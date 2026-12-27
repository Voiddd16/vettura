#!/usr/bin/env python3
"""命令行入口：实现位于 scripts/audio/prepare_fmod_addon.py。"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "audio" / "prepare_fmod_addon.py"), run_name="__main__")
