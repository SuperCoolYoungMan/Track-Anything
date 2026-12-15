"""CJ대한통운 direct adapter (official tracking page backend)."""

from __future__ import annotations

import re
from typing import Any
from urllib.parse import urlencode

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

ENTRY_URL = "https://www.cjlogistics.com/ko/tool/parcel/tracking"
DETAIL_URL = "https://www.cjlogistics.com/ko/tool/parcel/tracking-detail"

STATUS_MAP = {
    "11": "상품인수",
    "21": "상품이동중",
    "41": "상품이동중",
    "42": "배송지도착",
    "44": "상품이동중",
    "82": "배송출발",
    "91": "배달완료",
}

SPEC = CarrierSpec(
    id="kr.cjlogistics",
    name="CJ대한통운",
    country="KR",
    support="api",
    tracking_url_template=ENTRY_URL,
    validator=regex(r"\d{10}(\d{2})?"),
)


def parse_cj_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("CJ대한통운 조회 결과가 없습니다")
    detail_map = payload.get("parcelDetailResultMap") or {}
    parcel_map = payload.get("parcelResultMap") or {}
    events_raw = detail_map.get("resultList") if isinstance(detail_map, dict) else []
    parcels = parcel_map.get("resultList") if isinstance(parcel_map, dict) else []
    if not events_raw and not parcels:
        raise ProviderError("CJ대한통운 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    delivered = False
    for item in events_raw or []:
        if not isinstance(item, dict):
            continue
        code = str(item.get("crgSt") or "")
        if code == "91":
            delivered = True
        status = str(item.get("scanNm") or STATUS_MAP.get(code) or "알수없음")
        events.append(
            TrackEvent(
                time=str(item.get("dTime")) if item.get("dTime") else None,
                status=status,
                location=str(item.get("regBranNm")) if item.get("regBranNm") else None,
            )
        )
    if events and events[-1].normalized_status == "delivered":
        delivered = True
    status = "delivered" if delivered else (events[-1].normalized_status if events else "unknown")
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status=status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
        raw=payload,
    )


class CJLogisticsAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        html = self.client.request_text("GET", ENTRY_URL)
        match = re.search(r'name="_csrf"\s+value="([^"]+)"', html) or re.search(
            r'value="([^"]+)"[^>]*name="_csrf"', html
        )
        if not match:
            raise ProviderError("CJ대한통운 _csrf를 찾지 못했어")
        query = urlencode({"paramInvcNo": tracking_number, "_csrf": match.group(1)})
        payload = self.client.request_json("POST", f"{DETAIL_URL}?{query}")
        return parse_cj_payload(payload, tracking_number)
