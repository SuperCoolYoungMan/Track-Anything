"""Normalized parcel-tracking data shared by every carrier adapter."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any


class ProviderError(RuntimeError):
    """Raised when a carrier cannot return tracking data."""


def normalize_status(raw: str | None) -> str:
    if not raw:
        return "unknown"
    text = str(raw).lower()
    if "incomplete" in text:
        return "unknown"
    if any(k in text for k in ("배송완료", "배달완료", "배달 완료", "배송 완료", "配達完了", "delivered", "completed")):
        return "delivered"
    if any(k in text for k in ("배송출발", "배달출발", "배달준비", "배달 준비중", "배달 준비 중", "배송 시작", "配達中", "out_for_delivery", "out for delivery")):
        return "out_for_delivery"
    if any(k in text for k in ("보류", "반송", "취소", "exception", "returned", "cancel")):
        return "exception"
    if any(k in text for k in ("집하", "집화", "접수", "picked", "collected", "인수", "荷物受付", "label created")):
        return "picked_up"
    if any(k in text for k in ("배송중", "배송 중", "발송", "이동중", "도착", "출고", "입고", "출발", "輸送中", "発送済み", "in_transit", "in transit", "transit", "shipped", "departed", "arrived", "processed", "customs")):
        return "in_transit"
    return "unknown"


@dataclass(frozen=True)
class TrackEvent:
    time: str | None
    status: str
    location: str | None = None
    detail: str | None = None

    @property
    def normalized_status(self) -> str:
        return normalize_status(self.status)

    def to_dict(self) -> dict[str, Any]:
        return {
            "time": self.time,
            "status": self.status,
            "normalized_status": self.normalized_status,
            "location": self.location,
            "detail": self.detail,
        }


@dataclass(frozen=True)
class Carrier:
    id: str
    name: str
    country: str | None = None
    international: bool = False
    support: str = "planned"

    def to_dict(self) -> dict[str, Any]:
        return {
            "id": self.id,
            "name": self.name,
            "country": self.country,
            "international": self.international,
            "support": self.support,
        }


@dataclass
class TrackingResult:
    tracking_number: str
    carrier_id: str | None
    carrier_name: str | None
    status: str
    events: list[TrackEvent] = field(default_factory=list)
    delivered: bool = False
    estimated_delivery: str | None = None
    tracking_url: str | None = None
    raw: Any = field(default=None, repr=False, compare=False)

    def to_dict(self, include_raw: bool = False) -> dict[str, Any]:
        data: dict[str, Any] = {
            "tracking_number": self.tracking_number,
            "carrier_id": self.carrier_id,
            "carrier_name": self.carrier_name,
            "status": self.status,
            "delivered": self.delivered,
            "estimated_delivery": self.estimated_delivery,
            "tracking_url": self.tracking_url,
            "events": [e.to_dict() for e in self.events],
        }
        if include_raw:
            data["raw"] = self.raw
        return data
