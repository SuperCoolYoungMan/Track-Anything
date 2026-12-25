# Track Anything

[![CI](https://github.com/SuperCoolYoungMan/Track-Anything/actions/workflows/ci.yml/badge.svg)](https://github.com/SuperCoolYoungMan/Track-Anything/actions/workflows/ci.yml)
[![Crates.io](https://img.shields.io/crates/v/track-anything.svg)](https://crates.io/crates/track-anything)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

**Fast, carrier-direct parcel tracking for humans, Rust applications, and MCP agents.**

Track Anything talks to each carrier's own tracking surface instead of requiring an aggregator account. The current release is **1.1.0**.

- MCP Registry name: `mcp-name: io.github.SuperCoolYoungMan/track-anything`

## Highlights

- **19 direct carrier adapters** across Korea, North America, Europe, Japan, China, and EMS.
- **URL-only directory** for additional carriers when you just need the official tracking link.
- **Concurrent auto-detection**: matching carriers race and the first success wins.
- **Full scan mode**: query every matching carrier concurrently and inspect every attempt.
- **Round-based scanning**: retry only retryable failures with bounded exponential backoff.
- **Batch tracking**: preserve input order while processing many parcels concurrently.
- **Fast by design**: Rust, Tokio, connection pooling, HTTP/2, compression, per-host limits, TTL caching, and OAuth token reuse.
- **Agent-native MCP**: stdio and Streamable HTTP transports with structured JSON results and errors.
- **One core, three interfaces**: CLI, Rust library, and MCP server.
- **No secrets in output**: credentials are read from the environment and redacted from debug output.

## Install

### From source

```bash
cargo install --path . --locked
```

This installs both `track-anything` and `track-anything-mcp`.

### Development build

```bash
git clone https://github.com/SuperCoolYoungMan/Track-Anything.git
cd Track-Anything
cargo build --release
./target/release/track-anything --version
```

Prebuilt Linux, macOS, and Windows binaries are published on the [GitHub Releases](https://github.com/SuperCoolYoungMan/Track-Anything/releases) page once a version tag is released.

## Quick start

```bash
# List supported carriers
track-anything carriers

# Detect candidates without network access
track-anything detect 1Z12345E0205271688

# Track with an explicit carrier
track-anything track 1234567890 --carrier cj

# Let matching carriers race
track-anything track 1234567890 --json

# Scan every candidate concurrently, then retry retryable failures
track-anything scan 1234567890 --rounds 3 --interval-ms 1000 --json

# Poll every candidate until delivery (or the round budget)
track-anything watch 1234567890 --max-rounds 10 --interval-ms 60000 --json

# Build an official tracking URL
track-anything url 123456789012 --carrier fedex

# Batch track a JSON array
track-anything track-many parcels.json --json
```

`parcels.json` can contain strings or objects:

```json
[
  "1234567890",
  {"tracking_number": "1Z12345E0205271688", "carrier": "ups"}
]
```

Use `-` as the input path to read from stdin. Batch results are returned per item; one failed carrier does not fail the whole batch.

## MCP server

### stdio (recommended for local agents)

```bash
track-anything-mcp
# or
track-anything mcp
```

Example MCP client configuration:

```json
{
  "mcpServers": {
    "track-anything": {
      "command": "track-anything-mcp",
      "args": []
    }
  }
}
```

### Streamable HTTP

```bash
track-anything-mcp --transport http --bind 127.0.0.1:8000
# MCP endpoint: http://127.0.0.1:8000/mcp
# Health check: http://127.0.0.1:8000/healthz
```

The default bind address is loopback. Non-loopback binds refuse to start unless `TRACK_ANYTHING_HTTP_BEARER_TOKEN` is set (or `--insecure` / `TRACK_ANYTHING_HTTP_INSECURE=true` is explicitly passed). Configure `TRACK_ANYTHING_HTTP_ALLOWED_HOSTS` and `TRACK_ANYTHING_HTTP_ALLOWED_ORIGINS` (comma-separated) when placing the server behind a reverse proxy or custom hostname.

### Tools

| Tool | Purpose |
|---|---|
| `list_carriers` | List carriers, countries, and support levels |
| `detect_carrier` | Local, no-network tracking-number format detection |
| `tracking_url` | Build the official carrier tracking URL |
| `track_parcel` | Track one parcel; explicit carrier or concurrent auto-detection |
| `track_parcels` | Track many parcels with bounded concurrency |
| `scan_parcel` | Query every candidate concurrently with optional rounds |
| `scan_parcels` | Run scans for many parcels |
| `watch_parcel` | Poll every candidate until delivery or a round budget |
| `server_info` | Version, coverage, transports, and feature flags |

`track_parcel` supports `include_raw: true` when the original carrier payload is needed. It is off by default to keep agent responses small.

## Supported carriers

All carriers below have automatic (`api`) adapters. Credentials are only needed where noted.

| Region | Carriers |
|---|---|
| Korea | CJ대한통운, 우체국택배, 한진택배, 롯데택배, 로젠택배, 편의점택배 (CVSnet), 대신택배, 쿠팡로지스틱스, 우체국 EMS, 롯데글로벌 |
| Global | DHL, FedEx, UPS, USPS, 야마토운수, 사가와 급편, Cainiao, TNT, UPU EMS |

Additional **URL-only** entries provide official tracking links without automatic scraping: Japan Post, OnTrac, Royal Mail, Australia Post, Singapore Post, DPD, La Poste/Colissimo, Canada Post, China Post, Delhivery, DTDC, Blue Dart, Aramex, 일양로지스, KG로지스, and 경동택배. Use `track-anything url <number> --carrier <id>`; URL-only carriers are excluded from automatic scan candidates.

Credential environment variables:

| Carrier | Variables |
|---|---|
| DHL | `DHL_API_KEY` |
| FedEx | `FEDEX_CLIENT_ID`, `FEDEX_CLIENT_SECRET` |
| USPS | `USPS_CLIENT_ID`, `USPS_CLIENT_SECRET` |

Carrier websites and unofficial endpoints can change or rate-limit automated calls. Use the library gently, for shipments you are allowed to look up.

## Rust library

```rust
use track_anything::{Config, ScanOptions, TrackingService};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = TrackingService::new(Config::default())?;

    let result = service.track("1234567890", Some("cj")).await?;
    println!("{} {:?}", result.status, result.events.last());

    let scan = service
        .scan(
            "1234567890",
            ScanOptions {
                rounds: 3,
                interval_ms: 1_000,
                ..ScanOptions::default()
            },
        )
        .await?;
    println!("{} attempts", scan.attempts.len());
    Ok(())
}
```

## Configuration

| Environment variable | Default | Meaning |
|---|---:|---|
| `TRACK_ANYTHING_TIMEOUT_MS` | `12000` | Total request timeout (clamped 100–120000) |
| `TRACK_ANYTHING_CONNECT_TIMEOUT_MS` | `4000` | Connection timeout (clamped 100–60000) |
| `TRACK_ANYTHING_LOOKUP_TIMEOUT_MS` | `25000` | Per-lookup deadline across retries/session fetches |
| `TRACK_ANYTHING_CONCURRENCY` | `16` | Maximum batch/scan concurrency |
| `TRACK_ANYTHING_PER_HOST_CONCURRENCY` | `2` | Per-carrier-host concurrency |
| `TRACK_ANYTHING_MAX_BATCH_ITEMS` | `100` | Maximum items per batch request (clamped 1–1000) |
| `TRACK_ANYTHING_RETRIES` | `2` | Retries for retryable HTTP/network failures |
| `TRACK_ANYTHING_RETRY_BASE_MS` | `250` | Base retry delay |
| `TRACK_ANYTHING_CACHE_TTL_SECS` | `30` | Successful-result cache TTL |
| `TRACK_ANYTHING_CACHE_CAPACITY` | `2048` | Maximum cached results |
| `TRACK_ANYTHING_MAX_RESPONSE_BYTES` | `5242880` | Response size limit |
| `TRACK_ANYTHING_MAX_SCAN_ROUNDS` | `5` | Server-side cap for scan/watch rounds |
| `TRACK_ANYTHING_MAX_WATCH_SECS` | `300` | Server-side cap for total watch polling duration |
| `TRACK_ANYTHING_CIRCUIT_BREAKER_THRESHOLD` | `5` | Consecutive failed logical requests before opening a host circuit (`0` disables) |
| `TRACK_ANYTHING_CIRCUIT_BREAKER_COOLDOWN_SECS` | `30` | Circuit-open cooldown before a single half-open probe |
| `TRACK_ANYTHING_USER_AGENT` | project default | HTTP User-Agent |
| `TRACK_ANYTHING_HTTP_BIND` | `127.0.0.1:8000` | HTTP MCP bind address |
| `TRACK_ANYTHING_HTTP_BEARER_TOKEN` | unset | Optional bearer token required by the HTTP MCP endpoint |
| `TRACK_ANYTHING_HTTP_ALLOWED_HOSTS` | loopback default | Comma-separated allowed `Host` values for HTTP MCP |
| `TRACK_ANYTHING_HTTP_ALLOWED_ORIGINS` | unset | Comma-separated allowed `Origin` values for HTTP MCP |
| `TRACK_ANYTHING_HTTP_INSECURE` | `false` | Allow non-loopback HTTP bind without a bearer token |

## Performance and reliability

- `reqwest` connection pooling and keep-alive avoid repeated TLS handshakes.
- Matching carriers are queried concurrently instead of waiting for slow sequential timeouts.
- Per-host semaphores and bounded batch concurrency prevent request floods.
- Retryable HTTP 408/429/5xx and network failures use exponential backoff with jitter and `Retry-After` support.
- Per-host circuit breakers stop repeated scans from hammering a failing carrier.
- Successful results are cached briefly; OAuth tokens are cached until near expiry.
- Response bodies are size-limited and parsed with structured errors.
- `scan` returns every attempt so callers can distinguish a true negative from a carrier outage.

Run the local detection benchmark with:

```bash
cargo bench
```

## Versioning

The Rust implementation started at **0.0.1** and reached **1.0.0** after the API, MCP surface, release process, and test suite were stabilized.

| Version | Milestone |
|---|---|
| 0.0.1 | Initial Rust core and HTTP foundation |
| 0.1.0 | 19 adapters, CLI, MCP stdio/HTTP, scan/batch/retry/cache |
| 0.2.0 | Circuit breaker, bearer auth, URL-only directory, deterministic scans |
| 1.0.0 | Stable public API, watch polling, and production-ready release |
| 1.1.0 | Reliability, security, performance, and MCP schema-portability hardening |

See [CHANGELOG.md](CHANGELOG.md) for details.

## Development

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo bench
```

The original Python implementation remains in `track_anything/` as a reference implementation and is still tested:

```bash
uv sync --extra dev --extra mcp
uv run pytest -q
```

To inspect the MCP server with the official inspector:

```bash
cargo build --release
npx @modelcontextprotocol/inspector --cli \
  ./target/release/track-anything-mcp --method tools/list
```

See [CONTRIBUTING.md](CONTRIBUTING.md) for adapter and pull-request guidance, and [SECURITY.md](SECURITY.md) for credential and vulnerability-reporting guidance.

## License

MIT — see [LICENSE](LICENSE).