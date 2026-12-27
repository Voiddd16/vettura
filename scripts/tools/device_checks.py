#!/usr/bin/env python3
"""Android 实机测试用例套件（预检 / 生命周期 / 界面 / 功能交互 / 稳定性）。

设计原则：
- 判定只依赖 ADB 可观测信号：截图像素统计、logcat、控件树、dumpsys；
  Godot 的 SurfaceView 内部控件对 uiautomator 不可见，故界面预期靠
  「像素分析 + 基准截图对比」实现；
- 所有点击坐标走归一化 profile（0..1），可用 `--profile` 覆盖，
  也可先跑 `--grid` 输出带网格标注的截图来校准；
- 每项用例输出 PASS / FAIL / SKIP / WARN + 证据截图路径。
"""

from __future__ import annotations

import json
import re
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

from device_adb import AdbError, Device, DeviceInfo, LogcatCollector, PackageInfo
from device_image import DiffResult, FrameStats, analyze, compare, decode_png, write_diff_heatmap

# --------------------------------------------------------------------------- 默认配置

#: 大厅按钮归一化坐标（0..1）。实机尺寸/安全区变化时用 --profile 覆盖。
DEFAULT_PROFILE: dict = {
    "settings": [0.87, 0.028],
    "fullscreen": [0.94, 0.028],
    "drive": [0.30, 0.89],
    "track": [0.46, 0.89],
    "cars": [0.58, 0.89],
    "garage_mods": [0.70, 0.89],
    "mods_root": [0.82, 0.89],
    "showroom": [0.30, 0.925],
    "quit": [0.42, 0.925],
    "popup_close": [0.95, 0.04],
}

#: logcat 错误分类规则（顺序无关）。
ERROR_RULES: list[tuple[str, str]] = [
    ("crash", r"FATAL EXCEPTION|tombstone|signal \d+ \(SIG|Force finishing activity .*vettura"),
    ("anr", r"ANR in com\.vettura|ActivityManager:\s*ANR"),
    # 只认我们的扩展/运行库的 dlopen 失败；厂商 HAL 的 `mapper.qti.so` 之类
    # `vndksupport: Could not load ... from sphal namespace` 是系统噪音，不算。
    ("gdextension", r"dlopen failed:.*(?:libvettura|libgodot|libfmod)|Can't open dynamic library|__cxa_pure_virtual|Unrecognized UID|Failed to load GDExtension"),
    ("vulkan", r"Couldn't create Android Surface|Failed to create vulkan window|VK_ERROR_SURFACE_LOST_KHR|VK_ERROR_NATIVE_WINDOW_IN_USE_ANDROID"),
    ("rust_panic", r"panicked at|thread '[^']+' panicked"),
    ("godot_error", r"E godot\s+\(\d+\):\s*ERROR:"),
    ("smoke_fail", r"\[[a-z0-9-]+-smoke\] FAIL"),
    ("smoke_pass", r"\[[a-z0-9-]+-smoke\] PASS"),
]

#: CHANGELOG 已记录、不构成回归失败的历史噪音（命中记 WARN 而非 FAIL）。
DEFAULT_KNOWN_ISSUES: list[str] = [
    "Feature register-docs is enabled in an exported (non-editor) build",
    "Expected Image data size",
]

PASS_MARKERS = [
    "[lobby-smoke] PASS", "[drive-smoke] PASS", "[hud-mobile-smoke] PASS",
    "[layout-smoke] PASS", "[i18n-smoke] PASS", "[log-smoke] PASS",
    "[controls-smoke] PASS", "[display-smoke] PASS", "[gyro-smoke] PASS",
    "[mod-roots-smoke] PASS", "[mod-library-smoke] PASS",
]


@dataclass
class CaseResult:
    id: str
    name: str
    group: str
    status: str  # PASS / FAIL / SKIP / WARN / INFO
    detail: str = ""
    artifacts: list[str] = field(default_factory=list)
    duration: float = 0.0

    def as_dict(self) -> dict:
        return {
            "id": self.id, "name": self.name, "group": self.group,
            "status": self.status, "detail": self.detail,
            "artifacts": self.artifacts, "duration": round(self.duration, 3),
        }


