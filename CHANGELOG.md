# Changelog

All notable changes to the Rust implementation are documented here. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Planned

- Additional automatic carrier adapters and compatibility hardening.

## [1.1.0] - 2026-12-25

### Fixed

- Prevented a UTF-8 slicing panic in the UPS tracking-number validator on non-ASCII inputs (`track`/`scan`/`watch` now reject non-ASCII tracking numbers cleanly).
- Removed the process-global cookie jar; CJ and UPS now forward session cookies explicitly per request, preventing concurrent CSRF/XSRF collisions and cross-caller session leakage.
- Hardened `normalize_status` against false `delivered` matches such as `"Customs clearance completed"`, `"Could not be delivered"`, `"Undelivered"`, `"Expected to be delivered"`, `"배달실패"`, and `"배송예정"`.
- Fixed `watch` (and `scan` retry rounds) reading stale cached entries instead of polling upstream.
- Fixed auto-detect error aggregation so transient 5xx/timeout failures return retryable `upstream` errors instead of `not_found`.
- Fixed MCP `serverInfo` reporting `rmcp` instead of `track-anything 1.1.0`.
- Fixed `#[tool_handler]` ignoring the customized `self.tool_router` (annotations, normalized schemas, and output schemas are now actually served over MCP).
- Fixed nested HTML table extraction mixing inner-table rows/cells into outer tables.
- Replaced the fragile CVSnet regex extraction with streaming `serde_json::Deserializer` parsing.
- Rejected empty zero-event results for CJ and DHL when no delivery hint is present.
- Mapped HTTP 403 on unauthenticated scraper requests to `blocked` instead of misleading `authentication_required`.

### Added

- Per-key single-flight OAuth token caching with 30 s expiry margin and automatic single-retry invalidation on HTTP 401 (FedEx and USPS).
- Proper closed / failing / open / half-open circuit breaker counting logical requests rather than individual retry attempts.
- Single-flight result caching (`moka::future::Cache::try_get_with`) and `Arc<Value>` raw payloads to avoid deep clones.
- Same-host HTTPS-only redirect policy and disabled redirects on credentialed requests (prevents leaking `DHL-API-Key`).
- `Retry-After` HTTP-date parsing and raised backoff cap to 60 s.
- `Config` bounds clamping, `lookup_timeout`, `max_batch_items`, `max_watch_total_time`, and `endpoint_overrides` for mock testing and private proxies.
- HTTP MCP security controls: refuse non-loopback binds without a bearer token (override with `--insecure`), configurable `allowed_hosts`/`allowed_origins`, case-insensitive `Bearer` scheme, `WWW-Authenticate` header, constant-time length-safe token comparison, and Unix `SIGTERM` graceful shutdown.
- Portable MCP tool schemas (`$ref` inlined, nullable `anyOf`, no `uint*` formats — 0 strict portability warnings in MCP Inspector), `outputSchema` on all 9 tools, `ToolAnnotations` (`readOnlyHint`/`openWorldHint`), `#[serde(deny_unknown_fields)]`, and compact default `scan`/`watch` responses with opt-in `verbose`.
- Comprehensive mocked E2E integration tests (`tests/adapters_mock.rs`), expanded HTTP retry/redirect/circuit-breaker tests, and MCP stdio/HTTP contract tests.

### Changed

- Compiled all carrier regexes and CSS selectors once via `std::sync::LazyLock` and parsed HTML documents once per call.
- Treated wide `DigitsRange` formats (CVSnet, Coupang, Lotte Global) as broad fallbacks during auto-tracking.
- Upgraded `tokio` to 1.55.0 and `rmcp` to 3.17.0.
- Gated `publish-crate` / `publish-mcp` workflow jobs on tag refs (`refs/tags/v*`).

## [1.0.0] - 2026-12-17

### Added

- Stable public Rust API and MCP tool surface.
- `watch` / `watch_parcel` polling across every candidate until delivery or a configurable round budget.
- Release automation for Linux, macOS, and Windows binaries, crates.io, and the MCP Registry.
- MCP Registry metadata in `server.json`.
- GitHub issue/PR templates, Dependabot, security policy, contribution guide, and code of conduct.

### Changed

- Promoted the Rust implementation to 1.0.0 after end-to-end CLI, MCP stdio, MCP HTTP, retry, circuit-breaker, and parser verification.

## [0.2.0] - 2026-12-17

### Added

- Per-host circuit breakers to stop repeated scans from hammering failing carriers.
- Optional `TRACK_ANYTHING_HTTP_BEARER_TOKEN` authentication for the HTTP MCP endpoint.
- URL-only directory entries for Japan Post, OnTrac, Royal Mail, Australia Post, Singapore Post, DPD, La Poste, Canada Post, China Post, Delhivery, DTDC, Blue Dart, Aramex, 일양로지스, KG로지스, and 경동택배.
- Deterministic scan ordering and explicit-carrier handling for URL-only entries.

### Changed

- Automatic tracking now tries format-specific carriers before broad fallback formats, reducing false positives from generic alphanumeric/digit-only validators.
- Scan candidates are deduplicated while preserving registry order.
- Default HTTP headers now include Korean/English `Accept-Language`.

## [0.1.0] - 2026-12-17

### Added

- Rust 2024 implementation with a reusable async `TrackingService`.
- 19 direct carrier adapters ported from the Python reference implementation.
- Concurrent auto-detection: matching carriers race and the first success wins.
- `scan` and `scan_parcels` with bounded concurrency and round-based retry of retryable failures.
- `track_many` with input-order preservation and per-item failures.
- Shared HTTP client with connection pooling, cookies, compression, HTTP/2, per-host semaphores, retries, jitter, `Retry-After`, response-size limits, and OAuth token caching.
- TTL cache for successful tracking results.
- CLI commands: `track`, `scan`, `track-many`, `carriers`, `detect`, `url`, and `mcp`.
- MCP server over stdio and Streamable HTTP.
- MCP tools: `list_carriers`, `detect_carrier`, `tracking_url`, `track_parcel`, `track_parcels`, `scan_parcel`, `scan_parcels`, and `server_info`.
- Structured tracking/error models and normalized Korean/English/Japanese statuses.
- Offline parser tests, CLI tests, HTTP retry tests, and real MCP stdio/HTTP protocol tests.
- Criterion detection benchmark.

## [0.0.1] - 2026-12-17

### Added

- Initial Rust package skeleton.
- Shared configuration, credential redaction, normalized models, and structured errors.
- Async HTTP foundation and carrier registry design.

[Unreleased]: https://github.com/SuperCoolYoungMan/Track-Anything/compare/v1.1.0...HEAD
[1.1.0]: https://github.com/SuperCoolYoungMan/Track-Anything/releases/tag/v1.1.0
[1.0.0]: https://github.com/SuperCoolYoungMan/Track-Anything/releases/tag/v1.0.0