#!/usr/bin/env python3
"""准备生成的 addons/fmod：官方 SDK → 编译 GDExtension → 安装运行库/AAR → 写就绪戳。

仅做编排；下载/进度/校验/解压复用 scripts/tools/fetch.py 与 fetch_fmod.py。
当前自动构建支持 macOS 宿主（macOS universal，可附加 Android arm64/x86_64）。
生成的 addons/fmod 与 .cache 都不入库。
"""

from __future__ import annotations

import argparse
import datetime as dt
import hashlib
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "scripts" / "tools"))
import fetch_fmod  # noqa: E402
from fetch import FetchError, sha256_file  # noqa: E402

PLUGIN_REPO = "https://github.com/Voiddd16/fmod-gdextension.git"
PLUGIN_BRANCH = "feat/event-velocity"
PLUGIN_COMMIT = "9ed6926264610e0a3f7cab22347e84f489108277"
CACHE = ROOT / ".cache" / "fmod"
REPO = ROOT / ".cache" / "fmod-gdextension-build"
TOOLS = ROOT / ".cache" / "fmod-build-tools"
SCONS_CACHE = ROOT / ".cache" / "fmod-scons-cache"
LOG_DIR = CACHE / "build-logs"
ADDON = ROOT / "addons" / "fmod"
OVERLAY = Path(__file__).resolve().parent / "fmod_overlay"


def log(level: str, message: str) -> None:
    print(f"[prepare-fmod] {level} {message}", flush=True)


def run(cmd: list[str], *, cwd: Path | None = None, env: dict[str, str] | None = None,
        log_name: str) -> None:
    LOG_DIR.mkdir(parents=True, exist_ok=True)
    log_file = LOG_DIR / log_name
    with log_file.open("w", encoding="utf-8") as sink:
        completed = subprocess.run(cmd, cwd=cwd, env=env, stdout=sink,
                                   stderr=subprocess.STDOUT, text=True)
    if completed.returncode != 0:
        tail = "\n".join(log_file.read_text(errors="replace").splitlines()[-25:])
        raise FetchError(f"命令失败（exit {completed.returncode}），见 {log_file}：\n{tail}")


def ensure_source() -> None:
    if not (REPO / ".git").exists():
        log("INFO", f"克隆插件源码 {PLUGIN_REPO} @ {PLUGIN_BRANCH}")
        run(["git", "clone", "--depth", "1", "--branch", PLUGIN_BRANCH, PLUGIN_REPO, str(REPO)],
            log_name="clone-plugin.log")
    head = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=REPO, text=True).strip()
    if head != PLUGIN_COMMIT:
        raise FetchError(f"插件源码提交不匹配：锁 {PLUGIN_COMMIT}，实际 {head}（{REPO}）")
    if not (REPO / "godot-cpp" / "SConstruct").is_file():
        log("INFO", "初始化 godot-cpp 子模块")
        run(["git", "submodule", "update", "--init", "--depth", "1", "godot-cpp"],
            cwd=REPO, log_name="submodule-godot-cpp.log")


def scons_env() -> dict[str, str]:
    env = os.environ.copy()
    env["PYTHONPATH"] = str(TOOLS) + (os.pathsep + env["PYTHONPATH"] if env.get("PYTHONPATH") else "")
    env["SCONS_CACHE"] = str(SCONS_CACHE)
    return env


