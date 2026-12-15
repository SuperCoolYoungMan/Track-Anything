"""MCP server exposing direct carrier tracking tools to agents."""

from __future__ import annotations

from typing import Any

from .models import ProviderError
from .service import TrackingService


def _service() -> TrackingService:
    return TrackingService.from_env()


def build_server() -> Any:
    try:
        from mcp.server.fastmcp import FastMCP
    except ImportError:
        try:
            from mcp.server.mcpserver import MCPServer as FastMCP
        except ImportError as exc:
            raise ProviderError(
                "MCP support needs the mcp extra. Run: uv sync --extra mcp"
            ) from exc

    mcp = FastMCP("track-anything")

    @mcp.tool()
    def list_carriers() -> list[dict[str, Any]]:
        """List carriers. support is api, url, or planned."""
        return [c.to_dict() for c in _service().list_carriers()]

    @mcp.tool()
    def detect_carrier(tracking_number: str) -> list[dict[str, Any]]:
        """Find candidate carriers matching a tracking number format."""
        return [c.to_dict() for c in _service().detect(tracking_number)]

    @mcp.tool()
    def tracking_url(tracking_number: str, carrier: str) -> dict[str, Any]:
        """Return the carrier official tracking page URL for a parcel."""
        service = _service()
        return {"carrier": carrier, "tracking_url": service.tracking_url(tracking_number, carrier)}

    @mcp.tool()
    def track_parcel(
        tracking_number: str, carrier: str | None = None
    ) -> dict[str, Any]:
        """Track one parcel directly with the carrier. Carrier is detected when omitted."""
        return _service().track(tracking_number, carrier).to_dict()

    @mcp.tool()
    def track_parcels(items: list[dict[str, Any]]) -> list[dict[str, Any]]:
        """Track several parcels. Each item needs tracking_number."""
        return [r.to_dict() for r in _service().track_many(items)]

    return mcp


def main() -> None:
    build_server().run()


if __name__ == "__main__":
    main()
