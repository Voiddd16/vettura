#!/usr/bin/env python3
"""把 FMOD Engine 2.02.22 运行期动态库拷进 Godot 导出目录 / APK。

发行版必须自带 FMOD runtime：native 侧（`ext/audio/`）只**动态链接** FMOD，SDK 二进制
不入库，所以打包时要把对应平台的 `fmod` / `fmodstudio`（以及 AC/mod 老 bank
依赖的 Distance Filter DSP 插件）复制到可执行文件旁边。

    cd scripts
    python3 pack_fmod.py --platform macos --dest "../dist/Vettura.app"
    python3 pack_fmod.py --platform windows --dest "../dist/windows"
    python3 pack_fmod.py --all --dest-root ../dist          # 桌面三个平台各一个子目录
    python3 pack_fmod.py --platform android --dest ../build/android/Vettura.apk

Android 不是"放到 exe 旁边"，而是必须进 APK 的 `lib/<abi>/`：导出模板的
`extractNativeLibs=false`，系统直接从 APK 里 mmap `.so`，所以注入的库要
**不压缩**（Stored）并按 4 KiB 页对齐——这里注入后用 `zipalign -p 4` 重排、
再用 debug keystore 重签（原签名在改包后必然失效）。

缓存里没有该平台 SDK 时会自动用 `.fmod.env` 里的账号去 fmod.com 下载
（跨平台打包就在本机拉 Windows/Linux 安装包）；加 `--offline` 则只用缓存。
"""

from __future__ import annotations

import argparse
import os
import shutil
import subprocess
import sys
import zipfile
from pathlib import Path

# 从 scripts/pack_fmod.py 入口转发进来时，sys.path[0] 是 scripts/（那里也有
# 同名 fetch_fmod.py 入口转发），必须把自己的目录排在前面才能拿到真实现。
sys.path.insert(0, str(Path(__file__).resolve().parent))
import fetch_fmod  # noqa: E402


def host_platform() -> str:
    return fetch_fmod.host_platform()


def resolve_dest(dest: Path, plat: str) -> Path:
    """Godot 导出的可执行文件所在目录。

    macOS 传 `.app` 时自动落到 `Contents/MacOS`（Godot 把 exe 与 GDExtension
    都放在那里，`@loader_path` rpath 就在同目录找 dylib）。
    """
    if dest.suffix == ".app":
        return dest / "Contents" / "MacOS"
    return dest


def is_debug_library(name: str) -> bool:
    """调试变体会在名字里带大写的 `L`（`libfmodL` / `fmodL.dll`）。"""
    return "fmodL" in name or "fmodstudioL" in name


def select_files(runtime: Path, plat: str, profile: str) -> list[str]:
    """按 release/debug 变体挑出要随游戏分发的文件。

    Linux 的库名带版本号（`libfmod.so.13`），SONAME 也是它，所以按后缀整体拷贝，
    不逐个枚举固定文件名。
    """
    if plat == "windows":
        wanted = lambda name: name.endswith(".dll")
    elif plat == "macos":
        wanted = lambda name: name.endswith(".dylib")
    else:
        wanted = lambda name: ".so" in name

    selected: list[str] = []
    for path in sorted(runtime.iterdir()):
        if not path.is_file():
            continue
        name = path.name
        if name == fetch_fmod.PLUGIN_NAME[plat]:
            selected.append(name)
            continue
        if not wanted(name):
            continue  # 跳过 import library（*.lib）
        debug = is_debug_library(name)
        if profile == "release" and debug:
            continue
        if profile == "debug" and not debug:
            continue
        selected.append(name)
    return selected


