#!/usr/bin/env python3
"""addons/fmod 就绪戳检查回归（纯离线）。"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SCRIPT = ROOT / "scripts" / "audio" / "prepare_fmod_addon.py"


class PrepareCheckTests(unittest.TestCase):
    def setUp(self) -> None:
        self.tmp = tempfile.TemporaryDirectory()
        self.addon = Path(self.tmp.name) / "fmod"
        self.addon.mkdir()
        self.env = os.environ.copy()
        self.env["VETTURA_FMOD_ADDON_DIR"] = str(self.addon)

    def tearDown(self) -> None:
        self.tmp.cleanup()

    def _run(self, platform: str = "macos") -> subprocess.CompletedProcess[str]:
        return subprocess.run(
            [sys.executable, str(SCRIPT), "--check", "--platform", platform],
            env=self.env, text=True, encoding="utf-8", errors="replace",
            capture_output=True)

    def test_missing_stamp_fails_with_actionable_message(self) -> None:
        result = self._run()
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("prepare_fmod_addon.py", result.stdout + result.stderr)

    def test_matching_stamp_passes(self) -> None:
        stamp = {"fmod_version": "20316",
                 "plugin_commit": "9ed6926264610e0a3f7cab22347e84f489108277",
                 "platforms": ["macos"]}
        (self.addon / ".ready.json").write_text(json.dumps(stamp))
        result = self._run()
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_wrong_version_or_platform_fails(self) -> None:
        stamp = {"fmod_version": "20400",
                 "plugin_commit": "9ed6926264610e0a3f7cab22347e84f489108277",
                 "platforms": ["macos"]}
        (self.addon / ".ready.json").write_text(json.dumps(stamp))
        self.assertNotEqual(self._run().returncode, 0)
        stamp.update(fmod_version="20316", platforms=["linux"])
        (self.addon / ".ready.json").write_text(json.dumps(stamp))
        self.assertNotEqual(self._run().returncode, 0)

    def test_android_platform_check(self) -> None:
        stamp = {"fmod_version": "20316",
                 "plugin_commit": "9ed6926264610e0a3f7cab22347e84f489108277",
                 "platforms": ["android"]}
        (self.addon / ".ready.json").write_text(json.dumps(stamp))
        result = self._run("android")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        # 只准备了 Android 的制品不能让桌面平台误判为就绪。
        self.assertNotEqual(self._run("macos").returncode, 0)


if __name__ == "__main__":
    unittest.main()
