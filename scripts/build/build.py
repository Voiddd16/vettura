#!/usr/bin/env python3
"""一键编译：按「平台 + 架构」组合编译 GDExtension 库，并可顺手导出游戏包。

三种用法都能得到同一份执行计划：

```bash
python3 scripts/build.py                       # 交互 TUI（TTY 下默认）
python3 scripts/build.py --platform macos --arch arm64 --release --export
python3 scripts/build.py --platform macos+arm64,windows+x86_64 --yes
python3 scripts/build.py host                  # 老用法照旧
python3 scripts/build.py --list                # 看矩阵和能力（哪些能编、哪些能导出）
python3 scripts/build.py -p android+arm64 --bundle --garage ltk_csr_garage --car 某车 --export
```

## 平台 + 架构矩阵

| 平台 | 架构 | Rust target | 库产物 | 导出预设 |
| --- | --- | --- | --- | --- |
| macOS | arm64 / x86_64 | aarch64 / x86_64-apple-darwin | `libvettura_ext_*.dylib`（4 个） | macOS（universal） |
| Windows | x86_64 | x86_64-pc-windows-msvc | `vettura_ext_*.dll`（4 个） | 暂无（只能编库） |
| Linux | x86_64 | x86_64-unknown-linux-gnu | `libvettura_ext_*.so`（4 个） | Linux/X11 |
| Android | arm64 / x86_64 / armv7 | aarch64 / x86_64 / armv7-linux-androideabi | `libvettura_ext_*.so`（4 个） | Android |

扩展清单见 `scripts/build/extensions.py`：kn5 / sim / audio / render，每个是独立 cargo
工程与独立 `.gdextension`，扩展之间没有依赖。

几个和矩阵有关的硬事实（脚本会在预检里直接拦住，而不是让 cargo 报一堆错）：
- **Windows / Linux 目标需要对应主机**：GDExtension 要链接平台系统库，macOS 上
  交叉编 Windows 需要 MSVC 工具链或 cargo-xwin，本脚本不替你装；
- **Android armv7 编不过**：`oxijolt-sys` 只支持 64 位（`android.py` 的 `ABIS`
  里就把它排除了，这里保留矩阵项只是为了报错清楚）；
- **macOS 同时选 arm64 + x86_64 会自动 `lipo` 成 universal**，正好对上
  `export_presets.cfg` 里 macOS 的 `binary_format/architecture="universal"`。

## 动作

- **编译库**（默认）：桌面走 cargo（跨架构时先 `rustup target add`，产物落在
  `target/<triple>/<profile>/`），Android 转发 `scripts/android.py lib --abi <abi>`；
- **导出包**：Android 走 `android.py export`（导出后会注入 FMOD 运行期库），
  桌面走 `godot --export-<profile> "<preset>" "<export_path>"`（路径取自
  `export_presets.cfg`，不重复写死）；
- **静态检查 / 单元测试**：`cargo check + clippy` / `cargo test`，与平台无关，只跑一次。

## 选项

- `--flavor dev|release`：构建风味，一条轴决定下面四件事的默认值（推荐用它）：
  - 两者都用 cargo `release` profile（`CARGO_PROFILE_RELEASE_STRIP=symbols`，
    与正式版同样的编译参数，不带符号表）；区别在导出模板与日志策略。
  - `dev`（默认）：`--export-debug` 模板 + `custom_features="dev"` + **日志强制开启**
    （`enabled` 锁 true、级别默认 info 且不高于 warn）+ 大厅右下角显示构建戳。
    给志愿者收集 bug 数据用。
  - `release`：`--export-release` 模板 + 日志默认只落 error（允许用户完全关闭）
    + 大厅不显示构建戳，信息收进「设置 · 关于」。
- `--release`：`--flavor release` 的旧写法，仍然有效；
- `--profile debug|release`：单独覆盖 cargo profile（默认跟随 flavor）；
- `--export-mode debug|release`：单独覆盖 Godot 导出模板（默认跟随 flavor）；
- FMOD：**默认开启**——`ext/audio` 的 `fmod` feature 是 default，桌面原生目标
  直接链接，Android 编译期开 feature 并在导出后注入运行期 `.so`；
  `--fmod` 保留为兼容旧脚本的 no-op，`--no-fmod` 才关闭（关了就没声音）；
- `--bundle` + `--bundle-compress auto|none`（默认 `auto`）：把项目根的
  `bundled/`（按 `garage/ cars/ tracks/ graphics/ audio/ config/` 分类）打进包。
  `auto` 压成 payload 由 EditorExportPlugin 注入、运行时自动解压；`none` 原样
  进包、导出后 APK 条目设为 STORED、运行时只拷贝不解压。`--garage/--car/--track`
  给 `bundled/` 下的目录名或任意路径；有 `--bundle` 或 bundled/ 有内容时自动启用。
  **`--garage` 缺省不用写**：按 `bundled/default_garage.txt` → `bundled/garage/`
  第一个目录 → `mods/` 里第一个非车目录的顺序自动挑（见 `bundle_resources.auto_garage`）；
- `--hud auto|gt7|telemetry|broadcast|retro|endurance|irdashies|h2h|classic|all`：本次构建包含的 HUD 风格，写入
  `game/hud/build_manifest.cfg`，导出时未选中的风格目录会被临时排除；
- `--split-arch`：Android 按 ABI 拆包，每个架构单独出一个 `Vettura-<abi>.apk`
  （默认是一个包里带所有选中的 ABI）。只影响导出，不影响库编译；
- `--dry-run`：只打印计划，方便确认参数（CI 里也能用）。

TUI 的按键是方向键 + 空格 + 回车，`q`/`Esc` 取消；没有 `termios`（Windows）或
非 TTY 时会自动降级成「输序号」的问答（`scripts/build/tui.py`）。
"""

from __future__ import annotations

import argparse
import os
import platform
import re
import shutil
import subprocess
import sys
from contextlib import nullcontext
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
import android as android_script  # noqa: E402
import build_info  # noqa: E402
import bundle_resources as bundled  # noqa: E402
import extensions  # noqa: E402
import hud_build  # noqa: E402
import tui  # noqa: E402

ROOT = android_script.ROOT

