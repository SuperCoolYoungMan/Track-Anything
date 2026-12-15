import pytest

from track_anything.carriers.cj import CJLogisticsAdapter, parse_cj_payload
from track_anything.carriers.epost import parse_epost_html
from track_anything.carriers.hanjin import HanjinAdapter, parse_hanjin_html
from track_anything.carriers.logen import parse_logen_html
from track_anything.carriers.lotte import LotteAdapter, parse_lotte_payload
from track_anything.http import HttpClient
from track_anything.models import ProviderError


def test_cj_parse_delivered():
    payload = {
        "parcelResultMap": {"resultList": [{"sendrNm": "x"}]},
        "parcelDetailResultMap": {
            "resultList": [
                {"dTime": "2026-12-15 09:00:00", "regBranNm": "서울허브", "crgSt": "21", "scanNm": "상품이동중"},
                {"dTime": "2026-12-15 12:00:00", "regBranNm": "경기광주오포", "crgSt": "91", "scanNm": "배달완료"},
            ]
        },
    }
    result = parse_cj_payload(payload, "1234567890")
    assert result.status == "delivered"
    assert result.events[-1].location == "경기광주오포"


def test_cj_fetch_flow(fake_opener_factory):
    def handler(request):
        if request.full_url.endswith("/ko/tool/parcel/tracking"):
            return '<html><input name="_csrf" value="csrf123"></html>'
        return {
            "parcelResultMap": {"resultList": [{"sendrNm": "x"}]},
            "parcelDetailResultMap": {
                "resultList": [
                    {"dTime": "2026-12-15 12:00:00", "regBranNm": "서울", "crgSt": "82", "scanNm": "배송출발"}
                ]
            },
        }

    opener = fake_opener_factory(handler)
    adapter = CJLogisticsAdapter(client=HttpClient(opener=opener))
    result = adapter.fetch("1234567890")
    assert result.status == "out_for_delivery"
    detail_url = opener.requests[1].full_url
    assert "paramInvcNo=1234567890" in detail_url
    assert "_csrf=csrf123" in detail_url


def test_epost_parse_html():
    html = """
    <html><table id="processTable"><tbody>
      <tr><td>2026-12-15</td><td>09:00</td><td>서울</td><td>접수</td></tr>
      <tr><td>2026-12-15</td><td>15:00</td><td>부산</td><td>배달완료</td></tr>
    </tbody></table></html>
    """
    result = parse_epost_html(html, "1" * 13)
    assert result.status == "delivered"
    assert result.events[0].time == "2026-12-15 09:00"
    assert len(result.events) == 2


def test_hanjin_parse_html():
    html = """
    <html>
      <table><tr><td>구분</td><td>홍길동</td><td>김철수</td></tr></table>
      <table>
        <tr><th>날짜</th><th>시간</th><th>처리장소</th><th>현재상태</th></tr>
        <tr><td>2026-12-15</td><td>10:00</td><td>서울</td><td>배송중</td></tr>
      </table>
    </html>
    """
    result = parse_hanjin_html(html, "123456789012")
    assert result.status == "in_transit"
    assert result.events[0].location == "서울"


def test_hanjin_fetch_posts_form(fake_opener_factory):
    def handler(request):
        assert request.get_method() == "POST"
        body = request.data.decode("utf-8")
        assert "wblnum=123456789012" in body
        assert "mCode=MN038" in body
        return (
            "<html><table><tr><td>x</td></tr></table>"
            "<table><tr><td>2026-12-15</td><td>10:00</td><td>서울</td><td>배송중</td></tr></table></html>"
        )

    adapter = HanjinAdapter(client=HttpClient(opener=fake_opener_factory(handler)))
    result = adapter.fetch("123456789012")
    assert result.events[0].status == "배송중"


def test_lotte_parse_and_checksum():
    payload = {
        "errorCd": "0",
        "tracking": [
            {
                "GODS_STAT_CD": "41",
                "GODS_STAT_NM": "배달완료",
                "SCAN_YMD": "20261215",
                "SCAN_TME": "120000",
                "BRNSHP_NM": "서울",
                "PTN_BRNSHP_NM": "배송",
                "STATUS": "완료",
            }
        ],
    }
    result = parse_lotte_payload(payload, "123456789013")
    assert result.status == "delivered"
    assert result.events[0].time == "2026-12-15 12:00:00"


def test_lotte_fetch(fake_opener_factory):
    def handler(request):
        assert "invNo=123456789013" in request.full_url
        return {
            "errorCd": "0",
            "tracking": [
                {"GODS_STAT_CD": "10", "GODS_STAT_NM": "집하", "SCAN_YMD": "20261215", "SCAN_TME": "090000", "BRNSHP_NM": "서울", "STATUS": "접수"}
            ],
        }

    adapter = LotteAdapter(client=HttpClient(opener=fake_opener_factory(handler)))
    result = adapter.fetch("123456789013")
    assert result.status == "picked_up"


def test_logen_parse_html():
    html = """
    <html><table class="data"><tbody>
      <tr><td>2026-12-15 10:00</td><td>서울</td><td>배송완료 사진확인</td><td>문 앞</td></tr>
    </tbody></table></html>
    """
    result = parse_logen_html(html, "1234567890")
    assert result.status == "delivered"
    assert result.events[0].detail == "문 앞"


def test_epost_empty_raises():
    with pytest.raises(ProviderError):
        parse_epost_html("<html><table id='processTable'><tbody></tbody></table></html>", "1" * 13)
