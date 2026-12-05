#!/usr/bin/env python3
"""命令行入口：实现在 `tools/record_ai_lap.py`，这里只做转发。

分簇后命令保持不变：`python3 scripts/record_ai_lap.py ...`。
"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "tools/record_ai_lap.py"), run_name="__main__")
