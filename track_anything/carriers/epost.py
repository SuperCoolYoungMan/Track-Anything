"""우체국 (ePOST) direct adapter (official tracking endpoint HTML)."""

from __future__ import annotations

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_exact
from .htmlpage import clean_status_prefix, find_table, parse_tables

ENDPOINT_URL = "https://service.epost.go.kr/trace.RetrieveDomRigiTraceList.comm"

SPEC = CarrierSpec(
    id="kr.epost",
    name="우체국택배",
    country="KR",
    support="api",
    tracking_url_template=ENDPOINT_URL + "?sid1={tracking_number}",
    validator=digits_exact(13),
)


def parse_epost_html(html: str, tracking_number: str) -> TrackingResult:
    table = find_table(parse_tables(html), "processTable")
    if table is None:
        raise ProviderError("우체국 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for row in table.rows:
        if len(row) < 4:
            continue
        date, time, location, status = row[0], row[1], row[2], clean_status_prefix(row[3])
        events.append(
            TrackEvent(
                time=f"{date} {time}".strip() or None,
                status=status,
                location=location or None,
            )
        )
    if not events:
        raise ProviderError("우체국 조회 결과가 없습니다")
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


class EpostAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = SPEC.url_for(tracking_number)
        assert url is not None
        html = self.client.request_text("GET", url)
        return parse_epost_html(html, tracking_number)
