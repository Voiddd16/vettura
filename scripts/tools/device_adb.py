#!/usr/bin/env python3
"""Android 实机 ADB 控制层（纯标准库）。

只负责「跟设备说话」，不含任何测试判定逻辑：
- 设备发现 / 授权 / 锁屏与输入注入能力预检
- 应用安装、启停、返回、点击、滑动、文本、旋转
- 截图（PNG）、uiautomator 控件树、logcat 流式采集
- 内存 / CPU / 传感器采样

约定：所有外部命令失败都抛 `AdbError` 或返回显式结果，不静默吞错。
"""

from __future__ import annotations

import os
import re
import shutil
import subprocess
import threading
import time
import xml.etree.ElementTree as ET
from dataclasses import dataclass, field
from pathlib import Path
from typing import Callable, Iterable


class AdbError(RuntimeError):
    """adb 命令执行失败或设备状态不满足要求。"""


def find_adb() -> str:
    """按 PATH → Android SDK 常见落点顺序找 adb。"""
    found = shutil.which("adb")
    if found:
        return found
    candidates = [
        os.environ.get("ANDROID_HOME", ""),
        os.environ.get("ANDROID_SDK_ROOT", ""),
        str(Path.home() / "Library/Android/sdk"),
        str(Path.home() / "Android/Sdk"),
    ]
    for root in candidates:
        if not root:
            continue
        path = Path(root) / "platform-tools" / "adb"
        if path.is_file():
            return str(path)
    raise AdbError("找不到 adb，请安装 Android SDK platform-tools 或设置 ANDROID_HOME")


@dataclass
class DeviceInfo:
    serial: str
    state: str
    model: str = ""
    product: str = ""
    android_version: str = ""
    sdk: int = 0
    abi: str = ""
    width: int = 0
    height: int = 0
    density: int = 0
    cutout: str = ""
    battery: str = ""
    free_space: str = ""
    locked: bool = False
    input_allowed: bool = False

    @property
    def landscape(self) -> bool:
        return self.width > self.height


@dataclass
class PackageInfo:
    installed: bool = False
    version_name: str = ""
    version_code: str = ""
    permissions: list[str] = field(default_factory=list)
    granted_permissions: list[str] = field(default_factory=list)


class LogcatCollector:
    """后台持续采集 `adb logcat -v threadtime`，落盘并保留内存行缓冲。"""

    def __init__(self, device: "Device", out_file: Path, max_lines: int = 20000):
        self.device = device
        self.out_file = out_file
        self.max_lines = max_lines
        self.lines: list[str] = []
        self._proc: subprocess.Popen | None = None
        self._thread: threading.Thread | None = None
        self._lock = threading.Lock()
        self._stop = threading.Event()

    def start(self, clear: bool = True) -> None:
        if clear:
            self.device.run(["logcat", "-c"], check=False)
        cmd = self.device.adb_cmd(["logcat", "-v", "threadtime", "-T", "0"])
        self.out_file.parent.mkdir(parents=True, exist_ok=True)
        self._proc = subprocess.Popen(
            cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
            text=True, encoding="utf-8", errors="replace", bufsize=1,
        )
        self._stop.clear()
        self._thread = threading.Thread(target=self._pump, daemon=True)
        self._thread.start()

    def _pump(self) -> None:
        assert self._proc is not None and self._proc.stdout is not None
        with self.out_file.open("w", encoding="utf-8", errors="replace") as fp:
            for line in self._proc.stdout:
                if self._stop.is_set():
                    break
                line = line.rstrip("\r\n")
                fp.write(line + "\n")
                with self._lock:
                    self.lines.append(line)
                    if len(self.lines) > self.max_lines:
                        del self.lines[: len(self.lines) - self.max_lines]
                fp.flush()

    def snapshot(self) -> list[str]:
        with self._lock:
            return list(self.lines)

    def stop(self) -> None:
        self._stop.set()
        if self._proc is not None:
            try:
                self._proc.terminate()
                self._proc.wait(timeout=3)
            except (subprocess.TimeoutExpired, OSError):
                try:
                    self._proc.kill()
                except OSError:
                    pass
        if self._thread is not None:
            self._thread.join(timeout=2)


