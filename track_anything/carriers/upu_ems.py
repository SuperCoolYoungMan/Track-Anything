"""UPU EMS direct adapter (official EMS public tracking page)."""

from __future__ import annotations

import re
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex
from .htmlpage import parse_tables

ENDPOINT_URL = "https://items.ems.post/api/publicTracking/track"

SPEC = CarrierSpec(
    id="un.upu.ems",
    name="UPU EMS",
    country=None,
    support="api",
    tracking_url_template=ENDPOINT_URL + "?language=EN&itemId={tracking_number}",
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


def parse_upu_ems_html(html: str, tracking_number: str) -> TrackingResult:
    not_found = _element_text(html, "td", "no-results-found")
    if not_found:
        raise ProviderError(not_found)
    error = _element_text(html, "ul", "error")
    if error:
        raise ProviderError(error)
    tables = parse_tables(html)
    table = max(tables, key=lambda t: sum(1 for r in t.rows if len(r) >= 3), default=None)
    if table is None:
        raise ProviderError("UPU EMS 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for row in table.rows:
        if len(row) < 3:
            continue
        events.append(
            TrackEvent(time=row[0] or None, status=row[1], location=row[2] or None, detail=row[1])
        )
    if not events:
        raise ProviderError("UPU EMS 조회 결과가 없습니다")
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


class UpuEmsAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = ENDPOINT_URL + "?language=EN&itemId=" + quote(tracking_number, safe="")
        html = self.client.request_text("GET", url)
        return parse_upu_ems_html(html, tracking_number)