class Runner:
    """测试执行上下文：统一截图、日志、结果记录与报告数据。"""

    def __init__(
        self,
        device: Device,
        out_dir: Path,
        package: str = "com.vettura.game",
        activity: str = "com.vettura.game/com.godot.game.GodotAppLauncher",
        profile: dict | None = None,
        baseline_dir: Path | None = None,
        diff_threshold: float = 0.06,
        known_issues: list[str] | None = None,
        logcat: LogcatCollector | None = None,
        options: dict | None = None,
    ):
        self.device = device
        self.out_dir = out_dir
        self.shots_dir = out_dir / "screenshots"
        self.shots_dir.mkdir(parents=True, exist_ok=True)
        self.package = package
        self.activity = activity
        self.profile = dict(DEFAULT_PROFILE)
        if profile:
            self.profile.update(profile)
        self.baseline_dir = baseline_dir
        self.diff_threshold = diff_threshold
        self.known_issues = list(DEFAULT_KNOWN_ISSUES if known_issues is None else known_issues)
        self.logcat = logcat
        self.options = options or {}
        self.results: list[CaseResult] = []
        self.info: dict = {}
        self._shot_seq = 0

    # ---------------------------------------------------------------- 工具

    def record(self, cid: str, name: str, group: str, status: str,
               detail: str = "", artifacts: list[str] | None = None) -> CaseResult:
        r = CaseResult(cid, name, group, status, detail, artifacts or [])
        self.results.append(r)
        tag = {"PASS": "PASS", "FAIL": "FAIL", "SKIP": "SKIP", "WARN": "WARN"}.get(status, "INFO")
        print(f"[{tag}] {cid} {name}" + (f" — {detail}" if detail else ""), flush=True)
        return r

    def case(self, cid: str, name: str, group: str, fn):
        """执行单个用例，异常转为 FAIL，保留耗时。"""
        t0 = time.monotonic()
        try:
            fn()
        except AdbError as exc:
            self.record(cid, name, group, "FAIL", str(exc).splitlines()[0])
        except Exception as exc:  # noqa: BLE001 - 用例隔离，任何异常都不能中断整个套件
            self.record(cid, name, group, "FAIL", f"{type(exc).__name__}: {exc}")
        finally:
            if self.results and self.results[-1].id == cid and self.results[-1].duration == 0.0:
                self.results[-1].duration = time.monotonic() - t0

    def shot(self, tag: str) -> Path:
        self._shot_seq += 1
        safe = re.sub(r"[^A-Za-z0-9_.-]+", "_", tag)
        path = self.shots_dir / f"{self._shot_seq:02d}_{safe}.png"
        self.device.screencap(path)
        return path

    def stats(self, path: Path) -> FrameStats:
        return analyze(decode_png(path), step=self.options.get("sample_step", 4))

    def compare_files(self, before: Path, after: Path, threshold: int = 24) -> DiffResult:
        return compare(decode_png(before), decode_png(after),
                       step=self.options.get("sample_step", 4), threshold=threshold)

    def wait_ui(self, timeout: float = 25.0, settle: float = 0.8) -> tuple[Path, FrameStats]:
        """等待画面从启动黑屏转为有效 UI 并稳定。"""
        deadline = time.monotonic() + timeout
        last: Path | None = None
        while time.monotonic() < deadline:
            path = self.shot("wait_ui")
            st = self.stats(path)
            if st.looks_like_ui:
                time.sleep(settle)
                path2 = self.shot("wait_ui_settle")
                st2 = self.stats(path2)
                if st2.looks_like_ui:
                    return path2, st2
                last = path2
            else:
                last = path
            time.sleep(0.5)
        path = last or self.shot("wait_ui_timeout")
        return path, self.stats(path)

    def wait_lobby_loaded(self, timeout: float = 30.0) -> None:
        """等大厅结束「正在加载车辆…」遮罩后再截首屏。

        `looks_like_ui()` 只排除黑屏/纯色：大厅加载遮罩（暗底 + 标题/进度条）
        同样有足够亮度变化，真机冷启动稍慢（或缓存未热、首次解压车模）就会被
        误当首屏，随后 VS02/FN01 在遮罩上点击失败。加载遮罩期间 Godot 日志会
        依次出现车模加载与赛道预热完成，等它们出现即可；没有模组/选择器场景
        则等超时后按原流程走（不改变无模组时的行为）。
        """
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            text = "\n".join(self.log_lines())
            if "[lobby] car loaded" in text and "[lobby] preheated track in" in text:
                time.sleep(0.4)
                return
            time.sleep(0.25)

    def tap_key(self, key: str, settle: float = 0.8) -> tuple[Path, Path, DiffResult]:
        """按 profile 中的归一化坐标点击，返回点击前后截图与差异。"""
        nx, ny = self.profile[key]
        dev = self.device.info()
        w, h = dev.width, dev.height
        before = self.shot(f"{key}_before")
        self.device.tap(int(nx * w), int(ny * h))
        time.sleep(settle)
        after = self.shot(f"{key}_after")
        return before, after, self.compare_files(before, after)

    def log_lines(self) -> list[str]:
        return self.logcat.snapshot() if self.logcat else []

    def classify_logs(self, lines: list[str]) -> dict[str, list[str]]:
        hits: dict[str, list[str]] = {k: [] for k, _ in ERROR_RULES}
        for line in lines:
            for name, pattern in ERROR_RULES:
                if re.search(pattern, line, re.I):
                    hits[name].append(line)
        return hits

    # ---------------------------------------------------------------- 1. 预检

    def check_preflight(self, dev: DeviceInfo, pkg: PackageInfo) -> None:
        self.record("PF01", "ADB 设备连接与授权", "预检", "PASS",
                    f"serial={dev.serial} model={dev.model} Android {dev.android_version} (API {dev.sdk})")

        if dev.locked or not dev.input_allowed:
            self.record("PF02", "屏幕解锁与输入注入", "预检", "FAIL",
                        "设备处于锁屏或禁止输入注入；请关掉锁屏密码/手动解锁后重跑")
        else:
            self.record("PF02", "屏幕解锁与输入注入", "预检", "PASS",
                        f"{dev.width}x{dev.height} density={dev.density} input=ok")

        abi_ok = dev.abi.lower().startswith("arm64")
        self.record("PF03", "ABI 与屏幕配置", "预检", "PASS" if abi_ok else "WARN",
                    f"abi={dev.abi}, cutout={dev.cutout or 'none'}, free={dev.free_space or 'n/a'}")

        self.record("PF04", "目标包安装状态", "预检", "PASS" if pkg.installed else "FAIL",
                    f"{self.package} versionName={pkg.version_name or '?'} versionCode={pkg.version_code or '?'}"
                    if pkg.installed else f"未安装 {self.package}，请先传 --apk 安装")

        storage = "android.permission.MANAGE_EXTERNAL_STORAGE"
        if storage in pkg.granted_permissions:
            perm_status, perm_detail = "PASS", "MANAGE_EXTERNAL_STORAGE 已授予"
        elif storage in pkg.permissions:
            perm_status, perm_detail = "WARN", "MANAGE_EXTERNAL_STORAGE 已声明但未授予（模组目录功能会受限）"
        else:
            perm_status, perm_detail = "WARN", "未声明 MANAGE_EXTERNAL_STORAGE"
        self.record("PF05", "共享存储权限", "预检", perm_status, perm_detail)

        sensors = self.device.sensors()
        gyro = bool(re.search(r"gyroscope|GYRO", sensors, re.I))
        grav = bool(re.search(r"gravity|GRAVITY", sensors, re.I))
        self.record("PF06", "传感器可用性", "预检", "PASS" if gyro and grav else "WARN",
                    f"gyroscope={gyro}, gravity={grav}（project.godot 已开启两轴）")

    # ---------------------------------------------------------------- 2. 生命周期

    def check_lifecycle(self, start_info: dict) -> None:
        self.record("LC01", "冷启动 Activity", "生命周期", "PASS" if start_info["ok"] else "FAIL",
                    f"TotalTime={start_info['total_time_ms']}ms")

        lines = self.log_lines()
        engine = [l for l in lines if "Godot Engine v" in l]
        self.record("LC02", "Godot 引擎启动", "生命周期", "PASS" if engine else "FAIL",
                    engine[-1].split("Godot Engine ")[-1][:120] if engine else "logcat 中未见 Godot Engine 启动日志")

        hits = self.classify_logs(lines)
        fatal = hits["crash"] + hits["anr"] + hits["gdextension"] + hits["rust_panic"]
        self.record("LC03", "GDExtension 与致命错误", "生命周期",
                    "FAIL" if fatal else "PASS",
                    "; ".join(x[-200:] for x in fatal[:3]) if fatal else "无 dlopen / UID / panic / crash")

        fg = self.device.foreground_package()
        self.record("LC04", "前台进程归属", "生命周期",
                    "PASS" if self.package in fg else "WARN",
                    f"foreground={fg or 'unknown'}")

    # ---------------------------------------------------------------- 3. 界面预期

    def check_visual(self, lobby_shot: Path, lobby_stats: FrameStats) -> None:
        if lobby_stats.is_black:
            status, detail = "FAIL", f"黑屏 mean={lobby_stats.mean_luma} std={lobby_stats.std_luma}"
        elif lobby_stats.is_flat:
            status, detail = "FAIL", f"纯色屏 buckets={lobby_stats.unique_buckets} std={lobby_stats.std_luma}"
        elif not lobby_stats.looks_like_ui:
            status, detail = "WARN", f"画面变化不足 mean={lobby_stats.mean_luma} std={lobby_stats.std_luma}"
        else:
            status = "PASS"
            detail = (f"mean={lobby_stats.mean_luma} std={lobby_stats.std_luma} "
                      f"buckets={lobby_stats.unique_buckets} black={lobby_stats.black_ratio:.1%}")
        self.record("VS01", "大厅首屏非黑/非纯色", "界面", status, detail, [str(lobby_shot)])

        # 顶部标题栏、中部 3D 展台、底部信息板/按钮区都要有内容
        checks = []
        for name in ("top", "middle", "bottom"):
            reg = lobby_stats.regions.get(name)
            if reg is None:
                continue
            ok = reg.active_ratio > 0.01 or reg.std_luma > 8.0
            checks.append((name, ok, f"{name}: active={reg.active_ratio:.1%} std={reg.std_luma}"))
        bad = [c for c in checks if not c[1]]
        self.record("VS02", "分区内容密度（顶/中/底）", "界面",
                    "PASS" if not bad else "FAIL",
                    "; ".join(c[2] for c in checks), [str(lobby_shot)])

        # 边缘不应被操控条/挖孔大面积遮挡（边缘亮像素占比参考）
        edges = [r for k, r in lobby_stats.regions.items() if k.endswith("_edge")]
        edge_ok = all(e.active_ratio < 0.85 for e in edges) if edges else True
        self.record("VS03", "安全区与边缘溢出", "界面", "PASS" if edge_ok else "WARN",
                    "; ".join(f"{e.name}={e.active_ratio:.1%}" for e in edges), [str(lobby_shot)])

        # 稳定性：连续两帧差异应很小（无持续闪烁/加载遮罩残留）
        time.sleep(0.8)
        later = self.shot("lobby_stable")
        diff = self.compare_files(lobby_shot, later)
        self.record("VS04", "首屏稳定无残留加载动画", "界面",
                    "PASS" if diff.diff_ratio < 0.03 else "WARN",
                    f"0.8s 后画面差异={diff.diff_ratio:.2%}", [str(later)])

        # 基准截图对比
        if self.baseline_dir is None:
            self.record("VS05", "基准截图回归对比", "界面", "SKIP", "未指定 --baseline")
            return
        baseline = self.baseline_dir / "lobby.png"
        if not baseline.is_file():
            self.record("VS05", "基准截图回归对比", "界面", "SKIP", f"缺少基准图 {baseline}")
            return
        try:
            d = compare(decode_png(baseline), decode_png(lobby_shot),
                        step=self.options.get("sample_step", 4))
            art = []
            if d.diff_ratio > self.diff_threshold:
                heat = self.out_dir / "diff_lobby.png"
                write_diff_heatmap(decode_png(baseline), decode_png(lobby_shot), heat)
                art.append(str(heat))
            self.record("VS05", "基准截图回归对比", "界面",
                        "PASS" if d.diff_ratio <= self.diff_threshold else "FAIL",
                        f"差异={d.diff_ratio:.2%} (阈值 {self.diff_threshold:.0%}) "
                        f"分区={d.regions} bbox={d.bbox}", art)
        except Exception as exc:  # noqa: BLE001
            self.record("VS05", "基准截图回归对比", "界面", "FAIL", str(exc))

    def check_orientation(self) -> None:
        dev = self.device.info()
        if dev.height <= dev.width:
            self.record("VS06", "横竖屏布局", "界面", "SKIP", "设备当前已是横屏，跳过旋转")
            return
        self.device.set_rotation(1)
        time.sleep(2.0)
        rotated = self.device.info()
        if rotated.width <= rotated.height:
            self.record("VS06", "横竖屏布局", "界面", "SKIP",
                        "设备旋转被系统锁定，未能切到横屏（MIUI 需关闭方向锁定）")
            self.device.set_rotation(0)
            return
        shot = self.shot("landscape")
        st = self.stats(shot)
        self.record("VS06", "横竖屏布局", "界面",
                    "PASS" if st.looks_like_ui else "FAIL",
                    f"{rotated.width}x{rotated.height} mean={st.mean_luma} std={st.std_luma}",
                    [str(shot)])
        self.device.set_rotation(0)
        time.sleep(1.5)
        back, back_st = self.wait_ui(timeout=10)
        self.record("VS07", "旋转回竖屏恢复", "界面",
                    "PASS" if back_st.looks_like_ui else "FAIL",
                    f"{back_st.width}x{back_st.height} mean={back_st.mean_luma}", [str(back)])

    # ---------------------------------------------------------------- 4. 功能交互

    def _popup_flow(self, cid: str, name: str, key: str, min_diff: float = 0.015,
                    max_restore: float = 0.12) -> None:
        before, after, diff = self.tap_key(key)
        art = [str(before), str(after)]
        if diff.diff_ratio < min_diff:
            self.record(cid, name, "功能交互", "FAIL",
                        f"点击后画面无变化（差异 {diff.diff_ratio:.2%}，坐标 {self.profile[key]}）", art)
            return
        self.device.keyevent("KEYCODE_BACK")
        time.sleep(0.7)
        restored = self.shot(f"{key}_restored")
        art.append(str(restored))
        back_diff = self.compare_files(before, restored)
        status = "PASS" if back_diff.diff_ratio <= max_restore else "WARN"
        self.record(cid, name, "功能交互", status,
                    f"打开差异={diff.diff_ratio:.2%}, 返回后差异={back_diff.diff_ratio:.2%}", art)

    def check_functional(self) -> None:
        self._popup_flow("FN01", "设置弹窗打开与返回", "settings")
        self._popup_flow("FN02", "车辆库打开与返回", "cars")
        self._popup_flow("FN03", "赛道选择打开与返回", "track")
        self._popup_flow("FN04", "车库模组打开与返回", "garage_mods")

        # 全屏切换：不宜断言返回后画面一致，仅断言切换后画面有效且无崩溃
        before, after, diff = self.tap_key("fullscreen")
        st = self.stats(after)
        self.record("FN05", "全屏切换", "功能交互",
                    "PASS" if st.looks_like_ui else "FAIL",
                    f"差异={diff.diff_ratio:.2%}, mean={st.mean_luma} std={st.std_luma}",
                    [str(before), str(after)])
        # 再点一次还原（避免影响后续）
        self.device.tap(int(self.profile["fullscreen"][0] * self.device.info().width),
                        int(self.profile["fullscreen"][1] * self.device.info().height))
        time.sleep(0.6)

        # 展厅预览：场景切换，验证画面有效
        before, after, diff = self.tap_key("showroom")
        st = self.stats(after)
        self.record("FN06", "展厅预览切换", "功能交互",
                    "PASS" if st.looks_like_ui else "FAIL",
                    f"差异={diff.diff_ratio:.2%}, mean={st.mean_luma}", [str(before), str(after)])
        self.device.keyevent("KEYCODE_BACK")
        time.sleep(0.8)
        back, back_st = self.wait_ui(timeout=10)
        self.record("FN07", "展厅返回大厅", "功能交互",
                    "PASS" if back_st.looks_like_ui else "FAIL",
                    f"mean={back_st.mean_luma}", [str(back)])

        # 前后台切换（检验 Vulkan surface 恢复）
        before = self.shot("bg_before")
        self.device.keyevent("KEYCODE_HOME")
        time.sleep(1.2)
        self.device.start(self.activity)
        time.sleep(2.0)
        after, st = self.wait_ui(timeout=12)
        self.record("FN08", "前后台切换恢复", "功能交互",
                    "PASS" if st.looks_like_ui else "FAIL",
                    f"回到前台后 mean={st.mean_luma} std={st.std_luma}", [str(before), str(after)])

        # 模组目录：可能拉起 SAF 外部 Activity（CHANGELOG 已知会触发 Vulkan surface lost）
        if self.options.get("skip_mod_root"):
            self.record("FN09", "模组目录 / SAF 选择器", "功能交互", "SKIP", "--skip-mod-root")
        else:
            before, after, diff = self.tap_key("mods_root", settle=1.5)
            nodes = self.device.ui_nodes(self.device.ui_dump())
            system_ui = [n for n in nodes if n["package"] != self.package
                         and (n["text"] or n["desc"])]
            st = self.stats(after)
            dialog = bool(system_ui) or st.mean_luma > 20
            self.device.keyevent("KEYCODE_BACK")
            time.sleep(1.0)
            self.record("FN09", "模组目录 / SAF 选择器", "功能交互",
                        "PASS" if dialog else "WARN",
                        f"差异={diff.diff_ratio:.2%}, 系统控件={len(system_ui)}, "
                        f"可见文案={[n['text'] or n['desc'] for n in system_ui[:4]]}",
                        [str(before), str(after)])
            # SAF 打断后若黑屏，明确标出并提示已知问题
            recovered, rst = self.wait_ui(timeout=8)
            if rst.is_black:
                self.record("FN10", "SAF 打断后画面恢复", "功能交互", "FAIL",
                            "外部 Activity 返回后黑屏（对应 CHANGELOG：VK_ERROR_SURFACE_LOST_KHR）",
                            [str(recovered)])

    # ---------------------------------------------------------------- 5. 稳定性与性能

    def check_stability(self) -> None:
        lines = self.log_lines()
        hits = self.classify_logs(lines)
        known_hits = []
        real_hits = []
        for group, items in hits.items():
            if group == "smoke_pass":
                continue
            for line in items:
                if any(issue in line for issue in self.known_issues):
                    known_hits.append((group, line))
                else:
                    real_hits.append((group, line))
        if known_hits:
            self.record("ST01", "已知噪音白名单", "稳定性", "WARN",
                        f"{len(known_hits)} 条：{known_hits[0][1][-160:]}")
        blocking = [x for x in real_hits if x[0] in ("crash", "anr", "gdextension", "vulkan", "rust_panic", "godot_error", "smoke_fail")]
        self.record("ST02", "全程 logcat 错误扫描", "稳定性",
                    "FAIL" if blocking else "PASS",
                    f"共 {len(lines)} 行，阻断性错误 {len(blocking)} 条" +
                    (f"：{blocking[0][1][-180:]}" if blocking else ""),
                    [str(self.out_dir / "logcat.txt")])

        passes = hits.get("smoke_pass", [])
        self.record("ST03", "冒烟 PASS 标记", "稳定性", "INFO" if passes else "SKIP",
                    "; ".join(passes[-5:]) if passes else "发行包不含 headless 冒烟场景（正常）")

        mem = self.device.meminfo(self.package)
        cpu = self.device.cpuinfo(self.package)
        self.record("ST04", "内存与 CPU 采样", "稳定性", "INFO",
                    f"meminfo={mem}, cpu={cpu.splitlines()[0][:120] if cpu else 'n/a'}")
        self.info["meminfo"] = mem
        self.info["cpuinfo"] = cpu

    # ---------------------------------------------------------------- 汇总

    def summary(self) -> dict:
        counts: dict[str, int] = {}
        for r in self.results:
            counts[r.status] = counts.get(r.status, 0) + 1
        return {
            "counts": counts,
            "failed": [r.id for r in self.results if r.status == "FAIL"],
            "cases": [r.as_dict() for r in self.results],
            "info": self.info,
        }


