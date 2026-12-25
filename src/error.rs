use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Stable, machine-readable error categories exposed by CLI and MCP.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    InvalidTrackingNumber,
    UnknownCarrier,
    UnsupportedCarrier,
    AuthenticationRequired,
    Blocked,
    NotFound,
    RateLimited,
    Timeout,
    Network,
    Http,
    Parse,
    Upstream,
    Internal,
}

/// A serializable error safe to return to an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct TrackingError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub carrier_id: Option<String>,
    pub retryable: bool,
}

impl TrackingError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            carrier_id: None,
            retryable: false,
        }
    }

    pub fn with_carrier(mut self, carrier_id: impl Into<String>) -> Self {
        self.carrier_id = Some(carrier_id.into());
        self
    }

    pub fn retryable(mut self, retryable: bool) -> Self {
        self.retryable = retryable;
        self
    }

    pub fn invalid_tracking_number(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::InvalidTrackingNumber, message)
    }

    pub fn unknown_carrier(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnknownCarrier, message)
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::UnsupportedCarrier, message)
    }

    pub fn authentication(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::AuthenticationRequired, message)
    }

    pub fn blocked(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Blocked, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }

    pub fn parse(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Parse, message)
    }

    pub fn upstream(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Upstream, message).retryable(true)
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, message)
    }

    pub fn is_retryable(&self) -> bool {
        self.retryable
    }

    pub fn is_auth(&self) -> bool {
        self.code == ErrorCode::AuthenticationRequired
    }

    pub fn is_not_found(&self) -> bool {
        self.code == ErrorCode::NotFound
    }
}

impl fmt::Display for TrackingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(carrier) = &self.carrier_id {
            write!(f, "[{carrier}] {}", self.message)
        } else {
            f.write_str(&self.message)
        }
    }
}

impl std::error::Error for TrackingError {}

pub type Result<T> = std::result::Result<T, TrackingError>;
