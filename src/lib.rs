//! Track Anything: fast, carrier-direct parcel tracking.
//!
//! The crate exposes a reusable async [`TrackingService`], a carrier registry,
//! normalized tracking models, and an MCP server. It intentionally talks to
//! carrier-owned endpoints instead of requiring an aggregator account.

pub mod carriers;
pub mod cli;
pub mod config;
pub mod error;
pub mod http;
pub mod mcp;
pub mod models;
pub mod service;

pub use config::{Config, Credentials};
pub use error::{ErrorCode, Result, TrackingError};
pub use models::{
    BatchItemResult, Carrier, CarrierSupport, ScanAttempt, ScanOptions, ScanResult, TrackEvent,
    TrackingResult, TrackingStatus, WatchOptions, WatchResult,
};
pub use service::{TrackingService, clean_tracking_number};

/// Current crate/protocol version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
