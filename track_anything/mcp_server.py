"""MCP server exposing parcel tracking tools to agents."""

from __future__ import annotations

from typing import Any

from .models import ProviderError
from .service import TrackingService


def _service(provider_name: str | None = None) -> TrackingService:
    return TrackingService.from_env(provider_name)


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
    def list_carriers(provider: str | None = None) -> list[dict[str, Any]]:
        """List carriers supported by the selected tracking provider."""
        return [c.to_dict() for c in _service(provider).list_carriers()]

    @mcp.tool()
    def recommend_carrier(
        tracking_number: str, provider: str | None = None
    ) -> list[dict[str, Any]]:
        """Recommend carriers for a tracking number."""
        return [c.to_dict() for c in _service(provider).recommend_carrier(tracking_number)]

    @mcp.tool()
    def track_parcel(
        tracking_number: str,
        carrier: str | None = None,
        provider: str | None = None,
    ) -> dict[str, Any]:
        """Track one parcel. Carrier is auto-detected when omitted."""
        return _service(provider).track(tracking_number, carrier).to_dict()

    @mcp.tool()
    def track_parcels(
        items: list[dict[str, Any]], provider: str | None = None
    ) -> list[dict[str, Any]]:
        """Track several parcels. Each item needs tracking_number."""
        return [r.to_dict() for r in _service(provider).track_many(items)]

    return mcp


def main() -> None:
    build_server().run()


if __name__ == "__main__":
    main()
