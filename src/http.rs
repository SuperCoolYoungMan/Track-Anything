use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use encoding_rs::Encoding;
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use reqwest::header::{ACCEPT_LANGUAGE, HeaderMap, HeaderName, HeaderValue, RETRY_AFTER};
use reqwest::{Method, StatusCode};
use schemars::JsonSchema;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use tokio::sync::{Mutex, Semaphore};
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

/// Percent-encode a value for use in a query parameter or URL path segment.
pub fn encode_component(value: &str) -> String {
    utf8_percent_encode(value, QUERY_ENCODE_SET).to_string()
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
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            url: url.into(),
            headers: HeaderMap::new(),
            body: None,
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
        }
    }

    pub fn post_json(url: impl Into<String>, body: Value) -> Self {
        Self {
            method: Method::POST,
            url: url.into(),
            headers: HeaderMap::new(),
            body: Some(HttpBody::Json(body)),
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

    pub fn bearer(self, token: &str) -> Self {
        self.header("authorization", format!("Bearer {token}"))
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
struct CircuitState {
    consecutive_failures: u32,
    open_until: Option<Instant>,
}

/// Shared async HTTP client with pooling, cookies, retries, and per-host limits.
#[derive(Clone)]
pub struct HttpClient {
    inner: reqwest::Client,
    config: Arc<Config>,
    host_limiters: Arc<Mutex<HashMap<String, Arc<Semaphore>>>>,
    token_cache: Arc<Mutex<HashMap<String, CachedToken>>>,
    circuits: Arc<Mutex<HashMap<String, CircuitState>>>,
}

impl HttpClient {
    pub fn new(config: Arc<Config>) -> Result<Self> {
        let mut default_headers = HeaderMap::new();
        default_headers.insert(
            ACCEPT_LANGUAGE,
            HeaderValue::from_static("ko-KR,ko;q=0.9,en;q=0.5"),
        );
        let inner = reqwest::Client::builder()
            .use_rustls_tls()
            .default_headers(default_headers)
            .timeout(config.request_timeout)
            .connect_timeout(config.connect_timeout)
            .cookie_store(true)
            .gzip(true)
            .brotli(true)
            .user_agent(config.user_agent.clone())
            .redirect(reqwest::redirect::Policy::limited(5))
            .pool_max_idle_per_host(config.per_host_concurrency)
            .tcp_keepalive(Duration::from_secs(30))
            .build()
            .map_err(|error| {
                TrackingError::internal(format!("HTTP client init failed: {error}"))
            })?;
        Ok(Self {
            inner,
            config,
            host_limiters: Arc::new(Mutex::new(HashMap::new())),
            token_cache: Arc::new(Mutex::new(HashMap::new())),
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

    async fn limiter_for(&self, host: &str) -> Result<Arc<Semaphore>> {
        let mut limiters = self.host_limiters.lock().await;
        Ok(limiters
            .entry(host.to_string())
            .or_insert_with(|| Arc::new(Semaphore::new(self.config.per_host_concurrency)))
            .clone())
    }

    async fn check_circuit(&self, host: &str) -> Result<()> {
        if self.config.circuit_breaker_threshold == 0 {
            return Ok(());
        }
        let mut circuits = self.circuits.lock().await;
        if let Some(state) = circuits.get_mut(host)
            && let Some(open_until) = state.open_until
        {
            if open_until > Instant::now() {
                return Err(TrackingError::upstream(format!(
                    "circuit breaker open for {host}; retry after cooldown"
                )));
            }
            state.open_until = None;
            state.consecutive_failures = 0;
        }
        Ok(())
    }

    async fn record_success(&self, host: &str) {
        if self.config.circuit_breaker_threshold == 0 {
            return;
        }
        if let Some(state) = self.circuits.lock().await.get_mut(host) {
            state.consecutive_failures = 0;
            state.open_until = None;
        }
    }

    async fn record_failure(&self, host: &str, retryable: bool) {
        if !retryable || self.config.circuit_breaker_threshold == 0 {
            return;
        }
        let mut circuits = self.circuits.lock().await;
        let state = circuits.entry(host.to_string()).or_default();
        state.consecutive_failures = state.consecutive_failures.saturating_add(1);
        if state.consecutive_failures >= self.config.circuit_breaker_threshold {
            state.open_until = Some(Instant::now() + self.config.circuit_breaker_cooldown);
            state.consecutive_failures = 0;
            tracing::warn!(
                host,
                cooldown_secs = self.config.circuit_breaker_cooldown.as_secs(),
                "carrier circuit breaker opened"
            );
        }
    }

    /// Execute a request with bounded retries and exponential backoff + jitter.
    pub async fn request(&self, request: HttpRequest) -> Result<HttpResponse> {
        let host = Self::host_key(&request.url);
        self.check_circuit(&host).await?;
        let limiter = self.limiter_for(&host).await?;
        let mut last_error = TrackingError::internal("request did not run");

        for attempt in 0..=self.config.max_retries {
            let permit = limiter
                .clone()
                .acquire_owned()
                .await
                .map_err(|_| TrackingError::internal("HTTP concurrency limiter closed"))?;
            let outcome = self.execute_once(&request).await;
            drop(permit);

            match outcome {
                Ok(response) => {
                    self.record_success(&host).await;
                    return Ok(response);
                }
                Err(AttemptFailure::Fatal(error)) => {
                    self.record_failure(&host, error.retryable).await;
                    return Err(error);
                }
                Err(AttemptFailure::Retryable { error, retry_after }) => {
                    self.record_failure(&host, true).await;
                    last_error = error;
                    if attempt == self.config.max_retries {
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
                        .min(Duration::from_secs(10));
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
        Err(last_error)
    }

    async fn execute_once(
        &self,
        request: &HttpRequest,
    ) -> std::result::Result<HttpResponse, AttemptFailure> {
        let mut builder = self
            .inner
            .request(request.method.clone(), &request.url)
            .headers(request.headers.clone());
        builder = match &request.body {
            Some(HttpBody::Form(form)) => builder.form(form),
            Some(HttpBody::Json(json)) => builder.json(json),
            None => builder,
        };

        let mut response = builder.send().await.map_err(|error| {
            let (code, retryable) = if error.is_timeout() {
                (ErrorCode::Timeout, true)
            } else {
                (ErrorCode::Network, true)
            };
            AttemptFailure::Retryable {
                error: TrackingError::new(code, format!("network error: {error}"))
                    .retryable(retryable),
                retry_after: None,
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

        let retry_after = headers
            .get(RETRY_AFTER)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<u64>().ok())
            .map(Duration::from_secs);
        let message = error_detail(status, &body);
        let error = match status.as_u16() {
            401 | 403 => TrackingError::authentication(message),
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

    /// Fetch and cache an OAuth2 client-credentials token.
    pub async fn oauth_token(
        &self,
        cache_key: impl Into<String>,
        url: impl Into<String>,
        form: Vec<(String, String)>,
    ) -> Result<String> {
        let cache_key = cache_key.into();
        if let Some(token) = self.token_cache.lock().await.get(&cache_key)
            && token.expires_at > Instant::now() + Duration::from_secs(5)
        {
            return Ok(token.value.clone());
        }

        let payload: Value = self.post_form_json(url, form).await?;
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
            .clamp(30, 86_400);
        self.token_cache.lock().await.insert(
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
            return format!("HTTP {status} code={code}: {message}");
        }
        if let Some(message) = message {
            return format!("HTTP {status}: {message}");
        }
    }
    format!(
        "HTTP {status}: {}",
        trimmed.chars().take(200).collect::<String>()
    )
}

/// Small helper used by tests and adapter implementations.
pub fn json_string<T: Serialize>(value: &T) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

// Keep JsonSchema linked in this module's public API docs for downstream users
// that generate schemas from HTTP-facing types.
#[allow(dead_code)]
fn _assert_json_schema<T: JsonSchema>() {}
