import json

import pytest

from track_anything import cli
from track_anything.providers.mock import MockProvider
from track_anything.service import TrackingService


def test_mock_track_auto_carrier():
    service = TrackingService(MockProvider())
    result = service.track("123-456")
    assert result.tracking_number == "123456"
    assert result.status == "in_transit"
    assert len(result.events) == 3
    assert result.carrier_id is not None and result.carrier_id.startswith("mock.")


def test_mock_detect_13_digits():
    service = TrackingService(MockProvider())
    carriers = service.recommend_carrier("1" * 13)
    assert carriers[0].id == "mock.epost"


def test_track_many():
    service = TrackingService(MockProvider())
    results = service.track_many(
        [{"tracking_number": "111"}, {"tracking_number": "222", "carrier": "mock.dhl"}]
    )
    assert len(results) == 2
    assert results[1].carrier_id == "mock.dhl"


def test_cli_mock_json(capsys):
    code = cli.main(["track", "123456789012", "--provider", "mock", "--json"])
    assert code == 0
    data = json.loads(capsys.readouterr().out)
    assert data["provider"] == "mock"
    assert data["status"] == "in_transit"


def test_cli_without_key_returns_2(capsys, monkeypatch):
    monkeypatch.delenv("SWEETTRACKER_API_KEY", raising=False)
    monkeypatch.delenv("TRACKINGMORE_API_KEY", raising=False)
    monkeypatch.delenv("TRACK_PROVIDER", raising=False)
    code = cli.main(["track", "123456789012"])
    assert code == 2
    assert "SWEETTRACKER_API_KEY" in capsys.readouterr().err
