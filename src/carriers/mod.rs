//! Carrier registry and adapter dispatch.
//!
//! Every adapter talks to the carrier's own tracking surface. No aggregator
//! credentials are required.

mod global;
mod html;
mod kr;
mod spec;

pub use spec::{CarrierSpec, Validator};

use crate::config::Config;
use crate::error::{Result, TrackingError};
use crate::http::HttpClient;
use crate::models::{Carrier, CarrierSupport, TrackingResult, TrackingStatus};

pub(crate) use spec::{result_from_events, with_raw};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdapterKind {
    Cj,
    Epost,
    Hanjin,
    Logen,
    Lotte,
    Cvsnet,
    Daesin,
    CoupangLs,
    EpostEms,
    LotteGlobal,
    Dhl,
    FedEx,
    Ups,
    Usps,
    Yamato,
    Sagawa,
    Cainiao,
    Tnt,
    UpuEms,
    UrlOnly,
}

impl AdapterKind {
    pub(crate) async fn fetch(
        self,
        spec: &'static CarrierSpec,
        http: &HttpClient,
        config: &Config,
        tracking_number: &str,
    ) -> Result<TrackingResult> {
        match self {
            Self::Cj => kr::cj_fetch(http, config, tracking_number).await,
            Self::Epost => kr::epost_fetch(http, config, tracking_number).await,
            Self::Hanjin => kr::hanjin_fetch(http, config, tracking_number).await,
            Self::Logen => kr::logen_fetch(http, config, tracking_number).await,
            Self::Lotte => kr::lotte_fetch(http, config, tracking_number).await,
            Self::Cvsnet => kr::cvsnet_fetch(http, config, tracking_number).await,
            Self::Daesin => kr::daesin_fetch(http, config, tracking_number).await,
            Self::CoupangLs => kr::coupangls_fetch(http, config, tracking_number).await,
            Self::EpostEms => global::epost_ems_fetch(http, config, tracking_number).await,
            Self::LotteGlobal => global::lotte_global_fetch(http, config, tracking_number).await,
            Self::Dhl => global::dhl_fetch(http, config, tracking_number).await,
            Self::FedEx => global::fedex_fetch(http, config, tracking_number).await,
            Self::Ups => global::ups_fetch(http, config, tracking_number).await,
            Self::Usps => global::usps_fetch(http, config, tracking_number).await,
            Self::Yamato => global::yamato_fetch(http, config, tracking_number).await,
            Self::Sagawa => global::sagawa_fetch(http, config, tracking_number).await,
            Self::Cainiao => global::cainiao_fetch(http, config, tracking_number).await,
            Self::Tnt => global::tnt_fetch(http, config, tracking_number).await,
            Self::UpuEms => global::upu_ems_fetch(http, config, tracking_number).await,
            Self::UrlOnly => {
                if spec.support == CarrierSupport::Planned {
                    return Err(TrackingError::unsupported(format!(
                        "carrier {} is planned but not implemented yet",
                        spec.id
                    )));
                }
                Ok(TrackingResult {
                    tracking_number: tracking_number.to_string(),
                    carrier_id: spec.id.to_string(),
                    carrier_name: spec.name.to_string(),
                    status: TrackingStatus::Unknown,
                    delivered: false,
                    estimated_delivery: None,
                    tracking_url: spec.url_for(tracking_number),
                    events: Vec::new(),
                    elapsed_ms: None,
                    cached: false,
                    raw: None,
                })
            }
        }
    }
}

macro_rules! url_spec {
    ($id:literal, $name:literal, $country:expr, $url:literal, $international:expr) => {
        CarrierSpec {
            id: $id,
            name: $name,
            country: $country,
            support: CarrierSupport::Url,
            tracking_url_template: Some($url),
            international: $international,
            validator: Validator::Never,
            adapter: AdapterKind::UrlOnly,
        }
    };
}

