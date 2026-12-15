"""대신택배 direct adapter (official freight search POST, EUC-KR page)."""

from __future__ import annotations

import re

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex
from .htmlpage import parse_tables, tables_in_ancestor_id

SEARCH_URL = "https://www.ds3211.co.kr/freight/internalFreightSearch.ht"

SPEC = CarrierSpec(
    id="kr.daesin",
    name="대신택배",
    country="KR",
    support="api",
    tracking_url_template=None,
    validator=regex(r"\d+"),
)


def _effect_message(html: str) -> str:
    match = re.search(r'class="[^"]*effect[^"]*"[^>]*>(.*?)</div>', html, flags=re.DOTALL)
    if not match:
        return ""
    return " ".join(re.sub(r"<[^>]+>", " ", match.group(1)).split())


def parse_daesin_html(html: str, tracking_number: str) -> TrackingResult:
    tables = parse_tables(html)
    scoped = tables_in_ancestor_id(tables, "printarea")
    candidates = scoped if scoped else tables
    if len(candidates) < 2:
        message = _effect_message(html)
        if message.endswith("운송된 내역이 없습니다."):
            raise ProviderError(message)
        raise ProviderError(message or "대신택배 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for row in candidates[1].rows[1:]:
        if len(row) < 6:
            continue
        branch, location, _phone, enter_time, leave_time, current = row[0], row[1], row[2], row[3], row[4], row[5]
        if enter_time and current not in ("배달중", "배송완료"):
            status = "접수" if branch == "발송취급점" else f"{branch} - 도착"
            events.append(
                TrackEvent(time=enter_time or None, status=status, location=location or None)
            )
        if leave_time:
            status = "배송완료" if current == "배송완료" else f"{branch} - 출발"
            events.append(
                TrackEvent(time=leave_time or None, status=status, location=location or None)
            )
    if not events:
        raise ProviderError("대신택배 조회 결과가 없습니다")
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


class DaesinAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        response = self.client.request(
            "POST", SEARCH_URL, form={"billno": tracking_number}
        )
        html = response.body.decode("euc-kr", errors="replace")
        return parse_daesin_html(html, tracking_number)