# 发行链（dev / release）一律用 release 编译参数：优化 + 去符号表。
# dev 与 release 的区别只在导出模板、日志策略与大厅构建戳。
os.environ.setdefault("CARGO_PROFILE_RELEASE_STRIP", "symbols")

PROFILE_BY_FLAVOR = {"dev": "release", "release": "release"}
EXPORT_MODE_BY_FLAVOR = {"dev": "debug", "release": "release"}
FLAVOR_TITLES = {
    "dev": "dev　　：release 库（去符号）+ debug 模板 · 强制日志 · 大厅显示构建戳",
    "release": "release：release 库（去符号）+ release 模板 · 日志只落 error · 信息进关于页",
}

PLATFORM_TITLES = {
    "macos": "macOS",
    "windows": "Windows",
    "linux": "Linux",
    "android": "Android",
}


# ---------------------------------------------------------------- 平台 × 架构


@dataclass(frozen=True)
class Variant:
    """一个「平台 + 架构」组合，以及它在 cargo / Godot 两边的落点。"""

    platform: str
    arch: str
    triple: str
    preset: str = ""
    abi: str = ""
    note: str = ""

    @property
    def key(self) -> str:
        return f"{self.platform}+{self.arch}"

    @property
    def title(self) -> str:
        return f"{PLATFORM_TITLES[self.platform]} · {self.arch}"


VARIANTS: list[Variant] = [
    Variant("macos", "arm64", "aarch64-apple-darwin", "macOS"),
    Variant("macos", "x86_64", "x86_64-apple-darwin", "macOS"),
    Variant("windows", "x86_64", "x86_64-pc-windows-msvc", "Windows Desktop",
            note="需要 Windows 主机"),
    Variant("linux", "x86_64", "x86_64-unknown-linux-gnu",
            "Linux/X11", note="需要 Linux 主机"),
    Variant("android", "arm64", "aarch64-linux-android",
            "Android", abi="arm64-v8a"),
    Variant("android", "x86_64", "x86_64-linux-android",
            "Android", abi="x86_64"),
    Variant("android", "armv7", "armv7-linux-androideabi",
            "Android", abi="armeabi-v7a", note="oxijolt 只支持 64 位"),
]

PLATFORM_ALIASES = {
    "macos": "macos", "mac": "macos", "osx": "macos", "darwin": "macos",
    "windows": "windows", "win": "windows", "win64": "windows", "win32": "windows",
    "linux": "linux",
    "android": "android",
}

ARCH_ALIASES = {
    "arm64": "arm64", "aarch64": "arm64", "armv8": "arm64", "armv8a": "arm64",
    "arm64-v8a": "arm64", "arm64v8a": "arm64",
    "x86_64": "x86_64", "x64": "x86_64", "x86": "x86_64", "amd64": "x86_64",
    "armv7": "armv7", "arm32": "armv7", "armeabi-v7a": "armv7",
}


def host_platform() -> str:
    return {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}.get(
        platform.system(), platform.system().lower())


def host_arch() -> str:
    machine = platform.machine().lower()
    return "arm64" if machine in ("arm64", "aarch64") else "x86_64"


def macos_cpp_probe(variant: Variant) -> str:
    """macOS 交叉编译前探一下 C++ 标准库头：Jolt 是 C++ 源码，缺头会炸在 cmake 里。

    典型症状是 CommandLineTools 只装了宿主架构那套头文件，
    `--target=x86_64-apple-macosx` 直接报 `'new' file not found`。
    这类环境问题在这里说清楚，比让玩家读 30 行 cmake 日志好。
    """
    if variant.platform != "macos" or is_native(variant):
        return ""
    try:
        sdk = subprocess.run(["xcrun", "--show-sdk-path"], capture_output=True,
                             text=True, check=True, timeout=10).stdout.strip()
    except Exception:
        return ""
    if not sdk:
        return ""
    arch = "arm64" if variant.arch == "arm64" else "x86_64"
    try:
        probe = subprocess.run(
            ["clang++", "--target", f"{arch}-apple-macosx", "-isysroot", sdk,
             "-x", "c++", "-fsyntax-only", "-"],
            input="#include <new>\n", text=True, capture_output=True, timeout=30)
    except Exception:
        return ""
    if probe.returncode == 0:
        return ""
    return (f"本机 C++ 工具链缺 {arch} 的 libc++ 头（Jolt 要从源码编），"
            f"装完整 Xcode 或只出 arm64")


def is_native(variant: Variant) -> bool:
    return variant.platform == host_platform() and variant.arch == host_arch()


# ---------------------------------------------------------------- 参数 → 计划


@dataclass
class Plan:
    variants: list[Variant] = field(default_factory=list)
    build_lib: bool = True
    export: bool = False
    check: bool = False
    test: bool = False
    flavor: str = "dev"
    # None = 跟随 flavor；给了值就压过 flavor 派生出来的默认。
    profile_override: str | None = None
    export_mode_override: str | None = None
    fmod: bool = True
    hud: str = "auto"
    # 内置模组：车库成为默认展厅，车辆/赛道随包分发。
    garage: str = ""
    cars: list[str] = field(default_factory=list)
    tracks: list[str] = field(default_factory=list)
    bundle: bool = False
    # 显式关闭：即使 bundled/ 有内容也不进包（对外分发时用）。
    no_bundle: bool = False
    bundle_compress: str = "auto"
    split_arch: bool = False
    jobs: int = 0
    godot: Path = field(default_factory=lambda: android_script.default_godot())
    dry_run: bool = False
    strict: bool = False

    @property
    def profile(self) -> str:
        return self.profile_override or PROFILE_BY_FLAVOR[self.flavor]

    @property
    def export_mode(self) -> str:
        return self.export_mode_override or EXPORT_MODE_BY_FLAVOR[self.flavor]

    @property
    def is_dev(self) -> bool:
        return self.flavor == "dev"


