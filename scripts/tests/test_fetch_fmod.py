#!/usr/bin/env python3
"""官方 FMOD SDK 拉取适配器回归（本地模拟 fmod.com 响应，不访问外网）。"""

from __future__ import annotations

import io
import sys
import tarfile
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "audio"))
import fetch_fmod  # noqa: E402


def _fake_sdk(version: str) -> bytes:
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        root = f"fmodstudioapi{version}linux"
        header = b"#define FMOD_VERSION 0x00020316\n"
        for name, data in (
            (f"{root}/api/core/inc/fmod_common.h", header),
            (f"{root}/api/core/lib/x86_64/libfmod.so", b"official-libfmod"),
            (f"{root}/api/studio/lib/x86_64/libfmodstudio.so", b"official-libfmodstudio"),
        ):
            info = tarfile.TarInfo(name)
            info.size = len(data)
            tar.addfile(info, io.BytesIO(data))
    return buffer.getvalue()


class _FmodApi(BaseHTTPRequestHandler):
    archive = b""
    hits: dict[str, int] = {}

    def do_GET(self) -> None:  # noqa: N802
        type(self).hits[self.path] = type(self).hits.get(self.path, 0) + 1
        if self.path == "/api-get-download-link?ok":
            payload = f'{{"url":"http://127.0.0.1:{self.server.server_port}/sdk.tar.gz"}}'
            body = payload.encode()
            self.send_response(200)
        elif self.path == "/sdk.tar.gz":
            body = type(self).archive
            self.send_response(200)
        else:
            body = b'{"error":"Unauthorized"}'
            self.send_response(401)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_args: object) -> None:
        pass


class FmodOfficialTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), _FmodApi)
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()
        self.old_download = fetch_fmod.API_DOWNLOAD
        fetch_fmod.API_DOWNLOAD = f"http://127.0.0.1:{self.server.server_port}/api-get-download-link"
        _FmodApi.archive = _fake_sdk(fetch_fmod.DEFAULT_VERSION)
        _FmodApi.hits.clear()

    def tearDown(self) -> None:
        fetch_fmod.API_DOWNLOAD = self.old_download
        self.server.shutdown()
        self.server.server_close()
        self.tmp.cleanup()

    def test_official_sdk_download_extract_and_version(self) -> None:
        # official_download_url 会拼真实查询参数；测试里直接给它一个受控入口。
        original = fetch_fmod.official_download_url
        fetch_fmod.official_download_url = lambda *_a: (
            f"http://127.0.0.1:{self.server.server_port}/sdk.tar.gz")
        try:
            api = fetch_fmod.fetch_platform(
                "linux", fetch_fmod.DEFAULT_VERSION, self.root / "cache",
                token="test-token", user="test-user")
        finally:
            fetch_fmod.official_download_url = original
        self.assertEqual((api / "core/inc/fmod_common.h").is_file(), True)
        self.assertEqual((api / "core/lib/x86_64/libfmod.so").read_bytes(), b"official-libfmod")
        # 再次运行使用官方归档缓存，不重复下载。
        fetch_fmod.official_download_url = lambda *_a: (_ for _ in ()).throw(
            AssertionError("缓存命中不应再请求下载链接"))
        try:
            fetch_fmod.fetch_platform(
                "linux", fetch_fmod.DEFAULT_VERSION, self.root / "cache",
                token="unused", user="unused")
        finally:
            fetch_fmod.official_download_url = original
        self.assertEqual(_FmodApi.hits["/sdk.tar.gz"], 1)

    def test_unauthorized_is_explicit(self) -> None:
        with self.assertRaisesRegex(fetch_fmod.FetchError, "401 Unauthorized"):
            fetch_fmod.official_download_url("bad-token", "u", "linux", "20316")


if __name__ == "__main__":
    unittest.main()
