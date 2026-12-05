#!/usr/bin/env python3
"""命令行入口：实现在 `build/build.py`，这里只做转发。

分簇后命令保持不变：`python3 scripts/build.py ...`。
"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "build/build.py"), run_name="__main__")