def parse_platforms(raw: list[str] | None, arches: list[str] | None) -> list[Variant]:
    """把 `--platform macos+arm64,windows+x86` + `--arch` 解析成矩阵子集。"""
    wanted_arches = [ARCH_ALIASES[a.lower()] if a.lower() in ARCH_ALIASES else a.lower()
                     for a in (arches or [])]
    unknown_arch = [a for a in wanted_arches
                    if a not in {v.arch for v in VARIANTS}]
    if unknown_arch:
        raise SystemExit(f"未知架构：{', '.join(unknown_arch)}"
                         f"（可选：{', '.join(sorted({v.arch for v in VARIANTS}))}）")

    picks: list[Variant] = []
    tokens: list[str] = []
    for item in raw or []:
        tokens.extend(piece for piece in item.replace(" ", "").split(",") if piece)
    if not tokens:
        return picks

    for token in tokens:
        if token.lower() in ("all", "*"):
            picks.extend(VARIANTS)
            continue
        name, _, arch = token.partition("+")
        key = PLATFORM_ALIASES.get(name.lower())
        if key is None:
            raise SystemExit(f"未知平台：{name}"
                             f"（可选：{', '.join(PLATFORM_TITLES)}）")
        if arch:
            normalized = ARCH_ALIASES.get(arch.lower(), arch.lower())
            match = [v for v in VARIANTS if v.platform == key and v.arch == normalized]
            if not match:
                raise SystemExit(f"{PLATFORM_TITLES[key]} 没有架构 {arch}"
                                 f"（可选：{', '.join(v.arch for v in VARIANTS if v.platform == key)}）")
            picks.extend(match)
        else:
            picks.extend(v for v in VARIANTS if v.platform == key)

    if wanted_arches:
        picks = [v for v in picks if v.arch in wanted_arches]
    # 去重并保持矩阵顺序，输出稳定、好读。
    seen: set[str] = set()
    ordered: list[Variant] = []
    for variant in VARIANTS:
        if variant in picks and variant.key not in seen:
            seen.add(variant.key)
            ordered.append(variant)
    return ordered


def resolve_flavor(args: argparse.Namespace) -> str:
    """`--release` 是 `--flavor release` 的旧写法；两者都给以 `--release` 为准。"""
    if getattr(args, "release", False):
        return "release"
    return getattr(args, "flavor", "dev") or "dev"


def plan_overrides(args: argparse.Namespace) -> dict[str, str | None]:
    """把 CLI 的 profile / export-mode 覆盖项取出来（None = 跟随 flavor）。"""
    return {
        "profile_override": getattr(args, "profile", None),
        "export_mode_override": getattr(args, "export_mode", None),
    }


def legacy_plan(action: str, args: argparse.Namespace) -> Plan:
    """老的 `host|android|apk|all|check|test` 映射到同一份 Plan。"""
    host = [v for v in VARIANTS if is_native(v)][:1]
    android_all = [v for v in VARIANTS if v.platform == "android" and v.arch != "armv7"]
    plan = Plan(flavor=resolve_flavor(args), fmod=args.fmod, hud=args.hud, jobs=args.jobs,
                garage=args.garage or "", cars=args.car or [], tracks=args.track or [],
                bundle=args.bundle, no_bundle=args.no_bundle,
                bundle_compress=args.bundle_compress,
                split_arch=args.split_arch,
                godot=Path(args.godot).expanduser(), dry_run=args.dry_run,
                strict=args.strict, **plan_overrides(args))
    if action == "host":
        plan.variants = host
    elif action == "android":
        plan.variants = android_all
    elif action == "apk":
        plan.variants = android_all
        plan.build_lib = False
        plan.export = True
    elif action == "all":
        plan.variants = host + android_all
        plan.export = True
    elif action == "check":
        plan.build_lib = False
        plan.check = True
    elif action == "test":
        plan.build_lib = False
        plan.test = True
    return plan


# ---------------------------------------------------------------- 环境预检


def installed_targets() -> set[str]:
    """`rustup target list --installed`；拿不到就返回空集（预检降级）。"""
    try:
        result = subprocess.run(
            ["rustup", "target", "list", "--installed"],
            capture_output=True, text=True, check=True,
            timeout=10,  # rustup 装工具链时会持锁，别让 --list/--dry-run 卡住
        )
    except Exception:  # rustup 不在 / 老版本不支持 / 正被别的进程占用
        return set()
    return {line.strip() for line in result.stdout.splitlines() if line.strip()}


def check_variant(variant: Variant) -> str:
    """返回空字符串 = 可以编；否则返回拦下来的原因（预检，别让 cargo 报天书）。

    跨架构缺 target 不算阻塞：`build_variant()` 会自己 `rustup target add`。
    """
    if variant.note.startswith("oxijolt"):
        return variant.note
    if variant.platform in ("windows", "linux") and variant.platform != host_platform():
        return f"需要 {PLATFORM_TITLES[variant.platform]} 主机（交叉工具链本脚本不代装）"
    if variant.platform == "android":
        if android_script.ndk_dir(android_script.android_sdk()) is None:
            return "缺少 NDK，先运行：python3 scripts/android.py sdk --ndk"
        return ""
    return macos_cpp_probe(variant)


# ---------------------------------------------------------------- 执行


def preset_paths() -> dict[str, str]:
    """从 `export_presets.cfg` 读 `preset 名 → export_path`，避免路径写两份。"""
    config = ROOT / "export_presets.cfg"
    if not config.exists():
        return {}
    text = config.read_text(encoding="utf-8")
    paths: dict[str, str] = {}
    for block in re.split(r"(?m)^\[preset\.\d+\]\s*$", text)[1:]:
        name = re.search(r'(?m)^name="([^"]+)"', block)
        path = re.search(r'(?m)^export_path="([^"]*)"', block)
        if name and path:
            paths[name.group(1)] = path.group(1)
    return paths


def android_namespace(plan: Plan, abis: list[str],
                      export_path: str | None = None) -> argparse.Namespace:
    return argparse.Namespace(
        godot=plan.godot,
        cache=str(ROOT / ".cache" / "godot"),
        force=False,
        ndk=False,
        fmod=plan.fmod,
        abis=abis,
        # Android 那边也要跟着 flavor 走，否则会出现「release 库 + debug 模板」的怪包。
        flavor=plan.flavor,
        profile=plan.profile,
        export_mode=plan.export_mode,
        bundle=plan.bundle or bool(bundle_selections(plan)) or bundled.has_content(),
        bundle_compress=plan.bundle_compress,
        split_arch=False,
        export_path=export_path,
    )


