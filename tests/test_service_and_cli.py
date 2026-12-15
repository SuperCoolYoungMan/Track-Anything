import json

import pytest

from track_anything import cli
from track_anything.models import ProviderError
from track_anything.service import TrackingService


def test_detect_13_digits_prefers_epost():
    service = TrackingService()
    ids = [c.id for c in service.detect("1" * 13)]
    assert ids[0] == "kr.epost"
    assert "us.usps" in ids


def test_fedex_without_credentials_raises(monkeypatch):
    monkeypatch.delenv("FEDEX_CLIENT_ID", raising=False)
    monkeypatch.delenv("FEDEX_CLIENT_SECRET", raising=False)
    service = TrackingService()
    with pytest.raises(ProviderError, match="FEDEX_CLIENT_ID"):
        service.track("123456789012", carrier_id="us.fedex")


def test_cj_auto_track_with_fake_opener(fake_opener_factory):
    def handler(request):
        if request.full_url.endswith("/ko/tool/parcel/tracking"):
            return '<input name="_csrf" value="tok">'
        return {
            "parcelResultMap": {"resultList": [{"sendrNm": "x"}]},
            "parcelDetailResultMap": {
                "resultList": [
                    {"dTime": "2026-12-15 12:00:00", "regBranNm": "서울", "crgSt": "91", "scanNm": "배달완료"}
                ]
            },
        }

    service = TrackingService(opener=fake_opener_factory(handler))
    result = service.track("1234567890")
    assert result.carrier_id == "kr.cjlogistics"
    assert result.status == "delivered"


def test_cli_carriers_json(capsys):
    assert cli.main(["carriers", "--json"]) == 0
    data = json.loads(capsys.readouterr().out)
    by_id = {c["id"]: c for c in data}
    assert by_id["kr.cjlogistics"]["support"] == "api"
    assert by_id["de.dhl"]["support"] == "api"
    assert by_id["jp.yamato"]["support"] == "api"
    assert len(data) == 19


def test_cli_url(capsys):
    assert cli.main(["url", "123456789012", "--carrier", "us.fedex"]) == 0
    assert capsys.readouterr().out.strip().startswith("https://www.fedex.com/")


def test_cli_track_fedex_no_key_returns_2(capsys, monkeypatch):
    monkeypatch.delenv("FEDEX_CLIENT_ID", raising=False)
    monkeypatch.delenv("FEDEX_CLIENT_SECRET", raising=False)
    assert cli.main(["track", "123456789012", "--carrier", "fedex"]) == 2
    assert "FEDEX_CLIENT_ID" in capsys.readouterr().err
