#!/usr/bin/env python3
"""校验每个导出预设的 `exclude_filter` 是否覆盖了「非本平台目录」。

约定：`res://platform/<tag>/` 里放该平台专用文件，导出时只保留本平台那份。
裁剪**不是**靠导出插件做的——实测 `EditorExportPlugin._export_file` 在
`script_export_mode=2`（二进制 tokens，默认）下**看不到脚本**（`.gd` 被编译成
`.gdc` 后绕过钩子），所以脚本只能用预设的 `exclude_filter` 裁；而 `exclude_filter`
对场景/资源/嵌套目录同样生效，因此**统一用它**，不维护两套规则。

真正的 `export_presets.cfg` 不入库（每台机器的 SDK / 证书路径不同），所以规则写在
`export_presets.example.cfg` 里，本脚本优先生成"应有的样子"，再和本机真文件对比。

用法：`python3 scripts/check_platform_excludes.py`（退出码 0 = 通过）。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
REAL = ROOT / "export_presets.cfg"
EXAMPLE = ROOT / "export_presets.example.cfg"

#: `platform/` 下认的标签（与 `platform/README.md` 对齐）。
ALL_TAGS = ("android", "ios", "macos", "windows", "linux", "desktop")

#: 预设名 → 本平台应保留的标签。`common` 永远保留，不参与裁剪。
KEEP = {
    "Android": {"android"},
    "iOS": {"ios"},
    "Linux/X11": {"linux"},
    "macOS": {"macos"},
    "Windows Desktop": {"windows"},
}

#: 移动端不保留 `desktop`，桌面端保留（`desktop` = 非 mobile 的通用差异）。
MOBILE = {"Android", "iOS"}


def expected_excludes(name: str) -> list[str]:
    keep = set(KEEP.get(name, ()))
    if name not in MOBILE:
        keep.add("desktop")
    return [f"platform/{tag}/*" for tag in ALL_TAGS if tag not in keep]


def parse(path: Path) -> dict[str, list[str]]:
    """预设名 → exclude_filter 的条目列表。"""
    text = path.read_text(encoding="utf-8")
    blocks = re.split(r"(?m)^\[preset\.\d+\]\n", text)[1:]
    out: dict[str, list[str]] = {}
    for body in blocks:
        name_match = re.search(r'(?m)^name="([^"]+)"', body)
        if not name_match:
            continue
        name = name_match.group(1)
        filter_match = re.search(r'(?m)^exclude_filter="([^"]*)"', body)
        entries = [e.strip() for e in (filter_match.group(1) if filter_match else "").split(",")]
        out[name] = [e for e in entries if e]
    return out


def main() -> int:
    if not EXAMPLE.is_file():
        print("[platform-excludes] 找不到 export_presets.example.cfg", file=sys.stderr)
        return 1

    target = REAL if REAL.is_file() else EXAMPLE
    if not REAL.is_file():
        print(f"[platform-excludes] 注意：用 {EXAMPLE.name} 校验（本机没有 export_presets.cfg）")

    presets = parse(target)
    failures: list[str] = []
    for name, entries in presets.items():
        if name not in KEEP:
            continue
        missing = [p for p in expected_excludes(name) if p not in entries]
        if missing:
            failures.append(f"预设「{name}」缺少：{', '.join(missing)}")
        keep = set(KEEP[name])
        if name not in MOBILE:
            keep.add("desktop")
        excluded_tags = {p.split("/")[1] for p in entries if p.startswith("platform/")
                         and len(p.split("/")) > 2}
        leaked = sorted(excluded_tags & keep)
        if leaked:
            failures.append("预设「%s」把自己平台的目录排除了：%s" % (
                name, ", ".join(f"platform/{tag}/*" for tag in leaked)))

    unknown = [n for n in presets if n not in KEEP]
    for name in unknown:
        print(f"[platform-excludes] 警告：预设「{name}」不在映射表里，规则未知，请补 KEEP")

    if not failures:
        print(f"[platform-excludes] 通过：{len(presets)} 个预设的平台裁剪规则齐全")
        return 0
    for message in failures:
        print(f"[platform-excludes] 失败：{message}", file=sys.stderr)
    print("[platform-excludes] 修 export_presets.example.cfg 后，把本机 export_presets.cfg "
          "重新 `cp` 一次", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
