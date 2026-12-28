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
    build_android_aars()


ANDROID_AAR_MANIFEST = """<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android"
    xmlns:tools="http://schemas.android.com/tools"
    package="com.utopiarise.godot.fmod.android.plugin" >

    <uses-sdk android:minSdkVersion="24" />

    <application>
        <meta-data
            android:name="org.godotengine.plugin.v2.FmodPlugin"
            android:value="com.utopiarise.godot.fmod.android.plugin.FmodPlugin" />
    </application>

</manifest>"""

ANDROID_AAR_METADATA = """aarFormatVersion=1.0
aarMetadataVersion=1.0
minCompileSdk=1
minCompileSdkExtension=0
minAndroidGradlePluginVersion=1.0.0
"""


def build_android_aars() -> None:
    """用插件已签入的 Android 原生库和预编译 classes.jar 组装 Gradle AAR。

    避免为了两份 AAR 在 CI 上再装 JDK 17 / Android SDK / Gradle；
    产物布局与插件 android-plugin 的 `:library:assemble` 一致。
    """
    native_root = REPO / "demo/addons/fmod/libs/android"
    fmod_jar = REPO / "android-plugin/library/libraries/fmod.jar"
    gdextension = OVERLAY / "fmod.gdextension"
    dest = ADDON / "libs/android"
    abis = {"arm64": "arm64-v8a", "x86_64": "x86_64"}
    if not fmod_jar.is_file():
        user, password = fetch_fmod.load_credentials()
        token = fetch_fmod.login(user, password)
        api = fetch_fmod.fetch_platform("android", fetch_fmod.DEFAULT_VERSION, CACHE,
                                        token=token, user=user)
        source_jar = api / "core/lib/fmod.jar"
        if not source_jar.is_file():
            raise FetchError(f"Android SDK 中缺少 fmod.jar：{source_jar}")
        fmod_jar.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(source_jar, fmod_jar)
    for variant, target, suffix in (("debug", "template_debug", "L"),
                                    ("release", "template_release", "")):
        classes = OVERLAY / "android" / f"fmod-{variant}-classes.jar"
        for item in (fmod_jar, gdextension, classes):
            if not item.is_file():
                raise FetchError(f"组装 Android AAR 缺少文件：{item}")
        dest.mkdir(parents=True, exist_ok=True)
        out = dest / f"fmod-{variant}.aar"
        with zipfile.ZipFile(out, "w", zipfile.ZIP_DEFLATED) as archive:
            archive.writestr("R.txt", "")
            archive.writestr("AndroidManifest.xml", ANDROID_AAR_MANIFEST)
            archive.write(classes, "classes.jar")
            archive.write(fmod_jar, "libs/fmod.jar")
            archive.writestr("META-INF/com/android/build/gradle/aar-metadata.properties",
                             ANDROID_AAR_METADATA)
            archive.write(gdextension, "assets/addons/fmod/fmod.gdextension")
            for arch, abi in abis.items():
                for name in (f"libGodotFmod.android.{target}.{arch}.so",
                             f"libfmod{suffix}.so", f"libfmodstudio{suffix}.so"):
                    src = native_root / arch / name
                    if not src.is_file():
                        raise FetchError(f"组装 Android AAR 缺少原生库：{src}")
                    archive.write(src, f"jni/{abi}/{name}")
        log("OK", f"已组装 {out.relative_to(ROOT)}")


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


def _check_stamp(directory: Path, plat: str) -> tuple[bool, str]:
    path = directory / ".ready.json"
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



def fetch_from_github(plat: str, run_id: str) -> None:
    """不读取本地 FMOD 凭证：下载 Actions 用仓库 Secret 生成的插件制品。"""
    repo = os.environ.get("GITHUB_REPOSITORY", "Voiddd16/vettura")
    gh = shutil.which("gh")
    if not gh:
        raise FetchError("--from-github 需要安装并登录 GitHub CLI（gh auth login）")
    if run_id == "latest":
        listed = subprocess.run(
            [gh, "run", "list", "--repo", repo, "--workflow", "prepare-fmod.yml",
             "--branch", "main", "--status", "success", "--limit", "1", "--json", "databaseId"],
            capture_output=True, text=True)
        if listed.returncode != 0:
            raise FetchError(f"查询最新成功 Actions run 失败：{listed.stderr.strip()}")
        runs = json.loads(listed.stdout or "[]")
        if not runs:
            raise FetchError("main 上还没有成功的 prepare-fmod Actions run")
        run_id = str(runs[0]["databaseId"])
    log("INFO", f"从 GitHub Actions run {run_id} 下载 fmod-addon-{plat}（无需本地 FMOD 凭证）")
    listed = subprocess.run([gh, "api", f"repos/{repo}/actions/runs/{run_id}/artifacts"],
                            capture_output=True, text=True)
    if listed.returncode != 0:
        raise FetchError(f"查询 Actions 制品失败：{listed.stderr.strip()[-600:]}")
    artifacts = json.loads(listed.stdout or "{}").get("artifacts", [])
    wanted = next((a for a in artifacts if a.get("name") == f"fmod-addon-{plat}"), None)
    if not wanted or wanted.get("expired"):
        raise FetchError(f"run {run_id} 中没有可用的 fmod-addon-{plat} 制品")
    with tempfile.TemporaryDirectory(prefix="fmod-addon-") as temp:
        root = Path(temp)
        archive = root / "artifact.zip"
        with archive.open("wb") as sink:
            result = subprocess.run(
                [gh, "api", f"repos/{repo}/actions/artifacts/{wanted['id']}/zip"],
                stdout=sink, stderr=subprocess.PIPE, text=True)
        if result.returncode != 0:
            raise FetchError(f"下载 Actions 制品失败：{result.stderr.strip()[-600:]}")
        with zipfile.ZipFile(archive) as handle:
            handle.extractall(root / "addon")
        source = root / "addon"
        if (source / "fmod" / ".ready.json").is_file():
            source = source / "fmod"
        ok, reason = _check_stamp(source, plat)
        if not ok:
            raise FetchError(f"Actions 制品不可用：{reason}")
        if ADDON.exists():
            shutil.rmtree(ADDON)
        ADDON.parent.mkdir(parents=True, exist_ok=True)
        shutil.copytree(source, ADDON)
    log("OK", f"已安装 GitHub Actions 生成的 addons/fmod（{plat}，run {run_id}）")


def is_ready(plat: str) -> tuple[bool, str]:
    return _check_stamp(ADDON, plat)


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
    parser.add_argument("--from-github", nargs="?", const="latest", metavar="RUN_ID",
                        help="下载 Actions 用仓库 Secrets 生成的制品（默认 main 最近成功 run，或指定 RUN_ID）")
    args = parser.parse_args(argv)
    try:
        if args.from_github:
            fetch_from_github(args.platform, args.from_github)
            return 0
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
