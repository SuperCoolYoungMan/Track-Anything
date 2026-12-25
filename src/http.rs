use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use encoding_rs::Encoding;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use reqwest::header::{
    ACCEPT_LANGUAGE, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER, SET_COOKIE,
};
use reqwest::{Method, StatusCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep};
use url::Url;

use crate::config::Config;
use crate::error::{ErrorCode, Result, TrackingError};

const QUERY_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'/')
    .add(b':')
    .add(b';')
    .add(b'=')
    .add(b'&')
    .add(b'+')
    .add(b'$')
    .add(b',')
    .add(b'%')
    .add(b'@')
    .add(b'\\')
    .add(b'^')
    .add(b'|')
    .add(b'~')
    .add(b'[')
    .add(b']')
    .add(b'\'')
    .add(b'!');

const OAUTH_EXPIRY_MARGIN: Duration = Duration::from_secs(30);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);

/// Percent-encode a value for use in a query parameter or URL path segment.
pub fn encode_component(value: &str) -> String {
    utf8_percent_encode(value, QUERY_ENCODE_SET).to_string()
}

/// Extract `name=value` pairs from `Set-Cookie` headers for explicit forwarding
/// without relying on a process-global cookie jar.
pub fn cookie_header_from_set_cookie(headers: &HeaderMap) -> Option<String> {
    let pairs = headers
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .filter_map(|raw| raw.split(';').next())
        .map(str::trim)
        .filter(|pair| pair.contains('='))
        .collect::<Vec<_>>();
    (!pairs.is_empty()).then(|| pairs.join("; "))
}

#[derive(Debug, Clone)]
pub enum HttpBody {
    Form(Vec<(String, String)>),
    Json(Value),
}

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: HeaderMap,
    pub body: Option<HttpBody>,
    /// Marks whether the request carries carrier API credentials.
    pub send_credentials: bool,
    /// When false, HTTP redirects are not followed (prevents forwarding API keys).
    pub follow_redirects: bool,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            url: url.into(),
            headers: HeaderMap::new(),
            body: None,
            send_credentials: false,
            follow_redirects: true,
        }
    }

    pub fn post_form(
        url: impl Into<String>,
        form: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Self {
        Self {
            method: Method::POST,
            url: url.into(),
            headers: HeaderMap::new(),
            body: Some(HttpBody::Form(
                form.into_iter()
                    .map(|(key, value)| (key.into(), value.into()))
                    .collect(),
            )),
            send_credentials: false,
            follow_redirects: true,
        }
    }

    pub fn post_json(url: impl Into<String>, body: Value) -> Self {
        Self {
            method: Method::POST,
            url: url.into(),
            headers: HeaderMap::new(),
            body: Some(HttpBody::Json(body)),
            send_credentials: false,
            follow_redirects: true,
        }
    }

    pub fn header(mut self, name: &'static str, value: impl AsRef<str>) -> Self {
        if let (Ok(name), Ok(value)) = (
            HeaderName::from_bytes(name.as_bytes()),
            HeaderValue::from_str(value.as_ref()),
        ) {
            self.headers.insert(name, value);
        }
        self
    }

    pub fn bearer(mut self, token: &str) -> Self {
        self.send_credentials = true;
        self.follow_redirects = false;
        self.header("authorization", format!("Bearer {token}"))
    }

    pub fn with_credentials(mut self) -> Self {
        self.send_credentials = true;
        self.follow_redirects = false;
        self
    }

    pub fn no_redirects(mut self) -> Self {
        self.follow_redirects = false;
        self
    }
}

#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl HttpResponse {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn text_with_encoding(&self, encoding: &'static Encoding) -> String {
        let (text, _, _) = encoding.decode(&self.body);
        text.into_owned()
    }

    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        serde_json::from_slice(&self.body)
            .map_err(|error| TrackingError::parse(format!("invalid JSON response: {error}")))
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

