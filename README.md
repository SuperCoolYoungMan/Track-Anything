# Track Anything

Parcel tracking for humans, Python code, and MCP agents.
One normalized interface over multiple tracking providers.

## Providers

| Provider | Scope | Key | Cost |
|---|---|---|---|
| SweetTracker | Korean couriers | `SWEETTRACKER_API_KEY` | Free key after application, daily limit per key |
| TrackingMore | Global carriers | `TRACKINGMORE_API_KEY` | API access needs a paid plan |
| Mock | Demo only | none | Free, fake deterministic data |

There is no single free API that covers every carrier in the world.
Track Anything normalizes the providers above behind one interface.
It does not scrape carrier websites.

## Quick start

```bash
uv sync --extra mcp --extra dev
uv run track-anything track 123456789012 --provider mock
uv run track-anything carriers --provider mock
```

With a SweetTracker key:

```bash
export SWEETTRACKER_API_KEY="your-key"
uv run track-anything carriers
uv run track-anything track 1234567890123
```

When no carrier is given, the SweetTracker provider asks the
recommendation endpoint first and uses the top candidate.

## Python library

```python
from track_anything import TrackingService, get_provider

service = TrackingService(get_provider("mock"))
result = service.track("123456789012")
print(result.status)
print(result.events[-1].status)
```

## MCP server

```bash
uv run track-anything-mcp
```

Tools exposed to MCP clients:

- `list_carriers(provider=None)`
- `recommend_carrier(tracking_number, provider=None)`
- `track_parcel(tracking_number, carrier=None, provider=None)`
- `track_parcels(items, provider=None)`

Example MCP client config for a local clone:

```json
{
  "mcpServers": {
    "track-anything": {
      "command": "uv",
      "args": ["run", "--project", "/absolute/path/to/Track-Anything", "track-anything-mcp"],
      "env": { "SWEETTRACKER_API_KEY": "your-key" }
    }
  }
}
```

## Development

```bash
uv sync --extra dev --extra mcp
uv run pytest -q
```

## Roadmap

- Delivery Tracker GraphQL provider (`tracker.delivery`)
- More global providers behind the same interface
- Webhook-friendly polling helpers

## License

MIT
