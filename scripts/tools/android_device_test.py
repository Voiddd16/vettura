#!/usr/bin/env python3
"""Vettura Android 实机自动化测试（纯 Python 标准库，零第三方包）。

覆盖：设备预检 / 安装与冷启动 / logcat 崩溃与 GDExtension 断言 /
截图像素分析与基准对比 / 界面交互流程 / 旋转与前后台 / 性能采样。

用法（从仓库根执行）：

```bash
python3 scripts/android_device_test.py                       # 测已安装的 com.vettura.game
python3 scripts/android_device_test.py --apk build/android/Vettura.apk
python3 scripts/android_device_test.py --record-baseline build/android_baseline
python3 scripts/android_device_test.py --baseline build/android_baseline
python3 scripts/android_device_test.py --grid                # 输出带网格的截图校准坐标
python3 scripts/android_device_test.py --list-cases
```

Godot 的 UI 走 Vulkan SurfaceView，uiautomator 看不到游戏内控件；
界面预期由「像素统计 + 基准截图对比」判定，交互靠归一化坐标点击 +
点击前后画面差异断言。默认坐标可用 `--profile` 覆盖，先用 `--grid` 校准。
"""

from __future__ import annotations

import argparse
import datetime as dt
import json
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(Path(__file__).resolve().parent))

from device_adb import AdbError, Device, LogcatCollector
from device_checks import Runner, write_markdown_report
from device_image import decode_png, encode_png


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    p = argparse.ArgumentParser(description="Vettura Android 实机自动化测试")
    p.add_argument("--serial", help="adb 设备序列号（多设备时必填）")
    p.add_argument("--adb", help="adb 可执行文件路径")
    p.add_argument("--apk", type=Path, help="要安装的 APK；不传则测设备上已安装的版本")
    p.add_argument("--package", default="com.vettura.game")
    p.add_argument("--activity", default="com.vettura.game/com.godot.game.GodotAppLauncher")
    p.add_argument("--output", type=Path, help="报告输出目录（默认 build/android_test/<时间戳>）")
    p.add_argument("--baseline", type=Path, help="基准截图目录（含 lobby.png）")
    p.add_argument("--record-baseline", type=Path, help="只启动并录制基准截图到该目录")
    p.add_argument("--profile", type=Path, help="归一化点击坐标 JSON，覆盖内置默认")
    p.add_argument("--known-issues", type=Path, help="已知问题白名单（每行一条子串）")
    p.add_argument("--diff-threshold", type=float, default=0.06, help="基准对比差异率阈值，默认 0.06")
    p.add_argument("--sample-step", type=int, default=4, help="像素采样步长，默认 4")
    p.add_argument("--wait-unlock", type=float, default=0.0, help="等待用户解锁屏幕的秒数")
    p.add_argument("--startup-timeout", type=float, default=25.0, help="等待首屏渲染的秒数")
    p.add_argument("--skip-install", action="store_true", help="跳过安装（即使传了 --apk）")
    p.add_argument("--skip-interact", action="store_true", help="跳过点击交互用例")
    p.add_argument("--skip-rotate", action="store_true", help="跳过横竖屏旋转用例")
    p.add_argument("--skip-mod-root", action="store_true", help="跳过模组目录 / SAF 用例")
    p.add_argument("--grid", action="store_true", help="输出带 10%% 网格标注的截图，用于校准坐标")
    p.add_argument("--list-cases", action="store_true", help="列出所有用例后退出")
    return p.parse_args(argv)


def load_profile(path: Path | None) -> dict:
    if not path:
        return {}
    return json.loads(path.read_text(encoding="utf-8"))


def load_known_issues(path: Path | None) -> list[str] | None:
    if not path:
        return None
    return [line.strip() for line in path.read_text(encoding="utf-8").splitlines()
            if line.strip() and not line.lstrip().startswith("#")]