const CJ: CarrierSpec = CarrierSpec {
    id: "kr.cjlogistics",
    name: "CJ대한통운",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://www.cjlogistics.com/ko/tool/parcel/tracking"),
    international: false,
    validator: Validator::Digits(&[10, 12]),
    adapter: AdapterKind::Cj,
};
const EPOST: CarrierSpec = CarrierSpec {
    id: "kr.epost",
    name: "우체국택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://service.epost.go.kr/trace.RetrieveDomRigiTraceList.comm?sid1={tracking_number}",
    ),
    international: false,
    validator: Validator::Digits(&[13]),
    adapter: AdapterKind::Epost,
};
const HANJIN: CarrierSpec = CarrierSpec {
    id: "kr.hanjin",
    name: "한진택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: None,
    international: false,
    validator: Validator::Digits(&[12, 14]),
    adapter: AdapterKind::Hanjin,
};
const LOTTE: CarrierSpec = CarrierSpec {
    id: "kr.lotte",
    name: "롯데택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: None,
    international: false,
    validator: Validator::Lotte,
    adapter: AdapterKind::Lotte,
};
const LOGEN: CarrierSpec = CarrierSpec {
    id: "kr.logen",
    name: "로젠택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://www.ilogen.com/web/personal/trace/{tracking_number}"),
    international: false,
    validator: Validator::DigitsOnly,
    adapter: AdapterKind::Logen,
};
const CVSNET: CarrierSpec = CarrierSpec {
    id: "kr.cvsnet",
    name: "편의점택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://www.cvsnet.co.kr/invoice/tracking.do?invoice_no={tracking_number}",
    ),
    international: false,
    validator: Validator::DigitsRange { min: 9, max: 20 },
    adapter: AdapterKind::Cvsnet,
};
const DAESIN: CarrierSpec = CarrierSpec {
    id: "kr.daesin",
    name: "대신택배",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: None,
    international: false,
    validator: Validator::DigitsOnly,
    adapter: AdapterKind::Daesin,
};
const COUPANG: CarrierSpec = CarrierSpec {
    id: "kr.coupangls",
    name: "쿠팡로지스틱스",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://www.coupangls.com/web/modal/invoice/{tracking_number}"),
    international: false,
    validator: Validator::DigitsRange { min: 10, max: 20 },
    adapter: AdapterKind::CoupangLs,
};
const EPOST_EMS: CarrierSpec = CarrierSpec {
    id: "kr.epost.ems",
    name: "우체국 EMS",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://service.epost.go.kr/trace.RetrieveEmsRigiTraceList.comm?POST_CODE={tracking_number}&displayHeader=N",
    ),
    international: true,
    validator: Validator::Ems,
    adapter: AdapterKind::EpostEms,
};
const LOTTE_GLOBAL: CarrierSpec = CarrierSpec {
    id: "kr.lotte.global",
    name: "롯데글로벌",
    country: Some("KR"),
    support: CarrierSupport::Api,
    tracking_url_template: None,
    international: true,
    validator: Validator::DigitsRange { min: 9, max: 20 },
    adapter: AdapterKind::LotteGlobal,
};
const DHL: CarrierSpec = CarrierSpec {
    id: "de.dhl",
    name: "DHL",
    country: Some("DE"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://www.dhl.com/kr-ko/home/tracking/tracking-parcel.html?submit=1&tracking-id={tracking_number}",
    ),
    international: true,
    validator: Validator::Digits(&[10, 11]),
    adapter: AdapterKind::Dhl,
};
const FEDEX: CarrierSpec = CarrierSpec {
    id: "us.fedex",
    name: "FedEx",
    country: Some("US"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://www.fedex.com/fedextrack/?trknbr={tracking_number}"),
    international: true,
    validator: Validator::Digits(&[12, 15, 20, 22]),
    adapter: AdapterKind::FedEx,
};
const UPS: CarrierSpec = CarrierSpec {
    id: "us.ups",
    name: "UPS",
    country: Some("US"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://www.ups.com/track?tracknum={tracking_number}"),
    international: true,
    validator: Validator::Ups,
    adapter: AdapterKind::Ups,
};
const USPS: CarrierSpec = CarrierSpec {
    id: "us.usps",
    name: "USPS",
    country: Some("US"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://tools.usps.com/go/TrackConfirmAction?tLabels={tracking_number}",
    ),
    international: true,
    validator: Validator::Digits(&[13, 20, 22]),
    adapter: AdapterKind::Usps,
};
const YAMATO: CarrierSpec = CarrierSpec {
    id: "jp.yamato",
    name: "야마토운수",
    country: Some("JP"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://toi.kuronekoyamato.co.jp/cgi-bin/tneko"),
    international: true,
    validator: Validator::Digits(&[12]),
    adapter: AdapterKind::Yamato,
};
const SAGAWA: CarrierSpec = CarrierSpec {
    id: "jp.sagawa",
    name: "사가와 급편",
    country: Some("JP"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://k2k.sagawa-exp.co.jp/p/web/okurijosearch.do?okurijoNo={tracking_number}",
    ),
    international: true,
    validator: Validator::Digits(&[12]),
    adapter: AdapterKind::Sagawa,
};
const CAINIAO: CarrierSpec = CarrierSpec {
    id: "cn.cainiao.global",
    name: "Cainiao",
    country: Some("CN"),
    support: CarrierSupport::Api,
    tracking_url_template: Some("https://global.cainiao.com/detail.htm?mailNo={tracking_number}"),
    international: true,
    validator: Validator::AlphaNumeric { min: 8, max: 32 },
    adapter: AdapterKind::Cainiao,
};
const TNT: CarrierSpec = CarrierSpec {
    id: "nl.tnt",
    name: "TNT",
    country: Some("NL"),
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://www.tnt.com/express/en_gb/site/tracking.html?consignmentNumber={tracking_number}",
    ),
    international: true,
    validator: Validator::DigitsRange { min: 9, max: 11 },
    adapter: AdapterKind::Tnt,
};
const UPU_EMS: CarrierSpec = CarrierSpec {
    id: "un.upu.ems",
    name: "UPU EMS",
    country: None,
    support: CarrierSupport::Api,
    tracking_url_template: Some(
        "https://items.ems.post/api/publicTracking/track?language=EN&itemId={tracking_number}",
    ),
    international: true,
    validator: Validator::Ems,
    adapter: AdapterKind::UpuEms,
};

const JAPAN_POST: CarrierSpec = url_spec!(
    "jp.japanpost",
    "Japan Post",
    Some("JP"),
    "https://trackings.post.japanpost.jp/services/srv/search/direct?reqCodeNo1={tracking_number}&locale=en",
    true
);
const ONTRAC: CarrierSpec = url_spec!(
    "us.ontrac",
    "OnTrac",
    Some("US"),
    "https://www.ontrac.com/tracking/?number={tracking_number}",
    false
);
const ROYAL_MAIL: CarrierSpec = url_spec!(
    "gb.royalmail",
    "Royal Mail",
    Some("GB"),
    "https://www.royalmail.com/track-your-item#/tracking-results/{tracking_number}",
    true
);
const AUSPOST: CarrierSpec = url_spec!(
    "au.auspost",
    "Australia Post",
    Some("AU"),
    "https://auspost.com.au/mypost/track/#/details/{tracking_number}",
    true
);
const SINGPOST: CarrierSpec = url_spec!(
    "sg.singpost",
    "Singapore Post",
    Some("SG"),
    "https://www.singpost.com/track-items?trackingid={tracking_number}",
    true
);
const DPD: CarrierSpec = url_spec!(
    "de.dpd",
    "DPD",
    Some("DE"),
    "https://tracking.dpd.de/status/en_US/parcel/{tracking_number}",
    true
);
const LA_POSTE: CarrierSpec = url_spec!(
    "fr.laposte",
    "La Poste / Colissimo",
    Some("FR"),
    "https://www.laposte.fr/outils/suivre-vos-envois?code={tracking_number}",
    true
);
const CANADA_POST: CarrierSpec = url_spec!(
    "ca.canadapost",
    "Canada Post",
    Some("CA"),
    "https://www.canadapost-postescanada.ca/track-reperage/en#/search?searchFor={tracking_number}",
    true
);
const CHINA_POST: CarrierSpec = url_spec!(
    "cn.chinapost",
    "China Post",
    Some("CN"),
    "https://yjcx.chinapost.com.cn/qps/english/yjcx?mailNumber={tracking_number}",
    true
);
const DELHIVERY: CarrierSpec = url_spec!(
    "in.delhivery",
    "Delhivery",
    Some("IN"),
    "https://www.delhivery.com/track/package/{tracking_number}",
    false
);
const DTDC: CarrierSpec = url_spec!(
    "in.dtdc",
    "DTDC",
    Some("IN"),
    "https://www.dtdc.in/tracking/tracking_results.asp?action=track&Type=awb_no&strCnno={tracking_number}",
    false
);
const BLUE_DART: CarrierSpec = url_spec!(
    "in.bluedart",
    "Blue Dart",
    Some("IN"),
    "https://www.bluedart.com/tracking?trackingNumber={tracking_number}",
    false
);
const ARAMEX: CarrierSpec = url_spec!(
    "ae.aramex",
    "Aramex",
    Some("AE"),
    "https://www.aramex.com/us/en/track/results?mode=0&ShipmentNumber={tracking_number}",
    true
);
const ILYANG: CarrierSpec = url_spec!(
    "kr.ilyang",
    "일양로지스",
    Some("KR"),
    "https://www.ilyanglogis.com/functionality/tracking/?invoice_no={tracking_number}",
    false
);
const KG_LOGIS: CarrierSpec = url_spec!(
    "kr.kglogis",
    "KG로지스",
    Some("KR"),
    "https://www.kglogis.co.kr/contents/waybill.jsp?item_no={tracking_number}",
    false
);
const KYUNGDONG: CarrierSpec = url_spec!(
    "kr.kdexp",
    "경동택배",
    Some("KR"),
    "https://kdexp.com/service/delivery/delivery_view.do?barcode={tracking_number}",
    false
);

pub static SPECS: &[CarrierSpec] = &[
    CJ,
    EPOST,
    HANJIN,
    LOTTE,
    LOGEN,
    CVSNET,
    DAESIN,
    COUPANG,
    EPOST_EMS,
    LOTTE_GLOBAL,
    DHL,
    FEDEX,
    UPS,
    USPS,
    YAMATO,
    SAGAWA,
    CAINIAO,
    TNT,
    UPU_EMS,
    JAPAN_POST,
    ONTRAC,
    ROYAL_MAIL,
    AUSPOST,
    SINGPOST,
    DPD,
    LA_POSTE,
    CANADA_POST,
    CHINA_POST,
    DELHIVERY,
    DTDC,
    BLUE_DART,
    ARAMEX,
    ILYANG,
    KG_LOGIS,
    KYUNGDONG,
];

pub fn list_carriers() -> Vec<Carrier> {
    SPECS.iter().map(CarrierSpec::to_carrier).collect()
}

pub fn detect_carriers(tracking_number: &str) -> Vec<&'static CarrierSpec> {
    SPECS
        .iter()
        .filter(|spec| spec.matches(tracking_number))
        .collect()
}

pub fn find_carrier(carrier_id: &str) -> Result<&'static CarrierSpec> {
    let normalized = normalize_carrier_id(carrier_id);
    SPECS
        .iter()
        .find(|spec| spec.id == normalized)
        .ok_or_else(|| {
            let choices = SPECS
                .iter()
                .map(|spec| spec.id)
                .collect::<Vec<_>>()
                .join(", ");
            TrackingError::unknown_carrier(format!(
                "unknown carrier {carrier_id:?}; choices: {choices}"
            ))
        })
}

