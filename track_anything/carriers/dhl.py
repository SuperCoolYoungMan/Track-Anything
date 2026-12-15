"""DHL direct adapter (official DHL Shipment Tracking API)."""

from __future__ import annotations

import os
from typing import Any
from urllib.parse import urlencode

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult, normalize_status
from .base import CarrierSpec, digits_in

API_URL = "https://api-eu.dhl.com/track/shipments"

SPEC = CarrierSpec(
    id="de.dhl",
    name="DHL",
    country="DE",
    support="api",
    tracking_url_template="https://www.dhl.com/kr-ko/home/tracking/tracking-parcel.html?submit=1&tracking-id={tracking_number}",
    international=True,
    validator=digits_in(10, 11),
)


def _location_text(location: Any) -> str | None:
    if isinstance(location, str):
        return location or None
    if isinstance(location, dict):
        address = location.get("address")
        if isinstance(address, dict):
            text = address.get("addressLocality") or address.get("locality")
            if text:
                return str(text)
        for key in ("addressLocality", "locality", "name", "city"):
            if location.get(key):
                return str(location[key])
    return None


def parse_dhl_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("DHL 조회 결과가 없습니다")
    shipments = payload.get("shipments") or []
    if not shipments:
        raise ProviderError("DHL 조회 결과가 없습니다")
    shipment = shipments[0] if isinstance(shipments[0], dict) else {}
    events: list[TrackEvent] = []
    for item in reversed(shipment.get("events") or []):
        if not isinstance(item, dict):
            continue
        status = str(item.get("status") or item.get("description") or "unknown")
        events.append(
            TrackEvent(
                time=str(item["timestamp"]) if item.get("timestamp") else None,
                status=status,
                location=_location_text(item.get("location")),
                detail=str(item["description"]) if item.get("description") else None,
            )
        )
    delivered = normalize_status(str(shipment.get("status") or "")) == "delivered" or bool(
        events and events[-1].normalized_status == "delivered"
    )
    status = "delivered" if delivered else (events[-1].normalized_status if events else "unknown")
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status=status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
        raw=payload,
    )


class DHLAdapter:
    def __init__(self, client: HttpClient | None = None, api_key: str | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()
        self._api_key = api_key

    def fetch(self, tracking_number: str) -> TrackingResult:
        api_key = self._api_key or os.environ.get("DHL_API_KEY", "")
        if not api_key:
            raise ProviderError("DHL_API_KEY가 필요해. developer.dhl에서 발급받아 설정해줘.")
        query = urlencode(
            {"trackingNumber": tracking_number, "language": "en", "offset": "0", "limit": "1"}
        )
        payload = self.client.request_json(
            "GET",
            f"{API_URL}?{query}",
            headers={"DHL-API-Key": api_key, "Accept": "application/json"},
        )
        return parse_dhl_payload(payload, tracking_number)
