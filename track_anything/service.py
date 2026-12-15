"""High-level tracking service used by the CLI and the MCP server."""

from __future__ import annotations

import re
from typing import Any, Iterable

from .models import Carrier, ProviderError, TrackingResult
from .providers import TrackingProvider, get_provider


def clean_tracking_number(value: Any) -> str:
    return re.sub(r"[\s-]", "", str(value).strip())


class TrackingService:
    def __init__(self, provider: TrackingProvider) -> None:
        self.provider = provider

    @classmethod
    def from_env(cls, provider_name: str | None = None, *, opener: Any = None) -> "TrackingService":
        return cls(get_provider(provider_name, opener=opener))

    def list_carriers(self) -> list[Carrier]:
        return self.provider.list_carriers()

    def detect(self, tracking_number: str) -> list[Carrier]:
        if not self.provider.supports_detect:
            raise ProviderError(f"provider {self.provider.name} does not support carrier detection")
        return self.provider.detect(clean_tracking_number(tracking_number))

    def recommend_carrier(self, tracking_number: str) -> list[Carrier]:
        return self.detect(tracking_number)

    def track(self, tracking_number: Any, carrier_id: str | None = None) -> TrackingResult:
        number = clean_tracking_number(tracking_number)
        if not number:
            raise ValueError("tracking_number is empty")
        carrier = carrier_id
        if carrier is None and self.provider.supports_detect:
            candidates = self.provider.detect(number)
            if candidates:
                carrier = candidates[0].id
        return self.provider.track(carrier, number)

    def track_many(self, items: Iterable[Any]) -> list[TrackingResult]:
        results: list[TrackingResult] = []
        for item in items:
            if isinstance(item, dict):
                number = (
                    item.get("tracking_number")
                    or item.get("trackingNumber")
                    or item.get("number")
                    or ""
                )
                carrier = (
                    item.get("carrier")
                    or item.get("carrier_id")
                    or item.get("carrierId")
                )
            else:
                number = item
                carrier = None
            results.append(self.track(number, carrier))
        return results
