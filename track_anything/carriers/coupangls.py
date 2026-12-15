"""쿠팡로지스틱스 (Coupang Logistics Services) direct adapter."""

from __future__ import annotations

import re

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_range
from .htmlpage import parse_tables, tables_in_ancestor_class

PAGE_URL = "https://www.coupangls.com/web/modal/invoice/{tracking_number}"

SPEC = CarrierSpec(
    id="kr.coupangls",
    name="쿠팡로지스틱스",
    country="KR",
    support="api",
    tracking_url_template=PAGE_URL,
    validator=digits_range(10, 20),
)


def _modal_message(html: str) -> str:
    match = re.search(r'class="[^"]*modal-body[^"]*"[^>]*>(.*?)</div>', html, flags=re.DOTALL)
    if not match:
        return ""
    return " ".join(re.sub(r"<[^>]+>", " ", match.group(1)).split())


def parse_coupangls_html(html: str, tracking_number: str) -> TrackingResult:
    tables = parse_tables(html)
    scoped = tables_in_ancestor_class(tables, "tracking-detail")
    candidates = scoped if scoped else tables
    events: list[TrackEvent] = []
    for table in candidates:
        table_events: list[TrackEvent] = []
        for row in table.rows:
            if len(row) < 3:
                continue
            time_text, location, status = row[0], row[1], row[2]
            if status == "배송완료 사진확인":
                status = "배송완료"
            table_events.append(
                TrackEvent(
                    time=time_text or None,
                    status=status,
                    location=location or None,
                    detail=f"{status} - {location}" if location else status,
                )
            )
        if table_events:
            events = table_events
            break
    if not events:
        message = _modal_message(html)
        if "운송장 미등록" in message or "waybill is not registered" in message:
            raise ProviderError(message)
        raise ProviderError(message or "쿠팡로지스틱스 조회 결과가 없습니다")
    delivered = events[-1].normalized_status == "delivered"
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status="delivered" if delivered else events[-1].normalized_status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
    )


class CoupangLSAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = SPEC.url_for(tracking_number)
        assert url is not None
        html = self.client.request_text("GET", url)
        return parse_coupangls_html(html, tracking_number)
