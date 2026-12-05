"""构建信息戳：把 flavor / 版本 / commit / 构建时间写进 `game/build_info.json`。

为什么是 `.json` 而不是 `.cfg`：Godot 导出时会**丢弃**未被 `include_filter`
命中的 `.cfg` / `.txt`（实测过 `game/hud/build_manifest.cfg` 在导出的 PCK 里
直接消失），而 `.json` 会保留、内容变了还会重新导入。构建信息必须在导出包里
可读，所以只能走 `.json`。

为什么 `custom_features` 要在这里注入：`export_presets.cfg` 被 `.gitignore`
排除（每台机器的 SDK 路径不同），不能提交，所以 flavor 标记只能由构建脚本在
导出那一步临时改写、导完还原——和 `hud_build.export_filter()` 是同一个套路。
"""

from __future__ import annotations

import json
import re
import subprocess
from contextlib import contextmanager
from datetime import datetime
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
INFO_PATH = ROOT / "game" / "build_info.json"
PRESETS = ROOT / "export_presets.cfg"
# 改写 export_presets.cfg 前的原件备份：进程被 kill -9 时 `finally` 不执行，
# 下次启动靠这个文件把用户的预设还原回去。
PRESETS_BACKUP = ROOT / "export_presets.cfg.vettura-bak"

FLAVORS = ("dev", "release")

# `custom_features` 里给 dev 打一个标记，Rust / GDScript 两侧都用
# `OS.has_feature("dev")` 判定。release 不需要额外标记：`--export-release`
# 本身就会让 `OS.has_feature("release")` 为真。
FEATURE_BY_FLAVOR = {"dev": "dev", "release": ""}


def _git(*args: str) -> str:
    """跑一条 git 命令；失败（没装 git / 不在仓库 / 超时）一律返回空串。"""
    try:
        result = subprocess.run(["git", *args], cwd=ROOT, capture_output=True,
                                text=True, timeout=10)
    except Exception:
        return ""
    if result.returncode != 0:
        return ""
    return result.stdout.strip()


def project_version() -> str:
    """版本号的唯一真源是 `project.godot` 的 `config/version`。"""
    try:
        text = (ROOT / "project.godot").read_text(encoding="utf-8")
    except OSError:
        return "0.0.0"
    match = re.search(r'(?m)^config/version="([^"]*)"', text)
    return match.group(1) if match else "0.0.0"


def godot_version(godot: Path | None) -> str:
    """`godot --version` 输出形如 `4.7.2.stable.official.<hash>`，取前三段。"""
    if godot is None:
        return ""
    try:
        result = subprocess.run([str(godot), "--version"], capture_output=True,
                                text=True, timeout=15)
    except Exception:
        return ""
    raw = (result.stdout or result.stderr).strip().splitlines()
    if not raw:
        return ""
    return ".".join(raw[0].split(".")[:3])


def collect(flavor: str, godot: Path | None = None) -> dict[str, object]:
    """收集一份构建信息。任何一项拿不到都降级成占位值，绝不因为环境缺失而失败。"""
    if flavor not in FLAVORS:
        raise SystemExit(f"未知 flavor：{flavor}（可选：{'、'.join(FLAVORS)}）")
    return {
        "version": project_version(),
        "flavor": flavor,
        "commit": _git("rev-parse", "--short", "HEAD") or "unknown",
        "branch": _git("rev-parse", "--abbrev-ref", "HEAD") or "unknown",
        "built_at": datetime.now().isoformat(timespec="seconds"),
        "dirty": bool(_git("status", "--porcelain")),
        "godot": godot_version(godot),
    }


def stamp(flavor: str, godot: Path | None = None) -> dict[str, object]:
    """写 `game/build_info.json` 并返回内容（调用方用它打印一行摘要）。"""
    info = collect(flavor, godot)
    INFO_PATH.parent.mkdir(parents=True, exist_ok=True)
    INFO_PATH.write_text(
        json.dumps(info, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")
    return info


@contextmanager
def flavor_features(flavor: str):
    """临时把 `export_presets.cfg` 里每个预设的 `custom_features` 改成 flavor 标记。

    退出时（包括异常）逐字节还原原文——这个文件是用户本地的，不能被构建脚本
    改坏。文件不存在就什么都不做（还没配导出预设时也能跑 `--dry-run`）。
    """
    feature = FEATURE_BY_FLAVOR.get(flavor, "")
    if not PRESETS.exists():
        yield
        return
    # 上次被 kill -9 时 `finally` 没跑：先从备份还原，再继续。
    if PRESETS_BACKUP.exists():
        PRESETS.write_text(PRESETS_BACKUP.read_text(encoding="utf-8"), encoding="utf-8")
        PRESETS_BACKUP.unlink(missing_ok=True)
    original = PRESETS.read_text(encoding="utf-8")
    patched = re.sub(r'(?m)^custom_features=.*$',
                     f'custom_features="{feature}"', original)
    if patched == original:
        yield
        return
    PRESETS_BACKUP.write_text(original, encoding="utf-8")
    try:
        PRESETS.write_text(patched, encoding="utf-8")
        yield
    finally:
        PRESETS.write_text(original, encoding="utf-8")
        PRESETS_BACKUP.unlink(missing_ok=True)


def summary(info: dict[str, object]) -> str:
    """一行摘要，给 `build.py` 打印用。"""
    dirty = "+dirty" if info.get("dirty") else ""
    return (f"{info['flavor']} · v{info['version']} · "
            f"{info['commit']}{dirty} · {info['built_at']}")
