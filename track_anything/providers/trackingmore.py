"""TrackingMore provider for global carriers. Needs a paid-plan API key."""

from __future__ import annotations

from typing import Any

from ..http import JsonHttpClient
from ..models import Carrier, ProviderError, TrackEvent, TrackingResult, normalize_status


def _first(item: dict[str, Any], *keys: str) -> str | None:
    for key in keys:
        value = item.get(key)
        if value is not None and str(value) != "":
            return str(value)
    return None


class TrackingMoreProvider:
    name = "trackingmore"
    supports_detect = True

    def __init__(
        self,
        api_key: str,
        client: JsonHttpClient | None = None,
        base_url: str = "https://api.trackingmore.com/v4",
    ) -> None:
        if not api_key:
            raise ProviderError("TRACKINGMORE_API_KEY is not set")
        self._api_key = api_key
        self._client = client or JsonHttpClient()
        self._base_url = base_url.rstrip("/")

    def _headers(self) -> dict[str, str]:
        return {"Tracking-Api-Key": self._api_key}

    def _data(self, payload: Any) -> Any:
        if isinstance(payload, dict):
            code = payload.get("code")
            if code is not None and str(code) not in ("200", "0"):
                message = payload.get("msg") or payload.get("message") or ""
                raise ProviderError(f"TrackingMore code={code}: {message}")
            return payload.get("data", payload)
        return payload

    def list_carriers(self) -> list[Carrier]:
        raise ProviderError("list_carriers is not supported by the trackingmore provider; use detect()")

    def detect(self, tracking_number: str) -> list[Carrier]:
        payload = self._client.request_json(
            "POST",
            f"{self._base_url}/couriers/detect",
            headers=self._headers(),
            json_body={"tracking_number": tracking_number},
        )
        data = self._data(payload)
        items = data if isinstance(data, list) else [data] if isinstance(data, dict) else []
        carriers: list[Carrier] = []
        for item in items:
            if not isinstance(item, dict):
                continue
            carrier_id = _first(item, "courier_code", "id", "code")
            name = _first(item, "courier_name", "name", "full_name")
            if carrier_id and name:
                carriers.append(
                    Carrier(
                        id=carrier_id,
                        name=name,
                        country=_first(item, "country_code", "country"),
                        provider=self.name,
                    )
                )
        return carriers

    def track(self, carrier_id: str | None, tracking_number: str) -> TrackingResult:
        if not carrier_id:
            candidates = self.detect(tracking_number)
            if not candidates:
                raise ProviderError("could not detect a carrier for this tracking number")
            carrier_id = candidates[0].id
        payload = self._client.request_json(
            "POST",
            f"{self._base_url}/trackings/create",
            headers=self._headers(),
            json_body={"tracking_number": tracking_number, "courier_code": carrier_id},
        )
        data = self._data(payload)
        item = data[0] if isinstance(data, list) and data else data
        if not isinstance(item, dict):
            raise ProviderError("unexpected TrackingMore response")
        events: list[TrackEvent] = []
        origin_info = item.get("origin_info") if isinstance(item.get("origin_info"), dict) else {}
        raw_events = item.get("trackinfo") or origin_info.get("trackinfo") or item.get("events") or []
        if isinstance(raw_events, list):
            for raw in raw_events:
                if not isinstance(raw, dict):
                    continue
                events.append(
                    TrackEvent(
                        time=_first(raw, "date", "time", "datetime"),
                        status=_first(raw, "status", "description") or "unknown",
                        location=_first(raw, "location"),
                    )
                )
        delivered_status = normalize_status(_first(item, "delivery_status", "status"))
        delivered = delivered_status == "delivered" or bool(
            events and events[-1].normalized_status == "delivered"
        )
        if delivered:
            status = "delivered"
        elif delivered_status != "unknown":
            status = delivered_status
        elif events:
            status = events[-1].normalized_status
        else:
            status = "unknown"
        return TrackingResult(
            tracking_number=tracking_number,
            carrier_id=str(carrier_id),
            carrier_name=_first(item, "carrier_name", "courier_name", "name"),
            status=status,
            events=events,
            provider=self.name,
            delivered=delivered,
            estimated_delivery=_first(item, "estimated_time_of_delivery", "estimated_delivery"),
            raw=payload,
        )
