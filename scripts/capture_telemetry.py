#!/usr/bin/env python3
"""命令行入口：实现在 `tools/capture_telemetry.py`，这里只做转发。

分簇后命令保持不变：`python3 scripts/capture_telemetry.py ...`。
"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "tools/capture_telemetry.py"), run_name="__main__")
