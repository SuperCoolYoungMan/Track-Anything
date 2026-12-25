use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

use regex::Regex;
use serde_json::{Deserializer, Value};
use url::form_urlencoded;

use crate::carriers::html::{
    clean_status_prefix, find_table, find_table_by_class, parse_tables, strip_tags,
    tables_in_ancestor_class, tables_in_ancestor_id,
};
use crate::carriers::{AdapterKind, CarrierSpec, result_from_events, spec_for, with_raw};
use crate::config::Config;
use crate::error::{ErrorCode, Result, TrackingError};
use crate::http::{HttpClient, HttpRequest, cookie_header_from_set_cookie, encode_component};
use crate::models::{TrackEvent, TrackingResult};

const CJ_ENTRY_URL: &str = "https://www.cjlogistics.com/ko/tool/parcel/tracking";
const CJ_DETAIL_URL: &str = "https://www.cjlogistics.com/ko/tool/parcel/tracking-detail";
const EPOST_URL: &str = "https://service.epost.go.kr/trace.RetrieveDomRigiTraceList.comm";
const HANJIN_RESULT_URL: &str = "https://www.hanjin.com/kor/CMS/DeliveryMgr/WaybillResult.do";
const LOGEN_TRACE_URL: &str = "https://www.ilogen.com/web/personal/trace";
const LOTTE_API_URL: &str = "https://ftr.alps.llogis.com:18260/openapi/ftr/getCustomerInvTracking";
const CVSNET_URL: &str = "https://www.cvsnet.co.kr/invoice/tracking.do";
const DAESIN_SEARCH_URL: &str = "https://www.ds3211.co.kr/freight/internalFreightSearch.ht";
const COUPANG_URL: &str = "https://www.coupangls.com/web/modal/invoice";

const CJ_SESSION_TTL: Duration = Duration::from_secs(600);

static RE_CSRF_NAME_FIRST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"name="_csrf"\s+value="([^"]+)""#).expect("valid regex"));
static RE_CSRF_VALUE_FIRST: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"value="([^"]+)"[^>]*name="_csrf""#).expect("valid regex"));
static RE_COMM_SEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="[^"]*comm-sec[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static RE_EFFECT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="[^"]*effect[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static RE_MODAL_BODY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?s)class="[^"]*modal-body[^"]*"[^>]*>(.*?)</div>"#).expect("valid regex")
});
static RE_CVSNET_VAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"var\s+trackingInfo\s*=").expect("valid regex"));

#[derive(Clone)]
struct CjSession {
    entry_url: String,
    csrf: String,
    cookie: Option<String>,
    expires_at: Instant,
}

static CJ_SESSION_CACHE: LazyLock<Mutex<Option<CjSession>>> = LazyLock::new(|| Mutex::new(None));
static CJ_SESSION_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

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

fn cj_status_code(code: &str) -> Option<&'static str> {
    match code {
        "11" => Some("상품인수"),
        "21" | "41" | "44" => Some("상품이동중"),
        "42" => Some("배송지도착"),
        "82" => Some("배송출발"),
        "91" => Some("배달완료"),
        _ => None,
    }
}

pub(crate) fn parse_cj_payload(payload: &Value, tracking_number: &str) -> Result<TrackingResult> {
    let detail = payload.get("parcelDetailResultMap");
    let events_raw = detail
        .and_then(|value| value.get("resultList"))
        .and_then(Value::as_array);
    if events_raw.is_none_or(Vec::is_empty) {
        return Err(TrackingError::not_found("CJ대한통운 조회 결과가 없습니다"));
    }

    let mut events = Vec::new();
    let mut delivered = false;
    for item in events_raw.into_iter().flatten() {
        let code = string_value(item.get("crgSt")).unwrap_or_default();
        if code == "91" {
            delivered = true;
        }
        let status = string_value(item.get("scanNm"))
            .or_else(|| cj_status_code(&code).map(str::to_string))
            .unwrap_or_else(|| "알수없음".to_string());
        events.push(TrackEvent::new(
            string_value(item.get("dTime")),
            status,
            string_value(item.get("regBranNm")),
            None,
        ));
    }
    if events.is_empty() && !delivered {
        return Err(TrackingError::not_found("CJ대한통운 조회 결과가 없습니다"));
    }
    let result = result_from_events(spec(AdapterKind::Cj), tracking_number, events, delivered);
    Ok(with_raw(result, payload.clone()))
}

