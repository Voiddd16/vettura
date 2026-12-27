#!/usr/bin/env python3
"""准备生成的 addons/fmod：官方 SDK → 编译 GDExtension → 安装运行库 → 写就绪戳。

仅做编排；下载/进度/校验/解压复用 scripts/tools/fetch.py 与 fetch_fmod.py。
支持 macOS、Linux、Windows 原生宿主；Android AAR 自动化不是本脚本的目标。
生成的 addons/fmod 与 .cache 都不入库。
"""
from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import platform
import shutil
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))
sys.path.insert(0, str(ROOT / "scripts" / "tools"))
import fetch_fmod  # noqa: E402
from fetch import FetchError, sha256_file  # noqa: E402

PLUGIN_REPO = "https://github.com/Voiddd16/fmod-gdextension.git"
PLUGIN_BRANCH = "feat/event-velocity"
PLUGIN_COMMIT = "9ed6926264610e0a3f7cab22347e84f489108277"
CACHE = Path(os.environ.get("VETTURA_FMOD_CACHE_DIR", ROOT / ".cache" / "fmod"))
REPO = Path(os.environ.get("VETTURA_FMOD_PLUGIN_DIR", ROOT / ".cache" / "fmod-gdextension-build"))
TOOLS = Path(os.environ.get("VETTURA_FMOD_TOOLS_DIR", ROOT / ".cache" / "fmod-build-tools"))
SCONS_CACHE = Path(os.environ.get("VETTURA_FMOD_SCONS_CACHE", ROOT / ".cache" / "fmod-scons-cache"))
LOG_DIR = CACHE / "build-logs"
ADDON = Path(os.environ.get("VETTURA_FMOD_ADDON_DIR", ROOT / "addons" / "fmod"))
OVERLAY = Path(__file__).resolve().parent / "fmod_overlay"
DESKTOP = ("macos", "linux", "windows")


def log(level: str, message: str) -> None:
    print(f"[prepare-fmod] {level} {message}", flush=True)


def host_platform() -> str:
    return {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}.get(
        platform.system(), platform.system().lower())


def host_arch() -> str:
    machine = platform.machine().lower()
    if platform.system() == "Windows":
        return "arm64" if machine in ("arm64", "aarch64") else "x86_64"
    return "arm64" if machine in ("arm64", "aarch64") else "x86_64"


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
        log("INFO", "安装 SCons 到缓存工具目录")
        TOOLS.mkdir(parents=True, exist_ok=True)
        run([sys.executable, "-m", "pip", "install", "--quiet", "--target", str(TOOLS), "scons"],
            env=env, log_name="install-scons.log")
    return env


def _patch_macos_include(repo: Path) -> None:
    """本机 CLT 的 clang 若不会自动加入 SDK 内 libc++ 头，给缓存 SConstruct 加可选 include。"""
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


def _link_sdk(repo: Path, name: str, api_dir: Path) -> None:
    libs = repo / "libs"
    libs.mkdir(exist_ok=True)
    link = libs / name
    if link.is_symlink():
        if os.readlink(link) == os.path.relpath(api_dir, libs):
            return
        link.unlink()
    elif link.exists():
        if link.is_dir():
            shutil.rmtree(link)
        else:
            link.unlink()
    if platform.system() == "Windows":
        shutil.copytree(api_dir, link)
    else:
        os.symlink(os.path.relpath(api_dir, libs), link)


def _scons_targets(targets: tuple[str, ...], platform_name: str, arch: str,
                   env: dict[str, str], prefix: str) -> None:
    jobs = str(os.cpu_count() or 4)
    for target in targets:
        log("BUILD", f"{platform_name} {arch} {target}")
        run([sys.executable, "-m", "SCons", f"platform={platform_name}", f"arch={arch}",
             f"target={target}", f"-j{jobs}", "fmod_lib_dir=libs/"],
            cwd=REPO, env=env, log_name=f"{prefix}-{arch}-{target}.log")


def build_macos(api_dir: Path) -> None:
    env = ensure_scons()
    _link_sdk(REPO, "osx", api_dir)
    sdk = subprocess.check_output(["xcrun", "--show-sdk-path"], text=True).strip()
    include = Path(sdk) / "usr/include/c++/v1"
    if include.is_dir():
        _patch_macos_include(REPO)
        env["FMOD_BUILD_EXTRA_INCLUDE"] = str(include)
    _scons_targets(("editor", "template_debug", "template_release"), "macos", "universal",
                   env, "macos")
    source = api_dir / "core/examples/plugins/fmod_distance_filter.cpp"
    out = CACHE / "build/macos/libfmod_distance_filter.dylib"
    out.parent.mkdir(parents=True, exist_ok=True)
    cenv = os.environ.copy()
    cenv["CPLUS_INCLUDE_PATH"] = str(api_dir / "core/inc")
    log("BUILD", "macOS Distance Filter（官方源码，universal）")
    run(["clang++", "-std=c++17", "-O2", "-dynamiclib", "-arch", "x86_64", "-arch", "arm64",
         f"-I{api_dir / 'core/inc'}", str(source), "-o", str(out)],
        env=cenv, log_name="distance-filter-macos.log")


