//! Model Context Protocol server exposing the tracking service to agents.

use futures::{StreamExt, stream};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ServerCapabilities, ServerConfig};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{
    ErrorData as McpError, Json, ServerHandler, ServiceExt, tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::models::{
    BatchItemResult, Carrier, CarrierSupport, ScanOptions, ScanResult, TrackingItem, WatchOptions,
};
use crate::service::TrackingService;
use crate::{TrackingError, VERSION};

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ListCarriersParams {
    /// ISO country code filter, for example KR, US, JP.
    pub country: Option<String>,
    /// Filter by support level: api, url, or planned.
    pub support: Option<CarrierSupport>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ListCarriersResponse {
    pub count: usize,
    pub carriers: Vec<Carrier>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct DetectCarrierParams {
    /// Tracking number in any common spacing/hyphen format.
    pub tracking_number: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct DetectCarrierResponse {
    pub tracking_number: String,
    pub candidates: Vec<Carrier>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackingUrlParams {
    pub tracking_number: String,
    /// Carrier id or alias, for example cj, kr.cjlogistics, fedex.
    pub carrier: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackingUrlResponse {
    pub carrier: String,
    pub tracking_url: Option<String>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackParcelParams {
    pub tracking_number: String,
    /// Optional carrier id or alias. If omitted, matching carriers race.
    pub carrier: Option<String>,
    /// Include the unmodified carrier payload. Off by default to save tokens.
    pub include_raw: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct TrackParcelsParams {
    pub items: Vec<TrackingItem>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct TrackParcelsResponse {
    pub count: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub results: Vec<BatchItemResult>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScanParcelParams {
    pub tracking_number: String,
    /// Explicit carrier ids/aliases. Defaults to every format-matching carrier.
    pub carriers: Option<Vec<String>>,
    /// Number of scan rounds for retryable failures (1-20, default 1).
    pub rounds: Option<u32>,
    /// Base delay between rounds in milliseconds (default 500).
    pub interval_ms: Option<u64>,
    /// Maximum concurrent carrier requests (default 8).
    pub concurrency: Option<usize>,
    /// Stop after the first round with a successful result (default true).
    pub stop_on_success: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct WatchParcelParams {
    pub tracking_number: String,
    /// Explicit carrier ids/aliases. Defaults to every format-matching carrier.
    pub carriers: Option<Vec<String>>,
    /// Maximum polling rounds (default 5, server cap applies).
    pub max_rounds: Option<u32>,
    /// Delay between polling rounds in milliseconds (default 30000).
    pub interval_ms: Option<u64>,
    /// Maximum concurrent carrier requests per round (default 8).
    pub concurrency: Option<usize>,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct ScanParcelsParams {
    pub items: Vec<TrackingItem>,
    pub rounds: Option<u32>,
    pub interval_ms: Option<u64>,
    pub concurrency: Option<usize>,
    pub stop_on_success: Option<bool>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanParcelItemResult {
    pub tracking_number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<ScanResult>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<TrackingError>,
    pub elapsed_ms: u64,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ScanParcelsResponse {
    pub count: usize,
    pub succeeded: usize,
    pub failed: usize,
    pub results: Vec<ScanParcelItemResult>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct ServerInfo {
    pub name: String,
    pub version: String,
    pub carrier_count: usize,
    pub api_carrier_count: usize,
    pub transports: Vec<String>,
    pub features: Vec<String>,
}

#[derive(Clone)]
pub struct TrackAnythingServer {
    service: TrackingService,
    #[allow(dead_code)] // Read by the rmcp tool_handler macro.
    tool_router: ToolRouter<Self>,
}

impl TrackAnythingServer {
    pub fn new(service: TrackingService) -> Self {
        Self {
            service,
            tool_router: Self::tool_router(),
        }
    }

    pub fn from_env() -> crate::Result<Self> {
        Ok(Self::new(TrackingService::from_env()?))
    }
}

#[tool_router]
impl TrackAnythingServer {
    #[tool(
        description = "List supported parcel carriers and their support level (api, url, planned)."
    )]
    fn list_carriers(
        &self,
        Parameters(params): Parameters<ListCarriersParams>,
    ) -> Json<ListCarriersResponse> {
        let country = params.country.map(|value| value.to_uppercase());
        let carriers = self
            .service
            .list_carriers()
            .into_iter()
            .filter(|carrier| {
                country
                    .as_ref()
                    .is_none_or(|country| carrier.country.as_deref() == Some(country))
            })
            .filter(|carrier| {
                params
                    .support
                    .is_none_or(|support| carrier.support == support)
            })
            .collect::<Vec<_>>();
        Json(ListCarriersResponse {
            count: carriers.len(),
            carriers,
        })
    }

    #[tool(
        description = "Find every carrier whose tracking-number format matches. Does not make network requests."
    )]
    fn detect_carrier(
        &self,
        Parameters(params): Parameters<DetectCarrierParams>,
    ) -> Json<DetectCarrierResponse> {
        let number = crate::clean_tracking_number(&params.tracking_number);
        let candidates = self.service.detect(&number);
        Json(DetectCarrierResponse {
            tracking_number: number,
            candidates,
        })
    }

    #[tool(description = "Build the official carrier tracking-page URL for a parcel.")]
    fn tracking_url(
        &self,
        Parameters(params): Parameters<TrackingUrlParams>,
    ) -> Result<Json<TrackingUrlResponse>, McpError> {
        let tracking_url = self
            .service
            .tracking_url(&params.tracking_number, &params.carrier)
            .map_err(|error| McpError::invalid_params(error.to_string(), None))?;
        Ok(Json(TrackingUrlResponse {
            carrier: params.carrier,
            tracking_url,
        }))
    }

    #[tool(
        description = "Track one parcel directly with a carrier. If carrier is omitted, matching carriers are queried concurrently and the first success wins."
    )]
    async fn track_parcel(
        &self,
        Parameters(params): Parameters<TrackParcelParams>,
    ) -> Result<CallToolResult, McpError> {
        let include_raw = params.include_raw.unwrap_or(false);
        Ok(
            match self
                .service
                .track(&params.tracking_number, params.carrier.as_deref())
                .await
            {
                Ok(result) if include_raw => CallToolResult::structured(result.to_json_value(true)),
                Ok(result) => CallToolResult::structured(json!(result)),
                Err(error) => CallToolResult::structured_error(json!({ "error": error })),
            },
        )
    }

    #[tool(
        description = "Track many parcels with bounded concurrency. Each item needs tracking_number and may include carrier. Individual failures are returned per item."
    )]
    async fn track_parcels(
        &self,
        Parameters(params): Parameters<TrackParcelsParams>,
    ) -> Json<TrackParcelsResponse> {
        let results = self.service.track_many(params.items).await;
        let succeeded = results
            .iter()
            .filter(|result| result.result.is_some())
            .count();
        Json(TrackParcelsResponse {
            count: results.len(),
            succeeded,
            failed: results.len().saturating_sub(succeeded),
            results,
        })
    }

    #[tool(
        description = "Scan all format-matching carriers concurrently and return every attempt. Supports repeated rounds for retryable failures."
    )]
    async fn scan_parcel(
        &self,
        Parameters(params): Parameters<ScanParcelParams>,
    ) -> Result<CallToolResult, McpError> {
        let options = ScanOptions {
            carriers: params.carriers,
            rounds: params.rounds.unwrap_or(1),
            interval_ms: params.interval_ms.unwrap_or(500),
            concurrency: params.concurrency.unwrap_or(8),
            stop_on_success: params.stop_on_success.unwrap_or(true),
        };
        Ok(
            match self.service.scan(&params.tracking_number, options).await {
                Ok(result) => CallToolResult::structured(json!(result)),
                Err(error) => CallToolResult::structured_error(json!({ "error": error })),
            },
        )
    }

    #[tool(
        description = "Poll every candidate carrier repeatedly until delivery is reported or the round budget is exhausted. Use this for long-running delivery watches."
    )]
    async fn watch_parcel(
        &self,
        Parameters(params): Parameters<WatchParcelParams>,
    ) -> Result<CallToolResult, McpError> {
        let options = WatchOptions {
            carriers: params.carriers,
            max_rounds: params.max_rounds.unwrap_or(5),
            interval_ms: params.interval_ms.unwrap_or(30_000),
            concurrency: params.concurrency.unwrap_or(8),
        };
        Ok(
            match self.service.watch(&params.tracking_number, options).await {
                Ok(result) => CallToolResult::structured(json!(result)),
                Err(error) => CallToolResult::structured_error(json!({ "error": error })),
            },
        )
    }

    #[tool(
        description = "Scan many parcels concurrently. Each item is scanned across candidate carriers; one failure never fails the whole batch."
    )]
    async fn scan_parcels(
        &self,
        Parameters(params): Parameters<ScanParcelsParams>,
    ) -> Json<ScanParcelsResponse> {
        let rounds = params.rounds.unwrap_or(1);
        let interval_ms = params.interval_ms.unwrap_or(500);
        let concurrency = params.concurrency.unwrap_or(8);
        let stop_on_success = params.stop_on_success.unwrap_or(true);
        let results = stream::iter(params.items.into_iter().map(|item| {
            let service = self.service.clone();
            async move {
                let started = std::time::Instant::now();
                let number = crate::clean_tracking_number(&item.tracking_number);
                let carriers = item.carrier.map(|carrier| vec![carrier]);
                let result = service
                    .scan(
                        &number,
                        ScanOptions {
                            carriers,
                            rounds,
                            interval_ms,
                            concurrency,
                            stop_on_success,
                        },
                    )
                    .await;
                let elapsed_ms = started.elapsed().as_millis() as u64;
                match result {
                    Ok(result) => ScanParcelItemResult {
                        tracking_number: number,
                        result: Some(result),
                        error: None,
                        elapsed_ms,
                    },
                    Err(error) => ScanParcelItemResult {
                        tracking_number: number,
                        result: None,
                        error: Some(error),
                        elapsed_ms,
                    },
                }
            }
        }))
        .buffered(4)
        .collect::<Vec<_>>()
        .await;
        let succeeded = results
            .iter()
            .filter(|result| result.result.is_some())
            .count();
        Json(ScanParcelsResponse {
            count: results.len(),
            succeeded,
            failed: results.len().saturating_sub(succeeded),
            results,
        })
    }

    #[tool(
        description = "Return server version, carrier coverage, transports, and enabled features."
    )]
    fn server_info(&self) -> Json<ServerInfo> {
        let carriers = self.service.list_carriers();
        Json(ServerInfo {
            name: "track-anything".to_string(),
            version: VERSION.to_string(),
            carrier_count: carriers.len(),
            api_carrier_count: carriers
                .iter()
                .filter(|carrier| carrier.support == CarrierSupport::Api)
                .count(),
            transports: vec!["stdio".to_string(), "streamable-http".to_string()],
            features: vec![
                "concurrent-scan".to_string(),
                "batch-tracking".to_string(),
                "round-retry".to_string(),
                "ttl-cache".to_string(),
                "per-host-rate-limit".to_string(),
                "circuit-breaker".to_string(),
                "watch-polling".to_string(),
                "http-bearer-auth".to_string(),
            ],
        })
    }
}

