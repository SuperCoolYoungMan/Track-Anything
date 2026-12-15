"""한진택배 direct adapter (official WaybillResult form POST)."""

from __future__ import annotations

import re

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_in
from .htmlpage import parse_tables

RESULT_URL = "https://www.hanjin.com/kor/CMS/DeliveryMgr/WaybillResult.do"

SPEC = CarrierSpec(
    id="kr.hanjin",
    name="한진택배",
    country="KR",
    support="api",
    tracking_url_template=None,
    validator=digits_in(12, 14),
)


def _comm_section_text(html: str) -> str:
    match = re.search(
        r'class="[^"]*comm-sec[^"]*"[^>]*>(.*?)</div>', html, flags=re.DOTALL
    )
    if not match:
        return ""
    return " ".join(re.sub(r"<[^>]+>", " ", match.group(1)).split())


def parse_hanjin_html(html: str, tracking_number: str) -> TrackingResult:
    comm = _comm_section_text(html)
    if "운송장이 등록되지 않" in comm:
        raise ProviderError(comm)
    if "잘못된 운송장" in comm:
        raise ProviderError(comm)
    if len(html) < 2000 and "운송장이 등록되지 않" in html:
        raise ProviderError("운송장이 등록되지 않았습니다")
    tables = parse_tables(html)
    if len(tables) < 2:
        raise ProviderError("한진택배 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for row in tables[1].rows:
        if len(row) < 4:
            continue
        date, time, location, status = row[0], row[1], row[2], row[3]
        events.append(
            TrackEvent(
                time=f"{date} {time}".strip() or None,
                status=status,
                location=location or None,
            )
        )
    if not events:
        raise ProviderError("한진택배 조회 결과가 없습니다")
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


class HanjinAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        html = self.client.request_text(
            "POST",
            RESULT_URL,
            form={"wblnum": tracking_number, "mCode": "MN038", "schLang": "KR"},
        )
        return parse_hanjin_html(html, tracking_number)
