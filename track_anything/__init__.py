"""Track Anything: direct parcel tracking for CLI, Python, and MCP agents."""

from .carriers import list_carriers
from .models import Carrier, ProviderError, TrackEvent, TrackingResult
from .service import TrackingService

__version__ = "0.2.0"

__all__ = [
    "Carrier",
    "ProviderError",
    "TrackEvent",
    "TrackingResult",
    "TrackingService",
    "list_carriers",
    "__version__",
]
