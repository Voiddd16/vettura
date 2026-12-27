#!/usr/bin/env python3
"""命令行入口：通用拉取工具实现在 `tools/fetch.py`，这里只做转发。"""
import runpy
from pathlib import Path

if __name__ == "__main__":
    runpy.run_path(str(Path(__file__).resolve().parent / "tools/fetch.py"), run_name="__main__")
