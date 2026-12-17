# Changelog

All notable changes to the Rust implementation are documented here. The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

### Planned

- Additional automatic carrier adapters and compatibility hardening.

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

[Unreleased]: https://github.com/SuperCoolYoungMan/Track-Anything/compare/v1.0.0...HEAD
[1.0.0]: https://github.com/SuperCoolYoungMan/Track-Anything/releases/tag/v1.0.0