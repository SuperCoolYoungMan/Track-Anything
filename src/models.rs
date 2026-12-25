use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Normalized status shared by every carrier.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TrackingStatus {
    Unknown,
    PickedUp,
    InTransit,
    OutForDelivery,
    Delivered,
    Exception,
}

impl TrackingStatus {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::PickedUp => "picked_up",
            Self::InTransit => "in_transit",
            Self::OutForDelivery => "out_for_delivery",
            Self::Delivered => "delivered",
            Self::Exception => "exception",
        }
    }

    pub const fn is_delivered(self) -> bool {
        matches!(self, Self::Delivered)
    }
}

impl std::fmt::Display for TrackingStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Normalize Korean, English, and Japanese carrier status strings.
pub fn normalize_status(raw: &str) -> TrackingStatus {
    let text = raw.to_lowercase();
    if text.contains("incomplete") {
        return TrackingStatus::Unknown;
    }
    // Check explicit non-delivery / failure phrases before matching "delivered".
    if [
        "undelivered",
        "not delivered",
        "could not be delivered",
        "unable to deliver",
        "failed delivery",
        "delivery failed",
        "delivery attempt",
        "attempted delivery",
        "unsuccessful",
        "배달실패",
        "배달 실패",
        "배송실패",
        "배송 실패",
        "미배달",
        "미배송",
        "보류",
        "반송",
        "취소",
        "exception",
        "returned",
        "cancel",
        "配達不可",
        "持戻",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::Exception;
    }
    // Future-tense / estimated delivery messages must not mark a parcel delivered.
    if [
        "expected to be delivered",
        "scheduled to be delivered",
        "estimated delivery",
        "to be delivered",
        "배달예정",
        "배달 예정",
        "배송예정",
        "배송 예정",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::InTransit;
    }
    // "Customs clearance completed" or similar non-delivery completions are in-transit.
    if text.contains("customs") && text.contains("completed") {
        return TrackingStatus::InTransit;
    }
    if [
        "배송완료",
        "배달완료",
        "배달 완료",
        "배송 완료",
        "配達完了",
        "delivered",
        "delivery completed",
        "delivery complete",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::Delivered;
    }
    if [
        "배송출발",
        "배달출발",
        "배달준비",
        "배달 준비중",
        "배달 준비 중",
        "배송 시작",
        "配達中",
        "out_for_delivery",
        "out for delivery",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::OutForDelivery;
    }
    if [
        "집하",
        "집화",
        "접수",
        "picked",
        "collected",
        "인수",
        "荷物受付",
        "label created",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::PickedUp;
    }
    if [
        "배송중",
        "배송 중",
        "발송",
        "이동중",
        "도착",
        "출고",
        "입고",
        "출발",
        "輸送中",
        "発送済み",
        "in_transit",
        "in transit",
        "transit",
        "shipped",
        "departed",
        "arrived",
        "processed",
        "customs",
    ]
    .iter()
    .any(|keyword| text.contains(keyword))
    {
        return TrackingStatus::InTransit;
    }
    TrackingStatus::Unknown
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackEvent {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub time: Option<String>,
    pub status: String,
    pub normalized_status: TrackingStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl TrackEvent {
    pub fn new(
        time: Option<String>,
        status: impl Into<String>,
        location: Option<String>,
        detail: Option<String>,
    ) -> Self {
        let status = status.into();
        let normalized_status = normalize_status(&status);
        Self {
            time,
            status,
            normalized_status,
            location,
            detail,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum CarrierSupport {
    Api,
    Url,
    Planned,
}

impl CarrierSupport {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Api => "api",
            Self::Url => "url",
            Self::Planned => "planned",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Carrier {
    pub id: String,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
    pub international: bool,
    pub support: CarrierSupport,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct TrackingResult {
    pub tracking_number: String,
    pub carrier_id: String,
    pub carrier_name: String,
    pub status: TrackingStatus,
    pub delivered: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub estimated_delivery: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tracking_url: Option<String>,
    pub events: Vec<TrackEvent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub elapsed_ms: Option<u64>,
    #[serde(default)]
    pub cached: bool,
    #[serde(skip)]
    pub raw: Option<Arc<Value>>,
}

impl TrackingResult {
    pub fn to_json_value(&self, include_raw: bool) -> Value {
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);
        if include_raw && let Some(raw) = &self.raw {
            value["raw"] = raw.as_ref().clone();
        }
        value
    }
}

#[derive(Debug, Clone, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackingItem {
    /// Tracking number in any common spacing/hyphen format.
    #[serde(alias = "trackingNumber", alias = "number")]
    pub tracking_number: String,
    /// Optional carrier id or alias.
    #[serde(default, alias = "carrier_id", alias = "carrierId")]
    pub carrier: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct BatchItemResult {
    pub tracking_number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carrier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<TrackingResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<crate::TrackingError>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScanAttempt {
    pub round: u32,
    pub carrier_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<TrackingStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivered: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event_count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<TrackingResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<crate::TrackingError>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Clone)]
pub struct ScanOptions {
    pub carriers: Option<Vec<String>>,
    pub rounds: u32,
    pub interval_ms: u64,
    pub concurrency: usize,
    pub stop_on_success: bool,
    /// When false, omit full event histories from non-best attempts to reduce payload size.
    pub verbose: bool,
}

impl Default for ScanOptions {
    fn default() -> Self {
        Self {
            carriers: None,
            rounds: 1,
            interval_ms: 500,
            concurrency: 8,
            stop_on_success: true,
            verbose: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ScanResult {
    pub tracking_number: String,
    pub candidates: Vec<String>,
    pub rounds_completed: u32,
    pub attempts: Vec<ScanAttempt>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<TrackingResult>,
    pub elapsed_ms: u64,
}

impl ScanResult {
    pub fn succeeded(&self) -> bool {
        self.best.is_some()
    }
}

#[derive(Debug, Clone)]
pub struct WatchOptions {
    pub carriers: Option<Vec<String>>,
    pub max_rounds: u32,
    pub interval_ms: u64,
    pub concurrency: usize,
    pub max_total_ms: Option<u64>,
    pub verbose: bool,
}

impl Default for WatchOptions {
    fn default() -> Self {
        Self {
            carriers: None,
            max_rounds: 5,
            interval_ms: 30_000,
            concurrency: 8,
            max_total_ms: None,
            verbose: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WatchResult {
    pub tracking_number: String,
    pub candidates: Vec<String>,
    pub rounds_completed: u32,
    pub delivered: bool,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub final_result: Option<TrackingResult>,
    pub scans: Vec<ScanResult>,
    pub elapsed_ms: u64,
}
