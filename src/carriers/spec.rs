use std::sync::Arc;

use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;

use crate::models::{Carrier, CarrierSupport, TrackEvent, TrackingResult, TrackingStatus};

use super::AdapterKind;

/// Tracking-number format used for fast local carrier detection.
#[derive(Debug, Clone, Copy)]
pub enum Validator {
    Any,
    Never,
    DigitsOnly,
    Digits(&'static [usize]),
    DigitsRange { min: usize, max: usize },
    AlphaNumeric { min: usize, max: usize },
    Ems,
    Ups,
    Lotte,
}

impl Validator {
    /// Broad validators are useful as fallbacks but should not outrank a
    /// carrier-specific format during automatic tracking.
    pub const fn is_broad(self) -> bool {
        matches!(
            self,
            Self::DigitsOnly | Self::AlphaNumeric { .. } | Self::DigitsRange { .. }
        )
    }

    pub fn matches(self, value: &str) -> bool {
        if !value.is_ascii() {
            return false;
        }
        match self {
            Self::Any => !value.is_empty(),
            Self::Never => false,
            Self::DigitsOnly => !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()),
            Self::Digits(counts) => {
                value.bytes().all(|b| b.is_ascii_digit()) && counts.contains(&value.len())
            }
            Self::DigitsRange { min, max } => {
                value.bytes().all(|b| b.is_ascii_digit()) && (min..=max).contains(&value.len())
            }
            Self::AlphaNumeric { min, max } => {
                value.bytes().all(|b| b.is_ascii_alphanumeric())
                    && (min..=max).contains(&value.len())
            }
            Self::Ems => {
                let bytes = value.as_bytes();
                bytes.len() == 13
                    && bytes[..2].iter().all(|b| b.is_ascii_alphabetic())
                    && bytes[2..11].iter().all(|b| b.is_ascii_digit())
                    && bytes[11..].iter().all(|b| b.is_ascii_alphabetic())
            }
            Self::Ups => {
                let bytes = value.as_bytes();
                bytes.len() == 18
                    && bytes[..2].eq_ignore_ascii_case(b"1Z")
                    && bytes[2..].iter().all(|b| b.is_ascii_alphanumeric())
            }
            Self::Lotte => {
                if value.len() != 12 || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return false;
                }
                let prefix = value[..11].parse::<u64>().unwrap_or_default();
                let check = value[11..].parse::<u64>().unwrap_or_default();
                prefix % 7 == check
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct CarrierSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub country: Option<&'static str>,
    pub support: CarrierSupport,
    pub tracking_url_template: Option<&'static str>,
    pub international: bool,
    pub validator: Validator,
    pub adapter: AdapterKind,
}

impl CarrierSpec {
    pub fn matches(&self, tracking_number: &str) -> bool {
        self.validator.matches(tracking_number)
    }

    pub fn url_for(&self, tracking_number: &str) -> Option<String> {
        self.tracking_url_template.map(|template| {
            let encoded = utf8_percent_encode(tracking_number, NON_ALPHANUMERIC).to_string();
            template.replace("{tracking_number}", &encoded)
        })
    }

    pub fn to_carrier(&self) -> Carrier {
        Carrier {
            id: self.id.to_string(),
            name: self.name.to_string(),
            country: self.country.map(str::to_string),
            international: self.international,
            support: self.support,
        }
    }
}

pub(crate) fn result_from_events(
    spec: &'static CarrierSpec,
    tracking_number: &str,
    events: Vec<TrackEvent>,
    delivered_hint: bool,
) -> TrackingResult {
    let delivered = delivered_hint
        || events
            .last()
            .is_some_and(|event| event.normalized_status == TrackingStatus::Delivered);
    let status = if delivered {
        TrackingStatus::Delivered
    } else {
        events
            .last()
            .map(|event| event.normalized_status)
            .unwrap_or(TrackingStatus::Unknown)
    };
    TrackingResult {
        tracking_number: tracking_number.to_string(),
        carrier_id: spec.id.to_string(),
        carrier_name: spec.name.to_string(),
        status,
        delivered,
        estimated_delivery: None,
        tracking_url: spec.url_for(tracking_number),
        events,
        elapsed_ms: None,
        cached: false,
        raw: None,
    }
}

pub(crate) fn with_raw(mut result: TrackingResult, raw: Value) -> TrackingResult {
    result.raw = Some(Arc::new(raw));
    result
}
