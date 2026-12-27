#!/usr/bin/env python3
"""纯标准库 PNG 解码与实机截图分析（零第三方依赖）。

用途：
- 黑屏 / 纯色屏 / 花屏判定
- 分区内容密度与对比度（顶部标题区、中部信息板、底部按钮区）
- 与基准截图逐像素比对，输出差异率与差异热图

Android `screencap -p` 输出 8-bit RGBA/RGB PNG（无交错）；这里支持
灰度 / RGB / 调色板 / RGBA 的 8-bit 非交错 PNG，覆盖真机常见情形。
"""

from __future__ import annotations

import struct
import zlib
from dataclasses import dataclass, field
from pathlib import Path


class ImageError(RuntimeError):
    """PNG 解码或分析失败。"""


@dataclass
class Raster:
    width: int
    height: int
    channels: int  # 3=RGB, 4=RGBA
    data: bytes

    def pixel(self, x: int, y: int) -> tuple[int, int, int]:
        i = (y * self.width + x) * self.channels
        return self.data[i], self.data[i + 1], self.data[i + 2]


def _paeth(a: int, b: int, c: int) -> int:
    p = a + b - c
    pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
    if pa <= pb and pa <= pc:
        return a
    return b if pb <= pc else c


def decode_png(path: Path) -> Raster:
    """解码 8-bit 非交错 PNG 为 RGB/RGBA 原始字节。"""
    raw = Path(path).read_bytes()
    if not raw.startswith(b"\x89PNG\r\n\x1a\n"):
        raise ImageError(f"不是合法 PNG：{path}")

    pos = 8
    width = height = depth = color_type = interlace = 0
    idat = bytearray()
    palette = b""
    while pos + 8 <= len(raw):
        length = struct.unpack_from(">I", raw, pos)[0]
        ctype = raw[pos + 4: pos + 8]
        chunk = raw[pos + 8: pos + 8 + length]
        pos += 12 + length
        if ctype == b"IHDR":
            width, height, depth, color_type, _comp, _filt, interlace = struct.unpack(">IIBBBBB", chunk)
        elif ctype == b"PLTE":
            palette = chunk
        elif ctype == b"IDAT":
            idat.extend(chunk)
        elif ctype == b"IEND":
            break

    if depth != 8 or interlace != 0:
        raise ImageError(f"仅支持 8-bit 非交错 PNG（got depth={depth}, interlace={interlace}）")
    channel_map = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}
    if color_type not in channel_map:
        raise ImageError(f"不支持的 PNG 颜色类型：{color_type}")
    src_channels = channel_map[color_type]
    out_channels = 4 if color_type == 6 else 3
    bpp = src_channels
    stride = width * bpp

    try:
        inflated = zlib.decompress(bytes(idat))
    except zlib.error as exc:
        raise ImageError(f"PNG 数据解压失败：{exc}") from exc
    if len(inflated) < height * (stride + 1):
        raise ImageError("PNG 数据不完整")

    out = bytearray(width * height * out_channels)
    prev = bytearray(stride)
    offset = 0
    for y in range(height):
        ftype = inflated[offset]
        offset += 1
        row = bytearray(inflated[offset: offset + stride])
        offset += stride
        if ftype == 1:  # Sub
            for i in range(bpp, stride):
                row[i] = (row[i] + row[i - bpp]) & 0xFF
        elif ftype == 2:  # Up
            for i in range(stride):
                row[i] = (row[i] + prev[i]) & 0xFF
        elif ftype == 3:  # Average
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + ((left + prev[i]) >> 1)) & 0xFF
        elif ftype == 4:  # Paeth
            for i in range(stride):
                left = row[i - bpp] if i >= bpp else 0
                up_left = prev[i - bpp] if i >= bpp else 0
                row[i] = (row[i] + _paeth(left, prev[i], up_left)) & 0xFF
        elif ftype != 0:
            raise ImageError(f"未知 PNG 滤波类型：{ftype}")

        dst_base = y * width * out_channels
        if color_type == 6:
            out[dst_base: dst_base + stride] = row
        elif color_type == 2:
            for x in range(width):
                dst = dst_base + x * 3
                src = x * 3
                out[dst: dst + 3] = row[src: src + 3]
        elif color_type == 0:
            for x in range(width):
                v = row[x]
                dst = dst_base + x * 3
                out[dst], out[dst + 1], out[dst + 2] = v, v, v
        elif color_type == 3:
            for x in range(width):
                idx = row[x] * 3
                dst = dst_base + x * 3
                out[dst: dst + 3] = palette[idx: idx + 3]
        elif color_type == 4:
            for x in range(width):
                v = row[x * 2]
                dst = dst_base + x * 3
                out[dst], out[dst + 1], out[dst + 2] = v, v, v
        prev = row

    return Raster(width, height, out_channels, bytes(out))


