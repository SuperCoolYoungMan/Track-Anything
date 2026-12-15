"""Direct carrier registry. No aggregator providers."""

from __future__ import annotations

from ..http import HttpClient
from ..models import Carrier, ProviderError
from .base import CarrierSpec, UrlOnlyAdapter, digits_in, digits_range, regex
from .cj import CJLogisticsAdapter
from .cj import SPEC as CJ_SPEC
from .epost import EpostAdapter
from .epost import SPEC as EPOST_SPEC
from .hanjin import HanjinAdapter
from .hanjin import SPEC as HANJIN_SPEC
from .logen import LogenAdapter
from .logen import SPEC as LOGEN_SPEC
from .lotte import LotteAdapter
from .lotte import SPEC as LOTTE_SPEC

_ADAPTERS = {
    CJ_SPEC.id: CJLogisticsAdapter,
    EPOST_SPEC.id: EpostAdapter,
    HANJIN_SPEC.id: HanjinAdapter,
    LOTTE_SPEC.id: LotteAdapter,
    LOGEN_SPEC.id: LogenAdapter,
}

_URL_SPECS = (
    CarrierSpec(
        id="de.dhl",
        name="DHL",
        country="DE",
        support="url",
        tracking_url_template="https://www.dhl.com/kr-ko/home/tracking/tracking-parcel.html?submit=1&tracking-id={tracking_number}",
        international=True,
        validator=digits_in(10, 11),
    ),
    CarrierSpec(
        id="us.fedex",
        name="FedEx",
        country="US",
        support="url",
        tracking_url_template="https://www.fedex.com/fedextrack/?trknbr={tracking_number}",
        international=True,
        validator=digits_in(12, 15, 20, 22),
    ),
    CarrierSpec(
        id="us.ups",
        name="UPS",
        country="US",
        support="url",
        tracking_url_template="https://www.ups.com/track?tracknum={tracking_number}",
        international=True,
        validator=regex(r"[1][Zz][0-9A-Za-z]{16}"),
    ),
    CarrierSpec(
        id="us.usps",
        name="USPS",
        country="US",
        support="url",
        tracking_url_template="https://tools.usps.com/go/TrackConfirmAction?tLabels={tracking_number}",
        international=True,
        validator=digits_in(13, 20, 22),
    ),
)

_PLANNED_SPECS = (
    CarrierSpec(id="kr.cvsnet", name="편의점택배", country="KR"),
    CarrierSpec(id="kr.daesin", name="대신택배", country="KR"),
    CarrierSpec(id="kr.coupangls", name="쿠팡로지스틱스", country="KR"),
    CarrierSpec(id="kr.epost.ems", name="우체국 EMS", country="KR", international=True),
    CarrierSpec(id="kr.lotte.global", name="롯데글로벌", country="KR", international=True),
    CarrierSpec(id="jp.yamato", name="야마토운수", country="JP", international=True),
    CarrierSpec(id="jp.sagawa", name="사가와 급편", country="JP", international=True),
    CarrierSpec(id="cn.cainiao.global", name="Cainiao", country="CN", international=True),
    CarrierSpec(id="nl.tnt", name="TNT", country="NL", international=True),
    CarrierSpec(id="un.upu.ems", name="UPU EMS", country=None, international=True),
)

SPECS: tuple[CarrierSpec, ...] = (
    CJ_SPEC,
    EPOST_SPEC,
    HANJIN_SPEC,
    LOTTE_SPEC,
    LOGEN_SPEC,
    *_URL_SPECS,
    *_PLANNED_SPECS,
)

_BY_ID = {spec.id: spec for spec in SPECS}

_ALIASES = {
    "cj": "kr.cjlogistics",
    "cj대한통운": "kr.cjlogistics",
    "대한통운": "kr.cjlogistics",
    "epost": "kr.epost",
    "우체국": "kr.epost",
    "우체국택배": "kr.epost",
    "hanjin": "kr.hanjin",
    "한진": "kr.hanjin",
    "lotte": "kr.lotte",
    "롯데": "kr.lotte",
    "롯데택배": "kr.lotte",
    "logen": "kr.logen",
    "로젠": "kr.logen",
    "로젠택배": "kr.logen",
    "dhl": "de.dhl",
    "fedex": "us.fedex",
    "ups": "us.ups",
    "usps": "us.usps",
}


def normalize_carrier_id(value: str) -> str:
    key = str(value).strip().lower()
    return _ALIASES.get(key, key)


def list_carriers() -> list[Carrier]:
    return [spec.to_carrier() for spec in SPECS]


def find_carrier(carrier_id: str) -> CarrierSpec:
    normalized = normalize_carrier_id(carrier_id)
    spec = _BY_ID.get(normalized)
    if spec is None:
        raise ProviderError(f"unknown carrier {carrier_id!r}; choices: {', '.join(sorted(_BY_ID))}")
    return spec


def detect_carriers(tracking_number: str) -> list[CarrierSpec]:
    return [spec for spec in SPECS if spec.matches(tracking_number)]


def get_adapter(spec: CarrierSpec, client: HttpClient | None = None):
    adapter_cls = _ADAPTERS.get(spec.id)
    if adapter_cls is not None:
        return adapter_cls(client)
    if spec.support == "url":
        return UrlOnlyAdapter(spec)
    raise ProviderError(f"carrier {spec.id} is planned but not implemented yet")
