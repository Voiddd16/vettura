#!/usr/bin/env python3
"""通用拉取工具：下载、校验、缓存、解压，供各准备/构建/测试脚本复用。

只依赖 Python 标准库。诊断日志和进度条走 stderr，命令成功后把最终路径
打印到 stdout，方便脚本 `path=$(python3 scripts/fetch.py ...)` 消费。

    python3 scripts/fetch.py <url> --dest .cache/tools/unpacked --sha256 <hex> --extract auto --strip-components 1
    python3 scripts/fetch.py <url> --dest .cache/tools/file.zip --sha256 <hex> --offline

库调用示例：

    from fetch import fetch, download_file, extract_archive, FetchError, NotFound
    result = fetch(url, dest, sha256=..., extract="auto", cache_dir=..., offline=...)
    download_file(url, target, expected_sha256=..., label="mytool")
"""

from __future__ import annotations

import argparse
import hashlib
import os
import re
import shutil
import stat
import sys
import tarfile
import time
import urllib.error
import urllib.parse
import urllib.request
import zipfile
from dataclasses import dataclass
from pathlib import Path, PurePosixPath
from typing import BinaryIO, TextIO

for _stream in (sys.stdout, sys.stderr):
    try:
        _stream.reconfigure(encoding="utf-8", errors="replace")
    except (AttributeError, ValueError):
        pass

ROOT = Path(__file__).resolve().parent.parent.parent
DEFAULT_CACHE_DIR = ROOT / ".cache" / "fetch"
USER_AGENT = "vettura-fetch/1"
CHUNK_SIZE = 1 << 20
SHA256_RE = re.compile(r"^[0-9a-fA-F]{64}$")


class FetchError(RuntimeError):
    """拉取/校验/解压失败；调用方可直接展示消息。"""


class NotFound(FetchError):
    """HTTP 404，调用方可以据此尝试下一个候选地址。"""


def _log(level: str, message: str, label: str = "fetch") -> None:
    print(f"[{label}] {level} {message}", file=sys.stderr, flush=True)


def normalize_sha256(value: str | None) -> str | None:
    if not value:
        return None
    digest = value.strip().lower()
    if not SHA256_RE.match(digest):
        raise FetchError(f"SHA-256 格式无效（需要 64 位十六进制）：{value!r}")
    return digest


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with Path(path).open("rb") as handle:
        while chunk := handle.read(CHUNK_SIZE):
            digest.update(chunk)
    return digest.hexdigest()


def _human_bytes(value: float) -> str:
    size = float(value)
    for unit in ("B", "KiB", "MiB", "GiB"):
        if size < 1024.0 or unit == "GiB":
            return f"{size:.0f} {unit}" if unit == "B" else f"{size:.1f} {unit}"
        size /= 1024.0
    return f"{size:.1f} GiB"


def _human_time(seconds: float) -> str:
    seconds = max(0, int(round(seconds)))
    return f"{seconds // 60:02d}:{seconds % 60:02d}"


class Progress:
    """终端进度条；非 TTY（CI/管道）自动降级为每 10% 一行日志。"""

    def __init__(self, total: int | None, *, label: str = "fetch", action: str = "下载中",
                 stream: TextIO | None = None, width: int = 28, items: bool = False) -> None:
        self.total = total if total and total > 0 else None
        self.label = label
        self.action = action
        self.stream = stream or sys.stderr
        self.width = width
        self.items = items
        self.tty = bool(getattr(self.stream, "isatty", lambda: False)())
        self.started = time.monotonic()
        self._last_render = 0.0
        self._last_bucket = -1
        self._last_line = 0
        self._finished = False
        self.update(0)

    def _line(self, done: int) -> str:
        elapsed = max(time.monotonic() - self.started, 1e-6)
        speed = done / elapsed
        if self.total is None:
            bar = "?" * self.width
            if self.items:
                return f"[{self.label}] {self.action} [{bar}] 已处理 {done} 项"
            return (f"[{self.label}] {self.action} [{bar}] {_human_bytes(done)}  "
                    f"{_human_bytes(speed)}/s")
        fraction = min(1.0, done / self.total)
        filled = int(fraction * self.width)
        bar = "#" * filled + "-" * (self.width - filled)
        if self.items:
            return (f"[{self.label}] {self.action} [{bar}] {fraction * 100:3.0f}%  "
                    f"{done}/{self.total} 项")
        eta = (self.total - done) / speed if speed > 0 else 0.0
        return (f"[{self.label}] {self.action} [{bar}] {fraction * 100:3.0f}%  "
                f"{_human_bytes(done)} / {_human_bytes(self.total)}  "
                f"{_human_bytes(speed)}/s  ETA {_human_time(eta)}")

    def update(self, done: int) -> None:
        if self._finished:
            return
        now = time.monotonic()
        if self.total is None:
            if self.tty and now - self._last_render < 0.1:
                return
            line = self._line(done)
        else:
            bucket = min(10, int(done * 10 / self.total))
            if not self.tty:
                if bucket == self._last_bucket:
                    return
                self._last_bucket = bucket
                print(self._line(done), file=self.stream, flush=True)
                return
            if now - self._last_render < 0.1 and done < self.total:
                return
            line = self._line(done)
        if self.tty:
            self._last_line = max(self._last_line, len(line))
            self.stream.write("\r" + line.ljust(self._last_line))
            self.stream.flush()
        else:
            print(line, file=self.stream, flush=True)
        self._last_render = now

    def finish(self, done: int) -> None:
        if self._finished:
            return
        if self.tty:
            self.update(done)
            self.stream.write("\r" + " " * self._last_line + "\r")
            self.stream.flush()
        elif self.total is None or self._last_bucket < 10:
            print(self._line(done), file=self.stream, flush=True)
        self._finished = True


