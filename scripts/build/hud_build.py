#!/usr/bin/env python3
"""HUD 构建选项：选择本次构建包含哪些 HUD 风格，并同步给运行期与导出。

    python3 scripts/build.py host --hud gt7        # 只带 GT7（默认，需本机素材）
    python3 scripts/build.py apk  --hud classic    # 只带经典 HUD（不含 GT7 素材）
    python3 scripts/build.py apk  --hud telemetry  # 只带遥测 HUD（零外部素材）
    python3 scripts/build.py apk  --hud all        # 全部风格
    python3 scripts/build.py apk  --hud all        # 两套都带，游戏内可切换

做三件事：

1. **校验**：请求的风格目录/脚本是否存在；GT7 还要求 `assets/` 下的字体、贴图、
   音效在位（这些受原 mod 许可证限制，不进 git）。
2. **盖章**：把 `styles` 与 `default` 写进 `game/hud/build_manifest.cfg`
   （gitignore），运行期 `HudManager` 只枚举这里声明的风格。
3. **导出过滤**：未选中的风格目录会被临时写进 `export_presets.cfg` 的
   `exclude_filter`，导出结束原样恢复——所以「不带 GT7」的 APK 里既没有代码
   也没有素材。
"""

from __future__ import annotations

import contextlib
from datetime import datetime
from pathlib import Path
from typing import Iterable

ROOT = Path(__file__).resolve().parent.parent.parent
MANIFEST = ROOT / "game" / "hud" / "build_manifest.cfg"
PRESETS = ROOT / "export_presets.cfg"

# 风格 id → 目录/必需文件。新增风格只改这里 + game/hud/hud_registry.gd。
STYLES: dict[str, dict] = {
    "gt7": {
        "dir": ROOT / "game" / "hud" / "styles" / "gt7",
        "script": "gt7_hud.gd",
        "assets": [
            "assets/fonts/ui-regular.ttf",
            "assets/fonts/timing.ttf",
            "assets/img/tach/background.png",
            "assets/img/mfd_background.png",
        ],
        # 素材已替换为自绘/OFL/合成，可随发行版分发；保留字段给未来受限风格。
        "license_note": "",
    },
    "telemetry": {
        "dir": ROOT / "game" / "hud" / "styles" / "telemetry",
        "script": "telemetry_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "broadcast": {
        "dir": ROOT / "game" / "hud" / "styles" / "broadcast",
        "script": "broadcast_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "retro": {
        "dir": ROOT / "game" / "hud" / "styles" / "retro",
        "script": "retro_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "endurance": {
        "dir": ROOT / "game" / "hud" / "styles" / "endurance",
        "script": "endurance_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "irdashies": {
        "dir": ROOT / "game" / "hud" / "styles" / "irdashies",
        "script": "irdashies_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "h2h": {
        "dir": ROOT / "game" / "hud" / "styles" / "h2h",
        "script": "h2h_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "blocks": {
        "dir": ROOT / "game" / "hud" / "styles" / "blocks",
        "script": "blocks_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "grandprix": {
        "dir": ROOT / "game" / "hud" / "styles" / "grandprix",
        "script": "grandprix_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "trackside": {
        "dir": ROOT / "game" / "hud" / "styles" / "trackside",
        "script": "trackside_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "racevision": {
        "dir": ROOT / "game" / "hud" / "styles" / "racevision",
        "script": "racevision_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "pitwall": {
        "dir": ROOT / "game" / "hud" / "styles" / "pitwall",
        "script": "pitwall_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "blade": {
        "dir": ROOT / "game" / "hud" / "styles" / "blade",
        "script": "blade_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "f1like": {
        "dir": ROOT / "game" / "hud" / "styles" / "f1like",
        "script": "f1like_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "racingline": {
        "dir": ROOT / "game" / "hud" / "styles" / "racingline",
        "script": "racingline_hud.gd",
        "assets": [],
        "license_note": "",
    },
    "classic": {
        "dir": ROOT / "game" / "hud" / "styles" / "classic",
        "script": "hud_classic.gd",
        "assets": [],
        "license_note": "",
    },
}

DEFAULT_ORDER = ["gt7", "telemetry", "broadcast", "retro", "endurance", "irdashies", "h2h", "blocks", "grandprix", "trackside", "racevision", "pitwall", "blade", "f1like", "racingline", "classic"]

# build.py 选中的风格（同一进程内给 android.py 用）；直接跑 android.py 时为 None。
_SELECTED: list[str] | None = None