def ensure_runtime(plat: str, cache: Path, offline: bool, arch: str | None = None) -> Path:
    """保证 `runtime/<plat>`（Android 是 `runtime/android/<abi>`）里的库齐全。"""
    runtime = fetch_fmod.runtime_dir_for(cache, plat)
    if not fetch_fmod.runtime_ready(plat, cache):
        token = user = None
        if not offline:
            user, password = fetch_fmod.load_credentials()
            token = fetch_fmod.login(user, password)
        fetch_fmod.fetch_platform(
            plat, cache, token, user, allow_download=not offline, arch=arch
        )
        return fetch_fmod.runtime_dir_for(cache, plat)

    print(f"[cache] runtime 已齐：{runtime}")
    # 插件是单独产物：缓存里缺就尝试用已解压 SDK 补编（Windows 需要在 Windows 上编）。
    plugin = fetch_fmod.PLUGIN_NAME[plat]
    directories: list[tuple[Path, str | None]] = (
        [(runtime / abi, abi) for abi in fetch_fmod.ANDROID_ABIS]
        if plat == "android"
        else [(runtime, None)]
    )
    if all((directory / plugin).is_file() for directory, _ in directories):
        return runtime
    api_dir = fetch_fmod.unpacked_api(plat, cache)
    if api_dir is None:
        return runtime
    for directory, abi in directories:
        if not (directory / plugin).is_file():
            fetch_fmod.build_plugin(api_dir, plat, directory, abi=abi)
    return runtime


def pack(plat: str, dest: Path, profile: str, cache: Path, offline: bool,
         arch: str | None = None, abis: list[str] | None = None) -> int:
    """平台分发入口；Android 走注入 APK 的那条路。"""
    if plat == "android":
        ensure_runtime(plat, cache, offline)
        return pack_android(dest, profile, cache, abis or list(fetch_fmod.ANDROID_ABIS), arch)

    runtime = ensure_runtime(plat, cache, offline, arch)
    names = select_files(runtime, plat, profile)
    if not any(not is_debug_library(name) for name in names):
        sys.exit(f"[fail] {plat} 没有可分发的运行期库：{runtime}")

    dest.mkdir(parents=True, exist_ok=True)
    for name in names:
        source = runtime / name
        if not source.is_file():
            sys.exit(f"[fail] {plat} runtime 缺少 {name}：{source}")
        shutil.copy2(source, dest / name)

    if fetch_fmod.PLUGIN_NAME[plat] not in names:
        print(f"[warn] 缺少 DSP 插件 {fetch_fmod.PLUGIN_NAME[plat]}（老 AC/mod bank 会报 ERR_PLUGIN_MISSING）")

    total = sum((dest / name).stat().st_size for name in names) / 1e6
    print(f"[ok] {plat} → {dest}（{len(names)} 个文件，{total:.1f} MB）")
    for name in names:
        print(f"       {name}")
    return 0


# ----------------------------------------------------------------- Android APK

def build_tools(name: str) -> Path:
    """`zipalign` / `apksigner`：优先 Android SDK build-tools 的最新版本。"""
    roots = []
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        if os.environ.get(key):
            roots.append(Path(os.environ[key]))
    roots += [Path.home() / "Library" / "Android" / "sdk", Path.home() / "Android" / "sdk"]

    for root in roots:
        build_tools_dir = root / "build-tools"
        if not build_tools_dir.is_dir():
            continue
        for version in sorted(build_tools_dir.iterdir(), reverse=True):
            tool = version / name
            if tool.is_file():
                return tool
    found = shutil.which(name)
    if found:
        return Path(found)
    sys.exit(f"找不到 {name}：请装 Android SDK build-tools（scripts/android.py sdk）")


def editor_settings_path() -> Path | None:
    """Godot 编辑器设置文件：版本号就在文件名里（`editor_settings-4.8.tres`）。

    升级引擎后旧名字（`...-4.7.tres`）就不存在了，硬编码版本会让 APK 重签悄悄
    回落到 `~/.android/debug.keystore`（多数机器上恰好也是同一把 key，所以很难
    发现）。这里扫目录取**版本最高**的一份，4.7 / 4.8 / 以及以后的 4.9 都读得到。
    """
    import platform as host

    home = Path.home()
    if host.system() == "Darwin":
        directory = home / "Library" / "Application Support" / "Godot"
    elif host.system() == "Windows":
        directory = home / "AppData" / "Roaming" / "Godot"
    else:
        directory = home / ".local" / "share" / "godot"

    def version_key(path: Path) -> tuple[int, ...]:
        stem = path.name.removeprefix("editor_settings-").removesuffix(".tres")
        try:
            return tuple(int(part) for part in stem.split("."))
        except ValueError:
            return ()

    found = sorted(directory.glob("editor_settings-4.*.tres"), key=version_key)
    return found[-1] if found else None


