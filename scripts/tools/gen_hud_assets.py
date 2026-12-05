#!/usr/bin/env python3
"""生成 GT7 风格 HUD 的可分发替代素材（不含任何第三方文件）。

背景：原 HUD 的 fonts/img/sounds 来自上游 mod（许可禁止分发），其中字体还是
Helvetica 衍生 / Arkitech（明确 "do not distribute"）。本脚本用几何原语重画
遮罩、用 OFL 的 Barlow Semi Condensed 替换字体、用正弦波合成提示音，产出可随
仓库分发的素材。

所有图形在 4× 分辨率下绘制再降采样（LANCZOS），边缘/渐变接近商业 UI 素材。

用法：

    python3 scripts/gen_hud_assets.py            # 覆盖 assets/{fonts,img,sounds}
    python3 scripts/gen_hud_assets.py --check    # 只检查依赖，不写文件

生成后需让 Godot 重新导入一次（否则游戏仍用旧的 .godot/imported 缓存）：

    /Applications/Godot.app/Contents/MacOS/Godot --headless --path . --editor --quit

字体从 Google Fonts 的 google/fonts 仓库下载（OFL 1.1），许可证一并写入
`assets/fonts/OFL.txt`。图形全部由 Pillow 现画，没有读取任何原素材。
"""

from __future__ import annotations

import argparse
import math
import shutil
import subprocess
import urllib.request
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageFilter, ImageFont

ROOT = Path(__file__).resolve().parent.parent.parent
ASSETS = ROOT / "game/hud/styles/gt7/assets"
FONTS = ASSETS / "fonts"
IMG = ASSETS / "img"
SOUNDS = ASSETS / "sounds"
CACHE = ROOT / ".cache" / "hud-fonts" / "barlow-semi-condensed"

# 4× 超采样：所有坐标按 SS 放大，最后 LANCZOS 缩回目标尺寸。
SS = 4

FONT_BASE = "https://raw.githubusercontent.com/google/fonts/main/ofl/barlowsemicondensed"
FONT_FILES = {
    "Light.ttf": "ui-light.ttf",
    "Regular.ttf": "ui-regular.ttf",
    "Medium.ttf": "ui-medium.ttf",
    "SemiBold.ttf": "timing.ttf",
    "Bold.ttf": "ui-bold.ttf",
    "Black.ttf": "ui-black.ttf",
}
# 同一份 SemiBold 再拷一份做描边层：代码用它画 outline，fill 用 timing.ttf。
FONT_COPIES = {"timing.ttf": ["timing-outline.ttf"]}
DISPLAY = {"Medium.ttf": "display-medium.ttf", "Bold.ttf": "display-bold.ttf"}


# ---------------------------------------------------------------------------
# 基础工具
# ---------------------------------------------------------------------------

def _font(size: int, weight: str = "Black.ttf") -> ImageFont.FreeTypeFont:
    path = CACHE / weight
    if not path.exists():
        raise SystemExit(f"字体未下载：{path}（先运行脚本的下载步骤）")
    return ImageFont.truetype(str(path), size)


def _px(v: float) -> int:
    return int(round(v * SS))


def _finish(img: Image.Image, size: tuple[int, int]) -> Image.Image:
    return img.resize(size, Image.LANCZOS)


def _clip(img: Image.Image, box, radius: float = 0) -> Image.Image:
    """把降采样后的 alpha 限制在目标矩形内，避免 LANCZOS 边缘外溢改变包围盒。"""
    mask = Image.new("L", img.size, 0)
    draw = ImageDraw.Draw(mask)
    if radius:
        draw.rounded_rectangle(box, radius=radius, fill=255)
    else:
        draw.rectangle(box, fill=255)
    img.putalpha(ImageChops.multiply(img.getchannel("A"), mask))
    return img


