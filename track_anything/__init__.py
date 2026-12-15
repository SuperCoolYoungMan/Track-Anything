"""Track Anything: parcel tracking for CLI, Python, and MCP agents."""

from .models import Carrier, ProviderError, TrackEvent, TrackingResult
from .providers import get_default_provider, get_provider
from .service import TrackingService

__version__ = "0.1.0"

__all__ = [
    "Carrier",
    "ProviderError",
    "TrackEvent",
    "TrackingResult",
    "TrackingService",
    "get_default_provider",
    "get_provider",
    "__version__",
]
