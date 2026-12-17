## What changed

<!-- Describe the user-visible behavior and why it is needed. -->

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test --all-targets`
- [ ] Python tests, if the reference implementation changed
- [ ] README/CHANGELOG updated, if behavior or version changed

## Carrier changes

<!-- If this adds or fixes an adapter, list the carrier and response shape used in tests. -->

## Safety

- [ ] No credentials, real tracking numbers, or personal shipment data are included.
- [ ] New network behavior is bounded by the shared HTTP client limits.