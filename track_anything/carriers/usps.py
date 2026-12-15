"""USPS direct adapter (official USPS Tracking API v3, OAuth2)."""

from __future__ import annotations

import os
import re
from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_in

API_BASE = "https://api.usps.com"

SPEC = CarrierSpec(
    id="us.usps",
    name="USPS",
    country="US",
    support="api",
    tracking_url_template="https://tools.usps.com/go/TrackConfirmAction?tLabels={tracking_number}",
    international=True,
    validator=digits_in(13, 20, 22),
)

_MONTHS = {
    name: index + 1
    for index, name in enumerate(
        ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"]
    )
}

_TRANSIT_PREFIXES = (
    "USPS in possession of item",
    "Departed",
    "Arrived",
    "In Transit",
    "Processed",
    "Acceptance",
    "Customs",
    "Held in Customs",
    "Released from import customs",
    "Arrival at Post Office",
)


def _hour24(hour: int, ampm: str) -> int:
    return (hour % 12) + (0 if ampm.lower() == "am" else 12)


def _extract_time(text: str) -> str | None:
    match = re.search(r"(\d{1,2})/(\d{1,2})/(\d{4}),\s*(\d{1,2}):(\d{2})\s*([AaPp][Mm])", text)
    if match:
        month, day, year, hour, minute, ampm = match.groups()
        return f"{year}-{int(month):02d}-{int(day):02d} {_hour24(int(hour), ampm):02d}:{minute}:00"
    match = re.search(
        r"(January|February|March|April|May|June|July|August|September|October|November|December) (\d{1,2}), (\d{4}), (\d{1,2}):(\d{2})\s*([AaPp][Mm])",
        text,
    )
    if match:
        month_name, day, year, hour, minute, ampm = match.groups()
        return f"{year}-{_MONTHS[month_name]:02d}-{int(day):02d} {_hour24(int(hour), ampm):02d}:{minute}:00"
    return None


def _status_text(summary: str) -> str:
    if summary.startswith("Your item was delivered"):
        return "Delivered"
    if summary.startswith("Out for Delivery"):
        return "Out for Delivery"
    if summary.startswith("Shipping Label Created"):
        return "접수"
    if summary.startswith(_TRANSIT_PREFIXES):
        return "In Transit"
    return summary


def parse_usps_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("USPS 조회 결과가 없습니다")
    summaries = payload.get("eventSummaries") or []
    if not summaries:
        raise ProviderError("USPS 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for item in reversed(summaries):
        if isinstance(item, dict):
            text = str(item.get("eventDescription") or item.get("description") or "unknown")
        else:
            text = str(item)
        events.append(
            TrackEvent(time=_extract_time(text), status=_status_text(text), detail=text)
        )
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


class USPSAdapter:
    def __init__(
        self,
        client: HttpClient | None = None,
        client_id: str | None = None,
        client_secret: str | None = None,
    ) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()
        self._client_id = client_id
        self._client_secret = client_secret

    def _access_token(self) -> str:
        client_id = self._client_id or os.environ.get("USPS_CLIENT_ID", "")
        client_secret = self._client_secret or os.environ.get("USPS_CLIENT_SECRET", "")
        if not client_id or not client_secret:
            raise ProviderError(
                "USPS_CLIENT_ID와 USPS_CLIENT_SECRET이 필요해. USPS 개발자 콘솔에서 발급받아 설정해줘."
            )
        payload = self.client.request_json(
            "POST",
            f"{API_BASE}/oauth2/v3/token",
            form={
                "grant_type": "client_credentials",
                "client_id": client_id,
                "client_secret": client_secret,
            },
        )
        token = payload.get("access_token") if isinstance(payload, dict) else None
        if not token:
            raise ProviderError("USPS 액세스 토큰을 받지 못했어")
        return str(token)

    def fetch(self, tracking_number: str) -> TrackingResult:
        token = self._access_token()
        url = f"{API_BASE}/tracking/v3/tracking/{quote(tracking_number, safe='')}?expand=SUMMARY"
        payload = self.client.request_json(
            "GET", url, headers={"Authorization": f"Bearer {token}"}
        )
        return parse_usps_payload(payload, tracking_number)