def _redact_url(url: str) -> str:
    """日志里隐藏签名查询串（CloudFront/S3 的 Policy、Signature 等）。"""
    parsed = urllib.parse.urlsplit(url)
    if not parsed.query and not parsed.fragment:
        return url
    return urllib.parse.urlunsplit((parsed.scheme, parsed.netloc, parsed.path, "", ""))


def _open_url(url: str, *, timeout: float) -> BinaryIO:
    request = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    try:
        return urllib.request.urlopen(request, timeout=timeout)
    except urllib.error.HTTPError as error:
        if error.code == 404:
            raise NotFound(f"HTTP 404：{_redact_url(url)}") from error
        raise FetchError(f"HTTP {error.code}：{_redact_url(url)}") from error
    except (urllib.error.URLError, TimeoutError, OSError) as error:
        reason = getattr(error, "reason", error)
        raise FetchError(f"网络错误：{reason}（{_redact_url(url)}）") from error


def _download_once(url: str, part: Path, *, timeout: float, label: str) -> int:
    with _open_url(url, timeout=timeout) as response:
        total = int(response.headers.get("Content-Length") or 0)
        done = 0
        progress = Progress(total or None, label=label, action="下载中")
        with part.open("wb") as handle:
            while chunk := response.read(CHUNK_SIZE):
                handle.write(chunk)
                done += len(chunk)
                progress.update(done)
            handle.flush()
            os.fsync(handle.fileno())
        progress.finish(done)
        return done


def _matches(path: Path, expected_sha256: str | None) -> bool:
    if not path.is_file():
        return False
    return expected_sha256 is None or sha256_file(path) == expected_sha256


def download_file(url: str, dest: Path, *, expected_sha256: str | None = None,
                  timeout: float = 60.0, retries: int = 3, force: bool = False,
                  label: str = "fetch") -> Path:
    """下载到 `dest`；支持缓存命中、重试、.part 原子落盘与 SHA-256 校验。"""
    dest = Path(dest).expanduser().resolve()
    expected = normalize_sha256(expected_sha256)
    dest.parent.mkdir(parents=True, exist_ok=True)
    if dest.is_file() and not force:
        if expected is None or sha256_file(dest) == expected:
            _log("CACHE", f"复用已下载文件 {dest}", label)
            return dest
        _log("WARN", f"已有文件校验不匹配，重新下载 {dest}", label)
    if expected is not None:
        _log("INFO", f"下载 {_redact_url(url)}（SHA-256 {expected[:12]}…）", label)
    else:
        _log("INFO", f"下载 {_redact_url(url)}", label)
    part = dest.with_name(dest.name + ".part")
    last_error: FetchError | None = None
    for attempt in range(max(1, retries + 1)):
        try:
            _download_once(url, part, timeout=timeout, label=label)
            if expected is not None:
                actual = sha256_file(part)
                if actual != expected:
                    raise FetchError(
                        f"SHA-256 不匹配：期望 {expected}，实际 {actual}（{_redact_url(url)}）")
            os.replace(part, dest)
            size = dest.stat().st_size
            _log("OK", f"已保存 {dest}（{_human_bytes(size)}）", label)
            return dest
        except NotFound as error:
            part.unlink(missing_ok=True)
            raise error
        except FetchError as error:
            part.unlink(missing_ok=True)
            last_error = error
            if "SHA-256 不匹配" in str(error) or attempt >= retries:
                break
            delay = min(2 ** attempt, 8)
            _log("WARN", f"下载失败（{error}），{delay}s 后重试 "
                 f"{attempt + 1}/{retries}", label)
            time.sleep(delay)
    assert last_error is not None
    raise last_error


