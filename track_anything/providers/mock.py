"""Deterministic demo provider. Returns fake data, needs no key."""

from __future__ import annotations

from datetime import date

from ..models import Carrier, TrackEvent, TrackingResult

_CARRIERS = [
    Carrier(id="mock.cjlogistics", name="CJ대한통운 (mock)", country="KR", international=False, provider="mock"),
    Carrier(id="mock.epost", name="우체국택배 (mock)", country="KR", international=False, provider="mock"),
    Carrier(id="mock.dhl", name="DHL (mock)", country="DE", international=True, provider="mock"),
]


class MockProvider:
    name = "mock"
    supports_detect = True

    def list_carriers(self) -> list[Carrier]:
        return list(_CARRIERS)

    def detect(self, tracking_number: str) -> list[Carrier]:
        digits = "".join(ch for ch in tracking_number if ch.isdigit())
        if len(digits) == 13:
            return [_CARRIERS[1], _CARRIERS[0]]
        return [_CARRIERS[0], _CARRIERS[1]]

    def track(self, carrier_id: str | None, tracking_number: str) -> TrackingResult:
        carrier = next((c for c in _CARRIERS if c.id == carrier_id), _CARRIERS[0])
        today = date.today().isoformat()
        events = [
            TrackEvent(time=f"{today} 09:00:00", status="접수", location="서울 허브"),
            TrackEvent(time=f"{today} 14:00:00", status="배송중", location="물류센터"),
            TrackEvent(time=f"{today} 16:30:00", status="배송중", location="배송 기사님께 전달"),
        ]
        return TrackingResult(
            tracking_number=tracking_number,
            carrier_id=carrier.id,
            carrier_name=carrier.name,
            status="in_transit",
            events=events,
            provider=self.name,
            delivered=False,
        )
