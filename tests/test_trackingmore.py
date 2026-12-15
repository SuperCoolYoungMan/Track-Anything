import pytest

from track_anything.http import JsonHttpClient
from track_anything.models import ProviderError
from track_anything.providers.trackingmore import TrackingMoreProvider


def handler(request):
    url = request.full_url
    if "/couriers/detect" in url:
        return {
            "code": 200,
            "data": [
                {"courier_code": "cjlogistics", "courier_name": "CJ Logistics", "country_code": "KR"}
            ],
        }
    if "/trackings/create" in url:
        return {
            "code": 200,
            "data": [
                {
                    "tracking_number": "123456789012",
                    "courier_code": "cjlogistics",
                    "carrier_name": "CJ Logistics",
                    "delivery_status": "delivered",
                    "origin_info": {
                        "trackinfo": [
                            {"date": "2026-12-15 10:00:00", "status": "Delivered", "location": "Seoul"}
                        ]
                    },
                }
            ],
        }
    raise AssertionError(url)


def make_provider(fake_opener_factory):
    opener = fake_opener_factory(handler)
    provider = TrackingMoreProvider("test-key", client=JsonHttpClient(opener=opener))
    return provider, opener


def test_missing_key_raises():
    with pytest.raises(ProviderError):
        TrackingMoreProvider("")


def test_detect_and_track(fake_opener_factory):
    provider, opener = make_provider(fake_opener_factory)
    carriers = provider.detect("123456789012")
    assert carriers[0].id == "cjlogistics"
    header_names = {k.lower() for k in opener.requests[0].headers}
    assert "tracking-api-key" in header_names

    result = provider.track("cjlogistics", "123456789012")
    assert result.status == "delivered"
    assert result.delivered is True
    assert result.events[0].location == "Seoul"


def test_error_code_raises(fake_opener_factory):
    def bad_handler(request):
        return {"code": 4001, "msg": "bad request"}

    provider = TrackingMoreProvider(
        "bad-key", client=JsonHttpClient(opener=fake_opener_factory(bad_handler))
    )
    with pytest.raises(ProviderError, match="4001"):
        provider.detect("123")