class Device:
    """单台 adb 设备的操作封装。"""

    def __init__(self, serial: str | None = None, adb: str | None = None, timeout: float = 30.0):
        self.adb = adb or find_adb()
        self.timeout = timeout
        self.serial = serial or self._pick_serial()
        self._saved_screen_timeout: str | None = None
        self._saved_rotation: str | None = None

    # ------------------------------------------------------------------ 基础命令

    def adb_cmd(self, args: Iterable[str]) -> list[str]:
        cmd = [self.adb]
        if self.serial:
            cmd += ["-s", self.serial]
        return cmd + list(args)

    def run(self, args: Iterable[str], timeout: float | None = None, check: bool = True) -> subprocess.CompletedProcess:
        cmd = self.adb_cmd(args)
        try:
            proc = subprocess.run(
                cmd, capture_output=True, text=True,
                encoding="utf-8", errors="replace",
                timeout=timeout or self.timeout,
            )
        except subprocess.TimeoutExpired as exc:
            raise AdbError(f"adb 超时：{' '.join(args)}") from exc
        except OSError as exc:
            raise AdbError(f"adb 调用失败：{exc}") from exc
        if check and proc.returncode != 0:
            msg = (proc.stderr or proc.stdout or "").strip()
            raise AdbError(f"adb 命令失败：{' '.join(args)}\n{msg}")
        return proc

    def shell(self, command: str, timeout: float | None = None, check: bool = True) -> str:
        return self.run(["shell", command], timeout=timeout, check=check).stdout.strip()

    @staticmethod
    def _pick_serial() -> str:
        proc = subprocess.run(
            [find_adb(), "devices"], capture_output=True, text=True,
            encoding="utf-8", errors="replace", timeout=15,
        )
        rows = Device.parse_devices(proc.stdout)
        ready = [d for d in rows if d.state == "device"]
        if len(ready) == 1:
            return ready[0].serial
        if len(ready) > 1:
            raise AdbError("检测到多台设备，请用 --serial 指定：" + ", ".join(d.serial for d in ready))
        if rows:
            raise AdbError("设备未授权或离线：" + ", ".join(f"{d.serial}({d.state})" for d in rows))
        raise AdbError("没有检测到 adb 设备，请确认 USB 连接并开启「USB 调试」")

    @staticmethod
    def parse_devices(text: str) -> list[DeviceInfo]:
        out: list[DeviceInfo] = []
        for line in text.splitlines():
            parts = line.split()
            if len(parts) >= 2 and parts[1] in ("device", "unauthorized", "offline", "recovery", "sideload"):
                out.append(DeviceInfo(serial=parts[0], state=parts[1]))
        return out

    # ------------------------------------------------------------------ 预检

    def info(self) -> DeviceInfo:
        d = DeviceInfo(serial=self.serial, state="device")
        d.model = self.shell("getprop ro.product.model", check=False)
        d.product = self.shell("getprop ro.product.device", check=False)
        d.android_version = self.shell("getprop ro.build.version.release", check=False)
        sdk = self.shell("getprop ro.build.version.sdk", check=False)
        d.sdk = int(sdk) if sdk.isdigit() else 0
        d.abi = self.shell("getprop ro.product.cpu.abilist", check=False).split(",")[0]
        size = self.shell("wm size", check=False)
        m = re.search(r"(\d+)x(\d+)", size)
        if m:
            d.width, d.height = int(m.group(1)), int(m.group(2))
        dens = self.shell("wm density", check=False)
        m = re.search(r"(\d+)", dens)
        if m:
            d.density = int(m.group(1))
        cutout = self.shell("dumpsys display", check=False)
        m = re.search(r"cutout[^\n]{0,120}", cutout, re.I)
        d.cutout = m.group(0).strip() if m else ""
        d.battery = self.shell("dumpsys battery", check=False).replace("\n", " ")[:160]
        df = self.shell("df -h /sdcard", check=False)
        lines = [x for x in df.splitlines() if x.strip().startswith("/")]
        d.free_space = lines[-1] if lines else ""
        d.locked = self.is_locked()
        d.input_allowed = self.can_inject_input()
        return d

    def is_locked(self) -> bool:
        out = self.shell("dumpsys window", check=False)
        if "mDreamingLockscreen=true" in out or "mShowingLockscreen=true" in out:
            return True
        policy = self.shell("dumpsys window policy", check=False)
        return "isStatusBarKeyguard=true" in policy

    def can_inject_input(self) -> bool:
        """KEYCODE_UNKNOWN 无副作用；锁屏限制下 stderr 会有 INJECT_EVENTS 异常。"""
        proc = self.run(["shell", "input", "keyevent", "0"], check=False)
        text = proc.stdout + proc.stderr
        return "INJECT_EVENTS" not in text and "SecurityException" not in text

    def is_dozing(self) -> bool:
        """息屏 / AOD 状态：此时 shell 注入输入被系统拒绝，adb 自身无法点亮屏幕。"""
        out = self.shell("dumpsys power", check=False)
        return "mWakefulness=Dozing" in out or "mWakefulness=Asleep" in out

    def wake_by_activity(self, activity: str) -> None:
        """用 FLAG_TURN_SCREEN_ON|DISMISS_KEYGUARD|KEEP_SCREEN_ON 自动点亮并解 keyguard。

        不依赖 `input keyevent KEYCODE_WAKEUP`（息屏时 shell 注入会被拒），
        也不需要 root；实测可从 Dozing/AOD 直接唤醒。
        """
        flags = "0x10420080"  # NEW_TASK | TURN_SCREEN_ON | DISMISS_KEYGUARD | KEEP_SCREEN_ON
        self.run(["shell", "am", "start", "-n", activity, "-f", flags], check=False)

    def ensure_unlocked(self, activity: str | None = None, wait_seconds: float = 0.0) -> bool:
        """全自动点亮并解除锁屏；返回 True 表示已解锁且允许注入输入。

        `activity` 传入时用 `am start` 的亮屏标志唤醒（息屏也有效）。
        """
        if not self.is_locked() and self.can_inject_input():
            return True
        if activity:
            self.wake_by_activity(activity)
            time.sleep(0.8)
        if self.is_locked():
            self.run(["shell", "wm", "dismiss-keyguard"], check=False)
        if not self.is_dozing() and not self.can_inject_input():
            self.run(["shell", "input", "keyevent", "KEYCODE_WAKEUP"], check=False)
            self.run(["shell", "wm", "dismiss-keyguard"], check=False)
        deadline = time.monotonic() + wait_seconds
        while time.monotonic() < deadline:
            if not self.is_locked() and self.can_inject_input():
                return True
            time.sleep(0.5)
        return not self.is_locked() and self.can_inject_input()

    def keep_awake(self, minutes: int = 15) -> bool:
        """临时延长熄屏时间，结束时用 restore_settings() 还原。

        返回是否设置成功；HyperOS 未开「USB 调试（安全设置）」时会被 AppOps 拒绝。
        """
        if self._saved_screen_timeout is None:
            self._saved_screen_timeout = self.shell("settings get system screen_off_timeout", check=False)
        if self._saved_rotation is None:
            self._saved_rotation = self.shell("settings get system user_rotation", check=False)
        proc = self.run(
            ["shell", "settings", "put", "system", "screen_off_timeout", str(minutes * 60 * 1000)],
            check=False,
        )
        return "Exception" not in (proc.stdout + proc.stderr)

    def restore_settings(self) -> None:
        if self._saved_screen_timeout is not None:
            self.shell(f"settings put system screen_off_timeout {self._saved_screen_timeout}", check=False)
            self._saved_screen_timeout = None

    def package_info(self, package: str) -> PackageInfo:
        out = self.shell(f"dumpsys package {package}", check=False)
        info = PackageInfo(installed=f"Package [{package}]" in out)
        if info.installed:
            m = re.search(r"versionName=([^\s]+)", out)
            info.version_name = m.group(1) if m else ""
            m = re.search(r"versionCode=(\d+)", out)
            info.version_code = m.group(1) if m else ""
        requested = out.split("requested permissions:", 1)
        if len(requested) == 2:
            info.permissions = re.findall(r"(android\.permission\.[A-Z0-9_]+)", requested[1].split("install permissions:", 1)[0])
        info.granted_permissions = re.findall(r"(android\.permission\.[A-Z0-9_]+): granted=true", out)
        # MANAGE_EXTERNAL_STORAGE 是 AppOps 型权限：`dumpsys package` 常常不打印
        # `granted=true`，真正的授权状态在 `appops get` 里（allow 才算已授予）。
        if info.installed and "android.permission.MANAGE_EXTERNAL_STORAGE" not in info.granted_permissions:
            appops = self.shell(f"appops get {package} MANAGE_EXTERNAL_STORAGE", check=False)
            if re.search(r"MANAGE_EXTERNAL_STORAGE:\s*allow", appops):
                info.granted_permissions.append("android.permission.MANAGE_EXTERNAL_STORAGE")
        return info

    def sensors(self) -> str:
        return self.shell("dumpsys sensorservice", check=False)

    # ------------------------------------------------------------------ 应用生命周期

    def install(self, apk: Path, downgrade: bool = True) -> None:
        if not apk.is_file():
            raise AdbError(f"APK 不存在：{apk}")
        flags = ["-r", "-d"] if downgrade else ["-r"]
        proc = self.run(["install", *flags, str(apk)], timeout=300, check=False)
        if proc.returncode != 0 or "Success" not in proc.stdout:
            raise AdbError(f"安装失败：{apk}\n{proc.stdout}\n{proc.stderr}")

    def uninstall(self, package: str) -> None:
        self.run(["uninstall", package], timeout=120, check=False)

    def clear_data(self, package: str) -> None:
        self.shell(f"pm clear {package}", check=False)

    def force_stop(self, package: str) -> None:
        self.shell(f"am force-stop {package}", check=False)

    def start(self, activity: str, wait_ms: int = 5000) -> dict:
        """冷启动并返回 `am start -W` 的耗时信息。"""
        proc = self.run(
            ["shell", "am", "start", "-W", "-n", activity],
            timeout=60, check=False,
        )
        text = proc.stdout + proc.stderr
        result = {
            "ok": "Status: ok" in text and "Error" not in text,
            "total_time_ms": int(m.group(1)) if (m := re.search(r"TotalTime:\s*(\d+)", text)) else -1,
            "raw": text.strip(),
        }
        if not result["ok"]:
            raise AdbError(f"启动失败：{activity}\n{text}")
        return result

    def foreground_package(self) -> str:
        out = self.shell("dumpsys activity activities", check=False)
        m = re.search(r"mResumedActivity: ActivityRecord\{[^}]*\s(\S+)\s", out)
        if m:
            return m.group(1).split("/")[0]
        m = re.search(r"topResumedActivity=([^\s,]+)", out)
        return m.group(1).split("/")[0] if m else ""

    def pid(self, package: str) -> int:
        out = self.shell(f"pidof {package}", check=False)
        return int(out.split()[0]) if out.split() and out.split()[0].isdigit() else 0

    # ------------------------------------------------------------------ 输入

    def keyevent(self, key: str | int) -> None:
        self.run(["shell", "input", "keyevent", str(key)])

    def tap(self, x: int, y: int) -> None:
        self.run(["shell", "input", "tap", str(int(x)), str(int(y))])

    def swipe(self, x1: int, y1: int, x2: int, y2: int, duration_ms: int = 300) -> None:
        self.run(["shell", "input", "swipe", str(int(x1)), str(int(y1)),
                  str(int(x2)), str(int(y2)), str(int(duration_ms))])

    def input_text(self, text: str) -> None:
        # adb shell input text 不支持空格与部分符号，这里做基础转义
        safe = text.replace(" ", "%s").replace("&", "\\&")
        self.run(["shell", "input", "text", safe])

    def set_rotation(self, rotation: int) -> None:
        """0=竖屏 1=横屏（左转）2=反向竖屏 3=反向横屏。"""
        self.shell(f"settings put system user_rotation {rotation}", check=False)

    # ------------------------------------------------------------------ 采集

    def screencap(self, path: Path) -> Path:
        path.parent.mkdir(parents=True, exist_ok=True)
        proc = subprocess.run(
            self.adb_cmd(["exec-out", "screencap", "-p"]),
            capture_output=True, timeout=60,
        )
        if proc.returncode != 0 or not proc.stdout.startswith(b"\x89PNG\r\n\x1a\n"):
            raise AdbError(f"截图失败：{path}\n{proc.stderr.decode('utf-8', 'replace')}")
        path.write_bytes(proc.stdout)
        return path

    def ui_dump(self, path: Path | None = None) -> str:
        """导出当前系统控件树 XML（Godot SurfaceView 内部控件不可见，但系统对话框可见）。"""
        remote = "/data/local/tmp/vettura_test_window.xml"
        proc = self.run(["shell", "uiautomator", "dump", remote], timeout=30, check=False)
        if proc.returncode != 0 or "UI hierchary dumped" not in proc.stdout:
            raise AdbError("uiautomator dump 失败：" + (proc.stdout + proc.stderr).strip())
        xml = self.shell(f"cat {remote}", check=False)
        self.shell(f"rm -f {remote}", check=False)
        if path is not None:
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(xml, encoding="utf-8")
        return xml

    @staticmethod
    def ui_nodes(xml: str) -> list[dict]:
        """返回带 text / content-desc / bounds / package 的节点列表。"""
        nodes: list[dict] = []
        try:
            root = ET.fromstring(xml)
        except ET.ParseError:
            return nodes
        for el in root.iter("node"):
            nodes.append({
                "text": el.get("text", ""),
                "desc": el.get("content-desc", ""),
                "package": el.get("package", ""),
                "class": el.get("class", ""),
                "bounds": el.get("bounds", ""),
                "clickable": el.get("clickable", "false") == "true",
            })
        return nodes

    def meminfo(self, package: str) -> dict:
        out = self.shell(f"dumpsys meminfo {package}", check=False)
        result: dict[str, int] = {}
        for key, label in [
            ("total_pss_kb", "TOTAL"),
            ("native_heap_kb", "Native Heap"),
            ("java_heap_kb", "Java Heap"),
            ("graphics_kb", "Graphics"),
        ]:
            m = re.search(rf"^\s*{re.escape(label)}\s+([\d,]+)", out, re.M)
            if m:
                result[key] = int(m.group(1).replace(",", ""))
        return result

    def cpuinfo(self, package: str) -> str:
        out = self.shell("dumpsys cpuinfo", check=False)
        return "\n".join(line.strip() for line in out.splitlines() if package in line)
