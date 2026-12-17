# Security Policy

## Supported versions

Security fixes are applied to the latest release and the `main` branch.

## Reporting a vulnerability

Please report vulnerabilities privately through [GitHub Security Advisories](https://github.com/SuperCoolYoungMan/Track-Anything/security/advisories/new). Do not open a public issue for credential leaks, request-forgery risks, or remote-code-execution concerns.

Include:

- Affected version or commit
- Reproduction steps
- Impact and any suggested mitigation

We aim to acknowledge reports within seven days.

## Credential handling

- DHL, FedEx, and USPS credentials are read from environment variables.
- Credentials are redacted from `Debug` output.
- Never commit `.env` files or real tracking numbers.
- Raw carrier responses may contain personal data and are excluded from MCP responses by default.

## HTTP transport

The Streamable HTTP MCP transport binds to `127.0.0.1:8000` by default. Set `TRACK_ANYTHING_HTTP_BEARER_TOKEN` to require an `Authorization: Bearer <token>` header on `/mcp`. The `/healthz` endpoint remains unauthenticated.

If you expose the server beyond loopback:

- Set a strong, unique bearer token.
- Put it behind an authenticated TLS reverse proxy.
- Restrict network access with firewall rules.
- Apply request-rate limits appropriate for the carrier endpoints.
- Do not expose it directly to the public internet.

## Upstream requests

Carrier endpoints can change, block automated traffic, or return unexpected content. The client limits response sizes and concurrency, but users are responsible for complying with carrier terms and applicable law.