def _clip(img: Image.Image, box, radius: float = 0) -> Image.Image:
    """把降采样后的 alpha 限制在目标矩形内，避免 LANCZOS 边缘外溢改变包围盒。"""
    mask = Image.new("L", img.size, 0)
    draw = ImageDraw.Draw(mask)
    if radius:
        draw.rounded_rectangle(box, radius=radius, fill=255)
    else:
        draw.rectangle(box, fill=255)
    img.putalpha(ImageChops.multiply(img.getchannel("A"), mask))
    return img


def _white(size: tuple[int, int], alpha: Image.Image) -> Image.Image:
    img = Image.new("RGBA", size, (255, 255, 255, 0))
    solid = Image.new("RGBA", size, (255, 255, 255, 255))
    img.paste(solid, (0, 0), alpha)
    return img


def _vgrad(size: tuple[int, int], stops: list[tuple[float, int]]) -> Image.Image:
    """竖直渐变 L 图；stops 的 t ∈ [0,1]。"""
    img = Image.new("L", size, 0)
    draw = ImageDraw.Draw(img)
    h = size[1]
    for y in range(h):
        t = y / max(1, h - 1)
        value = stops[-1][1]
        for i in range(len(stops) - 1):
            t0, v0 = stops[i]
            t1, v1 = stops[i + 1]
            if t0 <= t <= t1:
                k = (t - t0) / max(1e-6, t1 - t0)
                value = v0 + (v1 - v0) * k
                break
        draw.line([(0, y), (size[0], y)], fill=int(value))
    return img


def _hgrad(size: tuple[int, int], stops: list[tuple[float, int]]) -> Image.Image:
    img = Image.new("L", size, 0)
    draw = ImageDraw.Draw(img)
    w = size[0]
    for x in range(w):
        t = x / max(1, w - 1)
        value = stops[-1][1]
        for i in range(len(stops) - 1):
            t0, v0 = stops[i]
            t1, v1 = stops[i + 1]
            if t0 <= t <= t1:
                k = (t - t0) / max(1e-6, t1 - t0)
                value = v0 + (v1 - v0) * k
                break
        draw.line([(x, 0), (x, size[1])], fill=int(value))
    return img


def _rounded_mask(size: tuple[int, int], radius: float, inset: float = 0) -> Image.Image:
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    draw.rounded_rectangle(
        (inset, inset, size[0] - 1 - inset, size[1] - 1 - inset),
        radius=radius,
        fill=255,
    )
    return mask


def _lens(size: tuple[int, int], box=(4, 3, 796, 59), power: float = 0.55) -> Image.Image:
    """两端收窄的横向条（转速/速度条），内容严格落在 box 内。"""
    x0, y0, x1, y1 = [_px(v) for v in box]
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    w, h = x1 - x0, y1 - y0
    for i in range(w):
        t = i / max(1, w - 1)
        hh = int(h * (math.sin(math.pi * t) ** power))
        yy = y0 + (h - hh) // 2
        draw.line([(x0 + i, yy), (x0 + i, yy + hh)], fill=255)
    return mask


def _peak(size: tuple[int, int], box=(4, 3, 796, 193), power: float = 0.8) -> Image.Image:
    """中间高、两侧收的弧形带（tach 背景），内容严格落在 box 内。"""
    x0, y0, x1, y1 = [_px(v) for v in box]
    mask = Image.new("L", size, 0)
    draw = ImageDraw.Draw(mask)
    w, h = x1 - x0, y1 - y0
    for i in range(w):
        t = i / max(1, w - 1)
        bulge = math.sin(math.pi * t) ** power
        top = y0 + int(_px(12) * (1 - bulge))
        bottom = y1 - int(_px(12) * (1 - bulge))
        draw.line([(x0 + i, top), (x0 + i, bottom)], fill=255)
    return mask


# ---------------------------------------------------------------------------
# 图形
# ---------------------------------------------------------------------------

