#!/usr/bin/env python3
"""从 fmod.com 官方账号拉取 FMOD Engine SDK（默认 2.03.16）。

只负责官方来源的认证、归档下载与解包；下载/重试/进度/解压复用通用
`scripts/tools/fetch.py`。凭证取环境变量 `FMOD_USER` / `FMOD_PASS` 或仓库根
`.fmod.env`（已 gitignore）。不会从 fmod-gdextension 插件仓库取 FMOD 运行库。

    python3 scripts/fetch_fmod.py                    # 当前平台
    python3 scripts/fetch_fmod.py --all              # macOS / Windows / Linux
    python3 scripts/fetch_fmod.py --android          # Android (arm64-v8a + x86_64)
    python3 scripts/fetch_fmod.py --extract-only     # 只解压缓存里的官方归档
"""

from __future__ import annotations

import argparse
import base64
import json
import os
import platform
import shutil
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "scripts" / "tools"))
from fetch import FetchError, download_file, extract_archive, sha256_file  # noqa: E402

DEFAULT_VERSION = "20316"
LOCK_FILE = Path(__file__).resolve().parent / "fmod.lock.json"
API_LOGIN = "https://www.fmod.com/api-login"
API_DOWNLOAD = "https://www.fmod.com/api-get-download-link"
USER_AGENT = (
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) "
    "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Safari/537.36"
)

# platform -> (fmod.com 下载目录, 官方归档文件名后缀)
PLATFORMS = {
    "windows": ("Windows", "win-installer.exe"),
    "macos": ("Mac", "mac-installer.dmg"),
    "linux": ("Linux", "linux.tar.gz"),
    "android": ("Android", "android.tar.gz"),
}
DESKTOP_PLATFORMS = ("windows", "macos", "linux")


def repo_root() -> Path:
    return ROOT


def load_credentials() -> tuple[str, str]:
    user = os.environ.get("FMOD_USER", "")
    password = os.environ.get("FMOD_PASS", "")
    env_file = repo_root() / ".fmod.env"
    if env_file.is_file():
        for line in env_file.read_text(encoding="utf-8").splitlines():
            line = line.strip()
            if not line or line.startswith("#") or "=" not in line:
                continue
            key, value = line.split("=", 1)
            value = value.strip().strip('"').strip("'")
            if key.strip() == "FMOD_USER" and not user:
                user = value
            elif key.strip() == "FMOD_PASS" and not password:
                password = value
    if not user or not password:
        raise FetchError(
            "缺少 FMOD 官方凭证：设置 FMOD_USER / FMOD_PASS，或在仓库根写 .fmod.env")
    return user, password


def _json_request(url: str, *, headers: dict[str, str], method: str = "GET") -> dict:
    request = urllib.request.Request(
        url, data=b"" if method == "POST" else None, headers=headers, method=method)
    try:
        with urllib.request.urlopen(request, timeout=60) as response:
            payload = json.loads(response.read().decode("utf-8"))
    except urllib.error.HTTPError as error:
        detail = error.read().decode("utf-8", "replace")[:200]
        if error.code == 401:
            raise FetchError(
                "FMOD 官方接口返回 401 Unauthorized：当前账号没有下载该 SDK 的权限，"
                f"请确认 FMOD 账号已获相应授权（{url.split('?')[0]}）") from error
        raise FetchError(f"FMOD 官方接口 HTTP {error.code}：{detail}") from error
    except (urllib.error.URLError, TimeoutError, OSError, ValueError) as error:
        raise FetchError(f"FMOD 官方接口请求失败：{error}") from error
    if not isinstance(payload, dict):
        raise FetchError(f"FMOD 官方接口返回格式异常：{payload!r}")
    return payload


def login(user: str, password: str) -> str:
    basic = base64.b64encode(f"{user}:{password}".encode("utf-8")).decode("ascii")
    payload = _json_request(API_LOGIN, method="POST", headers={
        "User-Agent": USER_AGENT,
        "Accept": "application/json, text/plain, */*",
        "Authorization": f"Basic {basic}",
    })
    token = payload.get("token")
    if not isinstance(token, str) or not token:
        raise FetchError("FMOD 官方登录未返回 token")
    return token


