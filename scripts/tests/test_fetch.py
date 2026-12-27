#!/usr/bin/env python3
"""通用拉取工具回归：下载、校验、缓存/离线、重试、解压与进度降级。"""

from __future__ import annotations

import hashlib
import io
import sys
import tempfile
import threading
import unittest
import zipfile
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
import fetch  # noqa: E402


class _Handler(BaseHTTPRequestHandler):
    routes: dict[str, tuple[int, bytes]] = {}
    hits: dict[str, int] = {}

    def do_GET(self) -> None:  # noqa: N802
        type(self).hits[self.path] = type(self).hits.get(self.path, 0) + 1
        status, body = type(self).routes.get(self.path, (404, b"missing"))
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_args: object) -> None:
        pass


class FetchToolTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls) -> None:
        cls.server = ThreadingHTTPServer(("127.0.0.1", 0), _Handler)
        cls.thread = threading.Thread(target=cls.server.serve_forever, daemon=True)
        cls.thread.start()
        cls.base = f"http://127.0.0.1:{cls.server.server_address[1]}"

    @classmethod
    def tearDownClass(cls) -> None:
        cls.server.shutdown()
        cls.server.server_close()

    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        _Handler.routes.clear()
        _Handler.hits.clear()

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_fetch_caches_and_verifies(self) -> None:
        body = b"payload-" * 1000
        digest = hashlib.sha256(body).hexdigest()
        _Handler.routes["/pkg.bin"] = (200, body)
        cache = self.root / "cache"
        dest = self.root / "out/pkg.bin"
        first = fetch.fetch(self.base + "/pkg.bin", dest, sha256=digest, cache_dir=cache)
        self.assertFalse(first.from_cache)
        self.assertEqual(dest.read_bytes(), body)
        second = fetch.fetch(self.base + "/pkg.bin", self.root / "other.bin",
                             sha256=digest, cache_dir=cache, offline=True)
        self.assertTrue(second.from_cache)
        self.assertEqual(_Handler.hits["/pkg.bin"], 1)

    def test_checksum_mismatch_leaves_no_file(self) -> None:
        _Handler.routes["/bad.bin"] = (200, b"damaged")
        dest = self.root / "bad.bin"
        with self.assertRaisesRegex(fetch.FetchError, "SHA-256 不匹配"):
            fetch.fetch(self.base + "/bad.bin", dest, sha256="0" * 64,
                        cache_dir=self.root / "cache", retries=0)
        self.assertFalse(dest.exists())
        self.assertFalse(dest.with_name("bad.bin.part").exists())

    def test_not_found_and_offline_error(self) -> None:
        with self.assertRaises(fetch.NotFound):
            fetch.fetch(self.base + "/missing", self.root / "x",
                        cache_dir=self.root / "cache", retries=0)
        with self.assertRaisesRegex(fetch.FetchError, "离线模式"):
            fetch.fetch(self.base + "/x", self.root / "x", offline=True,
                        cache_dir=self.root / "cache")

    def test_zip_extract_strip_and_traversal(self) -> None:
        archive = self.root / "pkg.zip"
        with zipfile.ZipFile(archive, "w") as handle:
            handle.writestr("top/bin/run.sh", "#!/bin/sh\n")
            handle.writestr("top/data/config.txt", "ok")
        fetch.extract_archive(archive, self.root / "out", strip_components=1)
        self.assertEqual((self.root / "out/bin/run.sh").read_text(), "#!/bin/sh\n")
        self.assertTrue((self.root / "out/data/config.txt").is_file())
        evil = self.root / "evil.zip"
        with zipfile.ZipFile(evil, "w") as handle:
            handle.writestr("../escape.txt", "no")
        with self.assertRaisesRegex(fetch.FetchError, "越界路径"):
            fetch.extract_archive(evil, self.root / "evil")
        self.assertFalse((self.root / "escape.txt").exists())

    def test_progress_non_tty_logs_percent_lines(self) -> None:
        stream = io.StringIO()
        progress = fetch.Progress(100, label="test", stream=stream)
        for done in (30, 60, 100):
            progress.update(done)
        progress.finish(100)
        lines = stream.getvalue().splitlines()
        self.assertTrue(any(" 30%" in line and "[####" in line for line in lines))
        self.assertTrue(any("100%" in line for line in lines))

    def test_items_progress_and_url_redaction(self) -> None:
        stream = io.StringIO()
        progress = fetch.Progress(2, label="test", action="解压中", stream=stream, items=True)
        progress.update(1)
        progress.finish(2)
        self.assertIn("1/2 项", stream.getvalue())
        self.assertNotIn("KiB", stream.getvalue())
        self.assertEqual(
            fetch._redact_url("https://cdn.example/a.zip?Expires=1&Signature=secret"),
            "https://cdn.example/a.zip")


if __name__ == "__main__":
    unittest.main()
