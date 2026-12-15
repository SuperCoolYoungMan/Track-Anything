"""Tiny HTML table extractor for carrier tracking pages (stdlib only)."""

from __future__ import annotations

from dataclasses import dataclass, field
from html.parser import HTMLParser

_VOID_TAGS = {"area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"}


@dataclass
class Table:
    attrs: dict[str, str]
    rows: list[list[str]] = field(default_factory=list)
    ancestor_ids: frozenset[str] = frozenset()
    ancestor_classes: frozenset[str] = frozenset()


class _TableParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.tables: list[Table] = []
        self._stack: list[Table] = []
        self._elements: list[tuple[str, dict[str, str]]] = []
        self._row: list[str] | None = None
        self._cell_parts: list[str] | None = None
        self._cell_tag: str | None = None

    def handle_startendtag(self, tag: str, attrs) -> None:
        return

    def handle_starttag(self, tag: str, attrs) -> None:
        attr = {str(k).lower(): str(v or "") for k, v in attrs}
        if tag == "table":
            ancestor_ids = frozenset(a["id"] for _, a in self._elements if a.get("id"))
            ancestor_classes = frozenset(
                token for _, a in self._elements for token in a.get("class", "").split()
            )
            table = Table(attrs=attr, ancestor_ids=ancestor_ids, ancestor_classes=ancestor_classes)
            self.tables.append(table)
            self._stack.append(table)
        elif tag == "tr" and self._stack:
            self._row = []
            self._stack[-1].rows.append(self._row)
        elif tag in ("td", "th") and self._row is not None:
            self._cell_parts = []
            self._cell_tag = tag
        if tag not in _VOID_TAGS:
            self._elements.append((tag, attr))

    def handle_data(self, data: str) -> None:
        if self._cell_parts is not None:
            self._cell_parts.append(data)

    def handle_endtag(self, tag: str) -> None:
        if tag in ("td", "th") and self._cell_parts is not None:
            if tag == "td" and self._row is not None and self._cell_tag == "td":
                self._row.append(" ".join("".join(self._cell_parts).split()))
            self._cell_parts = None
            self._cell_tag = None
        elif tag == "tr":
            self._row = None
        elif tag == "table" and self._stack:
            self._stack.pop()
            self._row = None
            self._cell_parts = None
        for index in range(len(self._elements) - 1, -1, -1):
            if self._elements[index][0] == tag:
                del self._elements[index:]
                break


def parse_tables(html: str) -> list[Table]:
    parser = _TableParser()
    parser.feed(html)
    return parser.tables


def find_table(tables: list[Table], table_id: str) -> Table | None:
    for table in tables:
        if table.attrs.get("id") == table_id:
            return table
    return None


def find_table_by_class(tables: list[Table], class_name: str) -> Table | None:
    for table in tables:
        if class_name in table.attrs.get("class", "").split():
            return table
    return None


def tables_in_ancestor_id(tables: list[Table], element_id: str) -> list[Table]:
    return [t for t in tables if element_id in t.ancestor_ids or t.attrs.get("id") == element_id]


def tables_in_ancestor_class(tables: list[Table], class_name: str) -> list[Table]:
    return [t for t in tables if class_name in t.ancestor_classes]


def clean_status_prefix(status: str) -> str:
    if status.startswith("접수 소포 물품 사진"):
        return "접수"
    return status
