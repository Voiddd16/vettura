#!/usr/bin/env python3
"""检查 `res://platform/<tag>/` 有没有被静态引用。

导出期裁剪（`addons/vettura_platform`）会把非本平台的目录整个 `skip()` 掉。
如果某个 `.tscn` 或 `preload()` 静态引用了那些文件，导出后就是悬空路径——
**运行时才炸**，导出期通常不报错。所以这条检查必须在提交前/CI 里跑。

规则：

- `.tscn` / `.tres` / `.scn` / `.res`：出现 `res://platform/` 即违规
  （场景与资源没有"动态加载"这回事）；
- `.gd`：`preload(...)` 或 `extends "res://platform/..."` 违规，
  `load(...)` 允许（那才是门面该用的方式）；
- 目录标签不认识时只告警：插件会把它在所有平台都裁掉，等于这个文件永远不进包。

用法：`python3 scripts/check_platform_refs.py`（退出码 0 = 通过）。
"""

from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
PREFIX = "res://platform/"

#: 会被导出器当"静态资源"处理的扩展名。
SCENE_SUFFIXES = {".tscn", ".tres", ".scn", ".res"}

#: 插件认的目录标签（与 `export_plugin.gd` 的 `derive_tags` 对齐）。
KNOWN_TAGS = {"android", "ios", "macos", "windows", "linux", "desktop", "common"}

#: 不扫描的目录：构建产物、外部素材、以及本插件自身。
SKIP_DIRS = {
    "build", "target", "android", "mods", "third_party", "addons",
    ".godot", ".cache", ".git", ".claude", ".agents", ".codegraph",
}

PRELOAD_RE = re.compile(r"""preload\s*\(\s*['"]""" + re.escape(PREFIX))
EXTENDS_RE = re.compile(r"""extends\s+['"]""" + re.escape(PREFIX))
ANY_REF_RE = re.compile(re.escape(PREFIX) + r"([^\"'\s\]]+)")


def iter_files() -> list[Path]:
    """项目里需要检查的文件（跳过构建产物与外部目录）。"""
    out: list[Path] = []
    for path in ROOT.rglob("*"):
        if not path.is_file():
            continue
        if any(part in SKIP_DIRS for part in path.relative_to(ROOT).parts[:-1]):
            continue
        if path.suffix in SCENE_SUFFIXES or path.suffix == ".gd":
            out.append(path)
    return sorted(out)


def check() -> tuple[list[str], list[str]]:
    """返回 (违规, 告警)。每条形如 `相对路径:行号 说明`。"""
    errors: list[str] = []
    warnings: list[str] = []
    for path in iter_files():
        rel = path.relative_to(ROOT).as_posix()
        try:
            text = path.read_text(encoding="utf-8")
        except UnicodeDecodeError:
            continue
        if PREFIX not in text:
            continue

        for number, line in enumerate(text.splitlines(), 1):
            if PREFIX not in line:
                continue
            if path.suffix in SCENE_SUFFIXES:
                errors.append(f"{rel}:{number} 场景/资源静态引用了 {PREFIX}（导出裁剪后会悬空）")
                continue
            if PRELOAD_RE.search(line) or EXTENDS_RE.search(line):
                errors.append(f"{rel}:{number} preload()/extends 静态引用了 {PREFIX}（改成 load()）")

        for match in ANY_REF_RE.finditer(text):
            tag = match.group(1).split("/", 1)[0].lower()
            if tag and tag not in KNOWN_TAGS:
                warnings.append(f"{rel} 引用未知平台目录 `{tag}`：插件会在所有平台裁掉它")
    return errors, warnings


def main() -> int:
    errors, warnings = check()
    for message in warnings:
        print(f"[platform-refs] 警告：{message}")
    if not errors:
        print("[platform-refs] 通过：没有静态引用 res://platform/")
        return 0
    for message in errors:
        print(f"[platform-refs] 失败：{message}", file=sys.stderr)
    print(f"[platform-refs] 共 {len(errors)} 处违规；"
          f"改成 load() 动态加载，或把文件挪出 res://platform/", file=sys.stderr)
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
