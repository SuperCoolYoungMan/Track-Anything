import asyncio
import inspect

import pytest

try:
    from mcp.server.fastmcp import FastMCP
except ImportError:
    try:
        from mcp.server.mcpserver import MCPServer as FastMCP
    except ImportError:
        pytest.skip("mcp package is not installed", allow_module_level=True)

from track_anything.mcp_server import build_server


async def _list_tools(server):
    result = server.list_tools()
    if inspect.isawaitable(result):
        return await result
    return result


def test_mcp_tools_registered():
    server = build_server()
    tools = asyncio.run(_list_tools(server))
    names = {tool.name for tool in tools}
    assert {"list_carriers", "detect_carrier", "tracking_url", "track_parcel", "track_parcels"} <= names