def android_keystore() -> tuple[Path, str, str]:
    """APK 重签用的 keystore —— 与 Godot 导出调试包时用的是同一把 debug key。

    优先读编辑器设置（`export/android/debug_keystore*`），否则回落到
    `~/.android/debug.keystore`（别名/口令都是 Android 的约定值）。
    """
    import re

    home = Path.home()
    settings = editor_settings_path()

    values: dict[str, str] = {}
    if settings is not None and settings.is_file():
        for line in settings.read_text(encoding="utf-8").splitlines():
            match = re.match(r'^(export/android/debug_keystore(?:_user|_pass)?)\s*=\s*"(.*)"$', line)
            if match:
                values[match.group(1)] = match.group(2)

    keystore = Path(values.get("export/android/debug_keystore") or home / ".android" / "debug.keystore")
    user = values.get("export/android/debug_keystore_user", "androiddebugkey")
    password = values.get("export/android/debug_keystore_pass", "android")
    if not keystore.is_file():
        sys.exit(f"找不到 debug keystore：{keystore}（用 Godot 导出一次调试包即可生成）")
    return keystore, user, password


def apk_lib_abis(apk: Path) -> list[str]:
    """APK 里已经有哪些 ABI 的 native 库（`lib/<abi>/*.so`）。"""
    with zipfile.ZipFile(apk) as archive:
        abis = []
        for name in archive.namelist():
            parts = name.split("/")
            if len(parts) >= 3 and parts[0] == "lib" and parts[2].endswith(".so"):
                if parts[1] not in abis:
                    abis.append(parts[1])
    return abis


def inject_into_apk(apk: Path, additions: dict[str, Path]) -> None:
    """把 `.so` 写进 APK 的 `lib/<abi>/`，不压缩（系统要直接 mmap）。

    改包会让原签名失效，所以顺手丢掉旧的签名文件，稍后统一重签。
    """
    import time

    temporary = apk.with_name(apk.name + ".inject.tmp")
    with zipfile.ZipFile(apk) as source, zipfile.ZipFile(temporary, "w") as target:
        for info in source.infolist():
            name = info.filename
            signature_file = name.startswith("META-INF/") and (
                name == "META-INF/MANIFEST.MF" or name.endswith((".SF", ".RSA", ".DSA", ".EC"))
            )
            if signature_file or name in additions:
                continue
            entry = zipfile.ZipInfo(name, date_time=info.date_time)
            entry.compress_type = info.compress_type
            entry.external_attr = info.external_attr
            target.writestr(entry, source.read(name))
        for name, path in additions.items():
            entry = zipfile.ZipInfo(name, date_time=time.localtime()[:6])
            entry.compress_type = zipfile.ZIP_STORED
            entry.external_attr = 0o644 << 16
            target.writestr(entry, path.read_bytes())
    temporary.replace(apk)


