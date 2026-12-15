"""Direct carrier registry. No aggregator providers."""

from __future__ import annotations

from ..http import HttpClient
from ..models import Carrier, ProviderError
from .cainiao import CainiaoAdapter
from .cainiao import SPEC as CAINIAO_SPEC
from .base import CarrierSpec, UrlOnlyAdapter
from .cj import CJLogisticsAdapter
from .cj import SPEC as CJ_SPEC
from .coupangls import CoupangLSAdapter
from .coupangls import SPEC as COUPANG_SPEC
from .cvsnet import CVSnetAdapter
from .cvsnet import SPEC as CVSNET_SPEC
from .daesin import DaesinAdapter
from .daesin import SPEC as DAESIN_SPEC
from .dhl import DHLAdapter
from .dhl import SPEC as DHL_SPEC
from .epost import EpostAdapter
from .epost import SPEC as EPOST_SPEC
from .epost_ems import EpostEmsAdapter
from .epost_ems import SPEC as EPOST_EMS_SPEC
from .fedex import FedExAdapter
from .fedex import SPEC as FEDEX_SPEC
from .hanjin import HanjinAdapter
from .hanjin import SPEC as HANJIN_SPEC
from .logen import LogenAdapter
from .logen import SPEC as LOGEN_SPEC
from .lotte import LotteAdapter
from .lotte import SPEC as LOTTE_SPEC
from .lotte_global import LotteGlobalAdapter
from .lotte_global import SPEC as LOTTE_GLOBAL_SPEC
from .sagawa import SagawaAdapter
from .sagawa import SPEC as SAGAWA_SPEC
from .tnt import TNTAdapter
from .tnt import SPEC as TNT_SPEC
from .upu_ems import SPEC as UPU_EMS_SPEC
from .upu_ems import UpuEmsAdapter
from .ups import SPEC as UPS_SPEC
from .ups import UPSAdapter
from .usps import SPEC as USPS_SPEC
from .usps import USPSAdapter
from .yamato import SPEC as YAMATO_SPEC
from .yamato import YamatoAdapter

_ADAPTERS = {
    CJ_SPEC.id: CJLogisticsAdapter,
    EPOST_SPEC.id: EpostAdapter,
    HANJIN_SPEC.id: HanjinAdapter,
    LOTTE_SPEC.id: LotteAdapter,
    LOGEN_SPEC.id: LogenAdapter,
    CVSNET_SPEC.id: CVSnetAdapter,
    DAESIN_SPEC.id: DaesinAdapter,
    COUPANG_SPEC.id: CoupangLSAdapter,
    EPOST_EMS_SPEC.id: EpostEmsAdapter,
    LOTTE_GLOBAL_SPEC.id: LotteGlobalAdapter,
    DHL_SPEC.id: DHLAdapter,
    FEDEX_SPEC.id: FedExAdapter,
    UPS_SPEC.id: UPSAdapter,
    USPS_SPEC.id: USPSAdapter,
    YAMATO_SPEC.id: YamatoAdapter,
    SAGAWA_SPEC.id: SagawaAdapter,
    CAINIAO_SPEC.id: CainiaoAdapter,
    TNT_SPEC.id: TNTAdapter,
    UPU_EMS_SPEC.id: UpuEmsAdapter,
}

SPECS: tuple[CarrierSpec, ...] = (
    CJ_SPEC,
    EPOST_SPEC,
    HANJIN_SPEC,
    LOTTE_SPEC,
    LOGEN_SPEC,
    CVSNET_SPEC,
    DAESIN_SPEC,
    COUPANG_SPEC,
    EPOST_EMS_SPEC,
    LOTTE_GLOBAL_SPEC,
    DHL_SPEC,
    FEDEX_SPEC,
    UPS_SPEC,
    USPS_SPEC,
    YAMATO_SPEC,
    SAGAWA_SPEC,
    CAINIAO_SPEC,
    TNT_SPEC,
    UPU_EMS_SPEC,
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
    "cvsnet": "kr.cvsnet",
    "gs25": "kr.cvsnet",
    "편의점택배": "kr.cvsnet",
    "daesin": "kr.daesin",
    "대신": "kr.daesin",
    "대신택배": "kr.daesin",
    "coupangls": "kr.coupangls",
    "coupang": "kr.coupangls",
    "쿠팡": "kr.coupangls",
    "쿠팡로지스틱스": "kr.coupangls",
    "ems": "kr.epost.ems",
    "우체국ems": "kr.epost.ems",
    "lotteglobal": "kr.lotte.global",
    "롯데글로벌": "kr.lotte.global",
    "dhl": "de.dhl",
    "fedex": "us.fedex",
    "ups": "us.ups",
    "usps": "us.usps",
    "yamato": "jp.yamato",
    "야마토": "jp.yamato",
    "야마토운수": "jp.yamato",
    "sagawa": "jp.sagawa",
    "사가와": "jp.sagawa",
    "cainiao": "cn.cainiao.global",
    "차이냐오": "cn.cainiao.global",
    "tnt": "nl.tnt",
    "upu": "un.upu.ems",
    "upuems": "un.upu.ems",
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