def installed(style_id: str) -> bool:
    spec = STYLES[style_id]
    if not (spec["dir"] / spec["script"]).exists():
        return False
    return all((spec["dir"] / rel).exists() for rel in spec["assets"])


def missing_assets(style_id: str) -> list[str]:
    spec = STYLES[style_id]
    return [rel for rel in spec["assets"] if not (spec["dir"] / rel).exists()]


def resolve(request: str) -> list[str]:
    """把 --hud 的取值解析成实际风格列表。"""
    request = (request or "auto").strip().lower()
    if request in ("auto", ""):
        styles = [sid for sid in DEFAULT_ORDER if installed(sid)]
        return styles or ["classic"]
    if request == "all":
        return [sid for sid in DEFAULT_ORDER if installed(sid)] or ["classic"]
    if request not in STYLES:
        raise SystemExit(f"未知 HUD 风格：{request}（可选 {', '.join(STYLES)}/all）")
    if not installed(request):
        spec = STYLES[request]
        missing = missing_assets(request)
        hint = ""
        if missing:
            hint = (
                "\n  缺少素材：" + ", ".join(missing)
                + '\n  先拷回：SRC=mods/GT7.HUD.-.v1.3.1/assettocorsa/apps/lua/GT7HUD; '
                'cp -R "$SRC/fonts" "$SRC/img" "$SRC/sounds" '
                "game/hud/styles/gt7/assets/"
            )
        raise SystemExit(f"HUD 风格不可用：{request}{hint}")
    return [request]


def default_style(styles: list[str]) -> str:
    for sid in DEFAULT_ORDER:
        if sid in styles:
            return sid
    return styles[0]


def stamp(styles: list[str]) -> None:
    default = default_style(styles)
    MANIFEST.parent.mkdir(parents=True, exist_ok=True)
    MANIFEST.write_text(
        "[build]\n"
        f'styles="{",".join(styles)}"\n'
        f'default="{default}"\n'
        f'built="{datetime.now().isoformat(timespec="seconds")}"\n',
        encoding="utf-8",
    )
    print(f"  HUD: {', '.join(styles)}（默认 {default}）→ {MANIFEST.relative_to(ROOT)}")
    for sid in styles:
        note = STYLES[sid].get("license_note")
        if note:
            print(f"  注意：{sid} — {note}")


def read_manifest() -> list[str]:
    if not MANIFEST.exists():
        return []
    for line in MANIFEST.read_text(encoding="utf-8").splitlines():
        line = line.strip()
        if line.startswith("styles="):
            raw = line.split("=", 1)[1].strip().strip('"')
            return [part for part in raw.split(",") if part]
    return []


def set_selection(styles: list[str]) -> None:
    global _SELECTED
    _SELECTED = list(styles)


def selection() -> list[str]:
    if _SELECTED is not None:
        return _SELECTED
    manifest = read_manifest()
    if manifest:
        return manifest
    return resolve("auto")


def excluded_patterns(styles: Iterable[str]) -> list[str]:
    chosen = set(styles)
    return [f"game/hud/styles/{sid}/*" for sid in STYLES if sid not in chosen]


@contextlib.contextmanager
def export_filter(styles: Iterable[str] | None = None):
    """导出期间把未选中的风格加进每个 preset 的 exclude_filter，结束后恢复。"""
    patterns = excluded_patterns(styles if styles is not None else selection())
    if not patterns or not PRESETS.exists():
        yield
        return
    original = PRESETS.read_text(encoding="utf-8")
    patched = _append_excludes(original, patterns)
    if patched == original:
        yield
        return
    PRESETS.write_text(patched, encoding="utf-8")
    print(f"  导出排除：{', '.join(patterns)}")
    try:
        yield
    finally:
        PRESETS.write_text(original, encoding="utf-8")


def _append_excludes(text: str, patterns: list[str]) -> str:
    lines = text.splitlines()
    out = []
    for line in lines:
        if line.startswith("exclude_filter="):
            existing = line.split("=", 1)[1].strip().strip('"')
            items = [item.strip() for item in existing.split(",") if item.strip()]
            for pattern in patterns:
                if pattern not in items:
                    items.append(pattern)
            line = 'exclude_filter="' + ", ".join(items) + '"'
        out.append(line)
    return "\n".join(out) + ("\n" if text.endswith("\n") else "")


def prepare(request: str) -> list[str]:
    styles = resolve(request)
    stamp(styles)
    set_selection(styles)
    return styles
