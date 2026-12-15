"""Tiny HTML table extractor for carrier tracking pages (stdlib only)."""

from __future__ import annotations

from dataclasses import dataclass, field
from html.parser import HTMLParser


@dataclass
class Table:
    attrs: dict[str, str]
    rows: list[list[str]] = field(default_factory=list)


class _TableParser(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=True)
        self.tables: list[Table] = []
        self._stack: list[Table] = []
        self._row: list[str] | None = None
        self._cell_parts: list[str] | None = None
        self._cell_tag: str | None = None

    def handle_starttag(self, tag: str, attrs) -> None:
        if tag == "table":
            table = Table(attrs={str(k).lower(): str(v or "") for k, v in attrs})
            self.tables.append(table)
            self._stack.append(table)
        elif tag == "tr" and self._stack:
            self._row = []
            self._stack[-1].rows.append(self._row)
        elif tag in ("td", "th") and self._row is not None:
            self._cell_parts = []
            self._cell_tag = tag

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


def parse_tables(html: str) -> list[Table]:
    parser = _TableParser()
    parser.feed(html)
    return parser.tables


def find_table(tables: list[Table], table_id: str) -> Table | None:
    for table in tables:
        if table.attrs.get("id") == table_id:
            return table
    return None


def clean_status_prefix(status: str) -> str:
    if status.startswith("접수 소포 물품 사진"):
        return "접수"
    return status