def ensure_scons() -> dict[str, str]:
    env = scons_env()
    probe = subprocess.run([sys.executable, "-c", "import SCons"], env=env,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    if probe.returncode != 0:
        log("INFO", "安装 SCons 到 .cache/fmod-build-tools")
        TOOLS.mkdir(parents=True, exist_ok=True)
        run([sys.executable, "-m", "pip", "install", "--quiet", "--target", str(TOOLS), "scons"],
            env=env, log_name="install-scons.log")
    return env


def _patch_macos_include(repo: Path) -> None:
    """本机 CLT 的 clang 不会自动加入 SDK 内的 libc++ 头；给缓存 SConstruct 加可选 include。"""
    sconstruct = repo / "SConstruct"
    text = sconstruct.read_text()
    if "FMOD_BUILD_EXTRA_INCLUDE" in text:
        return
    needle = 'env = SConscript("godot-cpp/SConstruct", {"api_version": "4.6"})\n'
    addition = needle + (
        '\n_extra = os.environ.get("FMOD_BUILD_EXTRA_INCLUDE", "").strip()\n'
        'if _extra:\n    env.Append(CCFLAGS=["-I" + _extra])\n')
    if needle not in text:
        raise FetchError("无法在缓存 SConstruct 中注入本机 libc++ include 兼容参数")
    sconstruct.write_text(text.replace(needle, addition, 1))


def ensure_sdk(plat: str, force: bool = False) -> Path:
    version = fetch_fmod.DEFAULT_VERSION
    expected = fetch_fmod.load_archive_sha256(version, plat)
    _, suffix = fetch_fmod.PLATFORMS[plat]
    archive = CACHE / "archives" / f"fmodstudioapi{version}{suffix}"
    cached_ok = archive.is_file() and sha256_file(archive) == expected
    token = user = None
    if force or not cached_ok:
        user, password = fetch_fmod.load_credentials()
        token = fetch_fmod.login(user, password)
        log("INFO", f"下载官方 FMOD {version} {plat}")
    else:
        log("CACHE", f"官方归档校验通过 {archive.name}")
    return fetch_fmod.fetch_platform(plat, version, CACHE, token=token, user=user,
                                     allow_download=bool(token), force=force,
                                     expected_sha256=expected)


def _symlink_sdk(repo: Path, name: str, api_dir: Path) -> None:
    libs = repo / "libs"
    libs.mkdir(exist_ok=True)
    link = libs / name
    target = os.path.relpath(api_dir, libs)
    if link.is_symlink():
        if os.readlink(link) == target:
            return
        link.unlink()
    elif link.exists():
        shutil.rmtree(link)
    os.symlink(target, link)


def build_macos(api_dir: Path) -> None:
    env = ensure_scons()
    _symlink_sdk(REPO, "osx", api_dir)
    sdk = subprocess.check_output(["xcrun", "--show-sdk-path"], text=True).strip()
    include = Path(sdk) / "usr/include/c++/v1"
    if include.is_dir():
        _patch_macos_include(REPO)
        env["FMOD_BUILD_EXTRA_INCLUDE"] = str(include)
    jobs = str(os.cpu_count() or 4)
    for target in ("editor", "template_debug", "template_release"):
        log("BUILD", f"macOS universal {target}")
        run([sys.executable, "-m", "SCons", "platform=macos", "arch=universal",
             f"target={target}", f"-j{jobs}", "fmod_lib_dir=libs/"],
            cwd=REPO, env=env, log_name=f"macos-{target}.log")
    _compile_distance_filter_macos(api_dir)


def _compile_distance_filter_macos(api_dir: Path) -> None:
    source = api_dir / "core/examples/plugins/fmod_distance_filter.cpp"
    out = CACHE / "build/macos/libfmod_distance_filter.dylib"
    out.parent.mkdir(parents=True, exist_ok=True)
    env = os.environ.copy()
    env["CPLUS_INCLUDE_PATH"] = str(api_dir / "core/inc")
    log("BUILD", "macOS Distance Filter（官方 2.03.16 源码，universal）")
    run(["clang++", "-std=c++17", "-O2", "-dynamiclib", "-arch", "x86_64", "-arch", "arm64",
         f"-I{api_dir / 'core/inc'}", str(source), "-o", str(out)],
        env=env, log_name="distance-filter-macos.log")


def ensure_ndk() -> Path:
    candidates = [os.environ.get("ANDROID_NDK_ROOT"), os.environ.get("ANDROID_NDK_HOME")]
    sdk = Path(os.environ.get("ANDROID_HOME", Path.home() / "Library/Android/sdk"))
    if (sdk / "ndk").is_dir():
        candidates.extend(sorted((p for p in (sdk / "ndk").iterdir() if p.is_dir()), reverse=True))
    for value in candidates:
        if value and (Path(value) / "toolchains/llvm/prebuilt").is_dir():
            return Path(value)
    raise FetchError("找不到 Android NDK（设置 ANDROID_NDK_ROOT 或安装 NDK 28.x）")


def build_android(api_dir: Path, mac_api_dir: Path) -> None:
    env = ensure_scons()
    ndk = ensure_ndk()
    env["ANDROID_NDK_ROOT"] = env["ANDROID_NDK_HOME"] = str(ndk)
    _symlink_sdk(REPO, "android", api_dir)
    jobs = str(os.cpu_count() or 4)
    for target in ("template_debug", "template_release"):
        for arch in ("arm64", "x86_64"):
            log("BUILD", f"Android {arch} {target}")
            run([sys.executable, "-m", "SCons", "platform=android", f"arch={arch}",
                 f"target={target}", f"-j{jobs}", "fmod_lib_dir=libs/"],
                cwd=REPO, env=env, log_name=f"android-{arch}-{target}.log")
    source = mac_api_dir / "core/examples/plugins/fmod_distance_filter.cpp"
    if not source.is_file():
        raise FetchError(f"缺少官方 Distance Filter 源码：{source}")
    bin_dir = ndk / "toolchains/llvm/prebuilt/darwin-x86_64/bin"
    for abi, compiler in (("arm64", "aarch64-linux-android24-clang++"),
                          ("x86_64", "x86_64-linux-android24-clang++")):
        out = CACHE / "build/android" / abi / "libfmod_distance_filter.so"
        out.parent.mkdir(parents=True, exist_ok=True)
        run([str(bin_dir / compiler), "-std=c++17", "-O2", "-shared", "-fPIC",
             f"-I{mac_api_dir / 'core/inc'}", str(source), "-o", str(out)],
            log_name=f"distance-filter-android-{abi}.log")


def package_android(api_dir: Path) -> None:
    native = REPO / "demo/addons/fmod/libs/android"
    templates = {v: ADDON / f"libs/android/fmod-{v}.aar" for v in ("debug", "release")}
    if not all(p.is_file() for p in templates.values()):
        raise FetchError("缺少 AAR 模板；请先在可正常访问 Gradle 依赖的环境运行 "
                         "android-plugin/gradlew :library:assemble")
    out_dir = CACHE / "build/android"
    out_dir.mkdir(parents=True, exist_ok=True)
    for variant, target, lfix in (("debug", "template_debug", "L"),
                                  ("release", "template_release", "")):
        replacements: dict[str, Path] = {"libs/fmod.jar": api_dir / "core/lib/fmod.jar"}
        for arch, abi in (("arm64", "arm64-v8a"), ("x86_64", "x86_64")):
            replacements[f"jni/{abi}/libGodotFmod.android.{target}.{arch}.so"] = (
                native / arch / f"libGodotFmod.android.{target}.{arch}.so")
            replacements[f"jni/{abi}/libfmod{lfix}.so"] = api_dir / f"core/lib/{abi}/libfmod{lfix}.so"
            replacements[f"jni/{abi}/libfmodstudio{lfix}.so"] = (
                api_dir / f"studio/lib/{abi}/libfmodstudio{lfix}.so")
        out = out_dir / f"fmod-{variant}.aar"
        with zipfile.ZipFile(templates[variant]) as zin, zipfile.ZipFile(
                out, "w", compression=zipfile.ZIP_DEFLATED) as zout:
            names = set()
            for info in zin.infolist():
                names.add(info.filename)
                data = (replacements[info.filename].read_bytes() if info.filename in replacements
                        else zin.read(info))
                entry = zipfile.ZipInfo(info.filename, date_time=info.date_time)
                entry.compress_type = info.compress_type
                entry.external_attr = info.external_attr
                zout.writestr(entry, data)
            if set(replacements) - names:
                raise FetchError(f"{templates[variant].name} 缺少待替换条目")
        log("OK", f"生成 Android AAR {out.name}")


def install(platforms: list[str]) -> None:
    source_addon = REPO / "demo/addons/fmod"
    if not ADDON.exists():
        shutil.copytree(source_addon, ADDON, ignore=shutil.ignore_patterns("libs", ".gitignore"))
    for item in OVERLAY.iterdir():
        if item.is_file():
            shutil.copy2(item, ADDON / item.name)
    if "macos" in platforms:
        dest = ADDON / "libs/macos"
        if dest.exists():
            shutil.rmtree(dest)
        shutil.copytree(source_addon / "libs/macos", dest)
        (ADDON / "plugins/macos").mkdir(parents=True, exist_ok=True)
        shutil.copy2(CACHE / "build/macos/libfmod_distance_filter.dylib",
                     ADDON / "plugins/macos/libfmod_distance_filter.dylib")
    if "android" in platforms:
        for arch in ("arm64", "x86_64"):
            target = ADDON / f"plugins/android/{arch}"
            target.mkdir(parents=True, exist_ok=True)
            shutil.copy2(CACHE / f"build/android/{arch}/libfmod_distance_filter.so",
                         target / "libfmod_distance_filter.so")
        dest = ADDON / "libs/android"
        dest.mkdir(parents=True, exist_ok=True)
        for variant in ("debug", "release"):
            shutil.copy2(CACHE / f"build/android/fmod-{variant}.aar", dest / f"fmod-{variant}.aar")


def write_stamp(platforms: list[str]) -> None:
    stamp = {
        "fmod_version": fetch_fmod.DEFAULT_VERSION,
        "plugin_commit": PLUGIN_COMMIT,
        "platforms": platforms,
        "built_at": dt.datetime.now(dt.timezone.utc).isoformat(),
    }
    (ADDON / ".ready.json").write_text(json.dumps(stamp, indent=2) + "\n", encoding="utf-8")
    log("OK", f"addons/fmod 就绪：{', '.join(platforms)}")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--android", action="store_true", help="同时构建并安装 Android AAR")
    parser.add_argument("--force", action="store_true", help="强制重新下载官方归档")
    parser.add_argument("--check", action="store_true", help="只检查就绪戳，不构建")
    args = parser.parse_args(argv)
    platforms = ["macos"] + (["android"] if args.android else [])
    try:
        if platform.system() != "Darwin":
            raise FetchError("当前自动构建仅支持 macOS 宿主（可附加 Android）")
        if args.check:
            stamp = json.loads((ADDON / ".ready.json").read_text(encoding="utf-8"))
            ok = (stamp.get("fmod_version") == fetch_fmod.DEFAULT_VERSION
                  and stamp.get("plugin_commit") == PLUGIN_COMMIT
                  and set(platforms).issubset(stamp.get("platforms", [])))
            log("OK" if ok else "ERROR", "就绪" if ok else "addons/fmod 缺少或版本不符")
            return 0 if ok else 1
        mac_api = ensure_sdk("macos", force=args.force)
        ensure_source()
        build_macos(mac_api)
        if args.android:
            android_api = ensure_sdk("android", force=args.force)
            build_android(android_api, mac_api)
            package_android(android_api)
        install(platforms)
        write_stamp(platforms)
        return 0
    except (FetchError, OSError, ValueError, KeyError) as error:
        log("ERROR", str(error))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
