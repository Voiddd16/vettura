#!/usr/bin/env python3
"""下载并解压一份 Godot 编辑器到 `.cache/godot/`，给 CI 与本地无 Godot 的机器用。

**只在没有现成 Godot 时用**：平时开发直接跑 `scripts/build.py`（它会从
`/Applications/Godot.app`、PATH 里找）。这个脚本存在的唯一理由是
GitHub Actions 的 runner 上没有 Godot。

    python3 scripts/fetch_godot.py                      # 按本机平台下载默认版本
    python3 scripts/fetch_godot.py --version 4.7.2
    python3 scripts/fetch_godot.py --platform linux
    python3 scripts/fetch_godot.py --url <任意 zip>      # 官方改名时的逃生口

下载地址按 Godot 官方 release 的命名约定拼：

    https://github.com/godotengine/godot/releases/download/{ver}-stable/
        Godot_v{ver}-stable_{平台后缀}.zip

平台后缀：`linux.x86_64` / `win64.exe` / `macos.universal`。
**官方一旦改命名，这里会 404**——脚本会把拼出来的完整 URL 打出来，
用 `--url` 覆盖即可，不用改代码。
"""

from __future__ import annotations

import argparse
import os
import platform
import shutil
import stat
import sys
import urllib.error
import urllib.request
import zipfile
from pathlib import Path

# Windows 上 stdout 默认走 cp1252（控制台代码页），打印中文会直接抛
# UnicodeEncodeError —— 在 GitHub 的 windows runner 上实测就是这一步挂的。
# 这里显式切 UTF-8；CI 里另外设了 PYTHONIOENCODING=utf-8 兜住其它脚本。
for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):  # 被重定向成非 TextIOWrapper 时跳过
        pass

ROOT = Path(__file__).resolve().parent.parent
DEFAULT_VERSION = "4.7.2"
DEFAULT_DEST = ROOT / ".cache" / "godot"

# 平台 → (官方 release 的文件后缀, 解压后可执行文件相对路径的候选)
PLATFORMS: dict[str, tuple[str, list[str]]] = {
    "linux": ("linux.x86_64", ["Godot_v{ver}-stable_linux.x86_64"]),
    "windows": ("win64.exe", ["Godot_v{ver}-stable_win64.exe",
                              "Godot_v{ver}-stable_win64_console.exe"]),
    "macos": ("macos.universal", ["Godot.app/Contents/MacOS/Godot"]),
}


def host_platform() -> str:
    return {"Darwin": "macos", "Linux": "linux", "Windows": "windows"}.get(
        platform.system(), platform.system().lower())


def release_url(version: str, plat: str) -> str:
    suffix, _ = PLATFORMS[plat]
    return (f"https://github.com/godotengine/godot/releases/download/"
            f"{version}-stable/Godot_v{version}-stable_{suffix}.zip")


def download(url: str, target: Path) -> None:
    target.parent.mkdir(parents=True, exist_ok=True)
    print(f"[godot] 下载 {url}")
    try:
        # GitHub 的 release 资产会 302 到 objects.githubusercontent.com，
        # urllib 默认跟随重定向，但需要带 UA（否则偶发 403）。
        request = urllib.request.Request(
            url, headers={"User-Agent": "vettura-build-script"})
        with urllib.request.urlopen(request, timeout=180) as response, \
                open(target, "wb") as handle:
            total = int(response.headers.get("Content-Length") or 0)
            done = 0
            while chunk := response.read(1 << 20):
                handle.write(chunk)
                done += len(chunk)
                if total:
                    print(f"\r  {done / 1e6:7.1f} / {total / 1e6:.1f} MB", end="")
        print()
    except urllib.error.HTTPError as error:
        # 404 基本等于"版本号或文件名不对"。把 URL 打全，让人能直接改。
        target.unlink(missing_ok=True)
        raise SystemExit(
            f"[godot] 下载失败：HTTP {error.code}\n"
            f"        地址：{url}\n"
            f"        多半是版本号或官方改名的原因；用 --url 直接给一个能下的 zip") from error


def extract(archive: Path, dest: Path) -> None:
    dest.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(archive) as zf:
        zf.extractall(dest)


def locate(dest: Path, version: str, plat: str) -> Path:
    """解压后在 `dest` 里找可执行文件，返回绝对路径。"""
    _, candidates = PLATFORMS[plat]
    for relative in candidates:
        candidate = dest / relative.format(ver=version)
        if candidate.is_file():
            return candidate
    # 官方偶尔把内容套一层目录；退化成"找同名主程序"。
    for relative in candidates:
        name = Path(relative.format(ver=version)).name
        for found in dest.rglob(name):
            if found.is_file():
                return found
    found = sorted(dest.rglob("Godot*"))
    listing = "\n".join(f"  {p.relative_to(dest)}" for p in found[:10]) or "  （空）"
    raise SystemExit(f"[godot] 解压后没找到可执行文件，目录内容：\n{listing}")


def main() -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--version", default=os.environ.get("GODOT_VERSION", DEFAULT_VERSION),
                        help=f"Godot 版本（默认 {DEFAULT_VERSION}，可用 GODOT_VERSION 覆盖）")
    parser.add_argument("--platform", default=host_platform(), choices=list(PLATFORMS),
                        help="要下载哪个平台的包（默认本机）")
    parser.add_argument("--dest", default=str(DEFAULT_DEST),
                        help="解压目录（默认 .cache/godot）")
    parser.add_argument("--url", default="", help="直接给 zip 地址，跳过版本号拼装")
    parser.add_argument("--force", action="store_true", help="已存在也重下")
    args = parser.parse_args()

    dest = Path(args.dest).expanduser().resolve()
    version = args.version.strip()
    url = args.url or release_url(version, args.platform)
    archive = dest / Path(url).name.split("?")[0]

    if archive.is_file() and not args.force:
        print(f"[godot] 复用已下载的 {archive}")
    else:
        download(url, archive)

    extract(archive, dest)
    executable = locate(dest, version, args.platform)
    if args.platform != "windows":
        # 官方 zip 里的 Unix 可执行位有时会丢（Windows 打的包尤其）。
        executable.chmod(executable.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP)
    print(f"[godot] 可执行文件：{executable}")
    print(f"[godot] 用法：python3 scripts/build.py --godot {executable} ...")
    return 0


if __name__ == "__main__":
    sys.exit(main())
