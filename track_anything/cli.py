"""Command line interface for Track Anything."""

from __future__ import annotations

import argparse
import json
import sys
from collections.abc import Sequence

from .models import ProviderError
from .service import TrackingService


def _add_common(parser: argparse.ArgumentParser) -> None:
    parser.add_argument("--provider", default=None, help="mock, sweettracker, or trackingmore")
    parser.add_argument("--json", action="store_true", dest="json_output", help="print JSON")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(prog="track-anything", description="Parcel tracking CLI")
    sub = parser.add_subparsers(dest="command", required=True)

    p_track = sub.add_parser("track", help="track one parcel")
    p_track.add_argument("tracking_number")
    p_track.add_argument("--carrier", default=None, help="carrier id or code")
    _add_common(p_track)

    p_carriers = sub.add_parser("carriers", help="list supported carriers")
    _add_common(p_carriers)

    p_detect = sub.add_parser("detect", help="recommend a carrier for a tracking number")
    p_detect.add_argument("tracking_number")
    _add_common(p_detect)

    sub.add_parser("mcp", help="run the MCP server over stdio")
    return parser


def main(argv: Sequence[str] | None = None) -> int:
    args = build_parser().parse_args(argv)

    if args.command == "mcp":
        from .mcp_server import main as mcp_main

        mcp_main()
        return 0

    try:
        service = TrackingService.from_env(args.provider)
        if args.command == "track":
            result = service.track(args.tracking_number, args.carrier)
            if args.json_output:
                print(json.dumps(result.to_dict(), ensure_ascii=False, indent=2))
            else:
                print(f"Carrier: {result.carrier_name or result.carrier_id or '-'}")
                print(f"Status: {result.status}")
                if result.estimated_delivery:
                    print(f"Estimated delivery: {result.estimated_delivery}")
                if not result.events:
                    print("(no events)")
                for event in result.events:
                    line = f"{event.time or '-'} {event.status}"
                    if event.location:
                        line += f" - {event.location}"
                    print(line)
        elif args.command == "carriers":
            carriers = service.list_carriers()
            if args.json_output:
                print(json.dumps([c.to_dict() for c in carriers], ensure_ascii=False, indent=2))
            else:
                for carrier in carriers:
                    suffix = " international" if carrier.international else ""
                    print(f"{carrier.id}\t{carrier.name}{suffix}")
        elif args.command == "detect":
            carriers = service.detect(args.tracking_number)
            if args.json_output:
                print(json.dumps([c.to_dict() for c in carriers], ensure_ascii=False, indent=2))
            elif not carriers:
                print("no carrier detected")
            else:
                for carrier in carriers:
                    print(f"{carrier.id}\t{carrier.name}")
    except (ProviderError, ValueError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
