"""사가와 급편 (Sagawa) direct adapter (official okurijosearch page)."""

from __future__ import annotations

import re

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_exact
from .htmlpage import find_table, parse_tables, tables_in_ancestor_id

PAGE_URL = "https://k2k.sagawa-exp.co.jp/p/web/okurijosearch.do?okurijoNo={tracking_number}"

SPEC = CarrierSpec(
    id="jp.sagawa",
    name="사가와 급편",
    country="JP",
    support="api",
    tracking_url_template=PAGE_URL,
    international=True,
    validator=digits_exact(12),
)


def _state_text(html: str) -> str:
    match = re.search(r'<span[^>]*class="[^"]*state[^"]*"[^>]*>(.*?)</span>', html, flags=re.DOTALL)
    if not match:
        return ""
    return " ".join(re.sub(r"<[^>]+>", " ", match.group(1)).split())


def parse_sagawa_html(html: str, tracking_number: str) -> TrackingResult:
    tables = parse_tables(html)
    if _state_text(html) == "該当なし":
        list_table = find_table(tables, "list1")
        message = ""
        if list_table is not None and len(list_table.rows) >= 2:
            message = " ".join(" ".join(row).split())
        raise ProviderError(message or "사가와 급편 조회 결과가 없습니다")
    scoped = tables_in_ancestor_id(tables, "detail1")
    if len(scoped) < 2:
        raise ProviderError("사가와 급편 조회 결과가 없습니다")
    start_date = None
    flat_info = " ".join(" ".join(row) for row in scoped[0].rows)
    date_match = re.search(r"(\d{4})年(\d{2})月(\d{2})日", flat_info)
    if date_match:
        start_date = f"{date_match.group(1)}-{date_match.group(2)}-{date_match.group(3)}"
    events: list[TrackEvent] = []
    for row in scoped[1].rows[1:]:
        if len(row) < 3:
            continue
        status, time_text, location = row[0], row[1], row[2]
        time_value: str | None = time_text or None
        if start_date and re.fullmatch(r"\d{1,2}:\d{2}(:\d{2})?", time_text or ""):
            time_value = f"{start_date} {time_text}"
        events.append(
            TrackEvent(
                time=time_value,
                status=status,
                location=location or None,
                detail=f"{location} - {status}" if location else status,
            )
        )
    if not events:
        raise ProviderError("사가와 급편 조회 결과가 없습니다")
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


class SagawaAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = SPEC.url_for(tracking_number)
        assert url is not None
        html = self.client.request_text("GET", url)
        return parse_sagawa_html(html, tracking_number)
