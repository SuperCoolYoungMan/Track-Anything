import pytest

from track_anything.carriers.cainiao import parse_cainiao_payload
from track_anything.carriers.coupangls import parse_coupangls_html
from track_anything.carriers.cvsnet import parse_cvsnet_html
from track_anything.carriers.daesin import DaesinAdapter, parse_daesin_html
from track_anything.carriers.epost_ems import parse_epost_ems_html
from track_anything.carriers.lotte_global import parse_lotte_global_payload
from track_anything.carriers.sagawa import parse_sagawa_html
from track_anything.carriers.tnt import parse_tnt_payload
from track_anything.carriers.upu_ems import parse_upu_ems_html
from track_anything.carriers.yamato import parse_yamato_html
from track_anything.http import HttpClient
from track_anything.models import ProviderError


def test_cvsnet_parse():
    html = (
        '<script>var trackingInfo = {"code":0,"carrierName":"CJ대한통운",'
        '"trackingDetails":[{"transCode":"91","transKind":"배송완료",'
        '"transTime":"2026-12-15 12:00","transWhere":"서울"}]};\n</script>'
    )
    result = parse_cvsnet_html(html, "1234567890")
    assert result.status == "delivered"
    assert result.carrier_name == "CJ대한통운"


def test_daesin_parse():
    html = """
    <html><body><div id="printarea">
      <table><tr><td>홍길동</td><td>010</td><td>김철수</td><td>010</td></tr></table>
      <table>
        <tr><th>취급점</th></tr>
        <tr><td>발송취급점</td><td>서울점</td><td>02-123</td><td>2026-12-15 09:00</td><td>2026-12-15 10:00</td><td>배송중</td></tr>
      </table>
    </div></body></html>
    """
    result = parse_daesin_html(html, "1234567890")
    assert result.events[0].status == "접수"
    assert result.status == "in_transit"
    assert len(result.events) == 2


def test_daesin_fetch_euc_kr(fake_opener_factory):
    html = (
        '<div id="printarea">'
        "<table><tr><td>홍길동</td><td>x</td><td>김철수</td><td>x</td></tr></table>"
        "<table><tr><th>h</th></tr>"
        "<tr><td>발송취급점</td><td>서울점</td><td>x</td><td>2026-12-15 09:00</td><td></td><td>배송중</td></tr>"
        "</table></div>"
    )

    def handler(request):
        assert "billno=1234567890" in request.data.decode("utf-8")
        return html.encode("euc-kr")

    adapter = DaesinAdapter(client=HttpClient(opener=fake_opener_factory(handler)))
    result = adapter.fetch("1234567890")
    assert result.events[0].location == "서울점"


def test_coupangls_parse():
    html = """
    <html><body><div class="tracking-detail"><table><tbody>
      <tr><td>2026-12-15 10:00</td><td>서울</td><td>배송완료</td></tr>
    </tbody></table></div></body></html>
    """
    result = parse_coupangls_html(html, "123456789012345")
    assert result.status == "delivered"


def test_epost_ems_parse():
    html = """
    <html><table class="detail_off"><tbody>
      <tr><td>2026-12-15 10:00</td><td>배달완료</td><td>Seoul</td><td>Delivered</td></tr>
    </tbody></table></html>
    """
    result = parse_epost_ems_html(html, "EE123456789KR")
    assert result.status == "delivered"
    assert result.events[0].detail == "Delivered"


def test_lotte_global_parse():
    payload = {
        "responseHeader": {"result": "success"},
        "trackingEvents": {
            "trackingEvents": [
                {"date": "2026-12-15", "time": "10:00:00", "description": "배달 완료"}
            ]
        },
    }
    result = parse_lotte_global_payload(payload, "1234567890")
    assert result.status == "delivered"


def test_yamato_parse():
    html = """
    <html><body><div class="parts-tracking-invoice-block">
      <div class="tracking-invoice-block-detail"><ol>
        <li><span class="date">2026/12/15 10:00</span><span class="item">配達完了</span><span class="name">東京</span></li>
      </ol></div>
    </div></body></html>
    """
    result = parse_yamato_html(html, "123456789012")
    assert result.status == "delivered"
    assert result.events[0].location == "東京"


def test_sagawa_parse():
    html = """
    <html><body><dd id="detail1">
      <table><tr><td>お問い合わせ日</td><td>2026年12月15日</td></tr></table>
      <table>
        <tr><th>状態</th><th>日時</th><th>場所</th></tr>
        <tr><td>輸送中</td><td>10:00</td><td>東京</td></tr>
      </table>
    </dd></body></html>
    """
    result = parse_sagawa_html(html, "123456789012")
    assert result.status == "in_transit"
    assert result.events[0].time == "2026-12-15 10:00"


def test_cainiao_parse():
    payload = {
        "module": [
            {
                "mailNoSource": "SOURCE",
                "detailList": [
                    {"timeStr": "2026-12-15 10:00:00", "actionCode": "GTMS_SIGNED", "desc": "Delivered"}
                ],
            }
        ]
    }
    result = parse_cainiao_payload(payload, "LP123456789CN")
    assert result.status == "delivered"


def test_tnt_parse():
    payload = {
        "tracker.output": {
            "consignment": [
                {
                    "events": [
                        {"date": "2026-12-15T10:00:00Z", "statusDescription": "Delivered", "location": {"city": "Seoul", "countryCode": "KR"}}
                    ]
                }
            ]
        }
    }
    result = parse_tnt_payload(payload, "123456789")
    assert result.status == "delivered"
    assert result.events[0].location == "Seoul, KR"


def test_upu_ems_parse():
    html = """
    <html><table><tbody>
      <tr><td>2026-12-15 10:00</td><td>Delivered</td><td>Seoul</td></tr>
    </tbody></table></html>
    """
    result = parse_upu_ems_html(html, "EE123456789KR")
    assert result.status == "delivered"


def test_upu_ems_not_found():
    html = '<html><table><tr><td class="no-results-found">No results found</td></tr></table></html>'
    with pytest.raises(ProviderError, match="No results"):
        parse_upu_ems_html(html, "EE123456789KR")
