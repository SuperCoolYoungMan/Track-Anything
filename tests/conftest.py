import json

import pytest


class FakeResponse:
    def __init__(self, body: bytes, headers=None) -> None:
        self._body = body
        self.status = 200
        self.headers = headers or {}

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        return False

    def read(self) -> bytes:
        return self._body


class FakeOpener:
    def __init__(self, handler):
        self.handler = handler
        self.requests = []

    def __call__(self, request, timeout=None):
        self.requests.append(request)
        payload = self.handler(request)
        headers = {}
        if isinstance(payload, tuple):
            payload, headers = payload
        if isinstance(payload, bytes):
            body = payload
        elif isinstance(payload, str):
            body = payload.encode("utf-8")
        else:
            body = json.dumps(payload, ensure_ascii=False).encode("utf-8")
        return FakeResponse(body, headers=headers)


@pytest.fixture
def fake_opener_factory():
    return FakeOpener