pub fn normalize_carrier_id(value: &str) -> String {
    let key = value.trim().to_lowercase();
    let canonical = match key.as_str() {
        "cj" | "cj대한통운" | "대한통운" => "kr.cjlogistics",
        "epost" | "우체국" | "우체국택배" => "kr.epost",
        "hanjin" | "한진" | "한진택배" => "kr.hanjin",
        "lotte" | "롯데" | "롯데택배" => "kr.lotte",
        "logen" | "로젠" | "로젠택배" => "kr.logen",
        "cvsnet" | "gs25" | "편의점택배" => "kr.cvsnet",
        "daesin" | "대신" | "대신택배" => "kr.daesin",
        "coupangls" | "coupang" | "쿠팡" | "쿠팡로지스틱스" => "kr.coupangls",
        "ems" | "우체국ems" => "kr.epost.ems",
        "lotteglobal" | "롯데글로벌" => "kr.lotte.global",
        "dhl" => "de.dhl",
        "fedex" => "us.fedex",
        "ups" => "us.ups",
        "usps" => "us.usps",
        "yamato" | "야마토" | "야마토운수" => "jp.yamato",
        "sagawa" | "사가와" | "사가와급편" => "jp.sagawa",
        "cainiao" | "차이냐오" => "cn.cainiao.global",
        "tnt" => "nl.tnt",
        "upu" | "upuems" => "un.upu.ems",
        "japanpost" | "japan-post" | "日本郵便" => "jp.japanpost",
        "ontrac" => "us.ontrac",
        "royalmail" | "royal-mail" => "gb.royalmail",
        "auspost" | "australiapost" | "australia-post" => "au.auspost",
        "singpost" | "singaporepost" | "singapore-post" => "sg.singpost",
        "dpd" => "de.dpd",
        "laposte" | "colissimo" => "fr.laposte",
        "canadapost" | "canada-post" => "ca.canadapost",
        "chinapost" | "china-post" => "cn.chinapost",
        "delhivery" => "in.delhivery",
        "dtdc" => "in.dtdc",
        "bluedart" | "blue-dart" => "in.bluedart",
        "aramex" => "ae.aramex",
        "ilyang" | "일양" | "일양로지스" => "kr.ilyang",
        "kglogis" | "kg로지스" => "kr.kglogis",
        "kdexp" | "kyungdong" | "경동" | "경동택배" => "kr.kdexp",
        _ => return key,
    };
    canonical.to_string()
}

pub(crate) fn spec_for(adapter: AdapterKind) -> Option<&'static CarrierSpec> {
    SPECS.iter().find(|spec| spec.adapter == adapter)
}