def write_markdown_report(report: dict, out: Path, context: dict) -> None:
    """生成人类可读的 Markdown 报告。"""
    c = report["counts"]
    lines = [
        "# Android 实机测试报告",
        "",
        f"- 时间：{context.get('time', '')}",
        f"- 设备：{context.get('model', '')} ({context.get('serial', '')}) · Android {context.get('android', '')} · {context.get('abi', '')}",
        f"- 屏幕：{context.get('size', '')} · density={context.get('density', '')}",
        f"- 包：{context.get('package', '')} {context.get('version', '')}",
        f"- 结果：**{c.get('PASS', 0)} PASS / {c.get('FAIL', 0)} FAIL / {c.get('WARN', 0)} WARN / {c.get('SKIP', 0)} SKIP**",
        f"- 日志与截图：`{out.name}/`",
        "",
        "| 用例 | 分组 | 状态 | 说明 |",
        "| --- | --- | --- | --- |",
    ]
    for r in report["cases"]:
        detail = r["detail"].replace("|", "\\|").replace("\n", " ")[:220]
        lines.append(f"| {r['id']} {r['name']} | {r['group']} | {r['status']} | {detail} |")
    if report["failed"]:
        lines += ["", "## 失败用例", ""]
        for r in report["cases"]:
            if r["status"] == "FAIL":
                lines.append(f"- **{r['id']} {r['name']}**：{r['detail']}")
                for art in r["artifacts"]:
                    lines.append(f"  - 证据：`{art}`")
    out.write_text("\n".join(lines) + "\n", encoding="utf-8")
