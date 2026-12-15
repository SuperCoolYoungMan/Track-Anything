"""SweetTracker (스마트택배) provider for Korean couriers."""

from __future__ import annotations

from typing import Any
from urllib.parse import urlencode

from ..http import JsonHttpClient
from ..models import Carrier, ProviderError, TrackEvent, TrackingResult, normalize_status


def _as_list(payload: Any) -> list[Any]:
    if isinstance(payload, list):
        return payload
    if isinstance(payload, dict):
        for key in ("Company", "companies", "data", "result"):
            value = payload.get(key)
            if isinstance(value, list):
                return value
    return []


def _first(item: dict[str, Any], *keys: str) -> str | None:
    for key in keys:
        value = item.get(key)
        if value is not None and str(value) != "":
            return str(value)
    return None


def _parse_carrier(item: Any, provider: str) -> Carrier | None:
    if not isinstance(item, dict):
        return None
    carrier_id = _first(item, "Code", "code", "id", "carrierId", "carrier_id")
    name = _first(item, "Name", "name", "carrierName", "carrier_name")
    if not carrier_id or not name:
        return None
    return Carrier(
        id=carrier_id,
        name=name,
        country=_first(item, "country", "countryCode", "country_code"),
        international=bool(item.get("International") or item.get("international") or False),
        provider=provider,
    )


class SweetTrackerProvider:
    name = "sweettracker"
    supports_detect = True

    def __init__(
        self,
        api_key: str,
        client: JsonHttpClient | None = None,
        base_url: str = "https://info.sweettracker.co.kr",
    ) -> None:
        if not api_key:
            raise ProviderError("SWEETTRACKER_API_KEY is not set")
        self._api_key = api_key
        self._client = client or JsonHttpClient()
        self._base_url = base_url.rstrip("/")

    def _url(self, path: str, params: dict[str, str]) -> str:
        query = urlencode({**params, "t_key": self._api_key})
        return f"{self._base_url}{path}?{query}"

    def list_carriers(self) -> list[Carrier]:
        payload = self._client.request_json("GET", self._url("/api/v1/companylist", {}))
        carriers = [_parse_carrier(item, self.name) for item in _as_list(payload)]
        return [c for c in carriers if c is not None]

    def detect(self, tracking_number: str) -> list[Carrier]:
        payload = self._client.request_json(
            "GET", self._url("/api/v1/recommend", {"t_invoice": tracking_number})
        )
        carriers = [_parse_carrier(item, self.name) for item in _as_list(payload)]
        return [c for c in carriers if c is not None]

    def track(self, carrier_id: str | None, tracking_number: str) -> TrackingResult:
        if not carrier_id:
            raise ProviderError("carrier_id is required for the sweettracker provider")
        url = self._url(
            "/api/v2/tracking/getInvoiceInfo",
            {"t_code": str(carrier_id), "t_invoice": tracking_number},
        )
        payload = self._client.request_json("POST", url, json_body={})
        if isinstance(payload, dict) and "code" in payload and "trackingDetails" not in payload:
            code = payload.get("code")
            if str(code) not in ("200", ""):
                raise ProviderError(f"SweetTracker code={code}: {payload.get('message', '')}")
        info = payload.get("TrackingInfo") if isinstance(payload, dict) else None
        if not isinstance(info, dict):
            info = payload if isinstance(payload, dict) else {}
        events: list[TrackEvent] = []
        for item in _as_list(info.get("trackingDetails") or info.get("tracks") or info.get("events")):
            if not isinstance(item, dict):
                continue
            events.append(
                TrackEvent(
                    time=_first(item, "timeString", "time", "date", "Time"),
                    status=_first(item, "status", "statusDetail", "description", "Status") or "unknown",
                    location=_first(item, "location", "locationDetail", "Location"),
                )
            )
        complete = str(info.get("completeYN", "")).upper() == "Y"
        delivered = complete or bool(events and events[-1].normalized_status == "delivered")
        if delivered:
            status = "delivered"
        elif events:
            status = events[-1].normalized_status
        else:
            status = "unknown"
        return TrackingResult(
            tracking_number=tracking_number,
            carrier_id=str(carrier_id),
            carrier_name=_first(info, "companyName", "carrierName"),
            status=status,
            events=events,
            provider=self.name,
            delivered=delivered,
            raw=payload,
        )
