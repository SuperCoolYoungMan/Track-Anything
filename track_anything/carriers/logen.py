"""로젠택배 direct adapter (official trace page HTML)."""

from __future__ import annotations

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex
from .htmlpage import parse_tables

TRACE_URL = "https://www.ilogen.com/web/personal/trace/{tracking_number}"

SPEC = CarrierSpec(
    id="kr.logen",
    name="로젠택배",
    country="KR",
    support="api",
    tracking_url_template=TRACE_URL,
    validator=regex(r"\d+"),
)


def parse_logen_html(html: str, tracking_number: str) -> TrackingResult:
    if "잘못된 접근입니다" in html and "운송장번호를 확인" in html:
        raise ProviderError("잘못된 접근입니다. 운송장번호를 확인해주세요.")
    tables = parse_tables(html)
    table = next((t for t in tables if "data" in t.attrs.get("class", "").split()), None)
    if table is None:
        raise ProviderError("로젠택배 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    empty_messages: list[str] = []
    for row in table.rows:
        if len(row) >= 4:
            status = row[2]
            if status == "배송완료 사진확인":
                status = "배송완료"
            events.append(
                TrackEvent(
                    time=row[0] or None,
                    status=status,
                    location=row[1] or None,
                    detail=row[3] or None,
                )
            )
        elif len(row) == 1 and row[0]:
            empty_messages.append(row[0])
    if not events:
        message = empty_messages[0] if empty_messages else "로젠택배 조회 결과가 없습니다"
        raise ProviderError(message)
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


class LogenAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = SPEC.url_for(tracking_number)
        assert url is not None
        html = self.client.request_text("GET", url)
        return parse_logen_html(html, tracking_number)
