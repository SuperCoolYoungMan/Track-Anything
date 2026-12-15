"""Cainiao Global direct adapter (official global detail endpoint)."""

from __future__ import annotations

from typing import Any
from urllib.parse import quote

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, regex

API_URL = "https://global.cainiao.com/global/detail.json"

SPEC = CarrierSpec(
    id="cn.cainiao.global",
    name="Cainiao",
    country="CN",
    support="api",
    tracking_url_template="https://global.cainiao.com/detail.htm?mailNo={tracking_number}",
    international=True,
    validator=regex(r"[A-Za-z0-9]{8,32}"),
)

_STATUS_BY_ACTION = {
    "GTMS_SIGNED": "Delivered",
    "GTMS_DO_DEPART": "Out for delivery",
}
_TRANSIT_ACTIONS = {
    "GTMS_SC_ARRIVE",
    "GTMS_SC_DEPART",
    "GTMS_ACCEPT",
    "CC_IM_START",
    "LH_ARRIVE",
    "LH_DEPART",
    "LH_HO_AIRLINE",
    "CC_EX_SUCCESS",
    "LH_HO_IN_SUCCESS",
    "SC_OUTBOUND_SUCCESS",
    "CW_OUTBOUND",
}


def parse_cainiao_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("Cainiao 조회 결과가 없습니다")
    modules = payload.get("module") or []
    if not modules or not isinstance(modules[0], dict):
        raise ProviderError("Cainiao 조회 결과가 없습니다")
    module = modules[0]
    details = module.get("detailList") or []
    if module.get("mailNoSource") == "EXTERNAL" and not details:
        raise ProviderError("Cainiao 조회 결과가 없습니다")
    events: list[TrackEvent] = []
    for item in reversed(details):
        if not isinstance(item, dict):
            continue
        action = str(item.get("actionCode") or "")
        status = _STATUS_BY_ACTION.get(action)
        if status is None:
            status = "In Transit" if action in _TRANSIT_ACTIONS else (action or "unknown")
        events.append(
            TrackEvent(
                time=str(item["timeStr"]) if item.get("timeStr") else None,
                status=status,
                detail=str(item["desc"]) if item.get("desc") else None,
            )
        )
    if not events:
        raise ProviderError("Cainiao 조회 결과가 없습니다")
    delivered = events[-1].normalized_status == "delivered"
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status="delivered" if delivered else events[-1].normalized_status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
        raw=payload,
    )


class CainiaoAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        url = (
            f"{API_URL}?mailNos={quote(tracking_number, safe='')}"
            "&lang=en-US&language=en-US"
        )
        payload = self.client.request_json("GET", url)
        return parse_cainiao_payload(payload, tracking_number)