def encode_png(path: Path, width: int, height: int, rgb: bytes) -> None:
    """写出 8-bit RGB PNG（用于差异热图）。"""
    stride = width * 3
    raw = bytearray()
    for y in range(height):
        raw.append(0)
        raw.extend(rgb[y * stride: (y + 1) * stride])
    chunks = [
        b"\x89PNG\r\n\x1a\n",
        b"IHDR" + struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0) + b"\x00\x00\x00\x00",
        b"IDAT" + zlib.compress(bytes(raw), 6) + b"\x00\x00\x00\x00",
        b"IEND" + b"\x00\x00\x00\x00",
    ]
    body = bytearray()
    for chunk in chunks:
        if chunk.startswith(b"\x89"):
            body.extend(chunk)
        else:
            ctype, payload = chunk[:4], chunk[4:]
            body.extend(struct.pack(">I", len(payload)))
            body.extend(chunk)
            body.extend(struct.pack(">I", zlib.crc32(ctype + payload) & 0xFFFFFFFF))
    Path(path).write_bytes(bytes(body))


@dataclass
class RegionStats:
    name: str
    rect: tuple[float, float, float, float]  # 归一化 [x0, y0, x1, y1]
    samples: int = 0
    mean_luma: float = 0.0
    std_luma: float = 0.0
    contrast: float = 0.0  # 5%~95% 亮度分位差
    active_ratio: float = 0.0  # 亮度 > 40 的像素占比
    unique_buckets: int = 0


@dataclass
class FrameStats:
    width: int
    height: int
    mean_luma: float
    std_luma: float
    black_ratio: float
    near_black_ratio: float
    white_ratio: float
    unique_buckets: int
    regions: dict[str, RegionStats] = field(default_factory=dict)
    step: int = 4

    @property
    def is_black(self) -> bool:
        return self.mean_luma < 12.0 and self.std_luma < 8.0

    @property
    def is_flat(self) -> bool:
        return self.unique_buckets <= 3 and self.std_luma < 6.0

    @property
    def looks_like_ui(self) -> bool:
        """既有足够亮度变化，也不是一整屏杂色（花屏时 unique_buckets 会极高且无稳定分区）。"""
        return not self.is_black and not self.is_flat and self.std_luma >= 10.0


def _luma(r: int, g: int, b: int) -> float:
    return 0.299 * r + 0.587 * g + 0.114 * b


def analyze(raster: Raster, step: int = 4,
            regions: dict[str, tuple[float, float, float, float]] | None = None) -> FrameStats:
    """按 step 采样统计画面与分区指标。"""
    if regions is None:
        regions = {
            "top": (0.0, 0.0, 1.0, 0.18),
            "middle": (0.0, 0.18, 1.0, 0.62),
            "bottom": (0.0, 0.62, 1.0, 1.0),
            "left_edge": (0.0, 0.0, 0.06, 1.0),
            "right_edge": (0.94, 0.0, 1.0, 1.0),
        }
    accum: dict[str, list[float]] = {name: [] for name in regions}
    buckets: set[int] = set()
    lumas: list[float] = []
    black = near_black = white = 0
    total = 0

    for y in range(0, raster.height, step):
        ny = y / raster.height
        for x in range(0, raster.width, step):
            r, g, b = raster.pixel(x, y)
            l = _luma(r, g, b)
            lumas.append(l)
            buckets.add((r >> 4) << 8 | (g >> 4) << 4 | (b >> 4))
            total += 1
            if l < 16:
                black += 1
            if l < 32:
                near_black += 1
            if l > 235:
                white += 1
            nx = x / raster.width
            for name, (x0, y0, x1, y1) in regions.items():
                if x0 <= nx < x1 and y0 <= ny < y1:
                    accum[name].append(l)

    mean = sum(lumas) / total
    var = sum((v - mean) ** 2 for v in lumas) / total
    std = var ** 0.5
    out_regions: dict[str, RegionStats] = {}
    for name, vals in accum.items():
        if not vals:
            continue
        svals = sorted(vals)
        m = sum(vals) / len(vals)
        sd = (sum((v - m) ** 2 for v in vals) / len(vals)) ** 0.5
        lo = svals[int(len(svals) * 0.05)]
        hi = svals[min(len(svals) - 1, int(len(svals) * 0.95))]
        out_regions[name] = RegionStats(
            name=name, rect=regions[name], samples=len(vals),
            mean_luma=round(m, 2), std_luma=round(sd, 2), contrast=round(hi - lo, 2),
            active_ratio=round(sum(1 for v in vals if v > 40) / len(vals), 4),
        )
    return FrameStats(
        width=raster.width, height=raster.height,
        mean_luma=round(mean, 2), std_luma=round(std, 2),
        black_ratio=round(black / total, 4), near_black_ratio=round(near_black / total, 4),
        white_ratio=round(white / total, 4), unique_buckets=len(buckets),
        regions=out_regions, step=step,
    )