def build_variant(variant: Variant, plan: Plan) -> dict[str, Path]:
    """编译一个组合的全部扩展，返回 `库名 → 产物路径`。"""
    if variant.platform == "android":
        ns = android_namespace(plan, [variant.abi])
        android_script.step_lib(ns)
        out: dict[str, Path] = {}
        for _, _, lib in extensions.EXTENSIONS:
            artifact = ROOT / "target" / "android" / variant.abi / f"lib{lib}.so"
            if not artifact.exists():
                raise SystemExit(f"编译产物缺失：{artifact}")
            out[lib] = artifact
        return out

    profile = plan.profile
    native = is_native(variant)
    if not native:
        with android_script.Step(f"安装 Rust 目标 {variant.triple}"):
            android_script.run(["rustup", "target", "add", variant.triple])

    # 没有 workspace：逐个扩展用自己的 Cargo.toml 编；依赖由 cargo 自动带。
    for crate, rel, _lib in extensions.EXTENSIONS:
        command = ["cargo", "build", "--manifest-path", extensions.manifest(rel)]
        if profile == "release":
            command.append("--release")
        if plan.jobs:
            command += ["-j", str(plan.jobs)]
        if not native:
            command += ["--target", variant.triple]
        # FMOD 只链进 audio 扩展，其它扩展不该被它拖下水。
        #
        # **两个方向都要显式指定**：`ext/audio` 的 `default = ["fmod"]`，所以
        # 只加 `--features fmod` 关不掉它——`--no-fmod` 必须配 `--no-default-features`，
        # 否则"关掉 FMOD"的构建照样链 `libfmod`，而导出又不会带上运行期库，
        # 结果是音频扩展在装机后 dlopen 失败（Android 有导出期守卫会拦住，
        # 桌面则是静默坏掉）。
        if native and crate == "vettura-ext-audio":
            if plan.fmod:
                command += ["--features", "fmod"]
            else:
                command += ["--no-default-features"]
        with android_script.Step(f"编译 {crate} · {variant.title}（{profile}）"):
            android_script.run(command)

    base = ROOT / "target" if native else ROOT / "target" / variant.triple
    artifacts: dict[str, Path] = {}
    for _, _, lib in extensions.EXTENSIONS:
        artifact = base / profile / extensions.lib_filename(lib, variant.platform)
        if not artifact.exists():
            raise SystemExit(f"编译产物缺失：{artifact}")
        print(f"  产物：{artifact}（{artifact.stat().st_size / 1e6:.1f} MB）")
        artifacts[lib] = artifact
    return artifacts


def mirror_debug_libs(plan: Plan, built: dict[Variant, dict[str, Path]]) -> None:
    """dev 包用 **debug 导出模板**，Godot 会按 `.gdextension` 里不带 `.release`
    的路径找库（`target/debug/...`）；而 flavor=dev 编的是 **release 库**。

    干净 checkout（CI、新克隆的机器）上 `target/debug/` 是空的，导出就会：
    `ERROR: GDExtension dynamic library not found` → 整个包跑起来没有扩展。
    本机能导出只是因为之前跑过 `cargo build`，`target/debug/` 里恰好有旧库。

    所以这里把刚编好的库同时放一份到 debug 路径。只在「导出 debug 模板」时做，
    `--profile debug` 时本来就是那个路径，不用多此一举。
    """
    if plan.profile == "debug" or plan.export_mode != "debug" or not plan.export:
        return
    debug_dir = ROOT / "target" / "debug"
    debug_dir.mkdir(parents=True, exist_ok=True)
    copied = 0
    for variant, artifacts in built.items():
        # Android 的 `.gdextension` 没有 debug/release 之分，路径是
        # `target/android/<abi>/`，由 android.py 直接写在那儿。
        if variant.platform == "android" or not is_native(variant):
            continue
        for lib, path in artifacts.items():
            destination = debug_dir / extensions.lib_filename(lib, variant.platform)
            if destination.resolve() == path.resolve():
                continue
            shutil.copy2(path, destination)
            copied += 1
    if copied:
        print(f"  已把 {plan.profile} 库复制到 target/debug/（debug 模板按该路径找库）："
              f"{copied} 个")


def finalize_macos(plan: Plan, artifacts: dict[str, list[Path]]) -> None:
    """收尾 macOS 的库目录：多架构 → universal；单架构 → 放到预设认的位置。

    每个 `.gdextension` 只认 `target/<profile>/libvettura_ext_*.dylib`，
    而跨架构产物在 `target/<triple>/<profile>/`，所以这里必须逐库收一次，
    否则导出会拿到上一轮的旧库。
    """
    if platform.system() != "Darwin" or not artifacts:
        return
    for lib, paths in artifacts.items():
        filename = extensions.lib_filename(lib, "macos")
        output = ROOT / "target" / plan.profile / filename
        output.parent.mkdir(parents=True, exist_ok=True)
        if len(paths) == 1:
            single = paths[0]
            if single.resolve() == output.resolve():
                continue
            shutil.copy2(single, output)
            print(f"  已拷到 {output}（单架构包只能跑同架构机器）")
            continue
        command = ["lipo", "-create", *[str(path) for path in paths], "-output", str(output)]
        with android_script.Step(f"合并 macOS universal 库 {filename}（lipo）"):
            android_script.run(command)
        print(f"  universal：{output}（{output.stat().st_size / 1e6:.1f} MB）")


def native_library_needs_fmod(variant: Variant, plan: Plan) -> bool:
    """刚编出的 audio 扩展是否真的链了 FMOD（扫二进制里的动态库名）。

    不用 `plan.fmod` 判断：`--fmod` 但缺 SDK 时 `build.rs` 会退化成 stub，
    产物里根本没有 FMOD 依赖，这时再拷运行期库既没意义又可能触发一次下载。
    """
    base = ROOT / "target" if is_native(variant) else ROOT / "target" / variant.triple
    library = base / plan.profile / extensions.lib_filename("vettura_ext_audio", variant.platform)
    if not library.is_file():
        return False
    data = library.read_bytes().lower()
    return any(marker in data for marker in (b"libfmod.dylib", b"fmod.dll", b"libfmod.so"))


