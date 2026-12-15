"""Carrier-direct tracking service used by the CLI and the MCP server."""

from __future__ import annotations

import re
from typing import Any, Iterable

from .carriers import detect_carriers, find_carrier, get_adapter, list_carriers
from .http import HttpClient
from .models import Carrier, ProviderError, TrackingResult


def clean_tracking_number(value: Any) -> str:
    return re.sub(r"[\s-]", "", str(value).strip())


class TrackingService:
    def __init__(self, client: HttpClient | None = None, opener: Any = None) -> None:
        self._client = client
        self._opener = opener

    @classmethod
    def from_env(cls, opener: Any = None) -> "TrackingService":
        return cls(opener=opener)

    def _new_client(self) -> HttpClient:
        if self._client is not None:
            return self._client
        return HttpClient(opener=self._opener)

    def list_carriers(self) -> list[Carrier]:
        return list_carriers()

    def detect(self, tracking_number: Any) -> list[Carrier]:
        number = clean_tracking_number(tracking_number)
        return [spec.to_carrier() for spec in detect_carriers(number)]

    def tracking_url(self, tracking_number: Any, carrier_id: str) -> str | None:
        spec = find_carrier(carrier_id)
        return spec.url_for(clean_tracking_number(tracking_number))

    def track(self, tracking_number: Any, carrier_id: str | None = None) -> TrackingResult:
        number = clean_tracking_number(tracking_number)
        if not number:
            raise ValueError("tracking_number is empty")
        if carrier_id:
            return self._track_spec(find_carrier(carrier_id), number)
        candidates = [s for s in detect_carriers(number) if s.support == "api"]
        if not candidates:
            raise ProviderError(
                "택배사를 특정하지 못했어. list_carriers로 확인하고 carrier를 지정해줘."
            )
        errors: list[str] = []
        for spec in candidates:
            try:
                return self._track_spec(spec, number)
            except ProviderError as exc:
                errors.append(f"{spec.id}: {exc}")
        raise ProviderError("조회 실패: " + "; ".join(errors))

    def _track_spec(self, spec, tracking_number: str) -> TrackingResult:
        if spec.validator is not None and not spec.matches(tracking_number):
            raise ProviderError(f"운송장번호 형식이 맞지 않음: {spec.id}")
        result = get_adapter(spec, client=self._new_client()).fetch(tracking_number)
        if not result.tracking_url:
            result.tracking_url = spec.url_for(tracking_number)
        return result

    def track_many(self, items: Iterable[Any]) -> list[TrackingResult]:
        results: list[TrackingResult] = []
        for item in items:
            if isinstance(item, dict):
                number = item.get("tracking_number") or item.get("trackingNumber") or item.get("number") or ""
                carrier = item.get("carrier") or item.get("carrier_id") or item.get("carrierId")
            else:
                number = item
                carrier = None
            results.append(self.track(number, carrier))
        return results