def official_download_url(token: str, user: str, platform: str, version: str) -> str:
    folder, suffix = PLATFORMS[platform]
    filename = f"fmodstudioapi{version}{suffix}"
    query = urllib.parse.urlencode({
        "path": f"files/fmodstudio/api/{folder}/",
        "filename": filename,
        "user": user,
    })
    payload = _json_request(
        f"{API_DOWNLOAD}?{query}",
        headers={
            "User-Agent": USER_AGENT,
            "Accept": "application/json, text/plain, */*",
            # 官网前端（及 2026-12 实测的下载接口）使用 "FMOD <token>"；
            # 旧的 "Bearer <token>" 会被 /api-get-download-link 拒绝为 401。
            "Authorization": f"FMOD {token}",
        },
    )
    url = payload.get("url")
    if not isinstance(url, str) or not url:
        raise FetchError(f"FMOD 官方接口没有返回下载链接：{payload}")
    return url


def _locate_api(root: Path) -> Path:
    for candidate in root.rglob("api"):
        if candidate.is_dir() and (candidate / "core").is_dir():
            return candidate
    raise FetchError(f"解包后找不到 api/core：{root}")


def _unpack_platform(archive: Path, platform: str, work: Path) -> Path:
    if platform in ("linux", "android"):
        extract_archive(archive, work, kind="tar", label="fmod")
        return _locate_api(work)
    if platform == "windows":
        seven_zip = shutil.which("7z") or shutil.which("7zz") or shutil.which("7za")
        if seven_zip is None:
            for candidate in ("C:/Program Files/7-Zip/7z.exe",
                              "C:/Program Files (x86)/7-Zip/7z.exe"):
                if Path(candidate).is_file():
                    seven_zip = candidate
                    break
        if seven_zip is None:
            raise FetchError("解开 Windows 官方安装包需要安装 7-Zip")
        completed = subprocess.run(
            [seven_zip, "x", "-y", f"-o{work}", str(archive)],
            capture_output=True, text=True,
        )
        if completed.returncode != 0:
            raise FetchError(f"7-Zip 解包失败：{completed.stderr[-300:]}")
        return _locate_api(work)
    # macOS .dmg 使用系统 hdiutil；解包完成后卸载临时卷。
    if platform == "macos":
        if sys.platform != "darwin" or shutil.which("hdiutil") is None:
            raise FetchError("解开 macOS 官方 FMOD .dmg 需要在 macOS 上运行 hdiutil")
        mount = work / "mount"
        mount.mkdir(parents=True, exist_ok=True)
        attached = subprocess.run(
            ["hdiutil", "attach", "-nobrowse", "-mountpoint", str(mount), str(archive)],
            capture_output=True, text=True,
        )
        if attached.returncode != 0:
            raise FetchError(f"挂载官方 FMOD .dmg 失败：{attached.stderr[-300:]}")
        try:
            api = mount / "FMOD Programmers API" / "api"
            if not (api / "core").is_dir():
                raise FetchError(f"官方 .dmg 内没有 FMOD Programmers API/api：{mount}")
            shutil.copytree(api, work / "api", symlinks=True)
        finally:
            subprocess.run(["hdiutil", "detach", str(mount), "-quiet"], check=False)
        return work / "api"
    raise FetchError(f"不支持的平台：{platform}")


def verify_sdk_version(api_dir: Path, version: str) -> str:
    header = api_dir / "core" / "inc" / "fmod_common.h"
    if not header.is_file():
        raise FetchError(f"官方 SDK 缺少版本头文件：{header}")
    import re
    match = re.search(r"#define\s+FMOD_VERSION\s+0x([0-9a-fA-F]{8})",
                      header.read_text(errors="ignore"))
    if not match:
        raise FetchError(f"无法从 {header} 读取 FMOD_VERSION")
    found = f"{int(match.group(1), 16):x}".zfill(5)
    if found != version:
        raise FetchError(f"官方 SDK 版本不符：需要 {version}，实际 {found}")
    return found


