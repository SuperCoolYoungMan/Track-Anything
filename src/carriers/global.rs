use std::sync::LazyLock;

use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use serde_json::{Value, json};
use url::form_urlencoded;

use crate::carriers::html::{
    element_text_by_selector, find_table_by_class, parse_tables_in_doc, strip_tags,
    tables_in_ancestor_id,
};
use crate::carriers::{AdapterKind, CarrierSpec, result_from_events, spec_for, with_raw};
use crate::config::Config;
use crate::error::{ErrorCode, Result, TrackingError};
use crate::http::{HttpClient, HttpRequest, cookie_header_from_set_cookie, encode_component};
use crate::models::{TrackEvent, TrackingResult, normalize_status};

const EPOST_EMS_URL: &str = "https://service.epost.go.kr/trace.RetrieveEmsRigiTraceList.comm";
const LOTTE_GLOBAL_URL: &str = "https://www.lotteglogis.com/home/reservation/global/track_ajax";
const DHL_API_URL: &str = "https://api-eu.dhl.com/track/shipments";
const FEDEX_API_BASE: &str = "https://apis.fedex.com";
const USPS_API_BASE: &str = "https://api.usps.com";
const UPS_PAGE_URL: &str = "https://www.ups.com/track";
const UPS_API_URL: &str = "https://webapis.ups.com/track/api/Track/GetStatus?loc=en_US";
const YAMATO_API_URL: &str = "https://toi.kuronekoyamato.co.jp/cgi-bin/tneko";
const SAGAWA_URL: &str = "https://k2k.sagawa-exp.co.jp/p/web/okurijosearch.do";
const CAINIAO_API_URL: &str = "https://global.cainiao.com/global/detail.json";
const TNT_API_URL: &str = "https://www.tnt.com/api/v3/shipment";
const UPU_EMS_URL: &str = "https://items.ems.post/api/publicTracking/track";

static SEL_NO_RESULTS: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("td.no-results-found").expect("valid selector"));
static SEL_ERROR_LIST: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse("ul.error").expect("valid selector"));
static SEL_YAMATO_INVOICE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".parts-tracking-invoice-block").expect("valid selector"));
static SEL_YAMATO_ERROR: LazyLock<Selector> = LazyLock::new(|| {
    Selector::parse(".parts-tracking-invoice-block .tracking-invoice-block-state.is-urgent-red")
        .expect("valid selector")
});
static SEL_YAMATO_LI: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".parts-tracking-invoice-block li").expect("valid selector"));
static SEL_ITEM: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".item").expect("valid selector"));
static SEL_DATE: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".date").expect("valid selector"));
static SEL_NAME: LazyLock<Selector> =
    LazyLock::new(|| Selector::parse(".name").expect("valid selector"));

static RE_UPS_XSRF: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"X-XSRF-TOKEN-ST=([^;]+)").expect("valid regex"));
static RE_USPS_NUMERIC_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(\d{1,2})/(\d{1,2})/(\d{4}),\s*(\d{1,2}):(\d{2})\s*([AaPp][Mm])")
        .expect("valid regex")
});
static RE_USPS_MONTH_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(January|February|March|April|May|June|July|August|September|October|November|December) (\d{1,2}), (\d{4}), (\d{1,2}):(\d{2})\s*([AaPp][Mm])",
    )
    .expect("valid regex")
});
static RE_SAGAWA_STATE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)<span[^>]*class="[^"]*state[^"]*"[^>]*>(.*?)</span>"#).expect("valid regex")
});
static RE_SAGAWA_DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d{4})年(\d{2})月(\d{2})日").expect("valid regex"));
static RE_TIME_ONLY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\d{1,2}:\d{2}(?::\d{2})?$").expect("valid regex"));

fn spec(kind: AdapterKind) -> &'static CarrierSpec {
    spec_for(kind).expect("carrier spec must exist for adapter")
}

fn string_value(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(value) if !value.is_empty() => Some(value.clone()),
        Value::String(_) | Value::Null => None,
        other => Some(other.to_string()),
    }
}

