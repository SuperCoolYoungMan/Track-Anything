import pytest

from track_anything.http import JsonHttpClient
from track_anything.models import ProviderError
from track_anything.providers.sweettracker import SweetTrackerProvider


def handler(request):
    url = request.full_url
    if "/companylist" in url:
        return [
            {"Code": "04", "Name": "CJ대한통운", "International": False},
            {"Code": "01", "Name": "우체국택배", "International": True},
        ]
    if "/recommend" in url:
        return [{"Code": "04", "Name": "CJ대한통운", "International": False}]
    if "/getInvoiceInfo" in url:
        return {
            "invoiceNo": "123456789012",
            "completeYN": "Y",
            "trackingDetails": [
                {
                    "timeString": "2026-12-15 10:00:00",
                    "status": "배송완료",
                    "location": "서울",
                }
            ],
        }
    raise AssertionError(url)


def make_provider(fake_opener_factory):
    opener = fake_opener_factory(handler)
    provider = SweetTrackerProvider("test-key", client=JsonHttpClient(opener=opener))
    return provider, opener


def test_missing_key_raises():
    with pytest.raises(ProviderError):
        SweetTrackerProvider("")


def test_list_carriers(fake_opener_factory):
    provider, opener = make_provider(fake_opener_factory)
    carriers = provider.list_carriers()
    assert [c.id for c in carriers] == ["04", "01"]
    assert carriers[1].international is True
    assert "/companylist" in opener.requests[0].full_url
    assert "t_key=test-key" in opener.requests[0].full_url


def test_detect_uses_recommend(fake_opener_factory):
    provider, opener = make_provider(fake_opener_factory)
    carriers = provider.detect("123456789012")
    assert carriers[0].id == "04"
    assert "t_invoice=123456789012" in opener.requests[0].full_url


def test_track_delivered(fake_opener_factory):
    provider, opener = make_provider(fake_opener_factory)
    result = provider.track("04", "123456789012")
    assert result.status == "delivered"
    assert result.delivered is True
    assert result.events[0].location == "서울"
    request = opener.requests[0]
    assert request.get_method() == "POST"
    assert "t_code=04" in request.full_url


def test_business_error_code_raises(fake_opener_factory):
    def bad_handler(request):
        return {"code": 101, "message": "invalid key"}

    provider = SweetTrackerProvider(
        "bad-key", client=JsonHttpClient(opener=fake_opener_factory(bad_handler))
    )
    with pytest.raises(ProviderError, match="101"):
        provider.track("04", "123")
