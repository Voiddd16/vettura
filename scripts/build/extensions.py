"""Vettura 扩展清单（唯一事实来源）。

仓库没有 cargo workspace：每个 crate 都是独立工程，扩展之间不互相依赖。
本文件被 `build.py` / `android.py` / `pack_fmod.py` 共用，避免库名散落各处。

- `EXTENSIONS`：会产出 `.gdextension` 的 5 个扩展（包名、目录、库名）；
- `LIB_CRATES`：纯 Rust 库与 Godot 胶水库（不产出扩展，供检查/测试）；
- `TOOL_CRATES`：格式排查 CLI。
"""

from __future__ import annotations

from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent

# (cargo 包名, 相对仓库根的目录, 产物库名)
EXTENSIONS: list[tuple[str, str, str]] = [
    ("vettura-ext-kn5", "ext/kn5", "vettura_ext_kn5"),
    ("vettura-ext-sim", "ext/sim", "vettura_ext_sim"),
    ("vettura-ext-audio", "ext/audio", "vettura_ext_audio"),
    ("vettura-ext-render", "ext/render", "vettura_ext_render"),
    ("vettura-ext-controls", "ext/controls", "vettura_ext_controls"),
]

LIB_CRATES: list[str] = [
    "kn5",
    "acdata",
    "physics",
    "track",
    "controls",
    "race-control",
    "race-weekend",
    "world",
    "assets",
    "audio",
    "render",
    "godot/common",
    "godot/kn5",
]

TOOL_CRATES: list[str] = [
    "tools/kn5-inspect",
    "tools/acd-inspect",
    "tools/render-inspect",
]

ALL_CRATES: list[str] = LIB_CRATES + [rel for _, rel, _ in EXTENSIONS] + TOOL_CRATES


def lib_filename(lib: str, platform: str) -> str:
    """cargo 产物文件名（`platform` 用 build.py 的 macos/windows/linux/android）。"""
    if platform == "windows":
        return f"{lib}.dll"
    if platform == "macos":
        return f"lib{lib}.dylib"
    return f"lib{lib}.so"


def manifest(rel: str) -> str:
    return str(ROOT / rel / "Cargo.toml")