#[tool_handler]
impl ServerHandler for TrackAnythingServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::from_build_env())
            .with_instructions(
                "Track parcels directly through carrier-owned endpoints. Use detect_carrier for a free local format check, track_parcel for one shipment, scan_parcel to query every candidate, and track_parcels/scan_parcels for batches. Errors are structured and retryable failures are marked."
                    .to_string(),
            )
    }
}

/// Run the MCP server over stdio (the default for local agent clients).
pub async fn serve_stdio(service: TrackingService) -> anyhow::Result<()> {
    let server = TrackAnythingServer::new(service);
    let running = server.serve(rmcp::transport::stdio()).await?;
    running.waiting().await?;
    Ok(())
}

/// Run the MCP server over Streamable HTTP at `/mcp`.
pub async fn serve_http(service: TrackingService, bind: &str) -> anyhow::Result<()> {
    let cancellation = CancellationToken::new();
    let service_factory = {
        let service = service.clone();
        move || Ok::<_, std::io::Error>(TrackAnythingServer::new(service.clone()))
    };
    let mcp_service = StreamableHttpService::new(
        service_factory,
        LocalSessionManager::default().into(),
        StreamableHttpServerConfig::default().with_cancellation_token(cancellation.child_token()),
    );
    let mcp_router = axum::Router::new().route_service("/mcp", mcp_service);
    let bearer_token = std::env::var("TRACK_ANYTHING_HTTP_BEARER_TOKEN")
        .ok()
        .filter(|token| !token.is_empty());
    let auth_enabled = bearer_token.is_some();
    let mcp_router = if let Some(expected) = bearer_token {
        let expected = std::sync::Arc::new(expected);
        mcp_router.layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let expected = expected.clone();
                async move {
                    use subtle::ConstantTimeEq;
                    let authorized: bool = request
                        .headers()
                        .get(axum::http::header::AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .and_then(|value| value.strip_prefix("Bearer "))
                        .is_some_and(|token| token.as_bytes().ct_eq(expected.as_bytes()).into());
                    if authorized {
                        next.run(request).await
                    } else {
                        use axum::response::IntoResponse;
                        (axum::http::StatusCode::UNAUTHORIZED, "unauthorized").into_response()
                    }
                }
            },
        ))
    } else {
        mcp_router
    };
    let router = axum::Router::new().merge(mcp_router).route(
        "/healthz",
        axum::routing::get(|| async { axum::Json(json!({ "status": "ok" })) }),
    );
    let listener = tokio::net::TcpListener::bind(bind).await?;
    tracing::info!(%bind, auth_enabled, "Track Anything MCP listening on http://{bind}/mcp");
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            cancellation.cancel();
        })
        .await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{TrackingResult, TrackingStatus};

    #[test]
    fn registers_all_agent_tools() {
        let server = TrackAnythingServer::new(TrackingService::new(Default::default()).unwrap());
        let names = server
            .tool_router
            .list_all()
            .into_iter()
            .map(|tool| tool.name.to_string())
            .collect::<Vec<_>>();
        for expected in [
            "list_carriers",
            "detect_carrier",
            "tracking_url",
            "track_parcel",
            "track_parcels",
            "scan_parcel",
            "scan_parcels",
            "watch_parcel",
            "server_info",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
    }

    #[test]
    fn server_info_reports_version_and_carriers() {
        let server = TrackAnythingServer::new(TrackingService::new(Default::default()).unwrap());
        let info = server.server_info().0;
        assert_eq!(info.version, VERSION);
        assert!(info.carrier_count >= 19);
        assert_eq!(info.api_carrier_count, 19);
        assert!(
            info.features
                .iter()
                .any(|feature| feature == "concurrent-scan")
        );
    }

    #[test]
    fn detects_without_network() {
        let server = TrackAnythingServer::new(TrackingService::new(Default::default()).unwrap());
        let result = server
            .detect_carrier(Parameters(DetectCarrierParams {
                tracking_number: "1234-5678-9012-3".to_string(),
            }))
            .0;
        assert_eq!(result.tracking_number, "1234567890123");
        assert!(!result.candidates.is_empty());
    }

    #[test]
    fn tracking_result_serializes() {
        let result: TrackingResult = serde_json::from_value(json!({
            "tracking_number": "123",
            "carrier_id": "kr.cjlogistics",
            "carrier_name": "CJ대한통운",
            "status": "in_transit",
            "delivered": false,
            "events": []
        }))
        .unwrap();
        assert_eq!(result.status, TrackingStatus::InTransit);
    }
}