def distribute_fmod(variant: Variant, plan: Plan, output: Path) -> None:
    """把 FMOD 运行期库放到导出的可执行文件旁边。

    `.gdextension` 用 `@loader_path` / 同目录找库，而 Godot 导出只搬 `res://`
    里的东西——`libfmod*.dylib` / `fmod.dll` / `libfmod.so` 都不在其中。少了这一步，
    装好的机器上音频扩展 dlopen 失败：游戏能跑，但完全没声音，日志里只有一行
    "GDExtension library not found"（桌面没有 Android 那样的导出期守卫）。

    macOS 传 `.app`，`pack_fmod.resolve_dest()` 会落到 `Contents/MacOS`
    （Godot 把可执行文件与扩展都放那里）。
    """
    if not plan.fmod or variant.platform not in ("macos", "windows", "linux"):
        return
    if not native_library_needs_fmod(variant, plan):
        print("  [fmod] 产物未链 FMOD（SDK 缺失时是 stub），跳过运行期库分发")
        return
    import pack_fmod  # 只有真要用时才导入；它依赖音频分簇里的 fetch_fmod

    # **必须过 `resolve_dest`**：`pack()` 只往传入的目录里拷，不会自己展开
    # `.app`。直接传 `.app` 会把 dylib 丢在 bundle 根目录（dyld 只看
    # `Contents/MacOS`，那边找不到库 —— 等于白拷）。
    # 非 macOS 的导出物是**文件**（`Vettura.exe` / `Vettura.x86_64`），要传它的
    # 父目录，否则 `pack()` 会在那个名字上建一个目录。
    dest = output if output.suffix == ".app" else output.parent
    dest = pack_fmod.resolve_dest(dest, variant.platform)
    with android_script.Step(f"分发 FMOD 运行期库（{variant.platform}）"):
        pack_fmod.pack(variant.platform, dest, plan.profile,
                       android_script.FMOD_CACHE, offline=True)


def export_variant(variant: Variant, plan: Plan) -> None:
    if not variant.preset:
        raise SystemExit(f"{variant.title} 还没有导出预设，只能编译库"
                         f"（export_presets.cfg 里只有：{', '.join(preset_paths())}）")
    android_script.require_godot(plan.godot)
    templates = android_script.templates_dir(plan.godot)
    if not templates.exists():
        raise SystemExit(f"缺少导出模板：{templates}\n"
                         f"先跑：python3 scripts/android.py templates")
    target = preset_paths().get(variant.preset, "")
    if not target:
        raise SystemExit(f"预设「{variant.preset}」没有 export_path")
    output = ROOT / target
    # Godot 不会替我们建目标目录，缺了就直接失败。
    output.parent.mkdir(parents=True, exist_ok=True)
    mode = plan.export_mode
    with android_script.Step(f"导出 {variant.preset}（{mode} · flavor={plan.flavor}）"):
        android_script.run([
            str(plan.godot), "--headless", "--path", str(ROOT),
            f"--export-{mode}", variant.preset, str(output),
        ])
        # **Godot 导出失败时退出码仍然是 0**（打印 ERROR 就返回了），所以必须
        # 自己验产物。不验的话这里会"成功"地留下一片空白，等到装机才发现。
        if not output.exists():
            raise SystemExit(
                f"导出失败：{output} 不存在。Godot 导出失败也只返回 0，"
                f"往上翻它的 ERROR 行（常见：目标目录不存在、模板缺失、"
                f"release 模板没配签名）")
        print(f"  产物：{output}")

    distribute_fmod(variant, plan, output)


def describe(plan: Plan) -> list[str]:
    lines: list[str] = []
    detail = f"cargo {plan.profile} · 导出 {plan.export_mode}"
    if plan.flavor == "dev":
        detail += " · 强制日志 + 大厅构建戳"
    else:
        detail += " · 日志只落 error"
    lines.append(f"flavor：{plan.flavor}（{detail}）")
    if plan.variants:
        lines.append("平台 + 架构：" + "、".join(v.key for v in plan.variants))
    actions: list[str] = []
    if plan.build_lib:
        actions.append(f"编译库（{plan.profile}）")
    if plan.export:
        actions.append("导出包")
    if plan.check:
        actions.append("静态检查")
    if plan.test:
        actions.append("单元测试")
    lines.append("动作：" + ("、".join(actions) if actions else "无"))
    lines.append("选项：" + " · ".join(filter(None, [
        "FMOD" if plan.fmod else "",
        f"HUD={plan.hud}",
        f"jobs={plan.jobs}" if plan.jobs else "",
    ])) or "无")
    # 只编译库时不涉及内置资源，别在计划里制造噪音。
    if plan.export:
        selections = bundle_selections(plan)
        wanted = bundle_wanted(plan, selections)
        if plan.no_bundle:
            if wanted:
                lines.append("内置资源：跳过（--no-bundle：bundled/ 的内容不进包）")
        elif wanted:
            mode = "auto 压缩" if plan.bundle_compress == "auto" else "none 不压缩"
            # 自动启用要写明，否则很容易在“只是打个包”时把本地内容带出去。
            auto = "" if (plan.bundle or selections) else " · 自动启用，--no-bundle 可关闭"
            lines.append("内置资源：bundled/（{} · {}{}）".format(
                bundled.describe(selections), mode, auto))
    if plan.split_arch and any(v.platform == "android" for v in plan.variants):
        lines.append("Android：按 ABI 拆包（split-arch）")
    return lines


def bundle_selections(plan: Plan) -> list[bundled.Selection]:
    """Plan 里的车库/车辆/赛道参数 → 待落进 bundled/ 的选择列表。"""
    return bundled.plan(plan.garage or None, plan.cars, plan.tracks)


def bundle_wanted(plan: Plan, selections: list[bundled.Selection]) -> bool:
    """是否**打算**内置资源（不考虑 `--no-bundle` 的否决）。

    三种来源：显式 `--bundle`、给了具体选择、或 `bundled/` 已有内容。最后一条是
    为了方便本地迭代（填过一次就一直带上），但也意味着"只是打个包"会把本地内容
    一起带出去——所以对外分发必须用 `--no-bundle` 明确关掉。
    """
    return plan.bundle or bool(selections) or bundled.has_content()