def _relative_member(name: str, strip_components: int) -> Path | None:
    pure = PurePosixPath(name.replace("\\", "/"))
    parts = [part for part in pure.parts if part not in ("", ".")]
    if pure.is_absolute() or any(part == ".." for part in parts):
        raise FetchError(f"压缩包包含越界路径：{name!r}")
    if len(parts) <= strip_components:
        return None
    return Path(*parts[strip_components:])


def _extract_zip(archive: Path, dest: Path, strip_components: int, label: str) -> None:
    with zipfile.ZipFile(archive) as handle:
        infos = handle.infolist()
        progress = Progress(len(infos), label=label, action="解压中", items=True)
        for index, info in enumerate(infos, 1):
            relative = _relative_member(info.filename, strip_components)
            if relative is not None:
                target = dest / relative
                if info.is_dir():
                    target.mkdir(parents=True, exist_ok=True)
                else:
                    target.parent.mkdir(parents=True, exist_ok=True)
                    mode = (info.external_attr >> 16) & 0o170777
                    if stat.S_ISLNK(mode):
                        link = handle.read(info).decode("utf-8", "surrogateescape")
                        if not _safe_link_target(dest, target, link):
                            raise FetchError(f"压缩包包含越界符号链接：{info.filename!r}")
                        target.unlink(missing_ok=True)
                        os.symlink(link, target)
                    else:
                        with handle.open(info) as source, target.open("wb") as sink:
                            shutil.copyfileobj(source, sink, CHUNK_SIZE)
                        permissions = mode & 0o777
                        if permissions:
                            target.chmod(permissions)
            progress.update(index)
        progress.finish(len(infos))


def _safe_link_target(dest: Path, link_path: Path, link_target: str) -> bool:
    if not link_target or os.path.isabs(link_target):
        return False
    root = dest.resolve()
    resolved = (link_path.parent / link_target).resolve(strict=False)
    return resolved == root or root in resolved.parents


def _extract_tar(archive: Path, dest: Path, strip_components: int, label: str) -> None:
    with tarfile.open(archive, "r:*") as handle:
        members = handle.getmembers()
        progress = Progress(len(members), label=label, action="解压中", items=True)
        for index, member in enumerate(members, 1):
            relative = _relative_member(member.name, strip_components)
            if relative is not None:
                target = dest / relative
                if member.isdir():
                    target.mkdir(parents=True, exist_ok=True)
                elif member.issym():
                    if not _safe_link_target(dest, target, member.linkname):
                        raise FetchError(f"压缩包包含越界符号链接：{member.name!r}")
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.unlink(missing_ok=True)
                    os.symlink(member.linkname, target)
                elif member.islnk():
                    source_rel = _relative_member(member.linkname, strip_components)
                    if source_rel is None:
                        raise FetchError(f"压缩包包含越界硬链接：{member.name!r}")
                    source = dest / source_rel
                    target.parent.mkdir(parents=True, exist_ok=True)
                    target.unlink(missing_ok=True)
                    try:
                        os.link(source, target)
                    except OSError as error:
                        raise FetchError(f"无法创建硬链接 {member.name!r}：{error}") from error
                elif member.isfile():
                    target.parent.mkdir(parents=True, exist_ok=True)
                    source = handle.extractfile(member)
                    if source is None:
                        raise FetchError(f"无法读取压缩包成员：{member.name!r}")
                    with source, target.open("wb") as sink:
                        shutil.copyfileobj(source, sink, CHUNK_SIZE)
                    permissions = member.mode & 0o777
                    if permissions:
                        target.chmod(permissions)
            progress.update(index)
        progress.finish(len(members))


def extract_archive(archive: Path, dest: Path, *, strip_components: int = 0,
                    kind: str = "auto", label: str = "fetch") -> Path:
    """安全解压 zip/tar 到 `dest`；`kind` 可为 auto/zip/tar。"""
    archive = Path(archive).expanduser().resolve()
    dest = Path(dest).expanduser().resolve()
    if not archive.is_file():
        raise FetchError(f"压缩包不存在：{archive}")
    if strip_components < 0:
        raise FetchError("strip_components 不能为负数")
    lower = archive.name.lower()
    if kind == "auto":
        if lower.endswith(".zip"):
            kind = "zip"
        elif lower.endswith((".tar", ".tar.gz", ".tgz", ".tar.bz2", ".tbz2",
                             ".tar.xz", ".txz")):
            kind = "tar"
        else:
            raise FetchError(f"无法根据文件名判断压缩格式：{archive.name}")
    dest.mkdir(parents=True, exist_ok=True)
    _log("INFO", f"解压 {archive.name} → {dest}", label)
    try:
        if kind == "zip":
            _extract_zip(archive, dest, strip_components, label)
        elif kind == "tar":
            _extract_tar(archive, dest, strip_components, label)
        else:
            raise FetchError(f"不支持的压缩格式：{kind}")
    except (zipfile.BadZipFile, tarfile.TarError, OSError) as error:
        raise FetchError(f"解压失败 {archive}：{error}") from error
    _log("OK", f"已解压到 {dest}", label)
    return dest


