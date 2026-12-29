#!/usr/bin/env python3
"""准备生成的 addons/fmod：官方 SDK → 编译 GDExtension → 安装运行库 → 写就绪戳。

仅做编排；下载/进度/校验/解压复用 scripts/tools/fetch.py 与 fetch_fmod.py。
支持 macOS、Linux、Windows 原生宿主；Android 在 Linux/macOS 宿主上用 NDK 交叉编译
GDExtension、再用插件仓库的 Gradle 工程打成 AAR（debug/release），随 addons/fmod 安装。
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
ANDROID_ARCHES = ("arm64", "x86_64")
PLATFORMS = (*DESKTOP, "android")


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


def _android_home() -> Path:
    for key in ("ANDROID_HOME", "ANDROID_SDK_ROOT"):
        value = os.environ.get(key)
        if value and Path(value).is_dir():
            return Path(value)
    raise FetchError("找不到 Android SDK：请设置 ANDROID_HOME（或 ANDROID_SDK_ROOT）")


def _android_ndk() -> Path:
    for key in ("ANDROID_NDK_ROOT", "ANDROID_NDK_HOME", "ANDROID_NDK"):
        value = os.environ.get(key)
        if value and Path(value).is_dir():
            return Path(value)
    ndk_root = _android_home() / "ndk"
    candidates = sorted(ndk_root.glob("*"), reverse=True) if ndk_root.is_dir() else []
    if not candidates:
        raise FetchError(
            f"找不到 Android NDK（{ndk_root}）；请安装 ndk;28.1.13356709 或设置 ANDROID_NDK_ROOT")
    return candidates[0]


def _java_home() -> Path | None:
    value = os.environ.get("JAVA_HOME")
    if value and Path(value).is_dir():
        return Path(value)
    javac = shutil.which("javac")
    return Path(javac).resolve().parent.parent if javac else None


def build_android(api_dir: Path) -> None:
    if host_platform() not in ("linux", "macos"):
        raise FetchError(f"Android 插件只能在 Linux/macOS 宿主构建（当前 {host_platform()}）")
    home = _android_home()
    ndk = _android_ndk()
    java_home = _java_home()
    if java_home is None and shutil.which("java") is None:
        raise FetchError("构建 Android AAR 需要 JDK 17：请设置 JAVA_HOME 或安装 java")
    env = ensure_scons()
    env["ANDROID_HOME"] = str(home)
    env["ANDROID_SDK_ROOT"] = str(home)
    env["ANDROID_NDK_ROOT"] = str(ndk)
    env["ANDROID_NDK_HOME"] = str(ndk)
    if java_home is not None:
        env["JAVA_HOME"] = str(java_home)
        env["PATH"] = str(java_home / "bin") + os.pathsep + env.get("PATH", "")
    _link_sdk(REPO, "android", api_dir)
    # AAR 的 jniLibs 同时要 arm64-v8a 与 x86_64 的 debug/release 库，缺一个 Gradle 任务就会失败。
    demo_libs = REPO / "demo" / "addons" / "fmod" / "libs" / "android"
    if demo_libs.exists():
        shutil.rmtree(demo_libs)
    abi_by_arch = {"arm64": "arm64-v8a", "x86_64": "x86_64"}
    for arch in ANDROID_ARCHES:
        _scons_targets(("template_debug", "template_release"), "android", arch, env, "android")
        # SCons 缓存命中时 AddPostAction 不会重放，FMOD 运行库显式从官方 SDK 拷齐，
        # 否则 Gradle 的 prepare*JniLibs 会报缺 libfmod*.so。
        dest = demo_libs / arch
        dest.mkdir(parents=True, exist_ok=True)
        abi = abi_by_arch[arch]
        for sdk_lib in (api_dir / "core" / "lib" / abi, api_dir / "studio" / "lib" / abi):
            for so in sorted(sdk_lib.glob("*.so")):
                shutil.copy2(so, dest / so.name)
    # AAR 的 Gradle 模块从 demo addon 读 fmod.gdextension，覆盖层先落盘，避免打进旧映射。
    shutil.copy2(OVERLAY / "fmod.gdextension.in", REPO / "demo" / "addons" / "fmod" / "fmod.gdextension")
    # Gradle 模块编译 Kotlin 插件依赖官方 Android SDK 里的 fmod.jar。
    fmod_jar = api_dir / "core" / "lib" / "fmod.jar"
    if not fmod_jar.is_file():
        raise FetchError(f"官方 Android SDK 缺少 fmod.jar：{fmod_jar}")
    jar_dir = REPO / "android-plugin" / "library" / "libraries"
    jar_dir.mkdir(parents=True, exist_ok=True)
    shutil.copy2(fmod_jar, jar_dir / "fmod.jar")
    gradlew = REPO / "android-plugin" / "gradlew"
    log("BUILD", "Android AAR（arm64 + x86_64 · debug/release）")
    run(["bash", str(gradlew), ":library:assemble", f"-PnativeLibrariesDir={demo_libs}"],
        cwd=REPO / "android-plugin", env=env, log_name="android-aar.log")
    # Android 导出走 `godot --editor`：编辑器要加载 FmodPlugin.gd 才会注册
    # FmodAndroidExportPlugin 并把 AAR 交给 Gradle。宿主编辑器库缺失时插件加载失败，
    # 导出不会报错但 APK 会静默缺 FMOD，所以 Android 制品必须带上宿主编辑器库
    # （含 distance filter 插件，源码在宿主 SDK 里，Android SDK 不带 examples）。
    host = host_platform()
    host_api = ensure_sdk(host)
    if host == "linux":
        build_linux(host_api)
    elif host == "macos":
        build_macos(host_api)


def _install_android_libs(source_addon: Path) -> None:
    src = source_addon / "libs" / "android"
    if not src.is_dir():
        raise FetchError(f"插件 Android 运行库缺失：{src}")
    dest = ADDON / "libs" / "android"
    if dest.exists():
        shutil.rmtree(dest)
    dest.parent.mkdir(parents=True, exist_ok=True)
    shutil.copytree(src, dest)
    aar_dir = REPO / "android-plugin" / "library" / "build" / "outputs" / "aar"
    for variant in ("debug", "release"):
        aar = aar_dir / f"fmod-{variant}.aar"
        if not aar.is_file():
            raise FetchError(f"Android AAR 构建产物缺失：{aar}")
        shutil.copy2(aar, dest / aar.name)


def install(plat: str) -> None:
    source_addon = REPO / "demo/addons/fmod"
    if not ADDON.exists():
        shutil.copytree(source_addon, ADDON, ignore=shutil.ignore_patterns("libs", ".gitignore"))
    for item in OVERLAY.iterdir():
        if item.is_file():
            target = "fmod.gdextension" if item.name == "fmod.gdextension.in" else item.name
            shutil.copy2(item, ADDON / target)
    arch = host_arch()
    if plat == "macos":
        _install_macos_libs(source_addon)
    elif plat == "linux":
        _install_arch_libs(source_addon, "linux", arch, "libfmod_distance_filter.so")
    elif plat == "windows":
        _install_arch_libs(source_addon, "windows", arch, "fmod_distance_filter.dll")
    elif plat == "android":
        _install_android_libs(source_addon)
        host = host_platform()
        if host == "linux":
            _install_arch_libs(source_addon, "linux", arch, "libfmod_distance_filter.so")
        elif host == "macos":
            _install_macos_libs(source_addon)


def _install_macos_libs(source_addon: Path) -> None:
    dest = ADDON / "libs/macos"
    if dest.exists():
        shutil.rmtree(dest)
    shutil.copytree(source_addon / "libs/macos", dest)
    (ADDON / "plugins/macos").mkdir(parents=True, exist_ok=True)
    shutil.copy2(CACHE / "build/macos/libfmod_distance_filter.dylib",
                 ADDON / "plugins/macos/libfmod_distance_filter.dylib")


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
    parser.add_argument("--platform", choices=PLATFORMS, default=host_platform(),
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
        if args.platform == "android":
            if host_platform() not in ("linux", "macos"):
                raise FetchError(
                    f"Android 插件只能在 Linux/macOS 宿主构建（当前 {host_platform()}）")
        elif args.platform != host_platform():
            raise FetchError(f"只能在对应宿主原生构建 {args.platform}（当前 {host_platform()}）")
        api = ensure_sdk(args.platform, force=args.force)
        ensure_source()
        {"macos": build_macos, "linux": build_linux, "windows": build_windows,
         "android": build_android}[args.platform](api)
        install(args.platform)
        write_stamp([args.platform])
        log("OK", f"addons/fmod 就绪：{args.platform}")
        return 0
    except (FetchError, OSError, ValueError, KeyError) as error:
        log("ERROR", str(error))
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
