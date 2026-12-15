# Track Anything

Direct parcel tracking for humans, Python code, and MCP agents.
No aggregator providers. Each carrier adapter talks to that carrier's
own official tracking surface, the same pages their websites use.

## Coverage

Automatic fetch (`api`) is implemented for all carriers below.

| Region | Carriers |
|---|---|
| Korea | CJ대한통운, 우체국택배, 한진택배, 롯데택배, 로젠택배, 편의점택배 (CVSnet), 대신택배, 쿠팡로지스틱스, 우체국 EMS, 롯데글로벌 |
| Global | DHL, FedEx, UPS, USPS, 야마토운수, 사가와 급편, Cainiao, TNT, UPU EMS |

DHL, FedEx, and USPS use their official developer APIs.
They need your own free developer credentials in environment variables:
`DHL_API_KEY`, `FEDEX_CLIENT_ID` + `FEDEX_CLIENT_SECRET`,
and `USPS_CLIENT_ID` + `USPS_CLIENT_SECRET`.
Every other carrier above needs no key.

Carrier pages can change or rate-limit automated calls.
Use it gently, for parcels you are allowed to look up.

## Quick start

```bash
uv sync --extra mcp --extra dev
uv run track-anything carriers
uv run track-anything track 1234567890 --carrier cj
uv run track-anything detect 1234567890123
uv run track-anything url 1Z12345E0205271688 --carrier ups
```

Without `--carrier`, automatic tracking only tries carriers whose
number format matches and that support automatic fetch.

## Python library

```python
from track_anything import TrackingService

service = TrackingService()
result = service.track("1234567890", carrier_id="kr.cjlogistics")
print(result.status)
print(result.events[-1].location)
```

## MCP server

```bash
uv run track-anything-mcp
```

Tools exposed to MCP clients:

- `list_carriers()`
- `detect_carrier(tracking_number)`
- `tracking_url(tracking_number, carrier)`
- `track_parcel(tracking_number, carrier=None)`
- `track_parcels(items)`

Example MCP client config for a local clone:

```json
{
  "mcpServers": {
    "track-anything": {
      "command": "uv",
      "args": ["run", "--project", "/absolute/path/to/Track-Anything", "track-anything-mcp"]
    }
  }
}
```

## Adding a carrier

1. Visit the carrier's official tracking page.
2. Add a `CarrierSpec` with an id, a number validator, and a tracking URL.
3. Add an adapter that fetches the official surface and parses events.
4. Add fixture tests with a captured response shape.
5. Register the adapter in `track_anything/carriers/__init__.py`.

## Development

```bash
uv sync --extra dev --extra mcp
uv run pytest -q
```

## License

MIT