def _ensure_fmod_addon(plan: Plan) -> None:
    """原生桌面构建前检查生成的 addons/fmod；拉取/准备逻辑留在独立脚本。"""
    desktop = sorted({variant.platform for variant in plan.variants
                      if variant.platform in ("macos", "linux", "windows")})
    if not desktop:
        return
    script = ROOT / "scripts" / "audio" / "prepare_fmod_addon.py"

    def ready() -> bool:
        return all(subprocess.run(
            [sys.executable, str(script), "--check", "--platform", plat],
            env=os.environ.copy()).returncode == 0 for plat in desktop)

    if ready():
        return
    if os.environ.get("VETTURA_AUTO_PREPARE") == "1" and len(desktop) == 1:
        print(f"[fmod] addons/fmod 未就绪，调用独立准备脚本（{desktop[0]}）")
        subprocess.run([sys.executable, str(script), "--platform", desktop[0]], check=True)
        if ready():
            return
    raise SystemExit(
        "[fmod] addons/fmod 未就绪或版本不符；请先运行 "
        "`python3 scripts/prepare_fmod_addon.py`"
        "（或显式设置 VETTURA_AUTO_PREPARE=1 自动准备）")


def execute(plan: Plan) -> int:
    if not plan.variants and not (plan.check or plan.test):
        print("没有选中任何目标。用 --list 看矩阵，或直接跑 TUI。", file=sys.stderr)
        return 2

    blocked = [(variant, reason) for variant in plan.variants
               if (reason := check_variant(variant))]
    usable = [variant for variant in plan.variants
              if variant not in [item[0] for item in blocked]]
    for variant, reason in blocked:
        print(f"!! 跳过 {variant.title}：{reason}", file=sys.stderr)
    if blocked and (plan.strict or not usable):
        if not usable and not plan.strict:
            print("!! 选中的目标在当前主机上都不可用（--list 可以看完整矩阵）",
                  file=sys.stderr)
        return 2
    if blocked:
        print(f"   本次只编可用的 {len(usable)} 个目标（--strict 可让跳过直接报错）")
        plan.variants = usable
    if plan.export:
        missing = [v.title for v in plan.variants if not v.preset]
        if missing:
            print(f"!! 这些目标没有导出预设，去掉 --export 或换目标：{', '.join(missing)}",
                  file=sys.stderr)
            return 2

    for line in describe(plan):
        print(f"[plan] {line}")
    if plan.dry_run:
        if plan.export:
            preview = build_info.collect(plan.flavor, plan.godot)
            print(f"[plan] 将写入构建信息：{build_info.summary(preview)}")
        return 0

    if plan.check:
        check()
    if plan.test:
        test()
    if not (plan.build_lib or plan.export):
        return 0

    _ensure_fmod_addon(plan)
    hud_build.prepare(plan.hud)
    macos_artifacts: dict[str, list[Path]] = {}
    built_by_variant: dict[Variant, dict[str, Path]] = {}
    for variant in plan.variants:
        if plan.build_lib:
            built = build_variant(variant, plan)
            built_by_variant[variant] = built
            if variant.platform == "macos":
                for lib, artifact in built.items():
                    macos_artifacts.setdefault(lib, []).append(artifact)
    if plan.build_lib:
        finalize_macos(plan, macos_artifacts)
        mirror_debug_libs(plan, built_by_variant)

    if plan.export:
        # 构建信息必须在导出**之前**写好：它会跟着 res:// 进包，是运行时
        # 判断 flavor、显示构建戳、填「关于」页的唯一来源。
        info = build_info.stamp(plan.flavor, plan.godot)
        print(f"[build] 构建信息 → {build_info.INFO_PATH.relative_to(ROOT)}"
              f"：{build_info.summary(info)}")
        # 内置资源：按 --bundle-compress 决定压缩模式，导出钩子负责塞文件/裁剪。
        # 显式 --bundle、给了具体选择、或 bundled/ 已有内容时都启用。
        selections = bundle_selections(plan)
        use_bundle = bundle_wanted(plan, selections) and not plan.no_bundle
        if plan.no_bundle and bundle_wanted(plan, selections):
            # 本地能玩不等于可以分发：显式关掉时留一条记录，避免事后翻包才发现。
            print("[bundle] --no-bundle：bundled/ 不进包（对外分享时用这个）")
        if use_bundle:
            bundled.prepare(selections, plan.bundle_compress)
        # 导出插件靠 `bundled/export_config.json` 判断是否启用，而那是上次构建的
        # 产物；不显式否决的话，`--no-bundle` 只能阻止重新生成 payload，旧 payload
        # 仍会被塞进包（实测踩过）。
        if plan.no_bundle:
            os.environ["VETTURA_BUNDLE_DISABLE"] = "1"
        try:
            _export_all(plan, use_bundle)
        finally:
            if plan.no_bundle:
                os.environ.pop("VETTURA_BUNDLE_DISABLE", None)
    return 0


def _export_all(plan: Plan, use_bundle: bool) -> None:
    """按选择导出：Android 一次带全部 ABI；桌面每个预设一次。"""
    # 所有平台共用的第一步：把 godot_mcp 在编辑器里注册的 autoload + 插件开关
    # 临时摘掉（`addons/*` 不进包，留着它启动就刷 Unrecognized UID）。Android 的
    # `step_export()` 里也有同样一步（单独跑 android.py 时用），已摘过时它识别为空操作。
    with android_script.clean_project_for_export():
        # custom_features / include_filter 只在这段窗口里被改写，
        # 导完立刻还原用户的预设文件。
        with build_info.flavor_features(plan.flavor):
            with (bundled.include_filter() if use_bundle else nullcontext()):
                # Android 只导一次，但要把**所有**选中的 ABI 一起交给导出/注入：
                # FMOD 运行期库是按 ABI 注入的，漏一个那个 ABI 在真机上 dlopen 就会失败。
                android_abis = [variant.abi for variant in plan.variants
                                if variant.platform == "android"]
                if plan.split_arch:
                    # 每个 ABI 单独出包：临时把预设里其它架构关掉，并改导出路径。
                    for abi in android_abis:
                        name = f"build/android/Vettura-{abi}.apk"
                        with android_script.android_arch_preset(abi, name):
                            android_script.step_export(
                                android_namespace(plan, [abi], export_path=name))
                        print(f"  拆分产物：{ROOT / name}")
                elif android_abis:
                    # 一个包带所有选中的 ABI；FMOD 按全部 ABI 注入。
                    android_script.step_export(android_namespace(plan, android_abis))
                # 桌面同一个预设只导一次（macOS 的 universal 包不该按架构各导一遍）。
                done: set[str] = set()
                for variant in plan.variants:
                    if variant.platform == "android" or variant.preset in done:
                        continue
                    done.add(variant.preset)
                    export_variant(variant, plan)


