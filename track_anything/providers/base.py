"""Provider interface implemented by every tracking backend."""

from __future__ import annotations

from typing import Protocol

from ..models import Carrier, TrackingResult


class TrackingProvider(Protocol):
    name: str
    supports_detect: bool

    def list_carriers(self) -> list[Carrier]:
        ...

    def detect(self, tracking_number: str) -> list[Carrier]:
        ...

    def track(self, carrier_id: str | None, tracking_number: str) -> TrackingResult:
        ...
