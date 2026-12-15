"""롯데글로벌 direct adapter (official global tracking AJAX endpoint)."""

from __future__ import annotations

from typing import Any

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

API_URL = "https://www.lotteglogis.com/home/reservation/global/track_ajax"

SPEC = CarrierSpec(
    id="kr.lotte.global",
    name="롯데글로벌",
    country="KR",
    support="api",
    tracking_url_template=None,
    international=True,
    validator=regex(r"\d{9,20}"),
)


def parse_lotte_global_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("롯데글로벌 조회 결과가 없습니다")
    header = payload.get("responseHeader") or {}
    if isinstance(header, dict) and header.get("result") == "error":
        message = str(header.get("message") or "")
        if "does't exists" in message or "doesn't exists" in message:
            raise ProviderError(message or "롯데글로벌 조회 결과가 없습니다")
        raise ProviderError(message or "롯데글로벌 조회 오류")
    container = payload.get("trackingEvents")
    items = container.get("trackingEvents") if isinstance(container, dict) else container
    if not isinstance(items, list) or not items:
        raise ProviderError("롯데글로벌 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for item in items:
        if not isinstance(item, dict):
            continue
        description = str(item.get("description") or "unknown")
        date_text = str(item.get("date") or "")
        time_text = str(item.get("time") or "")
        joined = f"{date_text} {time_text}".strip()
        events.append(
            TrackEvent(time=joined or None, status=description, detail=description)
        )
    if not events:
        raise ProviderError("롯데글로벌 조회 결과가 없습니다")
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


class LotteGlobalAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        payload = self.client.request_json(
            "POST", API_URL, form={"inv_no": tracking_number}
        )
        return parse_lotte_global_payload(payload, tracking_number)
