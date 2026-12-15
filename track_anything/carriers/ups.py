"""UPS direct adapter (official UPS tracking page backend)."""

from __future__ import annotations

import re
from datetime import datetime
from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

TRACK_PAGE_URL = "https://www.ups.com/track?track=yes&trackNums={tracking_number}&loc=en_US"
API_URL = "https://webapis.ups.com/track/api/Track/GetStatus?loc=en_US"

SPEC = CarrierSpec(
    id="us.ups",
    name="UPS",
    country="US",
    support="api",
    tracking_url_template="https://www.ups.com/track?tracknum={tracking_number}",
    international=True,
    validator=regex(r"[1][Zz][0-9A-Za-z]{16}"),
)


def _format_time(date_value: Any, time_value: Any) -> str | None:
    date_text = str(date_value or "")
    time_text = str(time_value or "")
    for fmt in ("%m/%d/%Y %H:%M:%S", "%m/%d/%Y %H:%M"):
        try:
            return datetime.strptime(f"{date_text} {time_text}", fmt).strftime("%Y-%m-%d %H:%M:%S")
        except ValueError:
            continue
    joined = f"{date_text} {time_text}".strip()
    return joined or None


def _location_text(location: Any) -> str | None:
    if isinstance(location, str):
        return location or None
    if isinstance(location, dict):
        address = location.get("address") if isinstance(location.get("address"), dict) else location
        parts = [str(address[k]) for k in ("city", "state", "country") if address.get(k)]
        return ", ".join(parts) or None
    return None


def parse_ups_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("UPS 조회 결과가 없습니다")
    if str(payload.get("statusCode")) == "402":
        raise ProviderError("UPS 잘못된 운송장 번호")
    details = payload.get("trackDetails") or []
    if not details or not isinstance(details[0], dict):
        raise ProviderError("UPS 조회 결과가 없습니다")
    detail = details[0]
    if str(detail.get("errorCode")) == "504":
        raise ProviderError("UPS 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for item in reversed(detail.get("shipmentProgressActivities") or []):
        if not isinstance(item, dict):
            continue
        milestone = item.get("milestoneName") if isinstance(item.get("milestoneName"), dict) else {}
        status = str(item.get("activityScan") or milestone.get("name") or "unknown")
        events.append(
            TrackEvent(
                time=_format_time(item.get("gmtDate"), item.get("gmtTime")),
                status=status,
                location=_location_text(item.get("location")),
                detail=str(item["activityScan"]) if item.get("activityScan") else None,
            )
        )
    if not events:
        raise ProviderError("UPS 조회 결과가 없습니다")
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


class UPSAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        page_url = TRACK_PAGE_URL.format(tracking_number=quote(tracking_number, safe=""))
        page = self.client.request("GET", page_url)
        headers = {
            "Accept": "application/json",
            "Content-Type": "application/json",
            "Origin": "https://www.ups.com",
        }
        xsrf_match = re.search(r"X-XSRF-TOKEN-ST=([^;]+)", page.headers.get("set-cookie", ""))
        if xsrf_match:
            headers["X-Xsrf-Token"] = xsrf_match.group(1)
        payload = self.client.request_json(
            "POST",
            API_URL,
            headers=headers,
            json_body={"Locale": "en_US", "TrackingNumber": [tracking_number]},
        )
        return parse_ups_payload(payload, tracking_number)