def draw_grid(src: Path, dst: Path, step: int = 4) -> None:
    """在截图上叠加 10% 归一化网格，便于人工读取按钮坐标。"""
    r = decode_png(src)
    w, h = r.width, r.height
    sw, sh = w // step, h // step
    rgb = bytearray(sw * sh * 3)
    for y in range(sh):
        for x in range(sw):
            si = (y * step * w + x * step) * r.channels
            di = (y * sw + x) * 3
            rgb[di: di + 3] = r.data[si: si + 3]
    for pct in range(10, 100, 10):
        gx = int(sw * pct / 100)
        gy = int(sh * pct / 100)
        for y in range(sh):
            i = (y * sw + gx) * 3
            rgb[i: i + 3] = b"\xff\x40\x40" if pct % 20 == 0 else b"\x40\xff\x80"
        for x in range(sw):
            i = (gy * sw + x) * 3
            rgb[i: i + 3] = b"\xff\x40\x40" if pct % 20 == 0 else b"\x40\xff\x80"
    encode_png(dst, sw, sh, bytes(rgb))


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    if args.list_cases:
        print("预检: PF01-PF06 | 生命周期: LC01-LC04 | 界面: VS01-VS07 "
              "| 功能交互: FN01-FN10 | 稳定性: ST01-ST04")
        return 0

    timestamp = dt.datetime.now().strftime("%Y%m%d_%H%M%S")
    out_dir = args.output or (ROOT / "build" / "android_test" / timestamp)
    out_dir.mkdir(parents=True, exist_ok=True)
    log_path = out_dir / "logcat.txt"

    try:
        dev = Device(serial=args.serial, adb=args.adb)
    except AdbError as exc:
        print(f"[FAIL] 设备预检：{exc}", file=sys.stderr)
        return 2

    print(f"设备：{dev.serial}", flush=True)
    if not dev.keep_awake(minutes=15):
        print("[WARN] 无法修改 screen_off_timeout（需开启「USB 调试（安全设置）」）；"
              "测试期间由 Activity 的 KEEP_SCREEN_ON 标志维持亮屏", flush=True)
    if not dev.ensure_unlocked(activity=args.activity, wait_seconds=args.wait_unlock):
        if dev.is_locked() or dev.is_dozing():
            hint = "屏幕未能点亮/解锁，请关掉锁屏密码后重跑"
        else:
            hint = ("屏幕已点亮但 shell 输入注入被拒：请在「开发者选项 → USB 调试（安全设置）」"
                    "打开开关（HyperOS/MIUI 需要它才允许 adb shell input 注入事件）")
        print(f"[FAIL] {hint}，然后重跑。", file=sys.stderr)
        dev.restore_settings()
        return 2

    info = dev.info()
    pkg = dev.package_info(args.package)
    # 刷新解锁后的输入能力
    info.locked = dev.is_locked()
    info.input_allowed = dev.can_inject_input()

    collector = LogcatCollector(dev, log_path)
    runner = Runner(
        dev, out_dir,
        package=args.package, activity=args.activity,
        profile=load_profile(args.profile), baseline_dir=args.baseline,
        diff_threshold=args.diff_threshold,
        known_issues=load_known_issues(args.known_issues),
        logcat=collector,
        options={"sample_step": args.sample_step, "skip_mod_root": args.skip_mod_root},
    )
    runner.info.update({
        "serial": info.serial, "model": info.model, "android": info.android_version,
        "sdk": info.sdk, "abi": info.abi, "size": f"{info.width}x{info.height}",
        "density": info.density, "package": args.package, "version": pkg.version_name,
    })

    try:
        collector.start(clear=True)
        if args.apk and not args.skip_install:
            print(f"安装 {args.apk} ...", flush=True)
            dev.install(args.apk)
            pkg = dev.package_info(args.package)
        runner.check_preflight(info, pkg)
        if not pkg.installed or not info.input_allowed:
            return 2

        dev.force_stop(args.package)
        start = dev.start(args.activity)
        runner.wait_lobby_loaded(timeout=min(30.0, max(5.0, args.startup_timeout - 5.0)))
        lobby_shot, lobby_stats = runner.wait_ui(timeout=args.startup_timeout)
        runner.info["startup_ms"] = start["total_time_ms"]
        runner.check_lifecycle(start)
        runner.check_visual(lobby_shot, lobby_stats)

        if args.grid:
            grid = out_dir / "grid.png"
            draw_grid(lobby_shot, grid)
            print(f"[INFO] 网格标注图：{grid}（红=20% 线，绿=10% 线；坐标写成 0..1 归一化值）", flush=True)

        if args.record_baseline:
            args.record_baseline.mkdir(parents=True, exist_ok=True)
            dst = args.record_baseline / "lobby.png"
            dst.write_bytes(lobby_shot.read_bytes())
            print(f"[INFO] 基准图已录制：{dst}", flush=True)
            return 0

        if not args.skip_interact:
            runner.check_functional()
            if not args.skip_rotate:
                runner.check_orientation()
        else:
            runner.record("FN00", "交互用例", "功能交互", "SKIP", "--skip-interact")

        runner.check_stability()
        report = runner.summary()
    finally:
        collector.stop()
        dev.restore_settings()

    report["context"] = runner.info
    (out_dir / "report.json").write_text(
        json.dumps(report, ensure_ascii=False, indent=2), encoding="utf-8")
    write_markdown_report(report, out_dir / "report.md", {
        **runner.info,
        "time": dt.datetime.now().strftime("%Y-%m-%d %H:%M:%S"),
    })
    c = report["counts"]
    print(f"\n报告：{out_dir / 'report.md'}  (JSON: {out_dir / 'report.json'})", flush=True)
    print(f"汇总：{c.get('PASS', 0)} PASS / {c.get('FAIL', 0)} FAIL / "
          f"{c.get('WARN', 0)} WARN / {c.get('SKIP', 0)} SKIP", flush=True)
    if report["failed"]:
        print("失败用例：" + ", ".join(report["failed"]), flush=True)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
