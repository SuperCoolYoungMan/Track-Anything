import pytest

from track_anything.carriers.dhl import DHLAdapter, parse_dhl_payload
from track_anything.carriers.fedex import FedExAdapter, parse_fedex_payload
from track_anything.carriers.ups import UPSAdapter, parse_ups_payload
from track_anything.carriers.usps import USPSAdapter, parse_usps_payload
from track_anything.http import HttpClient
from track_anything.models import ProviderError


def _header(request, name):
    for key, value in request.headers.items():
        if key.lower() == name.lower():
            return value
    return None


def test_dhl_parse():
    payload = {
        "shipments": [
            {
                "status": "delivered",
                "events": [
                    {"timestamp": "2026-12-15T10:00:00Z", "status": "delivered", "description": "Delivered", "location": {"address": {"addressLocality": "Seoul"}}},
                    {"timestamp": "2026-12-14T10:00:00Z", "status": "transit", "description": "In transit", "location": {"address": {"addressLocality": "Busan"}}},
                ],
            }
        ]
    }
    result = parse_dhl_payload(payload, "1234567890")
    assert result.status == "delivered"
    assert result.events[0].location == "Busan"
    assert result.events[-1].location == "Seoul"


def test_dhl_missing_key():
    with pytest.raises(ProviderError, match="DHL_API_KEY"):
        DHLAdapter(api_key=None).fetch("1234567890")


def test_fedex_parse():
    payload = {
        "output": {
            "completeTrackResults": [
                {
                    "trackResults": [
                        {
                            "scanEvents": [
                                {"date": "2026-12-15T10:00:00", "eventType": "DL", "eventDescription": "Delivered", "scanLocation": {"city": "Seoul", "countryCode": "KR"}}
                            ]
                        }
                    ]
                }
            ]
        }
    }
    result = parse_fedex_payload(payload, "123456789012")
    assert result.status == "delivered"
    assert result.events[0].location == "Seoul, KR"


def test_fedex_missing_credentials(monkeypatch):
    monkeypatch.delenv("FEDEX_CLIENT_ID", raising=False)
    monkeypatch.delenv("FEDEX_CLIENT_SECRET", raising=False)
    with pytest.raises(ProviderError, match="FEDEX_CLIENT_ID"):
        FedExAdapter().fetch("123456789012")


def test_fedex_fetch_flow(fake_opener_factory):
    def handler(request):
        if "/oauth/token" in request.full_url:
            assert "grant_type=client_credentials" in request.data.decode("utf-8")
            return {"access_token": "tok123"}
        assert _header(request, "Authorization") == "Bearer tok123"
        return {
            "output": {
                "completeTrackResults": [
                    {"trackResults": [{"scanEvents": [{"date": "2026-12-15T10:00:00", "eventType": "IT", "eventDescription": "In transit", "scanLocation": {"city": "Busan"}}]}]}
                ]
            }
        }

    adapter = FedExAdapter(client=HttpClient(opener=fake_opener_factory(handler)), client_id="id", client_secret="secret")
    result = adapter.fetch("123456789012")
    assert result.status == "in_transit"


def test_ups_parse():
    payload = {
        "trackDetails": [
            {
                "shipmentProgressActivities": [
                    {"gmtDate": "12/15/2026", "gmtTime": "10:00:00", "activityScan": "Delivered", "milestoneName": {"name": "Delivered"}}
                ]
            }
        ]
    }
    result = parse_ups_payload(payload, "1Z12345E0205271688")
    assert result.status == "delivered"
    assert result.events[0].time == "2026-12-15 10:00:00"


def test_ups_fetch_flow(fake_opener_factory):
    def handler(request):
        if "www.ups.com/track?" in request.full_url:
            return ("<html></html>", {"set-cookie": "X-XSRF-TOKEN-ST=tok123; Path=/"})
        assert _header(request, "X-Xsrf-Token") == "tok123"
        return {
            "trackDetails": [
                {"shipmentProgressActivities": [{"gmtDate": "12/15/2026", "gmtTime": "09:00:00", "activityScan": "Out for delivery", "milestoneName": {"name": "Out for delivery"}}]}
            ]
        }

    adapter = UPSAdapter(client=HttpClient(opener=fake_opener_factory(handler)))
    result = adapter.fetch("1Z12345E0205271688")
    assert result.status == "out_for_delivery"


def test_usps_parse():
    payload = {
        "eventSummaries": [
            "Delivered, Front Door on December 15, 2026, 10:00 am",
            "In Transit to Next Facility on December 14, 2026, 9:00 am",
        ]
    }
    result = parse_usps_payload(payload, "1234567890123")
    assert result.status == "delivered"
    assert result.events[0].time == "2026-12-14 09:00:00"
    assert result.events[-1].time == "2026-12-15 10:00:00"


def test_http_timeout_becomes_provider_error():
    def opener(request, timeout=None):
        raise TimeoutError("timed out")

    client = HttpClient(opener=opener)
    with pytest.raises(ProviderError, match="network error"):
        client.request_json("GET", "https://example.com")


def test_usps_missing_credentials(monkeypatch):
    monkeypatch.delenv("USPS_CLIENT_ID", raising=False)
    monkeypatch.delenv("USPS_CLIENT_SECRET", raising=False)
    with pytest.raises(ProviderError, match="USPS_CLIENT_ID"):
        USPSAdapter().fetch("1234567890123")