fn cached_cj_session(entry_url: &str) -> Option<CjSession> {
    let cache = CJ_SESSION_CACHE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    cache
        .as_ref()
        .filter(|session| session.entry_url == entry_url && session.expires_at > Instant::now())
        .cloned()
}

fn invalidate_cj_session(entry_url: &str) {
    let mut cache = CJ_SESSION_CACHE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    if cache
        .as_ref()
        .is_some_and(|session| session.entry_url == entry_url)
    {
        *cache = None;
    }
}

async fn cj_session(http: &HttpClient, entry_url: &str, force_refresh: bool) -> Result<CjSession> {
    if !force_refresh && let Some(session) = cached_cj_session(entry_url) {
        return Ok(session);
    }
    let _guard = CJ_SESSION_LOCK.lock().await;
    if !force_refresh && let Some(session) = cached_cj_session(entry_url) {
        return Ok(session);
    }
    let page = http.get(entry_url).await?;
    let cookie = cookie_header_from_set_cookie(&page.headers);
    let html = page.text();
    let csrf = RE_CSRF_NAME_FIRST
        .captures(&html)
        .or_else(|| RE_CSRF_VALUE_FIRST.captures(&html))
        .and_then(|captures| captures.get(1))
        .map(|value| value.as_str().to_string())
        .ok_or_else(|| TrackingError::parse("CJ대한통운 _csrf 토큰을 찾지 못했습니다"))?;
    let session = CjSession {
        entry_url: entry_url.to_string(),
        csrf,
        cookie,
        expires_at: Instant::now() + CJ_SESSION_TTL,
    };
    *CJ_SESSION_CACHE
        .lock()
        .unwrap_or_else(|poison| poison.into_inner()) = Some(session.clone());
    Ok(session)
}

pub(crate) async fn cj_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let entry_url = config.endpoint("kr.cjlogistics.entry", CJ_ENTRY_URL);
    let detail_url = config.endpoint("kr.cjlogistics.detail", CJ_DETAIL_URL);

    for attempt in 0..2 {
        let session = cj_session(http, &entry_url, attempt > 0).await?;
        let query = form_urlencoded::Serializer::new(String::new())
            .append_pair("paramInvcNo", tracking_number)
            .append_pair("_csrf", &session.csrf)
            .finish();
        let mut request = HttpRequest::post_form(
            format!("{detail_url}?{query}"),
            Vec::<(String, String)>::new(),
        )
        .header("Referer", &entry_url);
        if let Some(cookie) = &session.cookie {
            request = request.header("Cookie", cookie);
        }
        match http.request(request).await {
            Ok(response) => match response.json::<Value>() {
                Ok(payload) => return parse_cj_payload(&payload, tracking_number),
                Err(error) if attempt == 0 => {
                    tracing::debug!(%error, "CJ detail returned non-JSON; refreshing session");
                    invalidate_cj_session(&entry_url);
                }
                Err(error) => return Err(error),
            },
            Err(error)
                if attempt == 0
                    && matches!(
                        error.code,
                        ErrorCode::Blocked | ErrorCode::AuthenticationRequired
                    ) =>
            {
                invalidate_cj_session(&entry_url);
            }
            Err(error) => return Err(error),
        }
    }
    Err(TrackingError::upstream(
        "CJ대한통운 세션 갱신 후에도 조회하지 못했습니다",
    ))
}