@dataclass
class DiffResult:
    diff_ratio: float
    changed: int
    total: int
    regions: dict[str, float]
    bbox: tuple[int, int, int, int] | None = None  # 差异包围盒（像素坐标）


def compare(base: Raster, cur: Raster, step: int = 4,
            threshold: int = 24,
            regions: dict[str, tuple[float, float, float, float]] | None = None) -> DiffResult:
    """比较两张同尺寸截图，返回差异比例与分区差异。"""
    if base.width != cur.width or base.height != cur.height:
        raise ImageError(f"截图尺寸不一致：{base.width}x{base.height} vs {cur.width}x{cur.height}")
    if regions is None:
        regions = {
            "top": (0.0, 0.0, 1.0, 0.18),
            "middle": (0.0, 0.18, 1.0, 0.62),
            "bottom": (0.0, 0.62, 1.0, 1.0),
        }
    total = changed = 0
    region_total = {k: 0 for k in regions}
    region_changed = {k: 0 for k in regions}
    min_x, min_y, max_x, max_y = base.width, base.height, -1, -1

    for y in range(0, base.height, step):
        ny = y / base.height
        for x in range(0, base.width, step):
            r1, g1, b1 = base.pixel(x, y)
            r2, g2, b2 = cur.pixel(x, y)
            diff = abs(r1 - r2) + abs(g1 - g2) + abs(b1 - b2)
            is_diff = diff > threshold * 3
            total += 1
            if is_diff:
                changed += 1
                min_x = min(min_x, x)
                min_y = min(min_y, y)
                max_x = max(max_x, x)
                max_y = max(max_y, y)
            nx = x / base.width
            for name, (x0, y0, x1, y1) in regions.items():
                if x0 <= nx < x1 and y0 <= ny < y1:
                    region_total[name] += 1
                    if is_diff:
                        region_changed[name] += 1
    return DiffResult(
        diff_ratio=round(changed / total, 4) if total else 0.0,
        changed=changed, total=total,
        regions={k: round(region_changed[k] / region_total[k], 4) for k in regions if region_total[k]},
        bbox=(min_x, min_y, max_x, max_y) if changed else None,
    )


def write_diff_heatmap(base: Raster, cur: Raster, out: Path, step: int = 4, threshold: int = 24) -> None:
    """生成差异热图：灰底为当前画面，红色标出差异采样点。"""
    w, h = base.width // step, base.height // step
    rgb = bytearray(w * h * 3)
    for j, y in enumerate(range(0, base.height - step + 1, step)):
        for i, x in enumerate(range(0, base.width - step + 1, step)):
            r1, g1, b1 = base.pixel(x, y)
            r2, g2, b2 = cur.pixel(x, y)
            diff = abs(r1 - r2) + abs(g1 - g2) + abs(b1 - b2)
            idx = (j * w + i) * 3
            if diff > threshold * 3:
                rgb[idx], rgb[idx + 1], rgb[idx + 2] = 255, 48, 48
            else:
                # 原画面压暗作底图
                rgb[idx] = r2 >> 1
                rgb[idx + 1] = g2 >> 1
                rgb[idx + 2] = b2 >> 1
    encode_png(out, w, h, bytes(rgb))