# ---------------------------------------------------------------- 检查 / 测试


def _each_crate(args: list[str], label: str) -> None:
    """没有 workspace：逐个 crate 用 manifest-path 跑。

    `--manifest-path` 必须放在 `--` 之前（clippy 的 `-D warnings` 在 `--` 之后）。
    """
    subcommand, *rest = args
    for rel in extensions.ALL_CRATES:
        with android_script.Step(f"{label} · {rel}"):
            android_script.run([
                "cargo", subcommand,
                "--manifest-path", extensions.manifest(rel),
                *rest,
            ])


def check() -> None:
    _each_crate(["check"], "cargo check")
    _each_crate(["clippy", "--all-targets", "--", "-D", "warnings"], "cargo clippy")
    check_print_hygiene()


# 非冒烟 `print(` 的基线。只提示、不失败：防止「报障时需要的信息」被悄悄写进
# print，包一关就没了。
PRINT_BASELINE = 36


def check_print_hygiene() -> None:
    """统计 `game/` 下非冒烟的 `print(`，超过基线就提醒一句。

    排除 `*smoke*.gd`：那是输出契约（`[drive-smoke] PASS` 靠 stdout 判断），
    不能换成 `Log`。`probes/` 同理，压根不统计。
    """
    count = 0
    for path in sorted((ROOT / "game").rglob("*.gd")):
        if "smoke" in path.name:
            continue
        count += path.read_text(encoding="utf-8").count("print(")
    if count <= PRINT_BASELINE:
        print(f"  日志插桩：非冒烟 print {count} 处（基线 {PRINT_BASELINE}）")
        return
    print(f"\x1b[33m  日志插桩：非冒烟 print 从 {PRINT_BASELINE} 涨到 {count} 处。"
          f"报障时想看到的信息请用 Log.info/warn/error：\x1b[0m")
    print("    判据与分类见 docs/logging.md §5「GDScript 侧怎么选」")


def test() -> None:
    _each_crate(["test"], "cargo test")


# ---------------------------------------------------------------- TUI


def _variant_label(variant: Variant) -> str:
    reason = check_variant(variant)
    if reason:
        return (f"{_pad(variant.title, 18)}\x1b[31m✗ {reason}\x1b[0m")
    tags = ["原生" if is_native(variant) else "交叉"]
    tags.append(f"可导出 {variant.preset}" if variant.preset else "仅编库")
    return f"{_pad(variant.title, 18)}\x1b[2m{' · '.join(tags)}\x1b[0m"


def run_tui(plan: Plan) -> Plan | None:
    """四页问答：目标 → 动作 → 选项 → 确认。取消返回 None。"""
    labels = [_variant_label(variant) for variant in VARIANTS]
    # 默认勾上：原生目标 + Android arm64（最常见的两条链），且跳过不可用的。
    defaults = [index for index, variant in enumerate(VARIANTS)
                if not check_variant(variant)
                and (is_native(variant) or variant.key == "android+arm64")]
    picked = tui.multi_select("选择平台 + 架构", labels, preselected=defaults)
    if picked is None:
        return None
    plan.variants = [VARIANTS[index] for index in picked]

    actions = ["编译库", "导出包", "静态检查（cargo check + clippy）", "单元测试（cargo test）"]
    action_picks = tui.multi_select("选择动作", actions, preselected=[0])
    if action_picks is None:
        return None
    plan.build_lib = 0 in action_picks
    plan.export = 1 in action_picks
    plan.check = 2 in action_picks
    plan.test = 3 in action_picks

    if plan.build_lib or plan.export:
        flavors = [FLAVOR_TITLES["dev"], FLAVOR_TITLES["release"]]
        flavor_pick = tui.single_select("构建 flavor（dev 给志愿者收数据 · release 给玩家）",
                                        flavors, default=0 if plan.is_dev else 1)
        if flavor_pick is None:
            return None
        plan.flavor = "dev" if flavor_pick == 0 else "release"

        option_picks = tui.multi_select(
            "构建选项",
            ["接 FMOD（Android：编译开 feature 并注入 APK；桌面：原生目标才链接）"],
            preselected=[0], allow_empty=True)
        if option_picks is None:
            return None
        plan.fmod = 0 in option_picks

    if plan.export and plan.flavor == "dev":
        print("\x1b[33m提示：dev 用 debug 模板导出，适合给志愿者收集数据；"
              "正式发版请选 release。\x1b[0m")

    if not tui.confirm("准备执行", describe(plan)):
        print("已取消。")
        return None
    return plan


# ---------------------------------------------------------------- 入口


def _pad(text: str, width: int) -> str:
    """按终端显示宽度补空格：CJK / 全角字符占两列，`str.ljust` 会对不齐。"""
    import unicodedata

    shown = sum(2 if unicodedata.east_asian_width(ch) in ("W", "F") else 1 for ch in text)
    return text + " " * max(0, width - shown)


