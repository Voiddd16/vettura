#!/usr/bin/env python3
"""管理 `bundled/`（编译时内置资源）：目录按类别放，导出时可选压缩或不压缩。

两种模式：

- `--bundle-compress auto`（默认）：把 `bundled/` 压成 `bundled/_payload.zip`，
  EditorExportPlugin 把原始目录跳过、只把 zip 作为 `res://bundled_payload.zip`
  塞进导出包；运行时 `game/bundled_resources.gd` 自动解压到 `user://mods/bundled/`。
- `--bundle-compress none`：原始文件按 `include_filter="bundled/*"` 进包，
  插件按平台裁剪（desktop_only / mobile_only），导出后把 APK 里的条目改成
  `ZIP_STORED`；运行时只做原样拷贝（不解压）。

    python3 scripts/bundle_resources.py --garage mods/ltk_csr_garage
    python3 scripts/bundle_resources.py --garage ltk_csr_garage --bundle-compress none
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import zipfile
from contextlib import contextmanager
from dataclasses import dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "audio"))
ROOT = Path(__file__).resolve().parent.parent.parent
BUNDLE_DIR = ROOT / "bundled"
BUILD_ID_NAME = "build_id.txt"
DEFAULT_GARAGE_NAME = "default_garage.txt"
EXPORT_CONFIG_NAME = "export_config.json"
PAYLOAD_NAME = "_payload.zip"
CATEGORIES = ("garage", "cars", "tracks", "graphics", "audio", "config")
INCLUDE_PATTERN = "bundled/*"
COMPRESS_MODES = ("auto", "none")


@dataclass(frozen=True)
class Selection:
    """`--garage/--car/--track` 的一个值。"""

    category: str
    raw: str

    @property
    def label(self) -> str:
        return f"{self.category}:{self.raw}"


def plan(garage: str | None, cars: list[str] | None,
         tracks: list[str] | None) -> list[Selection]:
    items: list[Selection] = []
    if garage:
        items.append(Selection("garage", garage))
    else:
        # 没显式给 --garage 时自动挑一个：先把「缺省就带车库」变成默认行为，
        # 否则每台机器/每次构建都要手写一遍 `--garage mods/ltk_csr_garage`。
        # 找不到就返回 None（CI 上既没有 bundled/ 也没有 mods/，此时不打包）。
        discovered = auto_garage()
        if discovered:
            items.append(Selection("garage", discovered))
    items += [Selection("cars", item) for item in (cars or [])]
    items += [Selection("tracks", item) for item in (tracks or [])]
    return items


def is_car_dir(path: Path) -> bool:
    """是不是**车**模目录（有 `data.acd` 或 `data/car.ini`）。

    与 `game/garage_mod.gd` 的 `visual_plan()` 用同一判定：车的目录不能当展厅，
    否则玩家会把车当展台选进来。
    """
    return ((path / "data.acd").is_file()
            or (path / "data" / "car.ini").is_file())


def is_track_dir(path: Path) -> bool:
    """是不是**赛道**模组（有 `models.ini` 或 `models_*.ini`）。

    与 `game/mod_library.gd` 的分类一致：赛道不是展厅，缺省自动挑车库时必须跳过，
    否则会把未经验证的赛道模组当成默认车库打进包/摆车。
    """
    return any(
        entry.is_file() and entry.name.lower().startswith("models")
        and entry.name.lower().endswith(".ini")
        for entry in _safe_entries(path)
    )


def _safe_entries(path: Path) -> list[Path]:
    """目录项列表；权限不足或目录已消失时返回空，不中断整个打包流程。"""
    try:
        return list(path.iterdir())
    except OSError:
        return []


def is_garage_dir(path: Path) -> bool:
    """缺省展厅候选：不是车、不是赛道，且目录根有 `.kn5`（单模型车库）。

    与 `game/mod_library.gd::_classify` 一致：外层包装目录可能带一张预览/备用
    `.kn5`，真正可驾驶的赛道在更深的子目录里。子树里存在车辆/赛道元信息时
    不能把外层当车库，否则自动打包会把整条赛道打进 `garage/`。
    """
    if is_car_dir(path) or is_track_dir(path):
        return False
    # 先做最便宜的根目录 KN5 判断，再决定是否递归扫描子树：没有根 KN5 的
    # 大目录（源码、压缩包解压目录）不应先付出整棵树的遍历成本。
    if not any(entry.is_file() and entry.name.lower().endswith(".kn5")
               for entry in _safe_entries(path)):
        return False
    return not _has_nested_drivable_mod(path)


def _has_nested_drivable_mod(root: Path, depth: int = 0) -> bool:
    """子树里是否有车辆或赛道 mod 根（只查元信息，不加载模型）。"""
    if depth >= 12:
        return False
    skip = {"skins", "textures", "texture", "sfx", "sound", "sounds",
            "ui", "data", "extension", "config", "animations", "driver", "maps"}
    children = [entry for entry in _safe_entries(root)
                if entry.is_dir() and not entry.name.startswith(".")
                and not entry.name.startswith("__")
                and entry.name.lower() not in skip]
    for child in children:
        try:
            if is_track_dir(child):
                return True
            if is_car_dir(child) and any(
                    entry.is_file() and entry.name.lower().endswith(".kn5")
                    for entry in _safe_entries(child)):
                return True
        except OSError:
            continue
        if _has_nested_drivable_mod(child, depth + 1):
            return True
    return False


def auto_garage() -> str | None:
    """缺省展厅：以 `bundled/default_garage.txt` 为准，没有才去猜。

    三级来源，越靠前越权威：

    1. **`default_garage.txt` 已声明** → 就是它。这是构建脚本上一轮写下的默认
       展厅，也是运行时 `BundledResources` 读的那份。**不按目录排序重挑**，
       否则同一份 checkout 的默认展厅会随机漂。
    2. `bundled/garage/` 下第一个目录。
    3. `mods/` 下第一个**车库**目录（按名字排序，保证可复现；跳过车模与赛道）。

    找不到返回 `None`（CI 上既没 `bundled/` 也没 `mods/`，或本地只有车/赛道）——
    此时不打包默认车库，运行时大厅让车辆浮空展示，而不是拿赛道顶替。
    """
    garage_root = BUNDLE_DIR / "garage"

    # 1) 已声明的默认展厅。
    declared = BUNDLE_DIR / DEFAULT_GARAGE_NAME
    if declared.is_file():
        relative = declared.read_text(encoding="utf-8").strip()
        target = BUNDLE_DIR / relative
        if relative and target.is_dir():
            try:
                return target.relative_to(garage_root).as_posix()
            except ValueError:
                return str(target.resolve())

    # 2) bundled/garage/ 里现成的。
    if garage_root.is_dir():
        for candidate in sorted(garage_root.iterdir()):
            if candidate.is_dir() and not candidate.name.startswith("."):
                return candidate.name

    # 3) mods/ 里的车库目录（跳过车辆与赛道）。
    mods_root = ROOT / "mods"
    if mods_root.is_dir():
        for candidate in sorted(mods_root.iterdir()):
            if (candidate.is_dir() and not candidate.name.startswith(".")
                    and is_garage_dir(candidate)):
                return candidate.relative_to(ROOT).as_posix()
    return None



def describe(selections: list[Selection]) -> str:
    if not selections:
        return "bundled/ 现有资源（全类别）"
    return "、".join(item.label for item in selections)


def ensure_tree() -> None:
    for name in CATEGORIES:
        (BUNDLE_DIR / name).mkdir(parents=True, exist_ok=True)


def _unique_dir(parent: Path, name: str) -> Path:
    candidate = parent / name
    index = 2
    while candidate.exists():
        candidate = parent / f"{name}-{index}"
        index += 1
    return candidate


def _resolve(selection: Selection) -> Path | None:
    """把参数解析成 `bundled/<类别>/` 下的现有目录；必要时从外部拷进来。"""
    raw = Path(selection.raw).expanduser()
    if raw.is_absolute():
        source = raw.resolve()
    else:
        inside = BUNDLE_DIR / selection.category / selection.raw
        source = inside.resolve() if inside.is_dir() else (ROOT / raw).resolve()
    if not source.is_dir():
        raise SystemExit(f"[bundle] 目录不存在：{source}")
    target_dir = BUNDLE_DIR / selection.category
    if source == target_dir.resolve() or target_dir.resolve() in source.parents:
        return source
    # 同名再打一次 = 刷新：`_unique_dir` 会建出 `daytona_2017-2`，让游戏里出现
    # 两份同名赛道，也让 `bundled/` 越打越大。
    existing = target_dir / source.name
    if existing.exists():
        shutil.rmtree(existing)
        print(f"[bundle] {selection.category:<8} {source.name} 复打，替换已有副本")
    target = _unique_dir(target_dir, source.name)
    size = sum(path.stat().st_size for path in source.rglob("*") if path.is_file())
    print(f"[bundle] {selection.category:<8} {source.name} ← {source}（{size / 1e6:.1f} MB）")
    shutil.copytree(source, target)
    return target


# 系统目录元数据不是资源：会让 build_id 随 Finder 变动，并在 `user://mods/` 里
# 多出无用文件。
JUNK_NAMES = frozenset({".DS_Store", "Thumbs.db", "desktop.ini", ".gitkeep"})
# Godot 编辑器给 `bundled/` 里的文件生成的侧车文件（`*.uid` / `*.import`）。
# 侧车文件不是 mod 内容；`RIM.dds.uid` 会干扰涂装贴图的"去扩展名"匹配
# （见 `godot/kn5/src/cache.rs::Livery::scan`），必须挡在包外。
JUNK_SUFFIXES = (".uid", ".import")


def _is_junk(path: Path) -> bool:
    """是否要跳过：系统元数据 + macOS 的 `._*` 资源分支 + Godot 侧车文件。"""
    return (path.name in JUNK_NAMES or path.name.startswith("._")
            or path.name.endswith(JUNK_SUFFIXES))


def resource_files() -> list[Path]:
    """真正算资源的文件：类别目录 + 默认车库声明，不含生成物、说明与系统垃圾。"""
    files = [path for category in CATEGORIES
             for path in (BUNDLE_DIR / category).rglob("*")
             if path.is_file() and not _is_junk(path)]
    default_file = BUNDLE_DIR / DEFAULT_GARAGE_NAME
    if default_file.is_file():
        files.append(default_file)
    return files


def _fingerprint(files: list[Path]) -> str:
    digest = hashlib.sha1()
    for path in sorted(files):
        stat = path.stat()
        digest.update(path.relative_to(BUNDLE_DIR).as_posix().encode("utf-8"))
        digest.update(f"\0{stat.st_size}\0{stat.st_mtime_ns}\n".encode("utf-8"))
    return digest.hexdigest()


def prepare(selections: list[Selection], compress: str = "auto") -> Path | None:
    """把选择落进 `bundled/`、写指纹与导出配置，按模式生成 payload，返回目录。"""
    if compress not in COMPRESS_MODES:
        raise SystemExit(f"[bundle] 未知压缩模式：{compress}（可选 {COMPRESS_MODES}）")
    ensure_tree()
    garage_rel = ""
    for selection in selections:
        target = _resolve(selection)
        if target is None:
            continue
        relative = target.relative_to(BUNDLE_DIR).as_posix()
        if selection.category == "garage" and not garage_rel:
            garage_rel = relative
    garage_file = BUNDLE_DIR / DEFAULT_GARAGE_NAME
    if not garage_rel and not garage_file.exists() and selections:
        first = next((p for p in sorted((BUNDLE_DIR / "garage").iterdir()) if p.is_dir()), None)
        if first is not None:
            garage_rel = first.relative_to(BUNDLE_DIR).as_posix()
    # 内容没变就别重写：mtime 变化会让 build_id 每次构建都变，运行时白解压一遍。
    if garage_rel and (not garage_file.exists()
                       or garage_file.read_text(encoding="utf-8").strip() != garage_rel):
        garage_file.write_text(garage_rel + "\n", encoding="utf-8")

    files = resource_files()
    if not files:
        return None
    build_id = _fingerprint(files)
    (BUNDLE_DIR / BUILD_ID_NAME).write_text(build_id + "\n", encoding="utf-8")
    default = (BUNDLE_DIR / DEFAULT_GARAGE_NAME).read_text(encoding="utf-8").strip() \
        if (BUNDLE_DIR / DEFAULT_GARAGE_NAME).exists() else ""

    config = {
        "format": 1,
        "compress": compress == "auto",
        "build_id": build_id,
        "default_garage": default,
        "entries": len(files),
    }
    (BUNDLE_DIR / EXPORT_CONFIG_NAME).write_text(
        json.dumps(config, ensure_ascii=False, indent=2) + "\n", encoding="utf-8")

    payload = BUNDLE_DIR / PAYLOAD_NAME
    if config["compress"]:
        if payload.exists():
            payload.unlink()
        with zipfile.ZipFile(payload, "w", zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
            for path in files:
                zf.write(path, path.relative_to(BUNDLE_DIR).as_posix())
        print(f"[bundle] {len(files)} 个文件 → payload（{payload.stat().st_size / 1e6:.1f} MB）")
    else:
        if payload.exists():
            payload.unlink()  # 切回不压缩时清掉旧 payload，免得插件塞进包
        print(f"[bundle] {len(files)} 个文件原样进包（不压缩）")
    print(f"[bundle] build {build_id[:12]}，默认车库 {default or '无'}，模式 {compress}")
    return BUNDLE_DIR


def has_content() -> bool:
    return (BUNDLE_DIR / BUILD_ID_NAME).is_file()


def export_config() -> dict:
    """给导出流程读的 `export_config.json`（不存在时返回空字典）。"""
    path = BUNDLE_DIR / EXPORT_CONFIG_NAME
    if not path.is_file():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
    except (ValueError, OSError):
        return {}
    return data if isinstance(data, dict) else {}


def wants_compression() -> bool:
    return bool(export_config().get("compress", False))


def _build_tool(name: str) -> Path:
    """定位 Android SDK build-tools 里的 zipalign/apksigner。"""
    roots = [Path(os.environ[key]) for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT")
             if os.environ.get(key)]
    roots += [Path.home() / "Library" / "Android" / "sdk",
              Path.home() / "Android" / "sdk"]
    for root in roots:
        build_tools = root / "build-tools"
        if not build_tools.is_dir():
            continue
        for version in sorted(build_tools.iterdir(), reverse=True):
            candidate = version / name
            if candidate.is_file():
                return candidate
    found = shutil.which(name)
    if found:
        return Path(found)
    sys.exit(f"找不到 {name}：请安装 Android SDK build-tools")


def _debug_keystore() -> tuple[Path, str, str]:
    """取 Godot 导出调试包使用的 keystore；找不到则回落到 Android 默认 debug key。"""
    import platform as host

    home = Path.home()
    system = host.system()
    directory = {
        "Darwin": home / "Library" / "Application Support" / "Godot",
        "Windows": home / "AppData" / "Roaming" / "Godot",
    }.get(system, home / ".local" / "share" / "godot")

    def version_key(path: Path) -> tuple[int, ...]:
        stem = path.name.removeprefix("editor_settings-").removesuffix(".tres")
        try:
            return tuple(int(part) for part in stem.split("."))
        except ValueError:
            return ()

    settings_files = sorted(directory.glob("editor_settings-4.*.tres"), key=version_key)
    values: dict[str, str] = {}
    if settings_files and settings_files[-1].is_file():
        for line in settings_files[-1].read_text(encoding="utf-8").splitlines():
            match = re.match(
                r'^(export/android/debug_keystore(?:_user|_pass)?)\s*=\s*"(.*)"$', line)
            if match:
                values[match.group(1)] = match.group(2)
    keystore = Path(values.get("export/android/debug_keystore")
                    or home / ".android" / "debug.keystore")
    user = values.get("export/android/debug_keystore_user", "androiddebugkey")
    password = values.get("export/android/debug_keystore_pass", "android")
    if not keystore.is_file():
        sys.exit(f"找不到 debug keystore：{keystore}（用 Godot 导出一次调试包即可生成）")
    return keystore, user, password


def _align_and_sign(apk: Path) -> None:
    """zipalign（16 KiB 页兼容）+ apksigner 重签（debug keystore）。"""
    zipalign = _build_tool("zipalign")
    aligned = apk.with_name(apk.name + ".aligned.tmp")
    print(f"$ {zipalign} -f -P 16 4 {apk.name}")
    zipalign_run = subprocess.run(
        [str(zipalign), "-f", "-P", "16", "4", str(apk), str(aligned)],
        capture_output=True, text=True,
    )
    if zipalign_run.returncode != 0:
        # build-tools < 35 不识别 -P 16；退回 4 KiB 对齐。
        subprocess.run([str(zipalign), "-f", "-p", "4", str(apk), str(aligned)], check=True)
    aligned.replace(apk)
    keystore, user, password = _debug_keystore()
    apksigner = _build_tool("apksigner")
    print(f"$ {apksigner} sign --ks {keystore.name} --ks-key-alias {user}")
    subprocess.run(
        [str(apksigner), "sign", "--ks", str(keystore), "--ks-key-alias", user,
         "--ks-pass", f"pass:{password}", "--key-pass", f"pass:{password}", str(apk)],
        check=True,
    )
    verify = subprocess.run(
        [str(apksigner), "verify", "--print-certs", str(apk)],
        capture_output=True, text=True,
    )
    if verify.returncode != 0:
        detail = (verify.stderr or verify.stdout or "").strip()
        sys.exit(f"重签校验失败：{detail[-800:]}")
    print("[ok] 签名校验通过（debug keystore）")


def store_in_apk(apk: Path, compressed: bool | None = None) -> int:
    """整理 APK 里的内置资源条目，必要时重签 APK。

    - `compressed=True`（auto 模式）：把 `assets/bundled_payload.zip` 改成
      `ZIP_STORED`。Android 上 Godot 的 `ZIPReader` 打开 APK 内 deflate 压缩的
      700 MB 级嵌套 zip 会卡在首次启动解压（真机实测 100% CPU 不进大厅）；
      同时丢弃意外漏进包的 `assets/bundled/*` 原始文件，避免与 payload 重复。
    - `compressed=False`（none 模式）：把 `assets/bundled/*` 原始文件改成
      `ZIP_STORED`，运行时直接逐文件拷贝。
    """
    import zipfile

    if compressed is None:
        compressed = wants_compression()
    temporary = apk.with_name(apk.name + ".bundled.tmp")
    count = 0
    with zipfile.ZipFile(apk) as source, zipfile.ZipFile(temporary, "w") as target:
        for info in source.infolist():
            name = info.filename
            if compressed and name.startswith("assets/bundled/"):
                # auto 模式原始目录不应进包；漏进来的文件在这里兜底移除。
                count += 1
                continue
            entry = zipfile.ZipInfo(name, date_time=info.date_time)
            entry.external_attr = info.external_attr
            entry.compress_type = info.compress_type
            if compressed and name == "assets/bundled_payload.zip":
                if info.compress_type != zipfile.ZIP_STORED:
                    entry.compress_type = zipfile.ZIP_STORED
                    count += 1
            elif not compressed and name.startswith("assets/bundled/"):
                if info.compress_type != zipfile.ZIP_STORED:
                    entry.compress_type = zipfile.ZIP_STORED
                    count += 1
            target.writestr(entry, source.read(name))
    temporary.replace(apk)
    if count:
        _align_and_sign(apk)
    return count


def summary() -> dict[str, int]:
    result = {}
    for name in CATEGORIES:
        directory = BUNDLE_DIR / name
        result[name] = sum(1 for p in directory.iterdir() if p.is_dir()) \
            if directory.is_dir() else 0
    return result


@contextmanager
def include_filter(pattern: str = INCLUDE_PATTERN,
                   config: Path = ROOT / "export_presets.cfg"):
    """导出期间把 `bundled/*` 加进所有预设的 include_filter，导完还原。"""
    if not config.exists() or not pattern:
        yield
        return
    original = config.read_text(encoding="utf-8")

    def merge(match: re.Match[str]) -> str:
        items = [item.strip() for item in match.group(1).split(",") if item.strip()]
        if pattern not in items:
            items.append(pattern)
        return 'include_filter="%s"' % ",".join(items)

    patched = re.sub(r'(?m)^include_filter="(.*)"$', merge, original)
    if patched == original:
        yield
        return
    config.write_text(patched, encoding="utf-8")
    try:
        yield
    finally:
        config.write_text(original, encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--garage", help="默认车库：bundled/garage/ 下的目录名或外部路径")
    parser.add_argument("--car", action="append", default=[], help="内置车辆，可重复")
    parser.add_argument("--track", action="append", default=[], help="内置赛道，可重复")
    parser.add_argument("--bundle-compress", choices=COMPRESS_MODES, default="auto",
                        help="auto=压缩成 payload 并在运行时解压；none=原样进包不解压")
    parser.add_argument("--list", action="store_true", help="列出 bundled/ 现状")
    args = parser.parse_args()
    ensure_tree()
    if args.list:
        cfg = export_config()
        print("[bundle] " + json.dumps(summary(), ensure_ascii=False))
        print("[bundle] build_id: " + str(cfg.get("build_id", "无")))
        print("[bundle] mode: " + ("auto（压缩）" if cfg.get("compress") else "none（不压缩）"))
        return 0
    selections = plan(args.garage, args.car, args.track)
    prepare(selections, args.bundle_compress)
    return 0


if __name__ == "__main__":
    sys.exit(main())
