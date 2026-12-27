#!/usr/bin/env python3
"""命令行入口：实现在 `tools/android_device_test.py`，这里只做转发。

用法：`python3 scripts/android_device_test.py --help`
"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "tools/android_device_test.py"), run_name="__main__")