#[derive(Clone)]
struct CachedToken {
    value: String,
    expires_at: Instant,
}

#[derive(Debug, Clone, Default)]
enum CircuitState {
    #[default]
    Closed,
    Failing {
        consecutive_failures: u32,
    },
    Open {
        open_until: Instant,
    },
    HalfOpen,
}

/// Shared async HTTP client with pooling, isolated sessions, retries,
/// per-host rate limits, OAuth single-flight caching, and half-open circuit breaking.
#[derive(Clone)]
pub struct HttpClient {
    inner: reqwest::Client,
    no_redirect: reqwest::Client,
    config: Arc<Config>,
    host_limiters: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    token_cache: Arc<Mutex<HashMap<String, CachedToken>>>,
    token_locks: Arc<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>>,
    circuits: Arc<Mutex<HashMap<String, CircuitState>>>,
}

impl HttpClient {
    pub fn new(config: Arc<Config>) -> Result<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static("ko-KR,ko;q=0.9,en;q=0.5"),
        );
        let https_only = config.https_only;
        let same_host_redirect = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.stop();
            }
            let target = attempt.url();
            if https_only && target.scheme() != "https" {
                return attempt.error("refusing non-HTTPS redirect");
            }
            if let Some(prev) = attempt.previous().last()
                && !same_origin_host(prev, target)
            {
                return attempt.error("refusing cross-host redirect");
            }
            attempt.follow()
        });

        let base_builder = || {
            reqwest::Client::builder()
                .use_rustls_tls()
                .https_only(config.https_only)
                .default_headers(default_headers.clone())
                .timeout(config.request_timeout)
                .connect_timeout(config.connect_timeout)
                .gzip(true)
                .brotli(true)
                .user_agent(config.user_agent.clone())
                .pool_max_idle_per_host(config.per_host_concurrency)
                .tcp_keepalive(Duration::from_secs(30))
        };

        let inner = base_builder()
            .redirect(same_host_redirect)
            .build()
            .map_err(|error| {
                TrackingError::internal(format!("HTTP client init failed: {error}"))
            })?;
        let no_redirect = base_builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|error| {
                TrackingError::internal(format!("HTTP no-redirect client init failed: {error}"))
            })?;

        Ok(Self {
            inner,
            no_redirect,
            config,
            host_limiters: Arc::new(Mutex::new(HashMap::new())),
            token_cache: Arc::new(Mutex::new(HashMap::new())),
            token_locks: Arc::new(Mutex::new(HashMap::new())),
            circuits: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub async fn get(&self, url: impl Into<String>) -> Result<HttpResponse> {
        self.request(HttpRequest::get(url)).await
    }

    pub async fn get_text(&self, url: impl Into<String>) -> Result<String> {
        Ok(self.get(url).await?.text())
    }

    pub async fn get_json<T: DeserializeOwned>(&self, url: impl Into<String>) -> Result<T> {
        self.get(url).await?.json()
    }

    pub async fn post_form_text(
        &self,
        url: impl Into<String>,
        form: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Result<String> {
        Ok(self
            .request(HttpRequest::post_form(url, form))
            .await?
            .text())
    }

    pub async fn post_form_json<T: DeserializeOwned>(
        &self,
        url: impl Into<String>,
        form: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> Result<T> {
        self.request(HttpRequest::post_form(url, form))
            .await?
            .json()
    }

    pub async fn post_json<T: DeserializeOwned>(
        &self,
        url: impl Into<String>,
        body: Value,
    ) -> Result<T> {
        self.request(HttpRequest::post_json(url, body))
            .await?
            .json()
    }

    fn host_key(url: &str) -> String {
        Url::parse(url)
            .ok()
            .and_then(|url| url.host_str().map(str::to_ascii_lowercase))
            .unwrap_or_else(|| "unknown".to_string())
    }

    fn limiter_for(&self, host: &str) -> Arc<Semaphore> {
        let mut limiters = self
            .host_limiters
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        limiters
            .entry(host.to_string())
            .or_insert_with(|| Arc::new(Semaphore::new(self.config.per_host_concurrency)))
            .clone()
    }

    /// Returns `Ok(true)` if this call owns the half-open probe slot.
    fn acquire_circuit(&self, host: &str) -> Result<bool> {
        if self.config.circuit_breaker_threshold == 0 {
            return Ok(false);
        }
        let mut circuits = self
            .circuits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let now = Instant::now();
        match circuits.get(host) {
            Some(CircuitState::Open { open_until }) if *open_until > now => {
                Err(TrackingError::upstream(format!(
                    "circuit breaker open for {host}; retry after cooldown"
                )))
            }
            Some(CircuitState::Open { .. }) => {
                circuits.insert(host.to_string(), CircuitState::HalfOpen);
                Ok(true)
            }
            Some(CircuitState::HalfOpen) => Err(TrackingError::upstream(format!(
                "circuit breaker half-open for {host}; probe in flight"
            ))),
            _ => Ok(false),
        }
    }

    fn record_success(&self, host: &str) {
        if self.config.circuit_breaker_threshold == 0 {
            return;
        }
        let mut circuits = self
            .circuits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        circuits.insert(host.to_string(), CircuitState::Closed);
    }

    fn record_failure(&self, host: &str, is_probe: bool) {
        if self.config.circuit_breaker_threshold == 0 {
            return;
        }
        let mut circuits = self
            .circuits
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        let open_until = Instant::now() + self.config.circuit_breaker_cooldown;
        if is_probe {
            circuits.insert(host.to_string(), CircuitState::Open { open_until });
            tracing::warn!(
                host,
                cooldown_secs = self.config.circuit_breaker_cooldown.as_secs(),
                "carrier circuit breaker re-opened after failed probe"
            );
            return;
        }
        let next = match circuits.get(host) {
            Some(CircuitState::Failing {
                consecutive_failures,
            }) => consecutive_failures.saturating_add(1),
            _ => 1,
        };
        if next >= self.config.circuit_breaker_threshold {
            circuits.insert(host.to_string(), CircuitState::Open { open_until });
            tracing::warn!(
                host,
                cooldown_secs = self.config.circuit_breaker_cooldown.as_secs(),
                "carrier circuit breaker opened"
            );
        } else {
            circuits.insert(
                host.to_string(),
                CircuitState::Failing {
                    consecutive_failures: next,
                },
            );
        }
    }

    /// Execute a request with bounded retries and exponential backoff + jitter.
    pub async fn request(&self, request: HttpRequest) -> Result<HttpResponse> {
        let host = Self::host_key(&request.url);
        let mut is_probe = self.acquire_circuit(&host)?;
        let limiter = self.limiter_for(&host);
        let mut last_error = TrackingError::internal("request did not run");
        let mut failed_retryable = false;

        for attempt in 0..=self.config.max_retries {
            if attempt > 0 && !is_probe {
                is_probe = match self.acquire_circuit(&host) {
                    Ok(probe) => probe,
                    Err(error) => return Err(error),
                };
            }
            let permit = limiter
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| TrackingError::internal("HTTP concurrency limiter closed"))?;
            let outcome = self.execute_once(&request).await;
            drop(permit);

            match outcome {
                Ok(response) => {
                    self.record_success(&host);
                    return Ok(response);
                }
                Err(AttemptFailure::Fatal(error)) => {
                    // 404/400/401/403 mean the host answered cleanly; close any half-open probe.
                    if matches!(error.code, ErrorCode::NotFound) || is_probe {
                        self.record_success(&host);
                    }
                    return Err(error);
                }
                Err(AttemptFailure::Retryable { error, retry_after }) => {
                    failed_retryable = true;
                    last_error = error;
                    if is_probe || attempt == self.config.max_retries {
                        break;
                    }
                    let exponential = self
                        .config
                        .retry_base_delay
                        .saturating_mul(1u32 << attempt.min(6));
                    let jitter = Duration::from_millis(fastrand::u64(
                        0..=self.config.retry_base_delay.as_millis() as u64,
                    ));
                    let delay = retry_after
                        .unwrap_or(exponential + jitter)
                        .min(MAX_RETRY_DELAY);
                    tracing::debug!(
                        attempt = attempt + 1,
                        delay_ms = delay.as_millis() as u64,
                        error = %last_error,
                        "retrying carrier request"
                    );
                    sleep(delay).await;
                }
            }
        }
        if failed_retryable {
            self.record_failure(&host, is_probe);
        }
        Err(last_error)
    }

    async fn execute_once(
        &self,
        request: &HttpRequest,
    ) -> std::result::Result<HttpResponse, AttemptFailure> {
        let client = if request.follow_redirects {
            &self.inner
        } else {
            &self.no_redirect
        };
        let mut builder = client
            .request(request.method.clone(), &request.url)
            .headers(request.headers.clone());
        builder = match &request.body {
            Some(HttpBody::Form(form)) => builder.form(form),
            Some(HttpBody::Json(json)) => builder.json(json),
            None => builder,
        };

        let mut response = builder.send().await.map_err(|error| {
            let code = if error.is_timeout() {
                ErrorCode::Timeout
            } else {
                ErrorCode::Network
            };
            if error.is_redirect() {
                AttemptFailure::Fatal(TrackingError::new(
                    ErrorCode::Http,
                    format!("redirect blocked: {error}"),
                ))
            } else {
                AttemptFailure::Retryable {
                    error: TrackingError::new(code, format!("network error: {error}"))
                        .retryable(true),
                    retry_after: None,
                }
            }
        })?;

        let status = response.status();
        let headers = response.headers().clone();
        if let Some(length) = response.content_length()
            && length > self.config.max_response_bytes as u64
        {
            return Err(AttemptFailure::Fatal(TrackingError::new(
                ErrorCode::Http,
                format!("response too large: {length} bytes"),
            )));
        }

        let mut body = Vec::with_capacity(
            response
                .content_length()
                .unwrap_or_default()
                .min(self.config.max_response_bytes as u64) as usize,
        );
        while let Some(chunk) =
            response
                .chunk()
                .await
                .map_err(|error| AttemptFailure::Retryable {
                    error: TrackingError::new(
                        ErrorCode::Network,
                        format!("failed reading response: {error}"),
                    )
                    .retryable(true),
                    retry_after: None,
                })?
        {
            if body.len() + chunk.len() > self.config.max_response_bytes {
                return Err(AttemptFailure::Fatal(TrackingError::new(
                    ErrorCode::Http,
                    "response exceeded size limit",
                )));
            }
            body.extend_from_slice(&chunk);
        }

        if status.is_success() {
            return Ok(HttpResponse {
                status,
                headers,
                body,
            });
        }

        let retry_after = parse_retry_after(&headers);
        let message = error_detail(status, &body);
        let error = match status.as_u16() {
            401 => TrackingError::authentication(message),
            403 if request.send_credentials => TrackingError::authentication(message),
            403 => TrackingError::blocked(message),
            404 => TrackingError::not_found(message),
            408 => TrackingError::new(ErrorCode::Timeout, message).retryable(true),
            429 => TrackingError::new(ErrorCode::RateLimited, message).retryable(true),
            500..=599 => TrackingError::upstream(message),
            _ => TrackingError::new(ErrorCode::Http, message),
        };
        if error.retryable {
            Err(AttemptFailure::Retryable { error, retry_after })
        } else {
            Err(AttemptFailure::Fatal(error))
        }
    }

    fn cached_token(&self, cache_key: &str) -> Option<String> {
        let cache = self
            .token_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        cache
            .get(cache_key)
            .filter(|token| token.expires_at > Instant::now() + OAUTH_EXPIRY_MARGIN)
            .map(|token| token.value.clone())
    }

    fn token_lock(&self, cache_key: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .token_locks
            .lock()
            .unwrap_or_else(|poison| poison.into_inner());
        locks
            .entry(cache_key.to_string())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// Evict a cached OAuth token (e.g. after an upstream 401 response).
    pub fn invalidate_oauth_token(&self, cache_key: &str) {
        self.token_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .remove(cache_key);
    }

    /// Fetch and cache an OAuth2 client-credentials token using per-key single-flight.
    pub async fn oauth_token(
        &self,
        cache_key: impl Into<String>,
        url: impl Into<String>,
        form: Vec<(String, String)>,
    ) -> Result<String> {
        let cache_key = cache_key.into();
        if let Some(token) = self.cached_token(&cache_key) {
            return Ok(token);
        }

        let lock = self.token_lock(&cache_key);
        let _guard = lock.lock().await;
        if let Some(token) = self.cached_token(&cache_key) {
            return Ok(token);
        }

        let response = self
            .request(HttpRequest::post_form(url, form).with_credentials())
            .await?;
        let payload: Value = response.json()?;
        let token = payload
            .get("access_token")
            .and_then(Value::as_str)
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                TrackingError::authentication("OAuth token response had no access_token")
            })?
            .to_string();
        let expires_in = payload
            .get("expires_in")
            .and_then(Value::as_u64)
            .unwrap_or(3_600)
            .clamp(60, 86_400);
        self.token_cache
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
            .insert(
                cache_key,
                CachedToken {
                    value: token.clone(),
                    expires_at: Instant::now() + Duration::from_secs(expires_in),
                },
            );
        Ok(token)
    }
}

enum AttemptFailure {
    Fatal(TrackingError),
    Retryable {
        error: TrackingError,
        retry_after: Option<Duration>,
    },
}

fn same_origin_host(a: &Url, b: &Url) -> bool {
    match (a.host_str(), b.host_str()) {
        (Some(ha), Some(hb)) => ha.eq_ignore_ascii_case(hb),
        _ => false,
    }
}

fn parse_retry_after(headers: &HeaderMap) -> Option<Duration> {
    let raw = headers.get(RETRY_AFTER)?.to_str().ok()?.trim();
    if let Ok(seconds) = raw.parse::<u64>() {
        return Some(Duration::from_secs(seconds).min(MAX_RETRY_DELAY));
    }
    let when = httpdate::parse_http_date(raw).ok()?;
    let delta = when.duration_since(SystemTime::now()).unwrap_or_default();
    Some(delta.min(MAX_RETRY_DELAY))
}

fn error_detail(status: StatusCode, body: &[u8]) -> String {
    let text = String::from_utf8_lossy(body);
    let trimmed = text.trim();
    if let Ok(payload) = serde_json::from_str::<Value>(trimmed) {
        let message = payload
            .get("message")
            .or_else(|| payload.get("Message"))
            .or_else(|| payload.get("error"))
            .and_then(Value::as_str);
        let code = payload
            .get("code")
            .or_else(|| payload.get("Code"))
            .and_then(Value::as_str);
        if let (Some(code), Some(message)) = (code, message) {
            return format!(
                "HTTP {status} code={code}: {}",
                message.chars().take(160).collect::<String>()
            );
        }
        if let Some(message) = message {
            return format!(
                "HTTP {status}: {}",
                message.chars().take(160).collect::<String>()
            );
        }
    }
    format!("HTTP {status}")
}

/// Small helper used by tests and adapter implementations.
pub fn json_string<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

// Keep JsonSchema linked in this module's public API docs for downstream users
// that generate schemas from HTTP-facing types.
#[allow(dead_code)]
fn _assert_json_schema<T: JsonSchema>() {}
