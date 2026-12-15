"""Small HTTP client built on the standard library, with cookies."""

from __future__ import annotations

import json
from dataclasses import dataclass
from http.cookiejar import CookieJar
from typing import Any, Callable
from urllib.error import HTTPError, URLError
from urllib.parse import urlencode
from urllib.request import HTTPCookieProcessor, Request, build_opener

from .models import ProviderError

Opener = Callable[..., Any]

_DEFAULT_HEADERS = {
    "User-Agent": (
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
        "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0 Safari/537.36"
    ),
    "Accept-Language": "ko-KR,ko;q=0.9,en;q=0.5",
}


def _error_detail(status: int, body: bytes) -> str:
    text = body.decode("utf-8", errors="replace").strip()
    try:
        payload = json.loads(text)
    except (json.JSONDecodeError, ValueError):
        return f"HTTP {status}: {text[:200]}"
    if isinstance(payload, dict):
        message = payload.get("message") or payload.get("Message") or payload.get("error")
        code = payload.get("code") or payload.get("Code")
        if code is not None and message:
            return f"HTTP {status} code={code}: {message}"
        if message:
            return f"HTTP {status}: {message}"
    return f"HTTP {status}: {text[:200]}"


@dataclass
class HttpResponse:
    status: int
    headers: dict[str, str]
    body: bytes

    @property
    def text(self) -> str:
        return self.body.decode("utf-8", errors="replace")


class HttpClient:
    """One client instance keeps cookies across requests."""

    def __init__(self, opener: Opener | None = None, timeout: float = 15.0) -> None:
        if opener is None:
            opener = build_opener(HTTPCookieProcessor(CookieJar())).open
        self._opener = opener
        self.timeout = timeout

    def request(
        self,
        method: str,
        url: str,
        *,
        headers: dict[str, str] | None = None,
        form: dict[str, str] | None = None,
        json_body: Any = None,
    ) -> HttpResponse:
        request_headers = dict(_DEFAULT_HEADERS)
        request_headers.update(headers or {})
        data: bytes | None = None
        if form is not None:
            data = urlencode(form).encode("utf-8")
            request_headers.setdefault("Content-Type", "application/x-www-form-urlencoded")
        if json_body is not None:
            data = json.dumps(json_body).encode("utf-8")
            request_headers.setdefault("Content-Type", "application/json")
        request = Request(url, data=data, headers=request_headers, method=method.upper())
        try:
            with self._opener(request, timeout=self.timeout) as response:
                body = response.read()
                status = getattr(response, "status", None)
                if status is None and hasattr(response, "getcode"):
                    status = response.getcode()
                raw_headers = getattr(response, "headers", {}) or {}
                items = raw_headers.items() if hasattr(raw_headers, "items") else []
                header_map = {str(k).lower(): str(v) for k, v in items}
        except HTTPError as exc:
            raise ProviderError(_error_detail(exc.code, exc.read())) from None
        except URLError as exc:
            raise ProviderError(f"network error: {exc.reason}") from None
        except (TimeoutError, OSError) as exc:
            raise ProviderError(f"network error: {exc}") from None
        return HttpResponse(status=int(status or 200), headers=header_map, body=body)

    def request_json(self, method: str, url: str, **kwargs: Any) -> Any:
        response = self.request(method, url, **kwargs)
        if not response.body:
            return None
        try:
            return json.loads(response.text)
        except (json.JSONDecodeError, ValueError) as exc:
            raise ProviderError(f"invalid JSON response: {exc}") from None

    def request_text(self, method: str, url: str, **kwargs: Any) -> str:
        return self.request(method, url, **kwargs).text