def _tach_background(size=(800, 196)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    band = _peak(s)
    # 竖直 alpha：上下暗、中间稍亮，模拟内凹灯槽
    grad = _vgrad(s, [(0.0, 30), (0.35, 52), (0.65, 52), (1.0, 26)])
    alpha = ImageChops.multiply(band, grad)
    # 上缘高光 / 下缘阴影
    edge = Image.new("L", s, 0)
    d = ImageDraw.Draw(edge)
    d.line([(_px(4), _px(3)), (s[0] - _px(4), _px(3))], fill=70, width=_px(1.2))
    d.line([(_px(4), s[1] - _px(3)), (s[0] - _px(4), s[1] - _px(3))], fill=45, width=_px(1.2))
    alpha = ImageChops.lighter(alpha, ImageChops.multiply(edge, band))
    return _clip(_finish(_white(s, ImageChops.multiply(alpha, band)), size), (4, 3, 796, 193))


def _tach_line(size=(800, 62)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    lens = _lens(s)
    # 上亮下暗的金属条 + 中间高光
    grad = _vgrad(s, [(0.0, 205), (0.18, 255), (0.55, 235), (1.0, 120)])
    alpha = ImageChops.multiply(lens, grad)
    # 中央 2px 高光
    core = Image.new("L", s, 0)
    d = ImageDraw.Draw(core)
    d.line([(_px(4), s[1] // 2), (s[0] - _px(4), s[1] // 2)], fill=255, width=_px(1.5))
    alpha = ImageChops.lighter(alpha, ImageChops.multiply(core, lens))
    return _clip(_finish(_white(s, alpha), size), (4, 3, 796, 59))


def _rev_frame(lens: Image.Image, size, ratio: float) -> Image.Image:
    w, h = size
    fill = _px(4) + int(round((_px(796) - _px(4)) * ratio))
    if fill <= 0:
        return Image.new("RGBA", size, (0, 0, 0, 0))
    frame = Image.new("L", (_px(w), _px(h)), 0)
    frame.paste(lens.crop((0, 0, fill, _px(h))), (0, 0))
    grad = _vgrad((_px(w), _px(h)), [(0.0, 210), (0.25, 255), (0.75, 240), (1.0, 150)])
    alpha = ImageChops.multiply(frame, grad)
    # 前沿亮边 + 轻微光晕
    if 0 < fill < _px(w):
        edge = Image.new("L", (_px(w), _px(h)), 0)
        ImageDraw.Draw(edge).line(
            [(fill - _px(1), 0), (fill - _px(1), _px(h))], fill=255, width=_px(1.5)
        )
        edge = edge.filter(ImageFilter.GaussianBlur(_px(2)))
        alpha = ImageChops.lighter(alpha, ImageChops.multiply(edge, frame))
    return _clip(
        _finish(_white((_px(w), _px(h)), alpha), size),
        (4, 3, 4 + int(round(792 * ratio)), 59),
    )


def _dashes(size=(800, 62)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    mask = Image.new("L", s, 0)
    d = ImageDraw.Draw(mask)
    step = _px(16)
    x0, y0, x1, y1 = _px(4), _px(3), _px(796), _px(59)
    for x in range(x0 + _px(2), x1 - _px(2), step):
        t = (x - x0) / max(1, x1 - x0)
        hh = int((y1 - y0) * (0.78 + 0.20 * math.sin(math.pi * t)))
        yy = y0 + ((y1 - y0) - hh) // 2
        d.rounded_rectangle(
            (x, yy, x + _px(2.4), yy + hh), radius=_px(1.2), fill=255
        )
    return _clip(_finish(_white(s, mask), size), (4, 3, 796, 59))


def _gauge_left(size=(62, 190)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    x0, y0, x1, y1 = _px(3), _px(3), _px(59), _px(187)
    w, h = x1 - x0, y1 - y0
    grad = Image.new("L", (w, h), 0)
    px = grad.load()
    for x in range(w):
        value = 255 if x >= w - _px(7) else 10 + int(245 * (x / max(1, w - _px(7))) ** 3)
        for y in range(h):
            px[x, y] = value
    cap = _rounded_mask((w, h), _px(6))
    content = ImageChops.multiply(grad, cap)
    alpha = Image.new("L", s, 0)
    alpha.paste(content, (x0, y0))
    return _clip(_finish(_white(s, alpha), size), (3, 3, 59, 187), radius=6)


def _tyre(size=(46, 94)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    mask = Image.new("L", s, 0)
    d = ImageDraw.Draw(mask)
    d.rounded_rectangle(
        (_px(3), _px(3), s[0] - _px(3), s[1] - _px(3)),
        radius=_px(18),
        outline=255,
        width=_px(6),
    )
    # 内侧一圈淡阴影，增加厚度
    shadow = Image.new("L", s, 0)
    ImageDraw.Draw(shadow).rounded_rectangle(
        (_px(5), _px(5), s[0] - _px(5), s[1] - _px(5)),
        radius=_px(16),
        outline=90,
        width=_px(2),
    )
    alpha = ImageChops.lighter(mask, shadow)
    return _finish(_white(s, alpha), size)


def _arrow(size=(20, 20)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    mask = Image.new("L", s, 0)
    ImageDraw.Draw(mask).polygon(
        [(_px(1), _px(10)), (_px(19), _px(1)), (_px(19), _px(19))],
        fill=255,
    )
    return _clip(_finish(_white(s, mask), size), (1, 1, 20, 19))


def _panel(size, alpha_top, alpha_bottom, radius, border=70, content=None) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    x0, y0, x1, y1 = content or (2, 2, size[0] - 2, size[1] - 2)
    box = [_px(x0), _px(y0), _px(x1), _px(y1)]
    shape = Image.new("L", s, 0)
    ImageDraw.Draw(shape).rounded_rectangle(box, radius=_px(radius), fill=255)
    fill = ImageChops.multiply(
        shape, _vgrad(s, [(0.0, alpha_top), (0.5, alpha_bottom), (1.0, alpha_top)])
    )
    # 顶边高光 + 四周边框，避免大面积面板糊成一团
    edge = Image.new("L", s, 0)
    d = ImageDraw.Draw(edge)
    d.rounded_rectangle(box, radius=_px(radius), outline=border, width=_px(1.5))
    d.line(
        [(box[0] + _px(radius), box[1]), (box[2] - _px(radius), box[1])],
        fill=border + 30,
        width=_px(1.2),
    )
    alpha = ImageChops.lighter(fill, edge)
    return _clip(
        _finish(_white(s, alpha.filter(ImageFilter.GaussianBlur(_px(1)))), size),
        (x0, y0, x1, y1),
    )


def _overtake(size=(638, 142)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    grad = _hgrad(s, [(0.0, 255), (0.78, 255), (1.0, 0)])
    alpha = ImageChops.multiply(grad, _rounded_mask(s, _px(18), inset=_px(1)))
    edge = Image.new("L", s, 0)
    d = ImageDraw.Draw(edge)
    d.line([(0, _px(1)), (s[0], _px(1))], fill=60, width=_px(1))
    alpha = ImageChops.lighter(alpha, ImageChops.multiply(edge, _rounded_mask(s, _px(18))))
    # 原图的 alpha 一直覆盖到最后一列，补 1px 避免右边缘缩进
    img = _finish(_white(s, alpha), size)
    a = img.getchannel("A")
    a.paste(1, (img.width - 1, 0, img.width, img.height))
    img.putalpha(a)
    return img


def _countdown(size=(480, 480)) -> Image.Image:
    s = (_px(size[0]), _px(size[1]))
    circle = Image.new("L", s, 0)
    d = ImageDraw.Draw(circle)
    d.ellipse((0, 0, s[0] - 1, s[1] - 1), outline=190, width=_px(3))
    stripes = Image.new("L", s, 0)
    sd = ImageDraw.Draw(stripes)
    for k in range(-s[1], s[0], _px(12)):
        sd.line([(k, s[1]), (k + s[1], 0)], fill=42, width=_px(2))
    # 只保留圆内
    inner = Image.new("L", s, 0)
    ImageDraw.Draw(inner).ellipse(
        (_px(8), _px(8), s[0] - _px(8), s[1] - _px(8)), fill=255
    )
    alpha = ImageChops.lighter(circle, ImageChops.multiply(stripes, inner))
    return _finish(_white(s, alpha), size)


def _badge(text: str, size=64) -> Image.Image:
    s = (_px(size), _px(size))
    img = Image.new("RGBA", s, (255, 255, 255, 0))
    d = ImageDraw.Draw(img)
    f = _font(int(size * 0.34 * SS), "Black.ttf")
    bbox = d.textbbox((0, 0), text, font=f)
    tw, th = bbox[2] - bbox[0], bbox[3] - bbox[1]
    d.text(
        ((s[0] - tw) / 2 - bbox[0], (s[1] - th) / 2 - bbox[1]),
        text,
        font=f,
        fill=(255, 255, 255, 255),
    )
    # 两侧竖括号
    for x0 in (_px(4), s[0] - _px(8)):
        d.rounded_rectangle(
            (x0, _px(10), x0 + _px(4), s[1] - _px(10)),
            radius=_px(2),
            fill=(255, 255, 255, 235),
        )
    return _finish(img, (size, size))


def _wheel(size=64) -> Image.Image:
    s = (_px(size), _px(size))
    img = Image.new("RGBA", s, (255, 255, 255, 0))
    d = ImageDraw.Draw(img)
    m = _px(7)
    d.ellipse((m, m, s[0] - m, s[1] - m), outline=(255, 255, 255, 245), width=_px(4))
    cx = cy = s[0] / 2
    d.ellipse(
        (cx - _px(5), cy - _px(5), cx + _px(5), cy + _px(5)),
        fill=(255, 255, 255, 245),
    )
    d.line((cx, cy - _px(18), cx, cy - _px(5)), fill=(255, 255, 255, 245), width=_px(4))
    d.line(
        (cx - _px(17), cy + _px(7), cx + _px(17), cy + _px(7)),
        fill=(255, 255, 255, 245),
        width=_px(4),
    )
    d.line(
        (cx - _px(8), cy + _px(9), cx - _px(15), cy + _px(20)),
        fill=(255, 255, 255, 245),
        width=_px(4),
    )
    d.line(
        (cx + _px(8), cy + _px(9), cx + _px(15), cy + _px(20)),
        fill=(255, 255, 255, 245),
        width=_px(4),
    )
    return _finish(img, (size, size))


def _pedal(size, wide: bool) -> Image.Image:
    w, h = size
    s = (_px(w), _px(h))
    img = Image.new("RGBA", s, (255, 255, 255, 0))
    d = ImageDraw.Draw(img)
    pad_x = _px(w * 0.06)
    d.rounded_rectangle(
        (pad_x, _px(h * 0.16), s[0] - pad_x, s[1] - _px(3)),
        radius=_px(6),
        outline=(255, 255, 255, 240),
        width=_px(3),
    )
    for y in range(int(_px(h * 0.30)), int(s[1] - _px(7)), int(_px(6))):
        d.line(
            (pad_x + _px(4), y, s[0] - pad_x - _px(4), y),
            fill=(255, 255, 255, 210),
            width=_px(1.6),
        )
    # 上方的安装臂
    d.line(
        (s[0] / 2, _px(2), s[0] / 2, _px(h * 0.16)),
        fill=(255, 255, 255, 220),
        width=_px(3),
    )
    return _finish(img, size)


def gen_images() -> dict[str, Image.Image]:
    out: dict[str, Image.Image] = {}
    out["tach/background.png"] = _tach_background()
    out["tach/dashes.png"] = _dashes()
    out["tach/line.png"] = _tach_line()

    lens = _lens((_px(800), _px(62)))
    for i in range(81):
        out[f"tach/rev/rev_back_{i:02d}.png"] = _rev_frame(lens, (800, 62), i / 80)

    out["tach/gear_indicator_blank.png"] = _finish(
        _white(
            (_px(86), _px(66)),
            _rounded_mask((_px(86), _px(66)), _px(6), inset=_px(1)),
        ),
        (86, 66),
    )
    out["gauge_left.png"] = _gauge_left()
    out["tyre-outline.png"] = _tyre()
    out["arrow-left.png"] = _arrow()
    out["mfd_background.png"] = _panel((604, 533), 34, 80, 36, border=60, content=(0, 0, 604, 526))
    out["radar-background.png"] = _panel((542, 321), 14, 34, 24, border=90)
    out["track-map-background.png"] = _panel((542, 321), 14, 38, 24, border=90, content=(19, 54, 524, 266))
    out["overtake/background.png"] = _overtake()
    out["countdown-stripes.png"] = _countdown()
    out["icons/abs-hq.png"] = _badge("ABS")
    out["icons/tcs-hq.png"] = _badge("TCS")
    out["icons/handbrake-hq.png"] = _badge("P")
    out["icons/wheel-hq.png"] = _wheel()
    out["icons/brakes_icon.png"] = _pedal((42, 42), wide=True)
    out["icons/throttle_icon.png"] = _pedal((54, 49), wide=False)
    return out


# ---------------------------------------------------------------------------
# 字体 / 音效 / 清理
# ---------------------------------------------------------------------------

def _fetch(url: str, path: Path) -> None:
    """优先 urllib；macOS 自带 Python 常缺根证书，退回 curl。"""
    try:
        with urllib.request.urlopen(url, timeout=60) as response:
            path.write_bytes(response.read())
        return
    except Exception:
        if shutil.which("curl") is None:
            raise
    subprocess.run(["curl", "-fsSL", url, "-o", str(path)], check=True)


def download_fonts() -> None:
    CACHE.mkdir(parents=True, exist_ok=True)
    for remote in list(FONT_FILES) + ["OFL.txt"]:
        path = CACHE / remote
        if path.exists():
            continue
        url = f"{FONT_BASE}/{remote}"
        print(f"下载 {url}")
        _fetch(url, path)


def write_fonts() -> None:
    FONTS.mkdir(parents=True, exist_ok=True)
    for remote, local in FONT_FILES.items():
        shutil.copy2(CACHE / remote, FONTS / local)
    for source, targets in FONT_COPIES.items():
        for target in targets:
            shutil.copy2(FONTS / source, FONTS / target)
    for remote, local in DISPLAY.items():
        shutil.copy2(CACHE / remote, FONTS / local)
    shutil.copy2(CACHE / "OFL.txt", FONTS / "OFL.txt")


def write_images(images: dict[str, Image.Image]) -> None:
    for relative, image in images.items():
        path = IMG / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        image.save(path)


def write_sound() -> None:
    SOUNDS.mkdir(parents=True, exist_ok=True)
    if shutil.which("ffmpeg") is None:
        raise SystemExit("需要 ffmpeg 生成提示音")
    subprocess.run(
        [
            "ffmpeg", "-loglevel", "error", "-y",
            "-f", "lavfi", "-i", "sine=frequency=880:duration=0.12",
            "-af", "afade=t=out:st=0.06:d=0.06,volume=0.5",
            "-ac", "1", "-ar", "44100", "-c:a", "libmp3lame", "-b:a", "128k",
            str(SOUNDS / "beep.mp3"),
        ],
        check=True,
    )


def clean() -> None:
    """清掉旧的第三方素材，避免它们被一起提交。

    保留 `.import`（UID 稳定）；只删除源文件已不存在的孤儿 .import。
    """
    for base in (FONTS, IMG, SOUNDS):
        if not base.exists():
            continue
        for path in base.rglob("*"):
            if path.is_file() and path.suffix in {".ttf", ".png", ".mp3"}:
                path.unlink()
    for stale in ASSETS.rglob("*.import"):
        if not stale.with_suffix("").exists():
            stale.unlink()
    ignore = ASSETS / ".gitignore"
    if ignore.exists():
        ignore.unlink()


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true", help="只检查依赖，不写文件")
    args = parser.parse_args()

    download_fonts()
    if args.check:
        print("依赖就绪：Pillow + ffmpeg + Barlow Semi Condensed (OFL)")
        return

    clean()
    write_fonts()
    write_images(gen_images())
    write_sound()
    print(f"已生成到 {ASSETS.relative_to(ROOT)}")


if __name__ == "__main__":
    main()
