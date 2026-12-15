"""Small JSON HTTP client built on the standard library."""

from __future__ import annotations

import json
from typing import Any, Callable
from urllib.error import HTTPError, URLError
from urllib.request import Request, urlopen

from .models import ProviderError

Opener = Callable[..., Any]


def _default_opener(request: Request, timeout: float | None = None) -> Any:
    return urlopen(request, timeout=timeout)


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


class JsonHttpClient:
    def __init__(self, opener: Opener | None = None, timeout: float = 15.0) -> None:
        self._opener = opener or _default_opener
        self.timeout = timeout

    def request_json(
        self,
        method: str,
        url: str,
        *,
        headers: dict[str, str] | None = None,
        json_body: Any = None,
    ) -> Any:
        request_headers = dict(headers or {})
        data: bytes | None = None
        if json_body is not None:
            data = json.dumps(json_body).encode("utf-8")
            request_headers.setdefault("Content-Type", "application/json")
        request = Request(url, data=data, headers=request_headers, method=method.upper())
        try:
            with self._opener(request, timeout=self.timeout) as response:
                body = response.read()
        except HTTPError as exc:
            raise ProviderError(_error_detail(exc.code, exc.read())) from None
        except URLError as exc:
            raise ProviderError(f"network error: {exc.reason}") from None
        if not body:
            return None
        try:
            return json.loads(body.decode("utf-8"))
        except (UnicodeDecodeError, json.JSONDecodeError, ValueError) as exc:
            raise ProviderError(f"invalid JSON response: {exc}") from None