def print_matrix() -> None:
    targets = installed_targets()
    host = f"{PLATFORM_TITLES.get(host_platform(), host_platform())} · {host_arch()}"
    print(f"宿主：{host}    已装 Rust 目标：{len(targets)} 个")
    print(f"\n{_pad('平台 · 架构', 20)}{_pad('Rust target', 30)}{_pad('导出预设', 14)}状态")
    print("-" * 96)
    for variant in VARIANTS:
        reason = check_variant(variant)
        state = f"\x1b[31m不可用：{reason}\x1b[0m" if reason else (
            "\x1b[32m可编译\x1b[0m" + ("（原生）" if is_native(variant) else "（交叉）"))
        print(f"{_pad(variant.title, 20)}{_pad(variant.triple, 30)}"
              f"{_pad(variant.preset or '—', 14)}{state}")
    print("\n别名：mac/osx/darwin、win、x64/x86/amd64、armv8a/arm64-v8a、armv7/arm32")
    print("组合写法：--platform macos+arm64,windows+x86_64 或 --platform all")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("action", nargs="?",
                        choices=["host", "android", "apk", "all", "check", "test"],
                        help="老用法：固定动作（不给 action 时进 TUI / 按 --platform 执行）")
    parser.add_argument("--platform", "-p", action="append", metavar="平台[+架构]",
                        help="平台或平台+架构，可逗号分隔、可重复：macos+arm64,android+arm64")
    parser.add_argument("--arch", "-a", action="append", metavar="架构",
                        help="只在这些架构里挑：arm64,x86_64（配合 --platform 用）")
    parser.add_argument("--flavor", choices=list(build_info.FLAVORS), default="dev",
                        help="构建风味（默认 dev）：dev/release 都用 release 库（优化+去符号）；"
                             "dev = debug 模板 + 强制日志 + 大厅构建戳；"
                             "release = release 模板 + 日志只落 error")
    parser.add_argument("--release", action="store_true",
                        help="等同于 --flavor release（旧写法，保留）")
    parser.add_argument("--profile", choices=["debug", "release"], default=None,
                        help="单独覆盖 cargo profile（默认跟随 flavor）")
    parser.add_argument("--export-mode", choices=["debug", "release"], default=None,
                        dest="export_mode",
                        help="单独覆盖 Godot 导出模板（默认跟随 flavor）")
    parser.add_argument("--export", action="store_true", help="编译后导出游戏包")
    parser.add_argument("--check", action="store_true", help="先跑 cargo check + clippy")
    parser.add_argument("--test", action="store_true", help="逐个 crate 跑 cargo test")
    # FMOD 默认开启：不开就完全没声音。`--fmod` 保留为兼容旧脚本的 no-op。
    parser.add_argument("--fmod", dest="fmod", action="store_true",
                        help="(兼容) 接 FMOD——现在是默认行为")
    parser.add_argument("--no-fmod", dest="fmod", action="store_false",
                        help="关闭 FMOD（没有声音，只在专门验证无音频构建时用）")
    parser.set_defaults(fmod=True)
    parser.add_argument("--bundle", action="store_true",
                        help="把 bundled/ 打进包；有 bundled/ 内容时也会自动启用")
    parser.add_argument("--no-bundle", action="store_true",
                        help="即使 bundled/ 有内容也不打进包（对外分享时用：本地能玩的内容不一定可分发）")
    parser.add_argument("--bundle-compress", choices=["auto", "none"], default="auto",
                        help="auto（默认）= 压成 payload，运行时解压；none = 原样进包，运行时只拷贝不解压")
    parser.add_argument("--split-arch", action="store_true",
                        help="Android 按 ABI 拆包：每个架构一个 APK（Vettura-<abi>.apk）")
    parser.add_argument("--garage", metavar="名称或目录",
                        help="默认车库：不给时自动挑（default_garage.txt → bundled/garage/ 首个 "
                             "→ mods/ 里首个非车目录）；也可给 bundled/garage/ 下的目录名或任意目录")
    parser.add_argument("--car", action="append", metavar="名称或目录",
                        help="内置车辆，可重复")
    parser.add_argument("--track", action="append", metavar="名称或目录",
                        help="内置赛道，可重复")
    parser.add_argument("--hud", default="auto", choices=["auto", "gt7", "telemetry", "broadcast", "retro", "endurance", "irdashies", "h2h", "blocks", "grandprix", "trackside", "racevision", "pitwall", "blade", "f1like", "racingline", "classic", "all"],
                        help="本次构建包含的 HUD 风格（默认 auto）")
    parser.add_argument("--jobs", "-j", type=int, default=0, help="cargo -j N")
    parser.add_argument("--godot", default=str(android_script.default_godot()),
                        help="Godot 可执行文件（导出用）")
    parser.add_argument("--yes", "-y", action="store_true", help="不询问，直接按参数执行")
    parser.add_argument("--dry-run", action="store_true", help="只打印计划，不真的编")
    parser.add_argument("--strict", action="store_true",
                        help="有目标不可用就直接失败（默认是跳过并继续编其它）")
    parser.add_argument("--list", action="store_true", help="列出平台×架构矩阵与可用性")
    return parser


def main() -> None:
    parser = build_parser()
    args = parser.parse_args()

    if args.list:
        print_matrix()
        return

    if args.action:
        plan = legacy_plan(args.action, args)
        plan.check = plan.check or args.check
        plan.test = plan.test or args.test
        raise SystemExit(execute(plan))

    plan = Plan(flavor=resolve_flavor(args), fmod=args.fmod, hud=args.hud, jobs=args.jobs,
                garage=args.garage or "", cars=args.car or [], tracks=args.track or [],
                bundle=args.bundle, no_bundle=args.no_bundle,
                bundle_compress=args.bundle_compress,
                split_arch=args.split_arch,
                godot=Path(args.godot).expanduser(), check=args.check,
                test=args.test, dry_run=args.dry_run, **plan_overrides(args))

    if args.arch and not args.platform:
        raise SystemExit("--arch 需要配合 --platform 用，例如 --platform macos --arch arm64")

    if args.platform:
        plan.variants = parse_platforms(args.platform, args.arch)
        plan.export = args.export
        if not plan.variants:
            raise SystemExit("平台/架构过滤后没有可编目标，用 --list 看矩阵")
        raise SystemExit(execute(plan))

    if args.export or args.check or args.test:
        # 只给了动作没给平台：默认当前宿主 + Android arm64（最常见的两条链）。
        plan.variants = [v for v in VARIANTS if is_native(v) or v.key == "android+arm64"]
        plan.export = args.export
        raise SystemExit(execute(plan))

    if not tui.interactive():
        if args.yes:
            # 非交互 + -y 但没给平台：按最常见的两条链执行（原生 + Android arm64）。
            plan.variants = [v for v in VARIANTS
                             if is_native(v) or v.key == "android+arm64"]
            raise SystemExit(execute(plan))
        parser.print_help()
        print("\n非交互环境：请用 --platform/--arch 指定目标，例如\n"
              "  python3 scripts/build.py --platform macos+arm64 --flavor dev --export --yes\n"
              "  python3 scripts/build.py --platform macos+arm64 --flavor release --export --yes\n"
              "  或先看矩阵：python3 scripts/build.py --list")
        return

    tui_plan = run_tui(plan)
    if tui_plan is None:
        raise SystemExit(1)
    raise SystemExit(execute(tui_plan))


if __name__ == "__main__":
    main()
