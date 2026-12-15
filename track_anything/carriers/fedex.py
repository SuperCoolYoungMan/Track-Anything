"""FedEx direct adapter (official FedEx Track API, OAuth2)."""

from __future__ import annotations

import os
from typing import Any

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_in

API_BASE = "https://apis.fedex.com"

SPEC = CarrierSpec(
    id="us.fedex",
    name="FedEx",
    country="US",
    support="api",
    tracking_url_template="https://www.fedex.com/fedextrack/?trknbr={tracking_number}",
    international=True,
    validator=digits_in(12, 15, 20, 22),
)


def _location_text(location: Any) -> str | None:
    if isinstance(location, str):
        return location or None
    if isinstance(location, dict):
        parts = [
            str(location[key])
            for key in ("city", "stateOrProvinceCode", "countryCode")
            if location.get(key)
        ]
        return ", ".join(parts) or None
    return None


def parse_fedex_payload(payload: Any, tracking_number: str) -> TrackingResult:
    if not isinstance(payload, dict):
        raise ProviderError("FedEx 조회 결과가 없습니다")
    output = payload.get("output") or {}
    results = output.get("completeTrackResults") or []
    if not results:
        errors = output.get("errors") or []
        message = ""
        if errors and isinstance(errors[0], dict):
            message = str(errors[0].get("message") or "")
        raise ProviderError(message or "FedEx 조회 결과가 없습니다")
    track_results = results[0].get("trackResults") or [] if isinstance(results[0], dict) else []
    if not track_results:
        raise ProviderError("FedEx 조회 결과가 없습니다")
    track_result = track_results[0] if isinstance(track_results[0], dict) else {}
    scan_events = track_result.get("scanEvents") or []
    events: list[TrackEvent] = []
    delivered = False
    latest = track_result.get("latestStatusDetail") or {}
    if isinstance(latest, dict) and str(latest.get("code") or latest.get("derivedStatusCode") or "") == "DL":
        delivered = True
    for item in reversed(scan_events):
        if not isinstance(item, dict):
            continue
        if str(item.get("eventType") or "") == "DL":
            delivered = True
        status = str(item.get("eventDescription") or item.get("eventType") or "unknown")
        events.append(
            TrackEvent(
                time=str(item["date"]) if item.get("date") else None,
                status=status,
                location=_location_text(item.get("scanLocation")),
                detail=str(item["eventDescription"]) if item.get("eventDescription") else None,
            )
        )
    if not events:
        raise ProviderError("FedEx 조회 결과가 없습니다")
    if events[-1].normalized_status == "delivered":
        delivered = True
    status = "delivered" if delivered else events[-1].normalized_status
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


class FedExAdapter:
    def __init__(
        self,
        client: HttpClient | None = None,
        client_id: str | None = None,
        client_secret: str | None = None,
    ) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()
        self._client_id = client_id
        self._client_secret = client_secret

    def _access_token(self) -> str:
        client_id = self._client_id or os.environ.get("FEDEX_CLIENT_ID", "")
        client_secret = self._client_secret or os.environ.get("FEDEX_CLIENT_SECRET", "")
        if not client_id or not client_secret:
            raise ProviderError(
                "FEDEX_CLIENT_ID와 FEDEX_CLIENT_SECRET이 필요해. FedEx 개발자 콘솔에서 발급받아 설정해줘."
            )
        payload = self.client.request_json(
            "POST",
            f"{API_BASE}/oauth/token",
            form={
                "grant_type": "client_credentials",
                "client_id": client_id,
                "client_secret": client_secret,
            },
        )
        token = payload.get("access_token") if isinstance(payload, dict) else None
        if not token:
            raise ProviderError("FedEx 액세스 토큰을 받지 못했어")
        return str(token)

    def fetch(self, tracking_number: str) -> TrackingResult:
        token = self._access_token()
        payload = self.client.request_json(
            "POST",
            f"{API_BASE}/track/v1/trackingnumbers",
            headers={"Authorization": f"Bearer {token}"},
            json_body={
                "includeDetailedScans": True,
                "trackingInfo": [
                    {"trackingNumberInfo": {"trackingNumber": tracking_number}}
                ],
            },
        )
        return parse_fedex_payload(payload, tracking_number)
