"""Tracking provider implementations and selection."""

from __future__ import annotations

import os
from typing import Any, Callable

from ..http import JsonHttpClient
from ..models import Carrier, ProviderError, TrackingResult
from .base import TrackingProvider
from .mock import MockProvider
from .sweettracker import SweetTrackerProvider
from .trackingmore import TrackingMoreProvider

__all__ = [
    "Carrier",
    "MockProvider",
    "SweetTrackerProvider",
    "TrackingMoreProvider",
    "TrackingProvider",
    "TrackingResult",
    "get_provider",
    "get_default_provider",
]


def get_provider(name: str | None, *, opener: Callable[..., Any] | None = None) -> TrackingProvider:
    normalized = (name or "").strip().lower()
    if normalized == "mock":
        return MockProvider()
    if normalized == "sweettracker":
        client = JsonHttpClient(opener=opener) if opener is not None else None
        return SweetTrackerProvider(os.environ.get("SWEETTRACKER_API_KEY", ""), client=client)
    if normalized == "trackingmore":
        client = JsonHttpClient(opener=opener) if opener is not None else None
        return TrackingMoreProvider(os.environ.get("TRACKINGMORE_API_KEY", ""), client=client)
    if normalized:
        raise ProviderError(f"unknown provider {name!r}; choices: mock, sweettracker, trackingmore")
    return get_default_provider(opener=opener)


def get_default_provider(*, opener: Callable[..., Any] | None = None) -> TrackingProvider:
    selected = os.environ.get("TRACK_PROVIDER", "").strip().lower()
    if selected:
        return get_provider(selected, opener=opener)
    if os.environ.get("SWEETTRACKER_API_KEY"):
        return get_provider("sweettracker", opener=opener)
    if os.environ.get("TRACKINGMORE_API_KEY"):
        return get_provider("trackingmore", opener=opener)
    raise ProviderError(
        "No provider selected and no API key is set. "
        "Set SWEETTRACKER_API_KEY, or pass --provider mock for demo data."
    )
