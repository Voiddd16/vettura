#!/usr/bin/env python3
"""录一整圈 AI 驾驶视频：引擎 MovieWriter 直出整段视频 + FMOD 音轨，ffmpeg 转 mp4。

用法::

    python3 scripts/record_ai_lap.py                      # 完整一圈，默认赛道/车
    python3 scripts/record_ai_lap.py --laps 3 --best-lap  # 连跑三圈并剪出最快一圈
    python3 scripts/record_ai_lap.py --max-s 60           # 只录前 60 秒
    python3 scripts/record_ai_lap.py --view cockpit       # 驾驶位视角
    python3 scripts/record_ai_lap.py --view drone         # 无人机追踪
    python3 scripts/record_ai_lap.py --view tcam          # 赛道边定点机位追踪
    python3 scripts/record_ai_lap.py --car res://mods/trr_porsche_992_gt3r
    python3 scripts/record_ai_lap.py --car res://mods/bmw_m4_gt3_acc --livery 1_2022_st_racing_28
    python3 scripts/record_ai_lap.py --car res://mods/bmw_m4_gt3_acc --livery stock
    python3 scripts/record_ai_lap.py --resolution 2560x1440 --crf 18 --preset slow
    python3 scripts/record_ai_lap.py --keep-avi           # 保留中间 AVI

链路：Godot 以 `--write-movie` 运行 `res://probes/ai_lap.tscn`，引擎里的
MovieWriter 一边跑一边把每个渲染帧写进**同一个 AVI**（MJPEG 视频 + PCM 音轨），
不存在「逐帧截图再拼接」；跑完只得到一个连续视频文件。脚本最后用 ffmpeg 把它
转成 H.264/AAC 的 mp4。

声音：FMOD 通过 fmod-gdextension 的 Godot Audio Bus（On Demand）输出，直接进入
Godot 混音总线；MovieWriter 写出的 AVI 的 PCM 音轨就是 FMOD 的实时混音，按录制
帧采样对齐，转码时原样带入 mp4，不再需要单独录 WAV / atempo 对齐 / 二次混流。

分辨率：Movie Maker 按**根视口**尺寸录制。工程 `stretch/mode=canvas_items`
把根视口固定在 1280×720，所以脚本在录制期间临时写 `override.cfg`（viewport =
--resolution、`stretch/mode=disabled`），结束后删除/还原。

环境变量由本脚本转给 Godot：`AI_LAP_TRACK` / `AI_LAP_LAYOUT` / `AI_LAP_CAR` /
`AI_LAP_SKILL`（AI 难度 0..=110）/ `AI_LAP_LIVERY`（涂装目录名；不传则探针沿用
`GameSettings` 里玩家给该车选的涂装，`--livery stock` 强制原厂外观）/
`AI_LAP_VIEW`（chase / cockpit / hood /
bumper / wheel / drone / tcam / orbit）。
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import os
import re
import shutil
import signal
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
SCENE = "res://probes/ai_lap.tscn"
OVERRIDE = ROOT / "override.cfg"
OVERRIDE_MARK = "; vettura-record-movie (temporary)"
PROJECT_BASE_SIZE = (1280, 720)


def default_godot() -> str:
    """Godot 可执行文件：`$GODOT` > PATH > macOS 默认安装位置。"""
    override = os.environ.get("GODOT")
    if override:
        return override
    candidates = [
        shutil.which("godot"),
        shutil.which("godot4"),
        "/Applications/Godot.app/Contents/MacOS/Godot",
        "/Applications/Godot_mono.app/Contents/MacOS/Godot",
    ]
    for candidate in candidates:
        if candidate and Path(candidate).exists():
            return candidate
    return "godot"


# 默认难度档位：AC 的 AI level，110 = 巅峰（与探针 ai_lap.gd 一致）。见 docs/architecture/architecture-overview.md 的难度表。
DEFAULT_SKILL = 110


def find_tool(name: str, override: str | None = None) -> str:
    if override:
        return override
    for candidate in (name, f"/opt/homebrew/bin/{name}", f"/usr/local/bin/{name}"):
        found = shutil.which(candidate)
        if found:
            return found
    raise SystemExit(f"{name} not found: install it or pass --{name}")


def media_duration(path: Path, ffprobe: str) -> float:
    out = subprocess.run(
        [ffprobe, "-v", "error", "-show_entries", "format=duration",
         "-of", "json", str(path)],
        capture_output=True, text=True,
    )
    if out.returncode != 0:
        raise SystemExit(f"ffprobe 读取时长失败：{path}\n{out.stderr[-800:]}")
    return float(json.loads(out.stdout)["format"]["duration"])


def audio_levels(path: Path, ffmpeg: str) -> tuple[float | None, float | None]:
    """返回 (mean_volume, max_volume)，单位 dB；读不到时返回 (None, None)。

    FMOD 走 Godot Audio Bus 后音轨由 MovieWriter 直接写进 AVI；若插件没加载、
    路由仍停在独立设备或 `-map` 漏掉音轨，成片会静音但文件照样“成功”。
    这里做一次电平检查，静音直接报错，不让废片交付。
    """
    out = subprocess.run(
        [ffmpeg, "-hide_banner", "-nostats", "-i", str(path),
         "-af", "volumedetect", "-f", "null", "-"],
        capture_output=True, text=True,
    )
    mean = peak = None
    for line in out.stderr.splitlines():
        if "mean_volume:" in line:
            mean = _db_value(line)
        elif "max_volume:" in line:
            peak = _db_value(line)
    return mean, peak


def _db_value(line: str) -> float | None:
    text = line.split(":", 1)[1].strip().split()[0]
    try:
        return float(text)
    except (ValueError, IndexError):
        return None


def parse_laps(text: str) -> list[dict[str, object]]:
    """从探针输出里解析每圈完成时刻。

    行格式：
    `[ai-lap] LAP 2 done: last=117.56 s best=117.56 s sectors=[...] valid(last)=true t=242.345`
    `t` 是该次越线时的仿真器累计秒数，与 MovieWriter 的录制时间轴同起点。
    """
    pattern = re.compile(
        r"\[ai-lap\] LAP (\d+) done: last=([\d.]+) s best=([\d.]+) s "
        r".*?valid\(last\)=(\w+) t=([\d.]+)"
    )
    laps: list[dict[str, object]] = []
    for match in pattern.finditer(text):
        laps.append(
            {
                "lap": int(match.group(1)),
                "time_s": float(match.group(2)),
                "best_s": float(match.group(3)),
                "valid": match.group(4).lower() == "true",
                "end_s": float(match.group(5)),
            }
        )
    return laps


class movie_override:
    """临时把根视口设成录制分辨率（MovieWriter 在首帧前就定尺寸）。

    工程用 `canvas_items` 拉伸，根视口永远是 1280×720；`--resolution` 只改窗口。
    没有 `override.cfg` 时 Godot 用 project.godot 的 viewport 尺寸录制，所以这里
    写一份临时 override，退出时恢复原文件（或删除）。
    """

    def __init__(self, size: str) -> None:
        self.width, self.height = self._parse(size)
        self._saved: str | None = None

    @staticmethod
    def _parse(size: str) -> tuple[int, int]:
        parts = size.lower().split("x", 1)
        if len(parts) != 2 or not parts[0].isdigit() or not parts[1].isdigit():
            raise SystemExit(f"非法分辨率：{size}（例：2560x1440）")
        return int(parts[0]), int(parts[1])

    def needs_override(self) -> bool:
        return (self.width, self.height) != PROJECT_BASE_SIZE

    def __enter__(self) -> "movie_override":
        if not self.needs_override():
            return self
        # 上次被 kill -9 时可能留下我们的临时文件：认标记后直接删，不碰用户自己的。
        if OVERRIDE.exists():
            text = OVERRIDE.read_text(encoding="utf-8")
            if text.startswith(OVERRIDE_MARK):
                OVERRIDE.unlink()
            else:
                self._saved = text
        OVERRIDE.write_text(
            OVERRIDE_MARK + "\n"
            "[display]\n"
            f"window/size/viewport_width={self.width}\n"
            f"window/size/viewport_height={self.height}\n"
            'window/stretch/mode="disabled"\n',
            encoding="utf-8",
        )
        return self

    def __exit__(self, *exc: object) -> None:
        if not self.needs_override():
            return
        if self._saved is None:
            OVERRIDE.unlink(missing_ok=True)
        else:
            OVERRIDE.write_text(self._saved, encoding="utf-8")


def main() -> int:
    # SIGTERM（kill / 后台任务被取消）默认不会展开 with 块，override.cfg 会残留；
    # 转成 SystemExit 让上下文管理器正常恢复项目文件。
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(143))
    parser = argparse.ArgumentParser(description="record a full AI lap as mp4")
    parser.add_argument("--godot", default=default_godot(), help="Godot 可执行文件（默认自动探测 / $GODOT）")
    parser.add_argument("--ffmpeg", default=None, help="ffmpeg 路径")
    parser.add_argument("--ffprobe", default=None, help="ffprobe 路径")
    parser.add_argument("--fps", type=int, default=60, help="录制/输出帧率（默认 60）")
    parser.add_argument("--max-s", type=float, default=400.0, help="圈时/最长跑动秒数")
    parser.add_argument("--laps", type=int, default=1, help="目标圈数")
    parser.add_argument("--skill", type=int, default=DEFAULT_SKILL, help="AI 难度 0..=110")
    parser.add_argument("--ai-pace", type=float, default=1.0,
                        help="AI 外部配速倍率（110 档自带约 1.65）")
    parser.add_argument("--track", default=os.environ.get("AI_LAP_TRACK", "daytona_2017"))
    parser.add_argument("--layout", default=os.environ.get("AI_LAP_LAYOUT", "roadcourse"))
    parser.add_argument(
        "--car",
        default=os.environ.get("AI_LAP_CAR", "res://mods/trr_porsche_992_gt3r"),
    )
    parser.add_argument("--livery", default=None,
                        help="涂装目录名（如 1_2022_st_racing_28）；不传则沿用玩家"
                             "存档里给这台车选的涂装，传 stock 强制原厂外观")
    parser.add_argument("--view", choices=("chase", "cockpit", "hood", "bumper",
                                          "wheel", "drone", "tcam", "orbit"),
                        default="chase",
                        help="相机视角：chase=车后（默认）、cockpit=驾驶位、"
                             "hood=前机盖、bumper=保险杠、wheel=轮胎、"
                             "drone=无人机、tcam=定点追踪、orbit=环绕")
    parser.add_argument("--resolution", default="1920x1080",
                        help="录制分辨率（MovieWriter 按根视口录制）")
    parser.add_argument("--upscaler", default="native",
                        choices=["off", "auto", "native", "fsr1", "fsr2",
                                 "metalfx_spatial", "metalfx_temporal"],
                        help="上采样器（off = 不改显示管线、关闭 MSAA，录制更快；"
                             "最高画质用 native）")
    parser.add_argument("--upscaler-scale", type=float, default=1.0,
                        help="3D 渲染比例（1.0 = 原生分辨率）")
    parser.add_argument("--crf", type=int, default=20, help="x264 CRF（越小画质越高）")
    parser.add_argument("--preset", default="slow",
                        choices=["ultrafast", "superfast", "veryfast", "faster",
                                 "fast", "medium", "slow", "slower", "veryslow"],
                        help="x264 编码预设")
    parser.add_argument("--out", type=Path, default=None, help="输出 mp4 路径")
    parser.add_argument("--best-lap", action="store_true",
                        help="从多圈录制里剪出最快的一圈（配合 --laps N；含音轨时同步裁切）")
    parser.add_argument("--lap-pad-before", type=float, default=0.25,
                        help="--best-lap 在起跑线前多留的秒数（默认 0.25）")
    parser.add_argument("--lap-pad-after", type=float, default=0.25,
                        help="--best-lap 在终点线后多留的秒数（默认 0.25）")
    parser.add_argument("--keep-avi", action="store_true", help="保留中间 AVI")
    parser.add_argument("--no-audio", dest="audio", action="store_false", default=True,
                        help="只录视频，不编码音频")
    parser.add_argument("--no-run", action="store_true", help="只转码已有 AVI，不跑 Godot")
    parser.add_argument("--lap-log", type=Path, default=None,
                        help="配合 --no-run --best-lap：从保存的 Godot 日志/标准输出里解析圈时")
    args = parser.parse_args()

    ffmpeg = find_tool("ffmpeg", args.ffmpeg)
    ffprobe = find_tool("ffprobe", args.ffprobe)

    stamp = dt.datetime.now().strftime("%Y%m%d-%H%M%S")
    # `--track/--car` 可能是 `res://mods/xxx`，直接拼进文件名会造出 `ai_lap_res:/...`
    # 这种目录。只取最后一段并去掉路径分隔符。
    def tag(value: str, fallback: str) -> str:
        name = value.rstrip("/").rsplit("/", 1)[-1]
        cleaned = "".join(ch if ch.isalnum() or ch in "._-" else "_" for ch in name)
        return cleaned or fallback

    car_tag = tag(args.car, "default") if args.car else "default"
    track_tag = tag(args.track, "track")
    out = args.out or ROOT / f"build/ai_lap_{track_tag}_{args.layout}_{car_tag}_{args.view}_{stamp}.mp4"
    out.parent.mkdir(parents=True, exist_ok=True)
    avi = out.with_suffix(".avi")

    if args.best_lap and args.no_run and args.lap_log is None:
        print("[record] --best-lap 需要圈时日志：要么本次运行 Godot，"
              "要么用 --no-run --lap-log <日志文件>")
        return 1
    if args.best_lap and args.out is None:
        out = out.with_name(out.stem + "_best.mp4")
        avi = out.with_suffix(".avi")

    chosen: dict[str, object] | None = None
    clip_start = 0.0
    clip_end = 0.0
    if not args.no_run:
        env = dict(os.environ)
        env.update(
            {
                "AI_LAP_CAM": "1",
                "AI_LAP_MAX_S": str(args.max_s),
                "AI_LAP_LAPS": str(args.laps),
                "AI_LAP_SKILL": str(args.skill),
                "AI_LAP_PACE": str(args.ai_pace),
                "AI_LAP_TRACK": args.track,
                "AI_LAP_LAYOUT": args.layout,
                "AI_LAP_VIEW": args.view,
                "AI_LAP_WINDOW": args.resolution,
                "AI_LAP_1TO1": "1",
                "AI_LAP_UPSCALER": "" if args.upscaler == "off" else args.upscaler,
                "AI_LAP_UPSCALER_SCALE": str(args.upscaler_scale),
            }
        )
        if args.car:
            env["AI_LAP_CAR"] = args.car
        if args.livery is not None:
            livery = args.livery.strip()
            env["AI_LAP_LIVERY"] = "__stock__" if livery.lower() in (
                "stock", "off", "none", "原厂", "原厂外观") else livery
        print(f"[record] MovieWriter 直录 {args.resolution} @ {args.fps}fps -> {avi}")
        print(f"[record] 难度 skill={args.skill} pace={args.ai_pace}  "
              f"目标 {args.laps} 圈  上限 {args.max_s:.0f}s")
        with movie_override(args.resolution):
            proc = subprocess.run(
                [args.godot, "--path", str(ROOT), SCENE,
                 "--write-movie", str(avi),
                 "--fixed-fps", str(args.fps),
                 "--resolution", args.resolution],
                env=env,
                capture_output=True,
                text=True,
            )
        tail = proc.stdout.strip().splitlines()[-8:]
        for line in tail:
            print("[godot]", line)
        if proc.stderr.strip():
            for line in proc.stderr.strip().splitlines()[-10:]:
                print("[godot-err]", line)
        if "finished" not in proc.stdout:
            print(f"[record] Godot 进程退出码 {proc.returncode}，没有抓到完整一圈")
            return proc.returncode or 1
        if not avi.exists():
            print("[record] 没生成 AVI，检查 --write-movie 与 MovieWriter 支持")
            return 1
    if args.best_lap:
        lap_text = proc.stdout if not args.no_run else args.lap_log.read_text(
            encoding="utf-8", errors="ignore")
        laps = parse_laps(lap_text)
        for lap in laps:
            print("[record] LAP %d  %8.2f s  valid=%s  (line t=%.3f s)"
                  % (lap["lap"], lap["time_s"], lap["valid"], lap["end_s"]))
        valid = [lap for lap in laps if lap["valid"]]
        if not valid:
            print("[record] 没有有效的完整圈，无法剪出最快圈")
            return 1
        chosen = min(valid, key=lambda lap: lap["time_s"])
        print("[record] 最快圈：LAP %d，%.2f s（候选 %d 圈）"
              % (chosen["lap"], chosen["time_s"], len(valid)))
        clip_start = max(0.0, chosen["end_s"] - chosen["time_s"] - args.lap_pad_before)
        clip_end = chosen["end_s"] + args.lap_pad_after

    if not avi.exists():
        print(f"[record] 找不到 AVI：{avi}")
        return 1

    duration = media_duration(avi, ffprobe)
    print(f"[record] AVI {avi.name}  {duration:.1f}s  {avi.stat().st_size / 1e6:.1f} MB")
    # 音频与视频都在同一个 AVI 里：全部输入先声明，再统一写 -map。音轨已由
    # MovieWriter 按录制帧采样对齐，不再做 atempo/二次混流。
    command = [ffmpeg, "-y", "-i", str(avi)]
    if args.best_lap:
        clip_end = min(clip_end, duration)
        if clip_start >= clip_end:
            print(f"[record] 剪辑区间非法：{clip_start:.3f}..{clip_end:.3f}")
            return 1
        print("[record] 剪辑区间 %.3f s – %.3f s（%.2f s）"
              % (clip_start, clip_end, clip_end - clip_start))
        vf = f"[0:v:0]trim=start={clip_start:.3f}:end={clip_end:.3f},setpts=PTS-STARTPTS[v]"
        if args.audio:
            af = f"[0:a:0]atrim=start={clip_start:.3f}:end={clip_end:.3f},asetpts=PTS-STARTPTS[a]"
            command += ["-filter_complex", f"{vf};{af}", "-map", "[v]", "-map", "[a]"]
        else:
            command += ["-filter_complex", vf, "-map", "[v]"]
    else:
        command += ["-map", "0:v:0"]
        if args.audio:
            command += ["-map", "0:a:0"]
    command += [
        "-c:v", "libx264", "-pix_fmt", "yuv420p",
        "-crf", str(args.crf), "-preset", args.preset,
    ]
    if args.audio:
        command += ["-c:a", "aac", "-b:a", "256k"]
    command += ["-shortest", "-movflags", "+faststart", str(out)]
    encoded = subprocess.run(command, capture_output=True, text=True)
    if encoded.returncode != 0:
        print(encoded.stderr[-2000:])
        return 1

    size_mb = out.stat().st_size / 1e6
    print(f"[record] 视频 {out}  ({size_mb:.1f} MB, {media_duration(out, ffprobe):.1f}s @ {args.fps}fps)")
    if args.audio:
        mean, peak = audio_levels(out, ffmpeg)
        if mean is None or peak is None:
            print("[record] 警告：读不到输出音轨电平")
        else:
            print(f"[record] 音轨电平 mean={mean:.1f} dB  peak={peak:.1f} dB")
            if peak < -50.0:
                print("[record] 错误：音轨是静音。检查 FMOD GDExtension 是否加载、"
                      "项目设置 Fmod/Mixer/output/routing 是否走 Godot Audio Bus，"
                      "以及 MovieWriter AVI 是否带 PCM 音轨")
                return 1
    if not args.keep_avi:
        avi.unlink(missing_ok=True)
        print("[record] 已清理中间 AVI（--keep-avi 可保留）")
    return 0


if __name__ == "__main__":
    sys.exit(main())