def build_linux(api_dir: Path) -> None:
    env = ensure_scons()
    _link_sdk(REPO, "linux", api_dir)
    arch = host_arch()
    _scons_targets(("editor", "template_debug", "template_release"), "linux", arch, env, "linux")
    source = api_dir / "core/examples/plugins/fmod_distance_filter.cpp"
    out = CACHE / "build/linux" / arch / "libfmod_distance_filter.so"
    out.parent.mkdir(parents=True, exist_ok=True)
    compiler = shutil.which("clang++") or shutil.which("g++") or "c++"
    log("BUILD", f"Linux {arch} Distance Filter（官方源码）")
    run([compiler, "-std=c++17", "-O2", "-shared", "-fPIC", f"-I{api_dir / 'core/inc'}",
         str(source), "-o", str(out)], log_name=f"distance-filter-linux-{arch}.log")


def build_windows(api_dir: Path) -> None:
    env = ensure_scons()
    _link_sdk(REPO, "windows", api_dir)
    arch = host_arch()
    _scons_targets(("editor", "template_debug", "template_release"), "windows", arch, env, "windows")
    source = api_dir / "core/examples/plugins/fmod_distance_filter.cpp"
    out = CACHE / "build/windows" / arch / "fmod_distance_filter.dll"
    out.parent.mkdir(parents=True, exist_ok=True)
    log("BUILD", f"Windows {arch} Distance Filter（官方源码）")
    run(["cl", "/nologo", "/LD", "/O2", f"/I{api_dir / 'core/inc'}", str(source),
         f"/Fe:{out}"], env=env, log_name=f"distance-filter-windows-{arch}.log")


def install(plat: str) -> None:
    source_addon = REPO / "demo/addons/fmod"
    if not ADDON.exists():
        shutil.copytree(source_addon, ADDON, ignore=shutil.ignore_patterns("libs", ".gitignore"))
    for item in OVERLAY.iterdir():
        if item.is_file():
            shutil.copy2(item, ADDON / item.name)
    arch = host_arch()
    if plat == "macos":
        dest = ADDON / "libs/macos"
        if dest.exists():
            shutil.rmtree(dest)
        shutil.copytree(source_addon / "libs/macos", dest)
        (ADDON / "plugins/macos").mkdir(parents=True, exist_ok=True)
        shutil.copy2(CACHE / "build/macos/libfmod_distance_filter.dylib",
                     ADDON / "plugins/macos/libfmod_distance_filter.dylib")
    elif plat == "linux":
        _install_arch_libs(source_addon, "linux", arch, "libfmod_distance_filter.so")
    elif plat == "windows":
        _install_arch_libs(source_addon, "windows", arch, "fmod_distance_filter.dll")


def _install_arch_libs(source_addon: Path, plat: str, arch: str, filter_name: str) -> None:
    src = source_addon / "libs" / plat / arch
    if not src.is_dir():
        raise FetchError(f"插件构建产物缺失：{src}")
    dest = ADDON / "libs" / plat / arch
    if dest.exists():
        shutil.rmtree(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(src, dest)
    plugin_dest = ADDON / "plugins" / plat / arch
    plugin_dest.mkdir(parents=True, exist_ok=True)
    built_plugin = CACHE / "build" / plat / arch
    if plat == "linux":
        shutil.copy2(built_plugin / filter_name, plugin_dest / filter_name)
    else:
        shutil.copy2(built_plugin / filter_name, plugin_dest / filter_name)


def stamp_path() -> Path:
    return ADDON / ".ready.json"


def is_ready(plat: str) -> tuple[bool, str]:
    path = stamp_path()
    if not path.is_file():
        return False, f"缺少就绪戳 {path}"
    try:
        stamp = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        return False, f"就绪戳无法读取：{error}"
    if stamp.get("fmod_version") != fetch_fmod.DEFAULT_VERSION:
        return False, "FMOD 版本与锁文件不符"
    if stamp.get("plugin_commit") != PLUGIN_COMMIT:
        return False, "插件提交与锁不符"
    if plat not in stamp.get("platforms", []):
        return False, f"未准备平台 {plat}"
    return True, "就绪"


def write_stamp(platforms: list[str]) -> None:
    stamp = {"fmod_version": fetch_fmod.DEFAULT_VERSION, "plugin_commit": PLUGIN_COMMIT,
             "platforms": platforms,
             "built_at": dt.datetime.now(dt.timezone.utc).isoformat()}
    stamp_path().write_text(json.dumps(stamp, indent=2) + "\n", encoding="utf-8")


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__,
                                     formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--platform", choices=DESKTOP, default=host_platform(),
                        help="要准备的目标平台（默认当前宿主）")
    parser.add_argument("--force", action="store_true", help="强制重新下载官方归档并重建")
    parser.add_argument("--check", action="store_true", help="只检查就绪戳，不构建")
    args = parser.parse_args(argv)
    try:
        if args.check:
            ok, reason = is_ready(args.platform)
            log("OK" if ok else "ERROR", reason if ok else f"{reason}；请运行 python3 scripts/prepare_fmod_addon.py")
            return 0 if ok else 1
        if args.platform != host_platform():
            raise FetchError(f"只能在对应宿主原生构建 {args.platform}（当前 {host_platform()}）")
        api = ensure_sdk(args.platform, force=args.force)
        ensure_source()
        {"macos": build_macos, "linux": build_linux, "windows": build_windows}[args.platform](api)
        install(args.platform)
        write_stamp([args.platform])
        log("OK", f"addons/fmod 就绪：{args.platform}")
        return 0
    except (FetchError, OSError, ValueError, KeyError) as error:
        log("ERROR", str(error))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
