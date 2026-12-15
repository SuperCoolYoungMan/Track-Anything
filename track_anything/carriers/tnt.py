"""TNT direct adapter (official TNT shipment API)."""

from __future__ import annotations

from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

API_URL = "https://www.tnt.com/api/v3/shipment"

SPEC = CarrierSpec(
    id="nl.tnt",
    name="TNT",
    country="NL",
    support="api",
    tracking_url_template="https://www.tnt.com/express/en_gb/site/tracking.html?consignmentNumber={tracking_number}",
    international=True,
    validator=regex(r"\d{9,11}"),
)


def _location_text(location: Any) -> str | None:
    if isinstance(location, dict):
        parts = [str(location[k]) for k in ("city", "countryCode") if location.get(k)]
        return ", ".join(parts) or None
    if isinstance(location, str):
        return location or None
    return None


def parse_tnt_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("TNT 조회 결과가 없습니다")
    output = payload.get("tracker.output") or {}
    if isinstance(output, dict) and "notFound" in output:
        raise ProviderError("TNT 조회 결과가 없습니다")
    consignments = output.get("consignment") if isinstance(output, dict) else []
    if not consignments or not isinstance(consignments[0], dict):
        raise ProviderError("TNT 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for item in reversed(consignments[0].get("events") or []):
        if not isinstance(item, dict):
            continue
        status = str(item.get("statusDescription") or "unknown")
        events.append(
            TrackEvent(
                time=str(item["date"]) if item.get("date") else None,
                status=status,
                location=_location_text(item.get("location")),
                detail=status,
            )
        )
    if not events:
        raise ProviderError("TNT 조회 결과가 없습니다")
    delivered = events[-1].normalized_status == "delivered"
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status="delivered" if delivered else events[-1].normalized_status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
        raw=payload,
    )


class TNTAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = (
            f"{API_URL}?con={quote(tracking_number, safe='')}"
            "&locale=en_GB&searchType=CON&channel=OPENTRACK"
        )
        payload = self.client.request_json("GET", url)
        return parse_tnt_payload(payload, tracking_number)