def fetch_platform(platform: str, version: str, cache: Path, *, token: str | None = None,
                   user: str | None = None, allow_download: bool = True,
                   force: bool = False, expected_sha256: str | None = None) -> Path:
    """拉取/解包官方 SDK，返回 `api/` 目录；归档缓存于 `.cache/fmod/archives/`。"""
    if platform not in PLATFORMS:
        raise FetchError(f"不支持的平台：{platform}")
    _, suffix = PLATFORMS[platform]
    filename = f"fmodstudioapi{version}{suffix}"
    archive = cache / "archives" / filename
    expected = (expected_sha256 or load_archive_sha256(version, platform)).lower()
    cached_ok = archive.is_file() and sha256_file(archive) == expected
    if force or not cached_ok:
        if archive.is_file():
            print(f"[fmod] WARN 官方归档 SHA-256 不匹配，重新下载 {archive}", file=sys.stderr)
        if not allow_download:
            raise FetchError(
                f"缓存缺少官方归档或 SHA-256 不匹配 {archive}，当前为离线/只解压模式")
        if not token or not user:
            raise FetchError("下载官方 FMOD SDK 需要先登录官方账号")
        url = official_download_url(token, user, platform, version)
        download_file(url, archive, expected_sha256=expected, timeout=300.0,
                      force=force, label="fmod")
    else:
        print(f"[fmod] CACHE 复用官方归档 {archive}", file=sys.stderr)
    sdk_dir = cache / "sdk" / platform
    if sdk_dir.exists():
        shutil.rmtree(sdk_dir)
    sdk_dir.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="unpack-", dir=sdk_dir) as temp:
        api = _unpack_platform(archive, platform, Path(temp))
        target = sdk_dir / "api"
        shutil.copytree(api, target, symlinks=True)
    found = verify_sdk_version(target, version)
    print(f"[fmod] OK {platform} 官方 SDK {found}：{target}", file=sys.stderr)
    return target


def load_lock(path: Path | None = None) -> dict:
    lock_path = path or LOCK_FILE
    try:
        data = json.loads(lock_path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise FetchError(f"无法读取 FMOD 官方归档锁文件 {lock_path}：{error}") from error
    if not isinstance(data, dict) or not isinstance(data.get("archives"), dict):
        raise FetchError(f"FMOD 锁文件格式错误：{lock_path}")
    return data


def load_archive_sha256(version: str, platform: str, lock_path: Path | None = None) -> str:
    lock = load_lock(lock_path)
    if lock.get("version") != version:
        raise FetchError(
            f"锁文件只允许 FMOD {lock.get('version')}，请求的是 {version}")
    entry = lock["archives"].get(platform)
    if not isinstance(entry, dict) or not entry.get("sha256"):
        raise FetchError(f"锁文件缺少 {platform} 官方归档的 SHA-256")
    digest = str(entry["sha256"]).lower()
    if len(digest) != 64 or any(c not in "0123456789abcdef" for c in digest):
        raise FetchError(f"锁文件中 {platform} 的 SHA-256 格式无效")
    return digest


def host_platform() -> str:
    name = platform.system()
    mapping = {"Windows": "windows", "Darwin": "macos", "Linux": "linux"}
    if name not in mapping:
        raise FetchError(f"不支持的宿主平台：{name}")
    return mapping[name]


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--all", action="store_true", help="拉取桌面三个平台")
    parser.add_argument("--android", action="store_true", help="额外拉取 Android")
    parser.add_argument("--platform", action="append", choices=tuple(PLATFORMS),
                        help="指定平台（可重复）；默认当前宿主平台")
    parser.add_argument("--extract-only", action="store_true", help="只解压缓存中的官方归档")
    parser.add_argument("--force", action="store_true", help="忽略缓存重新下载")
    parser.add_argument("--version", default=os.environ.get("FMOD_VERSION", DEFAULT_VERSION))
    parser.add_argument("--cache-dir", type=Path,
                        default=Path(os.environ.get("FMOD_CACHE_DIR", ROOT / ".cache" / "fmod")))
    args = parser.parse_args(argv)
    try:
        platforms: list[str] = []
        if args.all:
            platforms.extend(DESKTOP_PLATFORMS)
        if args.android:
            platforms.append("android")
        platforms.extend(args.platform or ([] if platforms else [host_platform()]))
        platforms = list(dict.fromkeys(platforms))
        token = user = None
        if not args.extract_only:
            user, password = load_credentials()
            token = login(user, password)
            print("[fmod] OK 官方账号登录成功", file=sys.stderr)
        for plat in platforms:
            fetch_platform(plat, args.version, args.cache_dir.resolve(), token=token,
                           user=user, allow_download=not args.extract_only, force=args.force,
                           expected_sha256=load_archive_sha256(args.version, plat))
    except FetchError as error:
        print(f"[fmod] ERROR {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
