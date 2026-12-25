use std::collections::HashMap;
use std::env;
use std::time::Duration;

/// Credentials for carrier APIs that require an OAuth/API key.
#[derive(Clone, Default)]
pub struct Credentials {
    pub dhl_api_key: Option<String>,
    pub fedex_client_id: Option<String>,
    pub fedex_client_secret: Option<String>,
    pub usps_client_id: Option<String>,
    pub usps_client_secret: Option<String>,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials")
            .field(
                "dhl_api_key",
                &self.dhl_api_key.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "fedex_client_id",
                &self.fedex_client_id.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "fedex_client_secret",
                &self.fedex_client_secret.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "usps_client_id",
                &self.usps_client_id.as_ref().map(|_| "[redacted]"),
            )
            .field(
                "usps_client_secret",
                &self.usps_client_secret.as_ref().map(|_| "[redacted]"),
            )
            .finish()
    }
}

/// Runtime configuration. Every field can be tuned without recompiling.
#[derive(Debug, Clone)]
pub struct Config {
    pub request_timeout: Duration,
    pub connect_timeout: Duration,
    pub lookup_timeout: Duration,
    pub max_concurrency: usize,
    pub per_host_concurrency: usize,
    pub max_batch_items: usize,
    pub max_retries: u32,
    pub retry_base_delay: Duration,
    pub cache_ttl: Duration,
    pub cache_capacity: u64,
    pub max_response_bytes: usize,
    pub max_scan_rounds: u32,
    pub max_watch_total_time: Duration,
    pub circuit_breaker_threshold: u32,
    pub circuit_breaker_cooldown: Duration,
    pub https_only: bool,
    pub user_agent: String,
    pub credentials: Credentials,
    /// Optional per-endpoint base/URL overrides (primarily for testing or private proxies).
    pub endpoint_overrides: HashMap<String, String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            request_timeout: Duration::from_secs(12),
            connect_timeout: Duration::from_secs(4),
            lookup_timeout: Duration::from_secs(25),
            max_concurrency: 16,
            per_host_concurrency: 2,
            max_batch_items: 100,
            max_retries: 2,
            retry_base_delay: Duration::from_millis(250),
            cache_ttl: Duration::from_secs(30),
            cache_capacity: 2_048,
            max_response_bytes: 5 * 1024 * 1024,
            max_scan_rounds: 5,
            max_watch_total_time: Duration::from_secs(300),
            circuit_breaker_threshold: 5,
            circuit_breaker_cooldown: Duration::from_secs(30),
            https_only: true,
            user_agent: format!(
                "Mozilla/5.0 (compatible; TrackAnything/{}; +https://github.com/SuperCoolYoungMan/Track-Anything)",
                env!("CARGO_PKG_VERSION")
            ),
            credentials: Credentials::default(),
            endpoint_overrides: HashMap::new(),
        }
    }
}

fn env_string(name: &str) -> Option<String> {
    env::var(name).ok().filter(|value| !value.trim().is_empty())
}

fn env_parse<T: std::str::FromStr>(name: &str, default: T) -> T {
    env_string(name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

impl Config {
    pub fn from_env() -> Self {
        let defaults = Self::default();
        Self {
            request_timeout: Duration::from_millis(
                env_parse(
                    "TRACK_ANYTHING_TIMEOUT_MS",
                    defaults.request_timeout.as_millis() as u64,
                )
                .clamp(100, 120_000),
            ),
            connect_timeout: Duration::from_millis(
                env_parse(
                    "TRACK_ANYTHING_CONNECT_TIMEOUT_MS",
                    defaults.connect_timeout.as_millis() as u64,
                )
                .clamp(100, 60_000),
            ),
            lookup_timeout: Duration::from_millis(
                env_parse(
                    "TRACK_ANYTHING_LOOKUP_TIMEOUT_MS",
                    defaults.lookup_timeout.as_millis() as u64,
                )
                .clamp(500, 300_000),
            ),
            max_concurrency: env_parse("TRACK_ANYTHING_CONCURRENCY", defaults.max_concurrency)
                .clamp(1, 128),
            per_host_concurrency: env_parse(
                "TRACK_ANYTHING_PER_HOST_CONCURRENCY",
                defaults.per_host_concurrency,
            )
            .clamp(1, 16),
            max_batch_items: env_parse("TRACK_ANYTHING_MAX_BATCH_ITEMS", defaults.max_batch_items)
                .clamp(1, 1_000),
            max_retries: env_parse("TRACK_ANYTHING_RETRIES", defaults.max_retries).min(5),
            retry_base_delay: Duration::from_millis(
                env_parse(
                    "TRACK_ANYTHING_RETRY_BASE_MS",
                    defaults.retry_base_delay.as_millis() as u64,
                )
                .clamp(1, 10_000),
            ),
            cache_ttl: Duration::from_secs(
                env_parse(
                    "TRACK_ANYTHING_CACHE_TTL_SECS",
                    defaults.cache_ttl.as_secs(),
                )
                .min(3_600),
            ),
            cache_capacity: env_parse("TRACK_ANYTHING_CACHE_CAPACITY", defaults.cache_capacity)
                .clamp(16, 100_000),
            max_response_bytes: env_parse(
                "TRACK_ANYTHING_MAX_RESPONSE_BYTES",
                defaults.max_response_bytes,
            )
            .clamp(1_024, 50 * 1024 * 1024),
            max_scan_rounds: env_parse("TRACK_ANYTHING_MAX_SCAN_ROUNDS", defaults.max_scan_rounds)
                .clamp(1, 20),
            max_watch_total_time: Duration::from_secs(
                env_parse(
                    "TRACK_ANYTHING_MAX_WATCH_SECS",
                    defaults.max_watch_total_time.as_secs(),
                )
                .clamp(5, 3_600),
            ),
            circuit_breaker_threshold: env_parse(
                "TRACK_ANYTHING_CIRCUIT_BREAKER_THRESHOLD",
                defaults.circuit_breaker_threshold,
            )
            .min(100),
            circuit_breaker_cooldown: Duration::from_secs(
                env_parse(
                    "TRACK_ANYTHING_CIRCUIT_BREAKER_COOLDOWN_SECS",
                    defaults.circuit_breaker_cooldown.as_secs(),
                )
                .clamp(1, 600),
            ),
            https_only: true,
            user_agent: env_string("TRACK_ANYTHING_USER_AGENT").unwrap_or(defaults.user_agent),
            credentials: Credentials {
                dhl_api_key: env_string("DHL_API_KEY"),
                fedex_client_id: env_string("FEDEX_CLIENT_ID"),
                fedex_client_secret: env_string("FEDEX_CLIENT_SECRET"),
                usps_client_id: env_string("USPS_CLIENT_ID"),
                usps_client_secret: env_string("USPS_CLIENT_SECRET"),
            },
            endpoint_overrides: HashMap::new(),
        }
    }

    pub fn with_credentials(mut self, credentials: Credentials) -> Self {
        self.credentials = credentials;
        self
    }

    pub fn with_endpoint_override(
        mut self,
        key: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        self.endpoint_overrides.insert(key.into(), url.into());
        self
    }

    pub fn endpoint(&self, key: &str, default: &str) -> String {
        self.endpoint_overrides
            .get(key)
            .cloned()
            .unwrap_or_else(|| default.to_string())
    }
}
