"""야마토운수 (Yamato) direct adapter (official tneko form POST)."""

from __future__ import annotations

from html.parser import HTMLParser

from ..http import HttpClient
from ..models import ProviderError, TrackEvent, TrackingResult
from .base import CarrierSpec, digits_exact

API_URL = "https://toi.kuronekoyamato.co.jp/cgi-bin/tneko"
_VOID = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"}


class _YamatoParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.saw_invoice = False
        self.error_texts: list[str] = []
        self.events: list[dict[str, str]] = []
        self._stack: list[tuple[str, set[str]]] = []
        self._captures: list[tuple[str, int, list[str]]] = []
        self._current: dict[str, str] | None = None

    def _classes(self) -> set[str]:
        merged: set[str] = set()
        for _, classes in self._stack:
            merged |= classes
        return merged

    def handle_startendtag(self, tag: str, attrs) -> None:
        return

    def handle_starttag(self, tag: str, attrs) -> None:
        attr = {str(k).lower(): str(v or "") for k, v in attrs}
        classes = set(attr.get("class", "").split())
        if tag not in _VOID:
            self._stack.append((tag, classes))
        depth = len(self._stack) - 1
        all_classes = self._classes()
        if "parts-tracking-invoice-block" in all_classes:
            self.saw_invoice = True
        if "parts-tracking-invoice-block" in all_classes and {"tracking-invoice-block-state", "is-urgent-red"} <= classes:
            self._captures.append(("error", depth, []))
            return
        if "parts-tracking-invoice-block" in all_classes and "tracking-invoice-block-detail" in all_classes:
            if tag == "li" and self._current is None:
                self._current = {"item": "", "date": "", "name": ""}
            elif self._current is not None:
                for field_name in ("item", "date", "name"):
                    if field_name in classes:
                        self._captures.append((field_name, depth, []))
                        break

    def handle_data(self, data: str) -> None:
        for _kind, _depth, parts in self._captures:
            parts.append(data)

    def _finalize_from(self, index: int) -> None:
        remaining = []
        for kind, depth, parts in self._captures:
            if depth >= index:
                text = " ".join("".join(parts).split())
                if kind == "error":
                    if text:
                        self.error_texts.append(text)
                elif self._current is not None:
                    self._current[kind] = text
            else:
                remaining.append((kind, depth, parts))
        self._captures = remaining

    def handle_endtag(self, tag: str) -> None:
        index = None
        for i in range(len(self._stack) - 1, -1, -1):
            if self._stack[i][0] == tag:
                index = i
                break
        if index is None:
            return
        self._finalize_from(index)
        if tag == "li" and self._current is not None:
            if any(self._current.values()):
                self.events.append(self._current)
            self._current = None
        del self._stack[index:]


SPEC = CarrierSpec(
    id="jp.yamato",
    name="야마토운수",
    country="JP",
    support="api",
    tracking_url_template=API_URL,
    international=True,
    validator=digits_exact(12),
)


def parse_yamato_html(html: str, tracking_number: str) -> TrackingResult:
    parser = _YamatoParser()
    parser.feed(html)
    if not parser.saw_invoice:
        raise ProviderError("야마토운수 조회 결과가 없습니다")
    if parser.error_texts:
        raise ProviderError(parser.error_texts[0])
    events: list[TrackEvent] = []
    for item in parser.events:
        status = item.get("item") or "unknown"
        location = item.get("name") or None
        events.append(
            TrackEvent(
                time=item.get("date") or None,
                status=status,
                location=location,
                detail=f"{location or ''} - {status}".strip(" -"),
            )
        )
    if not events:
        raise ProviderError("야마토운수 조회 결과가 없습니다")
    delivered = events[-1].normalized_status == "delivered"
    return TrackingResult(
        tracking_number=tracking_number,
        carrier_id=SPEC.id,
        carrier_name=SPEC.name,
        status="delivered" if delivered else events[-1].normalized_status,
        events=events,
        delivered=delivered,
        tracking_url=SPEC.url_for(tracking_number),
    )


class YamatoAdapter:
    def __init__(self, client: HttpClient | None = None) -> None:
        self.spec = SPEC
        self.client = client or HttpClient()

    def fetch(self, tracking_number: str) -> TrackingResult:
        html = self.client.request_text(
            "POST", API_URL, form={"category": "0", "number01": tracking_number}
        )
        return parse_yamato_html(html, tracking_number)
