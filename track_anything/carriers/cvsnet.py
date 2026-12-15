"""편의점택배 (CVSnet) direct adapter (official tracking page)."""

from __future__ import annotations

import json
import re
from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

PAGE_URL = "https://www.cvsnet.co.kr/invoice/tracking.do?invoice_no={tracking_number}"

SPEC = CarrierSpec(
    id="kr.cvsnet",
    name="편의점택배",
    country="KR",
    support="api",
    tracking_url_template=PAGE_URL,
    validator=regex(r"\d{9,20}"),
)


def parse_cvsnet_html(html: str, tracking_number: str) -> TrackingResult:
    match = re.search(r"var\s+trackingInfo\s*=\s*(\{.*?\});\s*\n", html, flags=re.DOTALL)
    if not match:
        raise ProviderError("CVSnet trackingInfo를 찾지 못했어")
    try:
        data = json.loads(match.group(1))
    except (json.JSONDecodeError, ValueError) as exc:
        raise ProviderError(f"CVSnet trackingInfo 파싱 실패: {exc}") from None
    if not isinstance(data, dict):
        raise ProviderError("편의점택배 조회 결과가 없습니다")
    code = data.get("code")
    if isinstance(code, (int, float)) and int(code) in (100, 400, 404):
        raise ProviderError(str(data.get("msg") or "Not found Tracking Number"))
    details = data.get("trackingDetails") or []
    events: list[TrackEvent] = []
    for item in details:
        if not isinstance(item, dict):
            continue
        kind = str(item.get("transKind") or item.get("transCode") or "unknown")
        events.append(
            TrackEvent(
                time=str(item["transTime"]) if item.get("transTime") else None,
                status=kind,
                location=str(item["transWhere"]) if item.get("transWhere") else None,
                detail=f"{kind} 하였습니다." if item.get("transKind") else None,
            )
        )
    if not events:
        raise ProviderError("편의점택배 조회 결과가 없습니다")
    delivered = events[-1].normalized_status == "delivered"
    carrier_name = str(data["carrierName"]) if data.get("carrierName") else SPEC.name
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=carrier_name,
        status="delivered" if delivered else events[-1].normalized_status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
        raw=data,
    )


class CVSnetAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = SPEC.url_for(tracking_number)
        assert url is not None
        html = self.client.request_text("GET", url)
        return parse_cvsnet_html(html, tracking_number)
