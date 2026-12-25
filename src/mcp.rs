//! Model Context Protocol server exposing the tracking service to agents.

use std::net::SocketAddr;
use std::sync::Arc;

use axum::http::header::{AUTHORIZATION, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::IntoResponse;
use futures::{StreamExt, stream};
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, Implementation, ServerCapabilities, ServerConfig, ToolAnnotations,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{
    ErrorData as McpError, Json, ServerHandler, ServiceExt, tool, tool_handler, tool_router,
};
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use subtle::ConstantTimeEq;
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

use crate::models::{
    BatchItemResult, Carrier, CarrierSupport, ScanOptions, ScanResult, TrackingItem,
    TrackingResult, WatchOptions, WatchResult,
};
use crate::service::TrackingService;
use crate::{TrackingError, VERSION};

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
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
#[serde(deny_unknown_fields)]
pub struct TrackingUrlParams {
    /// Tracking number in any common spacing/hyphen format.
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
#[serde(deny_unknown_fields)]
pub struct TrackParcelParams {
    /// Tracking number in any common spacing/hyphen format.
    pub tracking_number: String,
    /// Optional carrier id or alias. If omitted, format-specific carriers race first.
    pub carrier: Option<String>,
    /// Include the unmodified carrier payload. Off by default to save tokens.
    pub include_raw: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct TrackParcelsParams {
    /// Parcels to track concurrently (bounded by server max_batch_items).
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
#[serde(deny_unknown_fields)]
pub struct ScanParcelParams {
    /// Tracking number in any common spacing/hyphen format.
    pub tracking_number: String,
    /// Explicit carrier ids/aliases. Defaults to every format-matching carrier.
    pub carriers: Option<Vec<String>>,
    /// Number of scan rounds for retryable failures (capped by server max_scan_rounds, default cap 5).
    pub rounds: Option<u32>,
    /// Base delay between rounds in milliseconds (default 500).
    pub interval_ms: Option<u64>,
    /// Maximum concurrent carrier requests (default 8).
    pub concurrency: Option<usize>,
    /// Stop after the first round with a successful result (default true).
    pub stop_on_success: Option<bool>,
    /// Include full event histories in every attempt. Off by default to save tokens (best always includes events).
    pub verbose: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchParcelParams {
    /// Tracking number in any common spacing/hyphen format.
    pub tracking_number: String,
    /// Explicit carrier ids/aliases. Defaults to every format-matching carrier.
    pub carriers: Option<Vec<String>>,
    /// Maximum polling rounds (capped by server max_scan_rounds, default cap 5).
    pub max_rounds: Option<u32>,
    /// Delay between polling rounds in milliseconds (default 30000).
    pub interval_ms: Option<u64>,
    /// Maximum concurrent carrier requests per round (default 8).
    pub concurrency: Option<usize>,
    /// Total watch time budget in milliseconds (capped by server max_watch_total_time).
    pub max_total_ms: Option<u64>,
    /// Include full event histories in every per-round attempt. Off by default.
    pub verbose: Option<bool>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ScanParcelsParams {
    /// Parcels to scan concurrently (bounded by server max_batch_items).
    pub items: Vec<TrackingItem>,
    /// Number of scan rounds per parcel for retryable failures (capped by server max_scan_rounds).
    pub rounds: Option<u32>,
    /// Base delay between rounds in milliseconds (default 500).
    pub interval_ms: Option<u64>,
    /// Maximum concurrent carrier requests per parcel (default 8).
    pub concurrency: Option<usize>,
    /// Stop after the first round with a successful result (default true).
    pub stop_on_success: Option<bool>,
    /// Include full event histories in every attempt. Off by default.
    pub verbose: Option<bool>,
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
    pub max_batch_items: usize,
    pub max_scan_rounds: u32,
    pub transports: Vec<String>,
    pub features: Vec<String>,
}

/// Options controlling the Streamable HTTP MCP transport.
#[derive(Debug, Clone)]
pub struct HttpServerOptions {
    pub bind: String,
    pub bearer_token: Option<String>,
    pub allowed_hosts: Vec<String>,
    pub allowed_origins: Vec<String>,
    pub insecure: bool,
}

impl HttpServerOptions {
    pub fn from_env(bind: String, insecure: bool) -> Self {
        let bearer_token = std::env::var("TRACK_ANYTHING_HTTP_BEARER_TOKEN")
            .ok()
            .filter(|token| !token.is_empty());
        let allowed_hosts = env_csv("TRACK_ANYTHING_HTTP_ALLOWED_HOSTS");
        let allowed_origins = env_csv("TRACK_ANYTHING_HTTP_ALLOWED_ORIGINS");
        let env_insecure = std::env::var("TRACK_ANYTHING_HTTP_INSECURE")
            .ok()
            .is_some_and(|value| {
                matches!(
                    value.trim().to_ascii_lowercase().as_str(),
                    "1" | "true" | "yes"
                )
            });
        Self {
            bind,
            bearer_token,
            allowed_hosts,
            allowed_origins,
            insecure: insecure || env_insecure,
        }
    }
}

fn env_csv(name: &str) -> Vec<String> {
    std::env::var(name)
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(str::trim)
                .filter(|item| !item.is_empty())
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn is_loopback_bind(bind: &str) -> bool {
    if let Ok(addr) = bind.parse::<SocketAddr>() {
        return addr.ip().is_loopback();
    }
    let host = bind
        .rsplit_once(':')
        .map(|(host, _)| host)
        .unwrap_or(bind)
        .trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn normalized_schema_arc<T: JsonSchema>() -> Arc<Map<String, Value>> {
    let value = serde_json::to_value(schema_for!(T)).unwrap_or_else(|_| json!({"type": "object"}));
    let mut map = match value {
        Value::Object(map) => map,
        _ => Map::new(),
    };
    normalize_schema_object(&mut map);
    Arc::new(map)
}

fn normalize_schema_object(schema: &mut Map<String, Value>) {
    let defs = schema
        .remove("$defs")
        .and_then(|value| value.as_object().cloned())
        .unwrap_or_default();
    let mut root = Value::Object(std::mem::take(schema));
    inline_and_normalize(&mut root, &defs, 0);
    if let Value::Object(map) = root {
        *schema = map;
    }
}

fn inline_and_normalize(value: &mut Value, defs: &Map<String, Value>, depth: usize) {
    if depth > 32 {
        return;
    }
    match value {
        Value::Object(map) => {
            if let Some(ref_name) = map
                .get("$ref")
                .and_then(Value::as_str)
                .and_then(|reference| reference.strip_prefix("#/$defs/"))
                .map(str::to_string)
                && let Some(target) = defs.get(&ref_name)
            {
                let mut replacement = target.clone();
                // Preserve sibling description/default if present.
                if let Value::Object(rep_map) = &mut replacement {
                    for key in ["description", "default"] {
                        if let Some(val) = map.get(key) {
                            rep_map
                                .entry(key.to_string())
                                .or_insert_with(|| val.clone());
                        }
                    }
                }
                *value = replacement;
                inline_and_normalize(value, defs, depth + 1);
                return;
            }

            if let Some(format) = map.get("format").and_then(Value::as_str)
                && matches!(
                    format,
                    "uint" | "uint8" | "uint16" | "uint32" | "uint64" | "int32" | "int64"
                )
            {
                map.remove("format");
            }

            if let Some(Value::Array(types)) = map.get("type").cloned() {
                let branches = types
                    .into_iter()
                    .filter_map(|t| t.as_str().map(str::to_string))
                    .map(|t| {
                        let mut branch = Map::new();
                        branch.insert("type".to_string(), Value::String(t.clone()));
                        if t != "null" {
                            for key in [
                                "items",
                                "properties",
                                "required",
                                "enum",
                                "minimum",
                                "maximum",
                            ] {
                                if let Some(val) = map.get(key) {
                                    branch.insert(key.to_string(), val.clone());
                                }
                            }
                        }
                        Value::Object(branch)
                    })
                    .collect::<Vec<_>>();
                map.remove("type");
                for key in [
                    "items",
                    "properties",
                    "required",
                    "enum",
                    "minimum",
                    "maximum",
                ] {
                    map.remove(key);
                }
                map.insert("anyOf".to_string(), Value::Array(branches));
            }

            for child in map.values_mut() {
                inline_and_normalize(child, defs, depth + 1);
            }
        }
        Value::Array(items) => {
            for item in items {
                inline_and_normalize(item, defs, depth + 1);
            }
        }
        _ => {}
    }
}

fn build_tool_router() -> ToolRouter<TrackAnythingServer> {
    let mut router = ToolRouter::new();
    for mut route in TrackAnythingServer::tool_router() {
        let name = route.attr.name.to_string();
        let mut input = (*route.attr.input_schema).clone();
        normalize_schema_object(&mut input);
        route.attr.input_schema = Arc::new(input);

        if let Some(output) = route.attr.output_schema.take() {
            let mut map = (*output).clone();
            normalize_schema_object(&mut map);
            route.attr.output_schema = Some(Arc::new(map));
        }

        let open_world = matches!(
            name.as_str(),
            "track_parcel" | "track_parcels" | "scan_parcel" | "scan_parcels" | "watch_parcel"
        );
        route.attr.annotations = Some(
            ToolAnnotations::new()
                .read_only(true)
                .open_world(open_world),
        );

        match name.as_str() {
            "tracking_url" => {
                route.attr.output_schema = Some(normalized_schema_arc::<TrackingUrlResponse>());
            }
            "track_parcel" => {
                route.attr.output_schema = Some(normalized_schema_arc::<TrackingResult>());
            }
            "track_parcels" => {
                route.attr.output_schema = Some(normalized_schema_arc::<TrackParcelsResponse>());
            }
            "scan_parcel" => {
                route.attr.output_schema = Some(normalized_schema_arc::<ScanResult>());
            }
            "scan_parcels" => {
                route.attr.output_schema = Some(normalized_schema_arc::<ScanParcelsResponse>());
            }
            "watch_parcel" => {
                route.attr.output_schema = Some(normalized_schema_arc::<WatchResult>());
            }
            _ => {}
        }

        router.add_route(route);
    }
    router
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
            tool_router: build_tool_router(),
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
    ) -> Result<CallToolResult, McpError> {
        Ok(
            match self
                .service
                .tracking_url(&params.tracking_number, &params.carrier)
            {
                Ok(tracking_url) => CallToolResult::structured(json!(TrackingUrlResponse {
                    carrier: params.carrier,
                    tracking_url,
                })),
                Err(error) => CallToolResult::structured_error(json!({ "error": error })),
            },
        )
    }

    #[tool(
        description = "Track one parcel directly with a carrier. If carrier is omitted, format-specific carriers race first and broad fallbacks run only if needed."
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
    ) -> Result<CallToolResult, McpError> {
        Ok(match self.service.try_track_many(params.items).await {
            Ok(results) => {
                let succeeded = results
                    .iter()
                    .filter(|result| result.result.is_some())
                    .count();
                CallToolResult::structured(json!(TrackParcelsResponse {
                    count: results.len(),
                    succeeded,
                    failed: results.len().saturating_sub(succeeded),
                    results,
                }))
            }
            Err(error) => CallToolResult::structured_error(json!({ "error": error })),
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
            verbose: params.verbose.unwrap_or(false),
        };
        Ok(
            match self.service.scan(&params.tracking_number, options).await {
                Ok(result) => CallToolResult::structured(json!(result)),
                Err(error) => CallToolResult::structured_error(json!({ "error": error })),
            },
        )
    }

    #[tool(
        description = "Poll every candidate carrier repeatedly until delivery is reported, the round budget is exhausted, or max_total_ms elapses. Always bypasses cached reads."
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
            max_total_ms: params.max_total_ms,
            verbose: params.verbose.unwrap_or(false),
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
    ) -> Result<CallToolResult, McpError> {
        let max_batch = self.service.config().max_batch_items;
        if params.items.len() > max_batch {
            let error = TrackingError::invalid_tracking_number(format!(
                "batch size {} exceeds limit {max_batch}",
                params.items.len()
            ));
            return Ok(CallToolResult::structured_error(json!({ "error": error })));
        }
        let rounds = params.rounds.unwrap_or(1);
        let interval_ms = params.interval_ms.unwrap_or(500);
        let concurrency = params.concurrency.unwrap_or(8);
        let stop_on_success = params.stop_on_success.unwrap_or(true);
        let verbose = params.verbose.unwrap_or(false);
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
                            verbose,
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
        Ok(CallToolResult::structured(json!(ScanParcelsResponse {
            count: results.len(),
            succeeded,
            failed: results.len().saturating_sub(succeeded),
            results,
        })))
    }

    #[tool(
        description = "Return server version, carrier coverage, limits, transports, and enabled features."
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
            max_batch_items: self.service.config().max_batch_items,
            max_scan_rounds: self.service.config().max_scan_rounds,
            transports: vec!["stdio".to_string(), "streamable-http".to_string()],
            features: vec![
                "concurrent-scan".to_string(),
                "batch-tracking".to_string(),
                "round-retry".to_string(),
                "ttl-cache".to_string(),
                "single-flight-cache".to_string(),
                "per-host-rate-limit".to_string(),
                "circuit-breaker-half-open".to_string(),
                "watch-polling".to_string(),
                "http-bearer-auth".to_string(),
                "portable-schemas".to_string(),
            ],
        })
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for TrackAnythingServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(
                Implementation::new("track-anything", VERSION).with_title("Track Anything"),
            )
            .with_instructions(
                "Track parcels directly through carrier-owned endpoints. Use detect_carrier for a free local format check, track_parcel for one shipment, scan_parcel to query every candidate, watch_parcel to poll until delivery, and track_parcels/scan_parcels for batches. Errors are structured and retryable failures are marked."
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
    serve_http_with_options(
        service,
        HttpServerOptions::from_env(bind.to_string(), false),
    )
    .await
}

/// Run the MCP server over Streamable HTTP with explicit security and host options.
pub async fn serve_http_with_options(
    service: TrackingService,
    options: HttpServerOptions,
) -> anyhow::Result<()> {
    if !is_loopback_bind(&options.bind) && options.bearer_token.is_none() && !options.insecure {
        anyhow::bail!(
            "refusing to bind HTTP MCP to non-loopback address '{}' without TRACK_ANYTHING_HTTP_BEARER_TOKEN (pass --insecure to override)",
            options.bind
        );
    }
    let listener = TcpListener::bind(&options.bind).await?;
    serve_http_with_listener(service, listener, options).await
}

/// Run the MCP server on an already-bound listener (avoids port races in tests).
pub async fn serve_http_with_listener(
    service: TrackingService,
    listener: TcpListener,
    options: HttpServerOptions,
) -> anyhow::Result<()> {
    let cancellation = CancellationToken::new();
    let service_factory = {
        let service = service.clone();
        move || Ok::<_, std::io::Error>(TrackAnythingServer::new(service.clone()))
    };
    let mut http_config =
        StreamableHttpServerConfig::default().with_cancellation_token(cancellation.child_token());
    if !options.allowed_hosts.is_empty() {
        http_config = http_config.with_allowed_hosts(options.allowed_hosts.clone());
    }
    if !options.allowed_origins.is_empty() {
        http_config = http_config.with_allowed_origins(options.allowed_origins.clone());
    }
    let mcp_service = StreamableHttpService::new(
        service_factory,
        LocalSessionManager::default().into(),
        http_config,
    );
    let mcp_router = axum::Router::new().route_service("/mcp", mcp_service);
    let auth_enabled = options.bearer_token.is_some();
    let mcp_router = if let Some(expected) = options.bearer_token {
        let expected = Arc::new(expected);
        mcp_router.layer(axum::middleware::from_fn(
            move |request: axum::extract::Request, next: axum::middleware::Next| {
                let expected = expected.clone();
                async move {
                    let authorized = request
                        .headers()
                        .get(AUTHORIZATION)
                        .and_then(|value| value.to_str().ok())
                        .and_then(parse_bearer_token)
                        .is_some_and(|token| constant_time_str_eq(token, &expected));
                    if authorized {
                        next.run(request).await
                    } else {
                        (
                            StatusCode::UNAUTHORIZED,
                            [(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"))],
                            "unauthorized",
                        )
                            .into_response()
                    }
                }
            },
        ))
    } else {
        mcp_router
    };
    let router = axum::Router::new().merge(mcp_router).route(
        "/healthz",
        axum::routing::get(|| async { axum::Json(json!({ "status": "ok", "version": VERSION })) }),
    );
    let local_addr = listener.local_addr()?;
    tracing::info!(%local_addr, auth_enabled, "Track Anything MCP listening on http://{local_addr}/mcp");
    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            cancellation.cancel();
        })
        .await?;
    Ok(())
}

fn parse_bearer_token(header: &str) -> Option<&str> {
    let (scheme, token) = header.trim().split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| !token.is_empty())
}

fn constant_time_str_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    let max_len = a.len().max(b.len());
    let mut diff = (a.len() ^ b.len()) as u8;
    for index in 0..max_len {
        let ab = *a.get(index).unwrap_or(&0);
        let bb = *b.get(index).unwrap_or(&0);
        diff |= ab ^ bb;
    }
    diff.ct_eq(&0).into()
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) =
            tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            signal.recv().await;
        } else {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::{TrackingResult, TrackingStatus};

    #[test]
    fn registers_all_agent_tools_with_portable_schemas_and_annotations() {
        let server = TrackAnythingServer::new(TrackingService::new(Default::default()).unwrap());
        let tools = server.tool_router.list_all();
        let names = tools
            .iter()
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
        for tool in &tools {
            assert!(
                tool.annotations.is_some(),
                "missing annotations on {}",
                tool.name
            );
            let input_json = serde_json::to_string(&tool.input_schema).unwrap();
            assert!(
                !input_json.contains("$ref"),
                "un-inlined $ref in {} input schema: {input_json}",
                tool.name
            );
            assert!(
                !input_json.contains("\"uint"),
                "non-portable uint format in {} input schema",
                tool.name
            );
            assert!(
                tool.output_schema.is_some(),
                "missing outputSchema on {}",
                tool.name
            );
        }
    }

    #[test]
    fn server_info_reports_track_anything_not_rmcp() {
        let server = TrackAnythingServer::new(TrackingService::new(Default::default()).unwrap());
        let info = server.get_info();
        assert_eq!(info.server_info.name, "track-anything");
        assert_eq!(info.server_info.version, VERSION);

        let tool_info = server.server_info().0;
        assert_eq!(tool_info.version, VERSION);
        assert!(tool_info.carrier_count >= 19);
        assert_eq!(tool_info.api_carrier_count, 19);
        assert!(
            tool_info
                .features
                .iter()
                .any(|feature| feature == "portable-schemas")
        );
    }

    #[test]
    fn rejects_unknown_parameter_fields() {
        let err = serde_json::from_value::<TrackParcelParams>(json!({
            "tracking_number": "1234567890",
            "carrier_id": "cj"
        }))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field"));
    }

    #[test]
    fn detects_loopback_binds() {
        assert!(is_loopback_bind("127.0.0.1:8000"));
        assert!(is_loopback_bind("[::1]:8000"));
        assert!(is_loopback_bind("localhost:8000"));
        assert!(!is_loopback_bind("0.0.0.0:8000"));
        assert!(!is_loopback_bind("192.168.1.10:8000"));
    }

    #[test]
    fn bearer_parsing_is_case_insensitive() {
        assert_eq!(parse_bearer_token("Bearer secret"), Some("secret"));
        assert_eq!(parse_bearer_token("bearer secret"), Some("secret"));
        assert_eq!(parse_bearer_token("Basic abc"), None);
        assert_eq!(parse_bearer_token("Bearer   "), None);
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