pub(crate) fn parse_epost_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let tables = parse_tables(html);
    let table = find_table(&tables, "processTable")
        .ok_or_else(|| TrackingError::not_found("우체국 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    for row in &table.rows {
        if row.len() < 4 {
            continue;
        }
        let time = format!("{} {}", row[0], row[1]).trim().to_string();
        events.push(TrackEvent::new(
            (!time.is_empty()).then_some(time),
            clean_status_prefix(&row[3]),
            (!row[2].is_empty()).then(|| row[2].clone()),
            None,
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("우체국 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::Epost),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn epost_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.epost", EPOST_URL);
    let url = format!("{base}?sid1={}", encode_component(tracking_number));
    let html = http.get_text(url).await?;
    parse_epost_html(&html, tracking_number)
}

fn comm_section_text(html: &str) -> String {
    RE_COMM_SEC
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| strip_tags(value.as_str()))
        .unwrap_or_default()
}

pub(crate) fn parse_hanjin_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let comm = comm_section_text(html);
    if comm.contains("운송장이 등록되지 않") || comm.contains("잘못된 운송장") {
        return Err(TrackingError::not_found(comm));
    }
    if html.len() < 2000 && html.contains("운송장이 등록되지 않") {
        return Err(TrackingError::not_found("운송장이 등록되지 않았습니다"));
    }
    let tables = parse_tables(html);
    if tables.len() < 2 {
        return Err(TrackingError::not_found("한진택배 조회 결과가 없습니다"));
    }
    let mut events = Vec::new();
    for row in &tables[1].rows {
        if row.len() < 4 {
            continue;
        }
        let time = format!("{} {}", row[0], row[1]).trim().to_string();
        events.push(TrackEvent::new(
            (!time.is_empty()).then_some(time),
            row[3].clone(),
            (!row[2].is_empty()).then(|| row[2].clone()),
            None,
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("한진택배 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::Hanjin),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn hanjin_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let url = config.endpoint("kr.hanjin", HANJIN_RESULT_URL);
    let html = http
        .post_form_text(
            url,
            [
                ("wblnum", tracking_number),
                ("mCode", "MN038"),
                ("schLang", "KR"),
            ],
        )
        .await?;
    parse_hanjin_html(&html, tracking_number)
}

pub(crate) fn parse_logen_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    if html.contains("잘못된 접근입니다") && html.contains("운송장번호를 확인") {
        return Err(TrackingError::not_found(
            "잘못된 접근입니다. 운송장번호를 확인해주세요.",
        ));
    }
    let tables = parse_tables(html);
    let table = find_table_by_class(&tables, "data")
        .ok_or_else(|| TrackingError::not_found("로젠택배 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    let mut empty_messages = Vec::new();
    for row in &table.rows {
        if row.len() >= 4 {
            let mut status = row[2].clone();
            if status == "배송완료 사진확인" {
                status = "배송완료".to_string();
            }
            events.push(TrackEvent::new(
                (!row[0].is_empty()).then(|| row[0].clone()),
                status,
                (!row[1].is_empty()).then(|| row[1].clone()),
                (!row[3].is_empty()).then(|| row[3].clone()),
            ));
        } else if row.len() == 1 && !row[0].is_empty() {
            empty_messages.push(row[0].clone());
        }
    }
    if events.is_empty() {
        return Err(TrackingError::not_found(
            empty_messages
                .first()
                .cloned()
                .unwrap_or_else(|| "로젠택배 조회 결과가 없습니다".to_string()),
        ));
    }
    Ok(result_from_events(
        spec(AdapterKind::Logen),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn logen_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.logen", LOGEN_TRACE_URL);
    let url = format!("{base}/{}", encode_component(tracking_number));
    let html = http.get_text(url).await?;
    parse_logen_html(&html, tracking_number)
}

fn format_lotte_time(ymd: Option<&Value>, time: Option<&Value>) -> Option<String> {
    let ymd = string_value(ymd).unwrap_or_default();
    let time = string_value(time).unwrap_or_default();
    if ymd.len() == 8
        && ymd.bytes().all(|byte| byte.is_ascii_digit())
        && time.len() == 6
        && time.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Some(format!(
            "{}-{}-{} {}:{}:{}",
            &ymd[..4],
            &ymd[4..6],
            &ymd[6..],
            &time[..2],
            &time[2..4],
            &time[4..]
        ));
    }
    let joined = format!("{ymd} {time}").trim().to_string();
    (!joined.is_empty()).then_some(joined)
}

pub(crate) fn parse_lotte_payload(
    payload: &Value,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let tracking = payload
        .get("tracking")
        .and_then(Value::as_array)
        .filter(|tracking| !tracking.is_empty())
        .ok_or_else(|| TrackingError::not_found("롯데택배 조회 결과가 없습니다"))?;
    let mut events = Vec::new();
    let mut delivered = false;
    for item in tracking {
        let code = string_value(item.get("GODS_STAT_CD")).unwrap_or_default();
        if code == "41" {
            delivered = true;
        }
        let status = string_value(item.get("GODS_STAT_NM"))
            .or_else(|| (!code.is_empty()).then_some(code))
            .unwrap_or_else(|| "알수없음".to_string());
        let detail = [
            string_value(item.get("PTN_BRNSHP_NM")),
            string_value(item.get("STATUS")),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" - ");
        events.push(TrackEvent::new(
            format_lotte_time(item.get("SCAN_YMD"), item.get("SCAN_TME")),
            status,
            string_value(item.get("BRNSHP_NM")),
            (!detail.is_empty()).then_some(detail),
        ));
    }
    let result = result_from_events(spec(AdapterKind::Lotte), tracking_number, events, delivered);
    Ok(with_raw(result, payload.clone()))
}

pub(crate) async fn lotte_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.lotte", LOTTE_API_URL);
    let url = format!("{base}?invNo={}", encode_component(tracking_number));
    let payload: Value = http.get_json(url).await?;
    parse_lotte_payload(&payload, tracking_number)
}

pub(crate) fn parse_cvsnet_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let matched = RE_CVSNET_VAR
        .find(html)
        .ok_or_else(|| TrackingError::parse("CVSnet trackingInfo를 찾지 못했습니다"))?;
    let after = html[matched.end()..].trim_start();
    if !after.starts_with('{') {
        return Err(TrackingError::parse(
            "CVSnet trackingInfo JSON 객체를 찾지 못했습니다",
        ));
    }
    let data: Value = Deserializer::from_str(after)
        .into_iter::<Value>()
        .next()
        .transpose()
        .map_err(|error| TrackingError::parse(format!("CVSnet trackingInfo 파싱 실패: {error}")))?
        .ok_or_else(|| TrackingError::parse("CVSnet trackingInfo가 비어 있습니다"))?;
    let code = data.get("code").and_then(Value::as_i64);
    if matches!(code, Some(100 | 400 | 404)) {
        return Err(TrackingError::not_found(
            string_value(data.get("msg"))
                .unwrap_or_else(|| "Not found Tracking Number".to_string()),
        ));
    }
    let details = data
        .get("trackingDetails")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut events = Vec::new();
    for item in &details {
        let kind = string_value(item.get("transKind"))
            .or_else(|| string_value(item.get("transCode")))
            .unwrap_or_else(|| "unknown".to_string());
        let trans_kind = string_value(item.get("transKind"));
        events.push(TrackEvent::new(
            string_value(item.get("transTime")),
            kind.clone(),
            string_value(item.get("transWhere")),
            trans_kind.map(|kind| format!("{kind} 하였습니다.")),
        ));
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("편의점택배 조회 결과가 없습니다"));
    }
    let mut result = result_from_events(spec(AdapterKind::Cvsnet), tracking_number, events, false);
    if let Some(carrier_name) = string_value(data.get("carrierName")) {
        result.carrier_name = carrier_name;
    }
    Ok(with_raw(result, data))
}

pub(crate) async fn cvsnet_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.cvsnet", CVSNET_URL);
    let url = format!("{base}?invoice_no={}", encode_component(tracking_number));
    let html = http.get_text(url).await?;
    parse_cvsnet_html(&html, tracking_number)
}

fn effect_message(html: &str) -> String {
    RE_EFFECT
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| strip_tags(value.as_str()))
        .unwrap_or_default()
}

pub(crate) fn parse_daesin_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let tables = parse_tables(html);
    let scoped = tables_in_ancestor_id(&tables, "printarea");
    let candidates = if scoped.is_empty() {
        tables.iter().collect::<Vec<_>>()
    } else {
        scoped
    };
    if candidates.len() < 2 {
        let message = effect_message(html);
        if message.ends_with("운송된 내역이 없습니다.") {
            return Err(TrackingError::not_found(message));
        }
        return Err(TrackingError::not_found(if message.is_empty() {
            "대신택배 조회 결과가 없습니다".to_string()
        } else {
            message
        }));
    }
    let mut events = Vec::new();
    for row in candidates[1].rows.iter().skip(1) {
        if row.len() < 6 {
            continue;
        }
        let branch = &row[0];
        let location = &row[1];
        let enter_time = &row[3];
        let leave_time = &row[4];
        let current = &row[5];
        if !enter_time.is_empty() && current != "배달중" && current != "배송완료" {
            let status = if branch == "발송취급점" {
                "접수".to_string()
            } else {
                format!("{branch} - 도착")
            };
            events.push(TrackEvent::new(
                Some(enter_time.clone()),
                status,
                (!location.is_empty()).then(|| location.clone()),
                None,
            ));
        }
        if !leave_time.is_empty() {
            let status = if current == "배송완료" {
                "배송완료".to_string()
            } else {
                format!("{branch} - 출발")
            };
            events.push(TrackEvent::new(
                Some(leave_time.clone()),
                status,
                (!location.is_empty()).then(|| location.clone()),
                None,
            ));
        }
    }
    if events.is_empty() {
        return Err(TrackingError::not_found("대신택배 조회 결과가 없습니다"));
    }
    Ok(result_from_events(
        spec(AdapterKind::Daesin),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn daesin_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let url = config.endpoint("kr.daesin", DAESIN_SEARCH_URL);
    let response = http
        .request(HttpRequest::post_form(url, [("billno", tracking_number)]))
        .await?;
    let html = response.text_with_encoding(encoding_rs::EUC_KR);
    parse_daesin_html(&html, tracking_number)
}

fn modal_message(html: &str) -> String {
    RE_MODAL_BODY
        .captures(html)
        .and_then(|captures| captures.get(1))
        .map(|value| strip_tags(value.as_str()))
        .unwrap_or_default()
}

pub(crate) fn parse_coupangls_html(html: &str, tracking_number: &str) -> Result<TrackingResult> {
    let tables = parse_tables(html);
    let scoped = tables_in_ancestor_class(&tables, "tracking-detail");
    let candidates = if scoped.is_empty() {
        tables.iter().collect::<Vec<_>>()
    } else {
        scoped
    };
    let mut events = Vec::new();
    for table in candidates {
        let mut table_events = Vec::new();
        for row in &table.rows {
            if row.len() < 3 {
                continue;
            }
            let mut status = row[2].clone();
            if status == "배송완료 사진확인" {
                status = "배송완료".to_string();
            }
            table_events.push(TrackEvent::new(
                (!row[0].is_empty()).then(|| row[0].clone()),
                status.clone(),
                (!row[1].is_empty()).then(|| row[1].clone()),
                Some(if row[1].is_empty() {
                    status
                } else {
                    format!("{status} - {}", row[1])
                }),
            ));
        }
        if !table_events.is_empty() {
            events = table_events;
            break;
        }
    }
    if events.is_empty() {
        let message = modal_message(html);
        if message.contains("운송장 미등록") || message.contains("waybill is not registered")
        {
            return Err(TrackingError::not_found(message));
        }
        return Err(TrackingError::not_found(if message.is_empty() {
            "쿠팡로지스틱스 조회 결과가 없습니다".to_string()
        } else {
            message
        }));
    }
    Ok(result_from_events(
        spec(AdapterKind::CoupangLs),
        tracking_number,
        events,
        false,
    ))
}

pub(crate) async fn coupangls_fetch(
    http: &HttpClient,
    config: &Config,
    tracking_number: &str,
) -> Result<TrackingResult> {
    let base = config.endpoint("kr.coupangls", COUPANG_URL);
    let url = format!("{base}/{}", encode_component(tracking_number));
    let html = http.get_text(url).await?;
    parse_coupangls_html(&html, tracking_number)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::TrackingStatus;
    use serde_json::json;

    #[test]
    fn cj_parse_delivered() {
        let payload = json!({
            "parcelResultMap": {"resultList": [{"sendrNm": "x"}]},
            "parcelDetailResultMap": {"resultList": [
                {"dTime": "2026-12-15 09:00:00", "regBranNm": "서울허브", "crgSt": "21", "scanNm": "상품이동중"},
                {"dTime": "2026-12-15 12:00:00", "regBranNm": "경기광주오포", "crgSt": "91", "scanNm": "배달완료"}
            ]}
        });
        let result = parse_cj_payload(&payload, "1234567890").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(
            result.events.last().unwrap().location.as_deref(),
            Some("경기광주오포")
        );
    }

    #[test]
    fn cj_empty_events_returns_not_found() {
        let payload = json!({
            "parcelResultMap": {"resultList": [{"sendrNm": "x"}]},
            "parcelDetailResultMap": {"resultList": []}
        });
        let err = parse_cj_payload(&payload, "1234567890").unwrap_err();
        assert_eq!(err.code, ErrorCode::NotFound);
    }

    #[test]
    fn epost_parse_html() {
        let html = r#"<html><table id="processTable"><tbody>
          <tr><td>2026-12-15</td><td>09:00</td><td>서울</td><td>접수</td></tr>
          <tr><td>2026-12-15</td><td>15:00</td><td>부산</td><td>배달완료</td></tr>
        </tbody></table></html>"#;
        let result = parse_epost_html(html, "1111111111111").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].time.as_deref(), Some("2026-12-15 09:00"));
        assert_eq!(result.events.len(), 2);
    }

    #[test]
    fn hanjin_parse_html() {
        let html = r#"<html>
          <table><tr><td>구분</td><td>홍길동</td><td>김철수</td></tr></table>
          <table><tr><th>날짜</th><th>시간</th><th>처리장소</th><th>현재상태</th></tr>
          <tr><td>2026-12-15</td><td>10:00</td><td>서울</td><td>배송중</td></tr></table>
        </html>"#;
        let result = parse_hanjin_html(html, "123456789012").unwrap();
        assert_eq!(result.status, TrackingStatus::InTransit);
        assert_eq!(result.events[0].location.as_deref(), Some("서울"));
    }

    #[test]
    fn lotte_parse_and_format() {
        let payload = json!({"tracking": [{
            "GODS_STAT_CD": "41", "GODS_STAT_NM": "배달완료",
            "SCAN_YMD": "20261215", "SCAN_TME": "120000",
            "BRNSHP_NM": "서울", "PTN_BRNSHP_NM": "배송", "STATUS": "완료"
        }]});
        let result = parse_lotte_payload(&payload, "123456789013").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(
            result.events[0].time.as_deref(),
            Some("2026-12-15 12:00:00")
        );
    }

    #[test]
    fn logen_parse_html() {
        let html = r#"<html><table class="data"><tbody>
          <tr><td>2026-12-15 10:00</td><td>서울</td><td>배송완료 사진확인</td><td>문 앞</td></tr>
        </tbody></table></html>"#;
        let result = parse_logen_html(html, "1234567890").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.events[0].detail.as_deref(), Some("문 앞"));
    }

    #[test]
    fn cvsnet_parse_minified_and_multiline() {
        let html = r#"<script>var trackingInfo={"code":0,"carrierName":"CJ대한통운","trackingDetails":[{"transCode":"91","transKind":"배송완료","transTime":"2026-12-15 12:00","transWhere":"서울"}]};var other={};</script>"#;
        let result = parse_cvsnet_html(html, "1234567890").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
        assert_eq!(result.carrier_name, "CJ대한통운");
    }

    #[test]
    fn daesin_parse() {
        let html = r#"<html><body><div id="printarea">
          <table><tr><td>홍길동</td><td>010</td><td>김철수</td><td>010</td></tr></table>
          <table><tr><th>취급점</th></tr>
          <tr><td>발송취급점</td><td>서울점</td><td>02-123</td><td>2026-12-15 09:00</td><td>2026-12-15 10:00</td><td>배송중</td></tr>
          </table>
        </div></body></html>"#;
        let result = parse_daesin_html(html, "1234567890").unwrap();
        assert_eq!(result.events[0].status, "접수");
        assert_eq!(result.status, TrackingStatus::InTransit);
        assert_eq!(result.events.len(), 2);
    }

    #[test]
    fn coupangls_parse() {
        let html = r#"<html><body><div class="tracking-detail"><table><tbody>
          <tr><td>2026-12-15 10:00</td><td>서울</td><td>배송완료</td></tr>
        </tbody></table></div></body></html>"#;
        let result = parse_coupangls_html(html, "123456789012345").unwrap();
        assert_eq!(result.status, TrackingStatus::Delivered);
    }
}