@dataclass(frozen=True)
class FetchResult:
    path: Path
    url: str
    from_cache: bool
    extracted_to: Path | None = None


def _atomic_copy(source: Path, dest: Path) -> None:
    dest.parent.mkdir(parents=True, exist_ok=True)
    part = dest.with_name(dest.name + ".part")
    shutil.copyfile(source, part)
    os.replace(part, dest)


def fetch(url: str, dest: Path, *, sha256: str | None = None,
          extract: str = "none", strip_components: int = 0,
          cache_dir: Path | None = None, offline: bool = False, force: bool = False,
          timeout: float = 60.0, retries: int = 3, label: str = "fetch") -> FetchResult:
    """拉取 URL 到 `dest`；extract 为 none/auto/zip/tar，压缩包缓存在内容寻址目录。"""
    expected = normalize_sha256(sha256)
    dest = Path(dest).expanduser().resolve()
    cache_root = Path(cache_dir).expanduser().resolve() if cache_dir else DEFAULT_CACHE_DIR
    filename = Path(urllib.parse.urlparse(url).path).name or "download.bin"
    key = expected or hashlib.sha256(url.encode("utf-8")).hexdigest()
    cached = cache_root / key[:2] / key / filename
    extracting = extract not in ("none", "")
    if not extracting:
        if dest.is_file() and not force and _matches(dest, expected):
            _log("CACHE", f"复用目标文件 {dest}", label)
            return FetchResult(dest, url, True)
    elif offline and dest.is_dir():
        _log("CACHE", f"离线模式复用已解压目录 {dest}", label)
        return FetchResult(dest, url, True, dest)
    if cached.is_file() and not force and _matches(cached, expected):
        _log("CACHE", f"命中缓存 {cached}", label)
        from_cache = True
    else:
        if offline:
            raise FetchError(f"离线模式且缓存缺失或不匹配：{cached}（url={url}）")
        download_file(url, cached, expected_sha256=expected, timeout=timeout,
                      retries=retries, force=force, label=label)
        from_cache = False
    if not extracting:
        if dest != cached:
            _atomic_copy(cached, dest)
        return FetchResult(dest, url, from_cache)
    kind = extract if extract != "auto" else "auto"
    extract_archive(cached, dest, strip_components=strip_components, kind=kind, label=label)
    return FetchResult(cached, url, from_cache, dest)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("url", help="要拉取的 HTTP(S) 地址")
    parser.add_argument("--dest", required=True, type=Path,
                        help="下载目标文件；带 --extract 时为解压目录")
    parser.add_argument("--sha256", default="", help="期望的 SHA-256（强烈建议提供）")
    parser.add_argument("--extract", choices=("none", "auto", "zip", "tar"), default="none",
                        help="下载后是否解压以及格式（默认 none）")
    parser.add_argument("--strip-components", type=int, default=0,
                        help="解压时去掉前 N 层目录")
    parser.add_argument("--cache-dir", type=Path, default=DEFAULT_CACHE_DIR,
                        help=f"内容寻址缓存目录（默认 {DEFAULT_CACHE_DIR}）")
    parser.add_argument("--offline", action="store_true", help="只允许使用缓存，不访问网络")
    parser.add_argument("--force", action="store_true", help="忽略缓存/目标重新下载")
    parser.add_argument("--timeout", type=float, default=60.0, help="单次网络请求超时秒数")
    parser.add_argument("--retries", type=int, default=3, help="下载失败重试次数（默认 3）")
    parser.add_argument("--label", default="fetch", help="日志前缀（默认 fetch）")
    args = parser.parse_args(argv)
    try:
        result = fetch(args.url, args.dest, sha256=args.sha256 or None,
                       extract=args.extract, strip_components=args.strip_components,
                       cache_dir=args.cache_dir, offline=args.offline, force=args.force,
                       timeout=args.timeout, retries=args.retries, label=args.label)
    except FetchError as error:
        _log("ERROR", str(error), args.label)
        return 1
    print(result.extracted_to or result.path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
