# Contributing to Track Anything

Thanks for helping make carrier tracking faster and more reliable.

## Development setup

Requirements:

- Rust 1.88 or newer (stable)
- `cargo`
- Optional: `uv` and Python 3.11+ for the reference implementation

```bash
git clone https://github.com/SuperCoolYoungMan/Track-Anything.git
cd Track-Anything
cargo test --all-targets
```

Before opening a pull request, run:

```bash
cargo fmt --all
cargo clippy --all-targets -- -D warnings
cargo test --all-targets
cargo package --allow-dirty
```

If you changed the Python reference implementation, also run:

```bash
uv sync --extra dev --extra mcp
uv run pytest -q
```

## Adding a carrier

1. Add a `CarrierSpec` to `src/carriers/mod.rs` with a stable id, country, support level, tracking URL, validator, and `AdapterKind`.
2. Implement the adapter in `src/carriers/kr.rs` or `src/carriers/global.rs`.
3. Reuse `HttpClient`; do not create a new client per request.
4. Parse into `TrackingResult` with `TrackEvent::new`, which normalizes status consistently.
5. Return structured `TrackingError` values. Never panic on carrier-controlled input.
6. Add offline parser tests using captured response shapes. Do not make CI depend on live carrier sites.
7. Update the README carrier table and CHANGELOG.

### Adapter checklist

- [ ] Tracking numbers are validated before network access.
- [ ] URLs and form values are encoded.
- [ ] Missing credentials produce `authentication_required`.
- [ ] Empty/not-found responses produce a useful error.
- [ ] The parser handles malformed and empty payloads.
- [ ] `raw` is optional and never logged by default.
- [ ] Tests cover delivered, in-transit, and failure cases where possible.

## Design principles

- **No aggregator requirement.** Prefer the carrier's official tracking surface.
- **One core.** CLI, library, and MCP must share the same service behavior.
- **Concurrency with limits.** Never issue unbounded requests.
- **Agent-friendly failures.** Return structured, retryable errors instead of crashing a batch.
- **Small default responses.** Raw carrier payloads are opt-in.

## Versioning and releases

This project follows Semantic Versioning. Update `Cargo.toml`, `server.json`, `CHANGELOG.md`, and user-facing version references together. The current development target is 1.0.0.

To cut a release:

1. Run formatting, Clippy, tests, `cargo package --allow-dirty --locked`, and `cargo audit`.
2. Commit the version and changelog changes on `main`.
3. Create and push a matching tag such as `v1.0.0`.
4. The release workflow creates a GitHub Release and uploads cross-platform binaries.

Optional publishing is controlled by repository variables:

- `PUBLISH_TO_CRATES=true` plus the `CARGO_REGISTRY_TOKEN` secret publishes to crates.io.
- `PUBLISH_TO_MCP=true` (together with crates publishing) publishes `server.json` to the MCP Registry through GitHub OIDC.

The release workflow verifies that the tag, Cargo version, and both `server.json` versions match.

## Pull requests

- Keep changes focused and explain the user-visible behavior.
- Include tests for bug fixes and new adapters.
- Do not commit credentials, captured personal data, or real tracking numbers.
- Do not add generated `target/` artifacts.
- By contributing, you agree that your contributions are licensed under the MIT License.