def align_and_sign(apk: Path) -> None:
    """`zipalign -p 4` + `apksigner sign`（debug keystore，与导出时同一把）。"""
    zipalign = build_tools("zipalign")
    aligned = apk.with_name(apk.name + ".aligned.tmp")
    print(f"$ {zipalign} -f -p 4 {apk.name}")
    subprocess.run([str(zipalign), "-f", "-p", "4", str(apk), str(aligned)], check=True)
    aligned.replace(apk)

    keystore, user, password = android_keystore()
    apksigner = build_tools("apksigner")
    print(f"$ {apksigner} sign --ks {keystore.name} --ks-key-alias {user}")
    subprocess.run(
        [
            str(apksigner), "sign",
            "--ks", str(keystore),
            "--ks-key-alias", user,
            "--ks-pass", f"pass:{password}",
            "--key-pass", f"pass:{password}",
            str(apk),
        ],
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


def pack_android(dest: Path, profile: str, cache: Path, abis: list[str], arch: str | None = None) -> int:
    """把 Android 运行期库放进 APK（或 jniLibs 风格的目录）。

    `dest` 是 `.apk` 时按 APK 里已有的 ABI 注入；是目录时按 `<dest>/<abi>/` 铺开
    （给将来切 gradle build 的 jniLibs 用）。
    """
    if arch:
        wanted = [fetch_fmod.android_abi(arch)]
    else:
        wanted = list(abis)

    if dest.suffix == ".apk":
        if not dest.is_file():
            sys.exit(f"APK 不存在：{dest}（先跑 scripts/android.py export）")
        present = apk_lib_abis(dest)
        targets = [abi for abi in wanted if abi in present]
        if not targets:
            sys.exit(f"APK 里没有可注入的 ABI（已有 {present or '无'}；请求 {wanted}）")
        additions: dict[str, Path] = {}
        for abi in targets:
            runtime = fetch_fmod.runtime_dir_for(cache, "android", abi)
            names = select_files(runtime, "android", profile)
            if not any(not is_debug_library(name) for name in names):
                sys.exit(f"[fail] android {abi} 没有可分发的运行期库：{runtime}")
            for name in names:
                additions[f"lib/{abi}/{name}"] = runtime / name
        missing = [name for name in additions if not additions[name].is_file()]
        if missing:
            sys.exit(f"[fail] runtime 缺少 {missing}")
        inject_into_apk(dest, additions)
        align_and_sign(dest)
        total = sum(path.stat().st_size for path in additions.values()) / 1e6
        print(f"[ok] android → {dest}（{len(additions)} 个库，{total:.1f} MB，ABI {targets}）")
        for name in sorted(additions):
            print(f"       {name}")
        if fetch_fmod.PLUGIN_NAME["android"] not in {Path(name).name for name in additions}:
            print("[warn] 缺少 DSP 插件 libfmod_distance_filter.so（老 AC/mod bank 会报 ERR_PLUGIN_MISSING）")
        return 0

    dest.mkdir(parents=True, exist_ok=True)
    count = 0
    for abi in wanted:
        runtime = fetch_fmod.runtime_dir_for(cache, "android", abi)
        names = select_files(runtime, "android", profile)
        if not names:
            sys.exit(f"[fail] android {abi} 没有可分发的运行期库：{runtime}")
        target_dir = dest / abi
        target_dir.mkdir(parents=True, exist_ok=True)
        for name in names:
            shutil.copy2(runtime / name, target_dir / name)
            count += 1
        print(f"[ok] android {abi} → {target_dir}（{len(names)} 个库）")
    print(f"[ok] android → {dest}（共 {count} 个库）")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Copy the FMOD runtime libraries into a game export / APK")
    parser.add_argument("--platform", action="append", choices=sorted(fetch_fmod.PLATFORMS),
                        help="目标平台，可重复（android 必须显式指定）")
    parser.add_argument("--all", action="store_true", help="打包桌面三个平台（Android 单独指定）")
    parser.add_argument("--dest", type=Path,
                        help="导出目录 / macOS .app / Android 的 .apk（或 jniLibs 目录）")
    parser.add_argument("--dest-root", type=Path, help="与 --all 搭配：每个平台一个子目录")
    parser.add_argument("--profile", choices=["release", "debug", "both"], default="release", help="拷贝哪个变体（默认 release）")
    parser.add_argument("--arch", help="目标架构：x86_64 / x64 / arm64 / arm64-v8a ...（默认宿主机或 APK 里的 ABI）")
    parser.add_argument("--abi", action="append", help="Android ABI，可重复（默认 arm64-v8a + x86_64）")
    parser.add_argument("--offline", action="store_true", help="不下载，只用本地缓存（CI 用）")
    args = parser.parse_args()

    if args.all and args.dest_root is None:
        sys.exit("--all 需要 --dest-root")
    if not args.all and args.dest is None:
        sys.exit("需要 --dest（导出目录 / .app / .apk）")
    if args.dest is not None and args.dest_root is not None:
        sys.exit("--dest 与 --dest-root 二选一")

    cache = Path(os.environ.get("FMOD_CACHE_DIR", fetch_fmod.repo_root() / ".cache" / "fmod"))
    plats = list(fetch_fmod.DESKTOP_PLATFORMS) if args.all else (args.platform or [host_platform()])

    for plat in plats:
        dest = resolve_dest(args.dest_root / plat if args.all else args.dest, plat)
        pack(plat, dest, args.profile, cache, args.offline, args.arch, args.abi)

    if "android" in plats:
        print("[next] Android 端可直接 adb install -r 这个 APK；libfmod 已在 lib/<abi>/ 里并重签")
    else:
        print("[next] 重新导出 / 启动游戏即可；FMOD runtime 由 dyld / dll 搜索路径在同目录找到")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
