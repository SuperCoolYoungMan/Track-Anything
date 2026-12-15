"""Direct carrier adapter interface and carrier specs."""

from __future__ import annotations

import re
from dataclasses import dataclass, field
from typing import Callable, Protocol
from urllib.parse import quote

from ..models import Carrier, TrackingResult

Validator = Callable[[str], bool]


def digits_exact(count: int) -> Validator:
    return lambda value: value.isdigit() and len(value) == count


def digits_in(*counts: int) -> Validator:
    return lambda value: value.isdigit() and len(value) in counts


def digits_range(low: int, high: int) -> Validator:
    return lambda value: value.isdigit() and low <= len(value) <= high


def regex(pattern: str) -> Validator:
    compiled = re.compile(pattern)
    return lambda value: compiled.fullmatch(value) is not None


def all_of(*validators: Validator) -> Validator:
    return lambda value: all(v(value) for v in validators)


@dataclass(frozen=True)
class CarrierSpec:
    id: str
    name: str
    country: str | None = None
    support: str = "planned"
    tracking_url_template: str | None = None
    international: bool = False
    validator: Validator | None = field(default=None, repr=False, compare=False)
    adapter_cls: type | None = field(default=None, repr=False, compare=False)

    def matches(self, tracking_number: str) -> bool:
        return bool(self.validator and self.validator(tracking_number))

    def url_for(self, tracking_number: str) -> str | None:
        if not self.tracking_url_template:
            return None
        return self.tracking_url_template.format(
            tracking_number=quote(tracking_number, safe="")
        )

    def to_carrier(self) -> Carrier:
        return Carrier(
            id=self.id,
            name=self.name,
            country=self.country,
            international=self.international,
            support=self.support,
        )


class CarrierAdapter(Protocol):
    spec: CarrierSpec

    def fetch(self, tracking_number: str) -> TrackingResult:
        ...


class UrlOnlyAdapter:
    """Adapter for carriers where only the official tracking page is known."""

    def __init__(self, spec: CarrierSpec) -> None:
        self.spec = spec

    def fetch(self, tracking_number: str) -> TrackingResult:
        return TrackingResult(
            tracking_number=tracking_number,
            carrier_id=self.spec.id,
            carrier_name=self.spec.name,
            status="unknown",
            events=[],
            delivered=False,
            tracking_url=self.spec.url_for(tracking_number),
        )
