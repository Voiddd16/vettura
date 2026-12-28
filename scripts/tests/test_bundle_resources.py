#!/usr/bin/env python3
"""内置资源分类回归：嵌套赛道保护、扫描顺序与异常隔离。"""

from __future__ import annotations

import sys
import tempfile
import unittest
import zipfile
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "build"))
import bundle_resources as bundled  # noqa: E402


class GarageClassificationTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def test_single_kn5_garage(self) -> None:
        garage = self.root / "garage_x"
        garage.mkdir()
        (garage / "garage_x.kn5").write_text("")
        self.assertTrue(bundled.is_garage_dir(garage))

    def test_wrapper_with_nested_track_is_not_garage(self) -> None:
        wrapper = self.root / "suzuka_wrapper"
        nested = wrapper / "assettocorsa/content/tracks/suzuka"
        nested.mkdir(parents=True)
        (wrapper / "preview.kn5").write_text("")
        (nested / "models.ini").write_text("")
        (nested / "suzuka.kn5").write_text("")
        self.assertTrue(bundled.is_track_dir(nested))
        self.assertFalse(bundled.is_garage_dir(wrapper))

    def test_no_root_kn5_skips_nested_scan(self) -> None:
        # 空目录没有根 KN5：不能先递归整棵子树才发现不是车库。
        empty = self.root / "source_dump"
        (empty / "deep").mkdir(parents=True)
        with mock.patch.object(
            bundled, "_has_nested_drivable_mod",
            side_effect=AssertionError("没有根 KN5 时不应扫描子树"),
        ):
            self.assertFalse(bundled.is_garage_dir(empty))

    def test_nested_scan_tolerates_permission_error(self) -> None:
        root = self.root / "pack"
        (root / "locked").mkdir(parents=True)
        real_track = bundled.is_track_dir

        def flaky_track(path: Path) -> bool:
            if path.name == "locked":
                raise PermissionError("denied")
            return real_track(path)

        with mock.patch.object(bundled, "is_track_dir", side_effect=flaky_track):
            self.assertFalse(bundled._has_nested_drivable_mod(root))


class ApkBundledEntryTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def _make_apk(self) -> tuple[Path, bytes]:
        apk = self.root / "test.apk"
        payload = b"PK-fake-payload-" * 100
        with zipfile.ZipFile(apk, "w") as archive:
            archive.writestr(zipfile.ZipInfo("assets/bundled_payload.zip"),
                             payload, compress_type=zipfile.ZIP_DEFLATED)
            archive.writestr("assets/bundled/audio/raw.bank", b"raw",
                             compress_type=zipfile.ZIP_DEFLATED)
            archive.writestr("assets/other.txt", b"keep")
        return apk, payload

    def test_auto_mode_stores_payload_and_drops_raw_bundled(self) -> None:
        apk, payload = self._make_apk()
        with mock.patch.object(bundled, "_align_and_sign") as sign:
            changed = bundled.store_in_apk(apk, compressed=True)
        self.assertGreater(changed, 0)
        sign.assert_called_once_with(apk)
        with zipfile.ZipFile(apk) as archive:
            infos = {info.filename: info for info in archive.infolist()}
            self.assertNotIn("assets/bundled/audio/raw.bank", infos)
            self.assertEqual(infos["assets/bundled_payload.zip"].compress_type,
                             zipfile.ZIP_STORED)
            self.assertEqual(archive.read("assets/bundled_payload.zip"), payload)
            self.assertEqual(archive.read("assets/other.txt"), b"keep")

    def test_none_mode_stores_raw_bundled(self) -> None:
        apk = self.root / "test_none.apk"
        with zipfile.ZipFile(apk, "w") as archive:
            archive.writestr("assets/bundled/audio/raw.bank", b"raw",
                             compress_type=zipfile.ZIP_DEFLATED)
        with mock.patch.object(bundled, "_align_and_sign") as sign:
            changed = bundled.store_in_apk(apk, compressed=False)
        self.assertEqual(changed, 1)
        sign.assert_called_once_with(apk)
        with zipfile.ZipFile(apk) as archive:
            info = archive.getinfo("assets/bundled/audio/raw.bank")
            self.assertEqual(info.compress_type, zipfile.ZIP_STORED)


if __name__ == "__main__":
    unittest.main()