fn clean_text(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn descendant_text(element: &ElementRef<'_>, selector: &Selector) -> String {
    element
        .select(selector)
        .next()
        .map(|element| clean_text(&element.text().collect::<Vec<_>>().join("")))
        .unwrap_or_default()
}

pub(crate) fn parse_epost_ems_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let document = Html::parse_document(html);
    let not_found = element_text_by_selector(&document, &SEL_NO_RESULTS);
    if !not_found.is_empty() {
        return Err(TrackingError::not_found(not_found));
    }
    let error = element_text_by_selector(&document, &SEL_ERROR_LIST);
    if !error.is_empty() {
        return Err(TrackingError::upstream(error));
    }
    let tables = parse_tables_in_doc(&document);
    let table = find_table_by_class(&tables, "detail_off").or_else(|| {
        tables
            .iter()
            .find(|table| table.rows.iter().any(|row| row.len() >= 3))
    });
    let table = table.ok_or_else(|| TrackingError::not_found("우체국 EMS 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for row in &table.rows {
        if row.len() < 3 {
            continue;
        }
        let status = row[1].clone();
        let location = row[2].clone();
        let detail = row
            .get(3)
            .filter(|detail| !detail.is_empty())
            .cloned()
            .unwrap_or_else(|| format!("{status} - {location}"));
        events.push(TrackEvent::new(
            (!row[0].is_empty()).then(|| row[0].clone()),
            status,
            (!location.is_empty()).then_some(location),
            Some(detail),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("우체국 EMS 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::EpostEms),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn epost_ems_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.epost.ems", EPOST_EMS_URL);
    let url = format!(
        "{base}?POST_CODE={}&displayHeader=N",
        encode_component(tracking_number)
    );
    let html = http.get_text(url).await?;
    parse_epost_ems_html(&html, tracking_number)
}

pub(crate) fn parse_lotte_global_payload(
    payload: &Value,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let header = payload.get("responseHeader");
    if header
        .and_then(|header| header.get("result"))
        .and_then(Value::as_str)
        == Some("error")
    {
        let message = header
            .and_then(|header| header.get("message"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        if message.contains("does't exists") || message.contains("doesn't exists") {
            return Err(TrackingError::not_found(if message.is_empty() {
                "롯데글로벌 조회 결과가 없습니다"
            } else {
                message
            }));
        }
        return Err(TrackingError::upstream(if message.is_empty() {
            "롯데글로벌 조회 오류".to_string()
        } else {
            message.to_string()
        }));
    }
    let container = payload.get("trackingEvents");
    let items = container
        .and_then(|container| container.get("trackingEvents"))
        .or(container)
        .and_then(Value::as_array)
        .filter(|items| !items.is_empty())
        .ok_or_else(|| TrackingError::not_found("롯데글로벌 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for item in items {
        let description = string_value(item.get("description")).unwrap_or_else(|| "unknown".into());
        let date = string_value(item.get("date")).unwrap_or_default();
        let time = string_value(item.get("time")).unwrap_or_default();
        let joined = format!("{date} {time}").trim().to_string();
        events.push(TrackEvent::new(
            (!joined.is_empty()).then_some(joined),
            description.clone(),
            None,
            Some(description),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("롯데글로벌 조회 결과가 없습니다"));
    }
    let result = result_from_events(
        spec(AdapterKind::LotteGlobal),
        tracking_number,
        events,
        false,
    );
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn lotte_global_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let url = config.endpoint("kr.lotte.global", LOTTE_GLOBAL_URL);
    let payload: Value = http
        .post_form_json(url, [("inv_no", tracking_number)])
        .await?;
    parse_lotte_global_payload(&payload, tracking_number)
}

fn dhl_location(location: Option<&Value>) -> Option<String> {
    let location = location?;
    if let Some(text) = location.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    if let Some(address) = location.get("address")
        && let Some(text) = address
            .get("addressLocality")
            .or_else(|| address.get("locality"))
            .and_then(Value::as_str)
    {
        return Some(text.to_string());
    }
    for key in ["addressLocality", "locality", "name", "city"] {
        if let Some(text) = location.get(key).and_then(Value::as_str) {
            return Some(text.to_string());
        }
    }
    None
}

pub(crate) fn parse_dhl_payload(payload: &Value, tracking_number: &str) -> Result<TrackingResult> {
    let shipments = payload
        .get("shipments")
        .and_then(Value::as_array)
        .filter(|shipments| !shipments.is_empty())
        .ok_or_else(|| TrackingError::not_found("DHL 조회 결과가 없습니다"))?;
    let shipment = &shipments[0];
    let mut events = Vec::new();
    for item in shipment
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rev()
    {
        let status = string_value(item.get("status"))
            .or_else(|| string_value(item.get("description")))
            .unwrap_or_else(|| "unknown".to_string());
        events.push(TrackEvent::new(
            string_value(item.get("timestamp")),
            status,
            dhl_location(item.get("location")),
            string_value(item.get("description")),
        ));
    }
    let delivered_hint = shipment
        .get("status")
        .and_then(Value::as_str)
        .is_some_and(|status| normalize_status(status).is_delivered());
    if events.is_empty() && !delivered_hint {
        return Err(TrackingError::not_found("DHL 조회 결과가 없습니다"));
    }
    let result = result_from_events(
        spec(AdapterKind::Dhl),
        tracking_number,
        events,
        delivered_hint,
    );
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn dhl_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let api_key = config.credentials.dhl_api_key.as_deref().ok_or_else(|| {
        TrackingError::authentication(
            "DHL_API_KEY가 필요합니다. developer.dhl에서 발급받아 설정해 주세요.",
        )
    })?;
    let base = config.endpoint("de.dhl", DHL_API_URL);
    let query = form_urlencoded::Serializer::new(String::new())
        .append_pair("trackingNumber", tracking_number)
        .append_pair("language", "en")
        .append_pair("offset", "0")
        .append_pair("limit", "1")
        .finish();
    let response = http
        .request(
            HttpRequest::get(format!("{base}?{query}"))
                .header("DHL-API-Key", api_key)
                .header("Accept", "application/json")
                .with_credentials(),
        )
        .await?;
    let payload: Value = response.json()?;
    parse_dhl_payload(&payload, tracking_number)
}

fn fedex_location(location: Option<&Value>) -> Option<String> {
    let location = location?;
    if let Some(text) = location.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    let parts = ["city", "stateOrProvinceCode", "countryCode"]
        .into_iter()
        .filter_map(|key| location.get(key).and_then(Value::as_str))
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub(crate) fn parse_fedex_payload(
    payload: &Value,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let output = payload.get("output").cloned().unwrap_or_else(|| json!({}));
    let results = output
        .get("completeTrackResults")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if results.is_empty() {
        let message = output
            .get("errors")
            .and_then(Value::as_array)
            .and_then(|errors| errors.first())
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("FedEx 조회 결과가 없습니다");
        return Err(TrackingError::not_found(message));
    }
    let track_results = results[0]
        .get("trackResults")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let track_result = track_results
        .first()
        .ok_or_else(|| TrackingError::not_found("FedEx 조회 결과가 없습니다"))?;
    let latest = track_result.get("latestStatusDetail");
    let mut delivered = latest
        .and_then(|latest| {
            latest
                .get("code")
                .or_else(|| latest.get("derivedStatusCode"))
        })
        .and_then(Value::as_str)
        == Some("DL");
    let mut events = Vec::new();
    for item in track_result
        .get("scanEvents")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rev()
    {
        if item.get("eventType").and_then(Value::as_str) == Some("DL") {
            delivered = true;
        }
        let status = string_value(item.get("eventDescription"))
            .or_else(|| string_value(item.get("eventType")))
            .unwrap_or_else(|| "unknown".to_string());
        events.push(TrackEvent::new(
            string_value(item.get("date")),
            status,
            fedex_location(item.get("scanLocation")),
            string_value(item.get("eventDescription")),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("FedEx 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::FedEx), tracking_number, events, delivered);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn fedex_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let client_id = config
        .credentials
        .fedex_client_id
        .as_deref()
        .ok_or_else(|| {
            TrackingError::authentication(
                "FEDEX_CLIENT_ID와 FEDEX_CLIENT_SECRET이 필요합니다. FedEx 개발자 콘솔에서 발급받아 설정해 주세요.",
            )
        })?;
    let client_secret = config
        .credentials
        .fedex_client_secret
        .as_deref()
        .ok_or_else(|| {
            TrackingError::authentication(
                "FEDEX_CLIENT_ID와 FEDEX_CLIENT_SECRET이 필요합니다. FedEx 개발자 콘솔에서 발급받아 설정해 주세요.",
            )
        })?;
    let base = config.endpoint("us.fedex", FEDEX_API_BASE);
    let cache_key = format!("fedex:{base}:{client_id}");
    let body = json!({
        "includeDetailedScans": true,
        "trackingInfo": [
            {"trackingNumberInfo": {"trackingNumber": tracking_number}}
        ]
    });

    for attempt in 0..2 {
        let token = http
            .oauth_token(
                cache_key.clone(),
                format!("{base}/oauth/token"),
                vec![
                    ("grant_type".into(), "client_credentials".into()),
                    ("client_id".into(), client_id.into()),
                    ("client_secret".into(), client_secret.into()),
                ],
            )
            .await?;
        let response = http
            .request(
                HttpRequest::post_json(format!("{base}/track/v1/trackingnumbers"), body.clone())
                    .bearer(&token),
            )
            .await;
        match response {
            Ok(response) => {
                let payload: Value = response.json()?;
                return parse_fedex_payload(&payload, tracking_number);
            }
            Err(error) if attempt == 0 && error.code == ErrorCode::AuthenticationRequired => {
                http.invalidate_oauth_token(&cache_key);
            }
            Err(error) => return Err(error),
        }
    }
    Err(TrackingError::authentication(
        "FedEx OAuth 토큰을 갱신했지만 인증에 실패했습니다.",
    ))
}

fn format_ups_time(date: Option<&Value>, time: Option<&Value>) -> Option<String> {
    let date = string_value(date).unwrap_or_default();
    let time = string_value(time).unwrap_or_default();
    let date_parts = date.split('/').collect::<Vec<_>>();
    let time_parts = time.split(':').collect::<Vec<_>>();
    if let [month, day, year] = date_parts.as_slice()
        && let [hour, minute, second] = match time_parts.as_slice() {
            [hour, minute] => [*hour, *minute, "0"],
            [hour, minute, second] => [*hour, *minute, *second],
            _ => ["", "", ""],
        }
        && let (Ok(month), Ok(day), Ok(year), Ok(hour), Ok(minute), Ok(second)) = (
            month.parse::<u32>(),
            day.parse::<u32>(),
            year.parse::<u32>(),
            hour.parse::<u32>(),
            minute.parse::<u32>(),
            second.parse::<u32>(),
        )
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && hour < 24
        && minute < 60
        && second < 60
    {
        return Some(format!(
            "{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02}"
        ));
    }
    let joined = format!("{date} {time}").trim().to_string();
    (!joined.is_empty()).then_some(joined)
}

fn ups_location(location: Option<&Value>) -> Option<String> {
    let location = location?;
    if let Some(text) = location.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    let address = location.get("address").unwrap_or(location);
    let parts = ["city", "state", "country"]
        .into_iter()
        .filter_map(|key| address.get(key).and_then(Value::as_str))
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub(crate) fn parse_ups_payload(payload: &Value, tracking_number: &str) -> Result<TrackingResult> {
    if string_value(payload.get("statusCode")).as_deref() == Some("402") {
        return Err(TrackingError::invalid_tracking_number(
            "UPS 잘못된 운송장 번호",
        ));
    }
    let details = payload
        .get("trackDetails")
        .and_then(Value::as_array)
        .filter(|details| !details.is_empty())
        .ok_or_else(|| TrackingError::not_found("UPS 조회 결과가 없습니다"))?;
    let detail = &details[0];
    if string_value(detail.get("errorCode")).as_deref() == Some("504") {
        return Err(TrackingError::not_found("UPS 조회 결과가 없습니다"));
    }
    let mut events = Vec::new();
    for item in detail
        .get("shipmentProgressActivities")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rev()
    {
        let milestone = item.get("milestoneName");
        let status = string_value(item.get("activityScan"))
            .or_else(|| {
                milestone
                    .and_then(|milestone| milestone.get("name"))
                    .and_then(Value::as_str)
                    .map(str::to_string)
            })
            .unwrap_or_else(|| "unknown".to_string());
        events.push(TrackEvent::new(
            format_ups_time(item.get("gmtDate"), item.get("gmtTime")),
            status,
            ups_location(item.get("location")),
            string_value(item.get("activityScan")),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("UPS 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::Ups), tracking_number, events, false);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn ups_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let page_base = config.endpoint("us.ups.page", UPS_PAGE_URL);
    let api_url = config.endpoint("us.ups.api", UPS_API_URL);
    let page_url = format!(
        "{page_base}?track=yes&trackNums={}&loc=en_US",
        encode_component(tracking_number)
    );
    let page = http.get(page_url).await?;
    let cookie = cookie_header_from_set_cookie(&page.headers);
    let mut xsrf = None;
    for value in page.headers.get_all("set-cookie") {
        if let Ok(value) = value.to_str()
            && let Some(captures) = RE_UPS_XSRF.captures(value)
        {
            xsrf = captures.get(1).map(|value| value.as_str().to_string());
            break;
        }
    }
    let mut request = HttpRequest::post_json(
        api_url,
        json!({"Locale": "en_US", "TrackingNumber": [tracking_number]}),
    )
    .header("Accept", "application/json")
    .header("Content-Type", "application/json")
    .header("Origin", "https://www.ups.com");
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    if let Some(xsrf) = xsrf {
        request = request.header("X-Xsrf-Token", xsrf);
    }
    let response = http.request(request).await?;
    let payload: Value = response.json()?;
    parse_ups_payload(&payload, tracking_number)
}

const TRANSIT_PREFIXES: &[&str] = &[
    "USPS in possession of item",
    "Departed",
    "Arrived",
    "In Transit",
    "Processed",
    "Acceptance",
    "Customs",
    "Held in Customs",
    "Released from import customs",
    "Arrival at Post Office",
];

fn hour24(hour: u32, ampm: &str) -> u32 {
    (hour % 12)
        + if ampm.eq_ignore_ascii_case("am") {
            0
        } else {
            12
        }
}

fn extract_usps_time(text: &str) -> Option<String> {
    if let Some(captures) = RE_USPS_NUMERIC_TIME.captures(text) {
        let month = captures[1].parse::<u32>().ok()?;
        let day = captures[2].parse::<u32>().ok()?;
        let year = captures[3].parse::<u32>().ok()?;
        let hour = captures[4].parse::<u32>().ok()?;
        let minute = &captures[5];
        return Some(format!(
            "{year:04}-{month:02}-{day:02} {:02}:{minute}:00",
            hour24(hour, &captures[6])
        ));
    }
    let months = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let captures = RE_USPS_MONTH_TIME.captures(text)?;
    let month = months.iter().position(|month| *month == &captures[1])? + 1;
    let day = captures[2].parse::<u32>().ok()?;
    let year = captures[3].parse::<u32>().ok()?;
    let hour = captures[4].parse::<u32>().ok()?;
    let minute = &captures[5];
    Some(format!(
        "{year:04}-{month:02}-{day:02} {:02}:{minute}:00",
        hour24(hour, &captures[6])
    ))
}

fn usps_status_text(summary: &str) -> String {
    if summary.starts_with("Your item was delivered") {
        "Delivered".to_string()
    } else if summary.starts_with("Out for Delivery") {
        "Out for Delivery".to_string()
    } else if summary.starts_with("Shipping Label Created") {
        "접수".to_string()
    } else if TRANSIT_PREFIXES
        .iter()
        .any(|prefix| summary.starts_with(prefix))
    {
        "In Transit".to_string()
    } else {
        summary.to_string()
    }
}

pub(crate) fn parse_usps_payload(payload: &Value, tracking_number: &str) -> Result<TrackingResult> {
    let summaries = payload
        .get("eventSummaries")
        .and_then(Value::as_array)
        .filter(|summaries| !summaries.is_empty())
        .ok_or_else(|| TrackingError::not_found("USPS 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for item in summaries.iter().rev() {
        let text = if let Some(text) = item.as_str() {
            text.to_string()
        } else {
            string_value(item.get("eventDescription"))
                .or_else(|| string_value(item.get("description")))
                .unwrap_or_else(|| "unknown".to_string())
        };
        events.push(TrackEvent::new(
            extract_usps_time(&text),
            usps_status_text(&text),
            None,
            Some(text),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("USPS 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::Usps), tracking_number, events, false);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn usps_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let client_id = config
        .credentials
        .usps_client_id
        .as_deref()
        .ok_or_else(|| {
            TrackingError::authentication(
                "USPS_CLIENT_ID와 USPS_CLIENT_SECRET이 필요합니다. USPS 개발자 콘솔에서 발급받아 설정해 주세요.",
            )
        })?;
    let client_secret = config
        .credentials
        .usps_client_secret
        .as_deref()
        .ok_or_else(|| {
            TrackingError::authentication(
                "USPS_CLIENT_ID와 USPS_CLIENT_SECRET이 필요합니다. USPS 개발자 콘솔에서 발급받아 설정해 주세요.",
            )
        })?;
    let base = config.endpoint("us.usps", USPS_API_BASE);
    let cache_key = format!("usps:{base}:{client_id}");
    let tracking_url = format!(
        "{base}/tracking/v3/tracking/{}?expand=SUMMARY",
        encode_component(tracking_number)
    );

    for attempt in 0..2 {
        let token = http
            .oauth_token(
                cache_key.clone(),
                format!("{base}/oauth2/v3/token"),
                vec![
                    ("grant_type".into(), "client_credentials".into()),
                    ("client_id".into(), client_id.into()),
                    ("client_secret".into(), client_secret.into()),
                ],
            )
            .await?;
        let response = http
            .request(HttpRequest::get(&tracking_url).bearer(&token))
            .await;
        match response {
            Ok(response) => {
                let payload: Value = response.json()?;
                return parse_usps_payload(&payload, tracking_number);
            }
            Err(error) if attempt == 0 && error.code == ErrorCode::AuthenticationRequired => {
                http.invalidate_oauth_token(&cache_key);
            }
            Err(error) => return Err(error),
        }
    }
    Err(TrackingError::authentication(
        "USPS OAuth 토큰을 갱신했지만 인증에 실패했습니다.",
    ))
}

pub(crate) fn parse_yamato_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let document = Html::parse_document(html);
    if document.select(&SEL_YAMATO_INVOICE).next().is_none() {
        return Err(TrackingError::not_found("야마토운수 조회 결과가 없습니다"));
    }
    if let Some(error) = document.select(&SEL_YAMATO_ERROR).next() {
        let text = clean_text(&error.text().collect::<Vec<_>>().join(""));
        if !text.is_empty() {
            return Err(TrackingError::not_found(text));
        }
    }
    let mut events = Vec::new();
    for item in document.select(&SEL_YAMATO_LI) {
        let status = descendant_text(&item, &SEL_ITEM);
        let date = descendant_text(&item, &SEL_DATE);
        let location = descendant_text(&item, &SEL_NAME);
        if status.is_empty() && date.is_empty() && location.is_empty() {
            continue;
        }
        let status = if status.is_empty() {
            "unknown".to_string()
        } else {
            status
        };
        let detail = format!(
            "{} - {}",
            if location.is_empty() { "" } else { &location },
            status
        )
        .trim_matches(|character: char| character == '-' || character.is_whitespace())
        .to_string();
        events.push(TrackEvent::new(
            (!date.is_empty()).then_some(date),
            status,
            (!location.is_empty()).then_some(location),
            Some(detail),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("야마토운수 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::Yamato),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn yamato_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let url = config.endpoint("jp.yamato", YAMATO_API_URL);
    let html = http
        .post_form_text(url, [("category", "0"), ("number01", tracking_number)])
        .await?;
    parse_yamato_html(&html, tracking_number)
}

fn sagawa_state_text(html: &str) -> String {
    RE_SAGAWA_STATE
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| strip_tags(value.as_str()))
        .unwrap_or_default()
}

pub(crate) fn parse_sagawa_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let document = Html::parse_document(html);
    let tables = parse_tables_in_doc(&document);
    if sagawa_state_text(html) == "該当なし" {
        let message = crate::carriers::html::find_table(&tables, "list1")
            .filter(|table| table.rows.len() >= 2)
            .map(|table| {
                table
                    .rows
                    .iter()
                    .flatten()
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default();
        return Err(TrackingError::not_found(if message.is_empty() {
            "사가와 급편 조회 결과가 없습니다".to_string()
        } else {
            message
        }));
    }
    let scoped = tables_in_ancestor_id(&tables, "detail1");
    if scoped.len() < 2 {
        return Err(TrackingError::not_found("사가와 급편 조회 결과가 없습니다"));
    }
    let flat_info = scoped[0]
        .rows
        .iter()
        .flatten()
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let start_date = RE_SAGAWA_DATE
        .captures(&flat_info)
        .map(|captures| format!("{}-{}-{}", &captures[1], &captures[2], &captures[3]));
    let mut events = Vec::new();
    for row in scoped[1].rows.iter().skip(1) {
        if row.len() < 3 {
            continue;
        }
        let status = row[0].clone();
        let time = row[1].clone();
        let location = row[2].clone();
        let time = if let Some(start_date) = &start_date
            && RE_TIME_ONLY.is_match(&time)
        {
            format!("{start_date} {time}")
        } else {
            time
        };
        events.push(TrackEvent::new(
            (!time.is_empty()).then_some(time),
            status.clone(),
            (!location.is_empty()).then(|| location.clone()),
            Some(if location.is_empty() {
                status
            } else {
                format!("{location} - {status}")
            }),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("사가와 급편 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::Sagawa),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn sagawa_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("jp.sagawa", SAGAWA_URL);
    let url = format!("{base}?okurijoNo={}", encode_component(tracking_number));
    let html = http.get_text(url).await?;
    parse_sagawa_html(&html, tracking_number)
}

pub(crate) fn parse_cainiao_payload(
    payload: &Value,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let modules = payload
        .get("module")
        .and_then(Value::as_array)
        .filter(|modules| !modules.is_empty())
        .ok_or_else(|| TrackingError::not_found("Cainiao 조회 결과가 없습니다"))?;
    let module = &modules[0];
    let details = module
        .get("detailList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if module.get("mailNoSource").and_then(Value::as_str) == Some("EXTERNAL") && details.is_empty()
    {
        return Err(TrackingError::not_found("Cainiao 조회 결과가 없습니다"));
    }
    let transit_actions = [
        "GTMS_SC_ARRIVE",
        "GTMS_SC_DEPART",
        "GTMS_ACCEPT",
        "CC_IM_START",
        "LH_ARRIVE",
        "LH_DEPART",
        "LH_HO_AIRLINE",
        "CC_EX_SUCCESS",
        "LH_HO_IN_SUCCESS",
        "SC_OUTBOUND_SUCCESS",
        "CW_OUTBOUND",
    ];
    let mut events = Vec::new();
    for item in details.iter().rev() {
        let action = string_value(item.get("actionCode")).unwrap_or_default();
        let status = match action.as_str() {
            "GTMS_SIGNED" => "Delivered".to_string(),
            "GTMS_DO_DEPART" => "Out for delivery".to_string(),
            _ if transit_actions.contains(&action.as_str()) => "In Transit".to_string(),
            _ => {
                if action.is_empty() {
                    "unknown".to_string()
                } else {
                    action
                }
            }
        };
        events.push(TrackEvent::new(
            string_value(item.get("timeStr")),
            status,
            None,
            string_value(item.get("desc")),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("Cainiao 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::Cainiao), tracking_number, events, false);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn cainiao_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("cn.cainiao.global", CAINIAO_API_URL);
    let url = format!(
        "{base}?mailNos={}&lang=en-US&language=en-US",
        encode_component(tracking_number)
    );
    let payload: Value = http.get_json(url).await?;
    parse_cainiao_payload(&payload, tracking_number)
}

fn tnt_location(location: Option<&Value>) -> Option<String> {
    let location = location?;
    if let Some(text) = location.as_str() {
        return (!text.is_empty()).then(|| text.to_string());
    }
    let parts = ["city", "countryCode"]
        .into_iter()
        .filter_map(|key| location.get(key).and_then(Value::as_str))
        .collect::<Vec<_>>();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub(crate) fn parse_tnt_payload(payload: &Value, tracking_number: &str) -> Result<TrackingResult> {
    let output = payload
        .get("tracker.output")
        .cloned()
        .unwrap_or_else(|| json!({}));
    if output.get("notFound").is_some() {
        return Err(TrackingError::not_found("TNT 조회 결과가 없습니다"));
    }
    let consignments = output
        .get("consignment")
        .and_then(Value::as_array)
        .filter(|consignments| !consignments.is_empty())
        .ok_or_else(|| TrackingError::not_found("TNT 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for item in consignments[0]
        .get("events")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .rev()
    {
        let status =
            string_value(item.get("statusDescription")).unwrap_or_else(|| "unknown".into());
        events.push(TrackEvent::new(
            string_value(item.get("date")),
            status.clone(),
            tnt_location(item.get("location")),
            Some(status),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("TNT 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::Tnt), tracking_number, events, false);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn tnt_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("nl.tnt", TNT_API_URL);
    let url = format!(
        "{base}?con={}&locale=en_GB&searchType=CON&channel=OPENTRACK",
        encode_component(tracking_number)
    );
    let payload: Value = http.get_json(url).await?;
    parse_tnt_payload(&payload, tracking_number)
}

pub(crate) fn parse_upu_ems_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let document = Html::parse_document(html);
    let not_found = element_text_by_selector(&document, &SEL_NO_RESULTS);
    if !not_found.is_empty() {
        return Err(TrackingError::not_found(not_found));
    }
    let error = element_text_by_selector(&document, &SEL_ERROR_LIST);
    if !error.is_empty() {
        return Err(TrackingError::upstream(error));
    }
    let tables = parse_tables_in_doc(&document);
    let mut best: Option<(&crate::carriers::html::Table, usize)> = None;
    for table in &tables {
        let count = table.rows.iter().filter(|row| row.len() >= 3).count();
        if count > 0 && best.is_none_or(|(_, best_count)| count > best_count) {
            best = Some((table, count));
        }
    }
    let table = best
        .map(|(table, _)| table)
        .ok_or_else(|| TrackingError::not_found("UPU EMS 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for row in &table.rows {
        if row.len() < 3 {
            continue;
        }
        events.push(TrackEvent::new(
            (!row[0].is_empty()).then(|| row[0].clone()),
            row[1].clone(),
            (!row[2].is_empty()).then(|| row[2].clone()),
            Some(row[1].clone()),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("UPU EMS 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::UpuEms),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn upu_ems_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("un.upu.ems", UPU_EMS_URL);
    let url = format!(
        "{base}?language=EN&itemId={}",
        encode_component(tracking_number)
    );
    let html = http.get_text(url).await?;
    parse_upu_ems_html(&html, tracking_number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TrackingStatus;

    #[test]
    fn dhl_parse() {
        let payload = json!({"shipments": [{
            "status": "delivered",
            "events": [
                {"timestamp": "2026-12-15T10:00:00Z", "status": "delivered", "description": "Delivered", "location": {"address": {"addressLocality": "Seoul"}}},
                {"timestamp": "2026-12-14T10:00:00Z", "status": "transit", "description": "In transit", "location": {"address": {"addressLocality": "Busan"}}}
            ]
        }]});
        let result = parse_dhl_payload(&payload, "1234567890").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].location.as_deref(), Some("Busan"));
        assert_eq!(result.events[1].location.as_deref(), Some("Seoul"));
    }

    #[test]
    fn dhl_empty_without_delivered_returns_not_found() {
        let payload = json!({"shipments": [{"status": "transit", "events": []}]});
        let err = parse_dhl_payload(&payload, "1234567890").unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
    }

    #[test]
    fn fedex_parse() {
        let payload = json!({"output": {"completeTrackResults": [{
            "trackResults": [{
                "scanEvents": [
                    {"date": "2026-12-15T10:00:00", "eventType": "DL", "eventDescription": "Delivered", "scanLocation": {"city": "Seoul", "countryCode": "KR"}}
                ]
            }]
        }]}});
        let result = parse_fedex_payload(&payload, "123456789012").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].location.as_deref(), Some("Seoul, KR"));
    }

    #[test]
    fn ups_parse() {
        let payload = json!({"trackDetails": [{
            "shipmentProgressActivities": [
                {"gmtDate": "12/15/2026", "gmtTime": "10:00:00", "activityScan": "Delivered", "milestoneName": {"name": "Delivered"}}
            ]
        }]});
        let result = parse_ups_payload(&payload, "1Z12345E0205271688").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(
            result.events[0].time.as_deref(),
            Some("2026-12-15 10:00:00")
        );
    }

    #[test]
    fn usps_parse() {
        let payload = json!({"eventSummaries": [
            "Delivered, Front Door on December 15, 2026, 10:00 am",
            "In Transit to Next Facility on December 14, 2026, 9:00 am"
        ]});
        let result = parse_usps_payload(&payload, "1234567890123").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(
            result.events[0].time.as_deref(),
            Some("2026-12-14 09:00:00")
        );
        assert_eq!(
            result.events[1].time.as_deref(),
            Some("2026-12-15 10:00:00")
        );
    }

    #[test]
    fn epost_ems_parse() {
        let html = r#"<html><table class="detail_off"><tbody>
          <tr><td>2026-12-15 10:00</td><td>배달완료</td><td>Seoul</td><td>Delivered</td></tr>
        </tbody></table></html>"#;
        let result = parse_epost_ems_html(html, "EE123456789KR").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].detail.as_deref(), Some("Delivered"));
    }

    #[test]
    fn lotte_global_parse() {
        let payload = json!({
            "responseHeader": {"result": "success"},
            "trackingEvents": {"trackingEvents": [
                {"date": "2026-12-15", "time": "10:00:00", "description": "배달 완료"}
            ]}
        });
        let result = parse_lotte_global_payload(&payload, "1234567890").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
    }

    #[test]
    fn yamato_parse() {
        let html = r#"<html><body><div class="parts-tracking-invoice-block">
          <div class="tracking-invoice-block-detail"><ol>
            <li><span class="date">2026/12/15 10:00</span><span class="item">配達完了</span><span class="name">東京</span></li>
          </ol></div>
        </div></body></html>"#;
        let result = parse_yamato_html(html, "123456789012").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].location.as_deref(), Some("東京"));
    }

    #[test]
    fn sagawa_parse() {
        let html = r#"<html><body><dd id="detail1">
          <table><tr><td>お問い合わせ日</td><td>2026年12月15日</td></tr></table>
          <table><tr><th>状態</th><th>日時</th><th>場所</th></tr>
          <tr><td>輸送中</td><td>10:00</td><td>東京</td></tr></table>
        </dd></body></html>"#;
        let result = parse_sagawa_html(html, "123456789012").unwrap();
        assert_eq!(result.status, TrackingStatus::InTransit);
        assert_eq!(result.events[0].time.as_deref(), Some("2026-12-15 10:00"));
    }

    #[test]
    fn cainiao_parse() {
        let payload = json!({"module": [{
            "mailNoSource": "SOURCE",
            "detailList": [
                {"timeStr": "2026-12-15 10:00:00", "actionCode": "GTMS_SIGNED", "desc": "Delivered"}
            ]
        }]});
        let result = parse_cainiao_payload(&payload, "LP123456789CN").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
    }

    #[test]
    fn tnt_parse() {
        let payload = json!({"tracker.output": {"consignment": [{
            "events": [
                {"date": "2026-12-15T10:00:00Z", "statusDescription": "Delivered", "location": {"city": "Seoul", "countryCode": "KR"}}
            ]
        }]}});
        let result = parse_tnt_payload(&payload, "123456789").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].location.as_deref(), Some("Seoul, KR"));
    }

    #[test]
    fn upu_ems_parse() {
        let html = r#"<html><table><tbody>
          <tr><td>2026-12-15 10:00</td><td>Delivered</td><td>Seoul</td></tr>
        </tbody></table></html>"#;
        let result = parse_upu_ems_html(html, "EE123456789KR").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
    }

    #[test]
    fn upu_ems_not_found() {
        let html = r#"<html><table><tr><td class="no-results-found">No results found</td></tr></table></html>"#;
        let error = parse_upu_ems_html(html, "EE123456789KR").unwrap_err();
        assert!(error.message.contains("No results"));
    }
}
