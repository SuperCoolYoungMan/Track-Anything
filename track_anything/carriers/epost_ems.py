"""우체국 EMS direct adapter (official EMS tracking endpoint HTML)."""

from __future__ import annotations

import re
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex
from .htmlpage import find_table_by_class, parse_tables

ENDPOINT_URL = "https://service.epost.go.kr/trace.RetrieveEmsRigiTraceList.comm"

SPEC = CarrierSpec(
    id="kr.epost.ems",
    name="우체국 EMS",
    country="KR",
    support="api",
    tracking_url_template=ENDPOINT_URL + "?POST_CODE={tracking_number}&displayHeader=N",
    international=True,
    validator=regex(r"[A-Za-z]{2}\d{9}[A-Za-z]{2}"),
)


def _element_text(html: str, tag: str, class_name: str) -> str:
    match = re.search(
        rf'<{tag}[^>]*class="[^"]*{class_name}[^"]*"[^>]*>(.*?)</{tag}>',
        html,
        flags=re.DOTALL,
    )
    if not match:
        return ""
    return " ".join(re.sub(r"<[^>]+>", " ", match.group(1)).split())


def parse_epost_ems_html(html: str, tracking_number: str) -> TrackingResult:
    not_found = _element_text(html, "td", "no-results-found")
    if not_found:
        raise ProviderError(not_found)
    error = _element_text(html, "ul", "error")
    if error:
        raise ProviderError(error)
    tables = parse_tables(html)
    table = find_table_by_class(tables, "detail_off")
    if table is None:
        with_rows = [t for t in tables if any(len(r) >= 3 for r in t.rows)]
        table = with_rows[0] if with_rows else None
    if table is None:
        raise ProviderError("우체국 EMS 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for row in table.rows:
        if len(row) < 3:
            continue
        time_text, status, location = row[0], row[1], row[2]
        detail = row[3] if len(row) > 3 and row[3] else f"{status} - {location}"
        events.append(
            TrackEvent(
                time=time_text or None,
                status=status,
                location=location or None,
                detail=detail,
            )
        )
    if not events:
        raise ProviderError("우체국 EMS 조회 결과가 없습니다")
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


class EpostEmsAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = ENDPOINT_URL + "?POST_CODE=" + quote(tracking_number, safe="") + "&displayHeader=N"
        html = self.client.request_text("GET", url)
        return parse_epost_ems_html(html, tracking_number)
