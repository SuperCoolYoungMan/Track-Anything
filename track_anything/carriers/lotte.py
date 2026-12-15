"""롯데택배 (롯데글로벌로지스) direct adapter (official open endpoint)."""

from __future__ import annotations

from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, all_of, digits_exact

API_URL = "https://ftr.alps.llogis.com:18260/openapi/ftr/getCustomerInvTracking"


def _checksum_ok(value: str) -> bool:
    return len(value) == 12 and value.isdigit() and int(value[:11]) % 7 == int(value[11])


SPEC = CarrierSpec(
    id="kr.lotte",
    name="롯데택배",
    country="KR",
    support="api",
    tracking_url_template=None,
    validator=all_of(digits_exact(12), _checksum_ok),
)


def _format_time(ymd: Any, tme: Any) -> str | None:
    ymd_text = str(ymd or "")
    tme_text = str(tme or "")
    if len(ymd_text) == 8 and ymd_text.isdigit() and len(tme_text) == 6 and tme_text.isdigit():
        return (
            f"{ymd_text[:4]}-{ymd_text[4:6]}-{ymd_text[6:]} "
            f"{tme_text[:2]}:{tme_text[2:4]}:{tme_text[4:]}"
        )
    joined = f"{ymd_text} {tme_text}".strip()
    return joined or None


def parse_lotte_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("롯데택배 조회 결과가 없습니다")
    tracking = payload.get("tracking")
    if not isinstance(tracking, list) or not tracking:
        raise ProviderError("롯데택배 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    delivered = False
    for item in tracking:
        if not isinstance(item, dict):
            continue
        code = str(item.get("GODS_STAT_CD") or "")
        if code == "41":
            delivered = True
        status = str(item.get("GODS_STAT_NM") or code or "알수없음")
        detail_parts = [str(item.get("PTN_BRNSHP_NM") or ""), str(item.get("STATUS") or "")]
        detail = " - ".join(p for p in detail_parts if p) or None
        events.append(
            TrackEvent(
                time=_format_time(item.get("SCAN_YMD"), item.get("SCAN_TME")),
                status=status,
                location=str(item.get("BRNSHP_NM")) if item.get("BRNSHP_NM") else None,
                detail=detail,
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


class LotteAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = f"{API_URL}?invNo={quote(tracking_number, safe='')}"
        payload = self.client.request_json("GET", url)
        return parse_lotte_payload(payload, tracking_number)
