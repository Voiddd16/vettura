#!/usr/bin/env python3
"""极简终端 UI（纯标准库）：方向键选择、空格多选、回车确认。

为什么不引第三方库：`scripts/` 下所有脚本只依赖标准库（见 README「依赖策略」），
而 `rich` / `prompt_toolkit` 都会把「拿源码就能跑」变成「先装依赖」。

**自动降级**：`termios` 只有 Unix 有，且非 TTY（CI、重定向）根本读不到按键；
这两种情况都会落到「输序号」的问答模式，接口完全一样，调用方不用关心。

```python
from tui import multi_select, single_select, confirm
picks = multi_select("选平台", ["macOS", "Windows", "Android"], preselected=[0])
```

约定：
- `q` / `Esc` / `Ctrl-C` 一律当作「取消」，返回 `None`（调用方据此退出）；
- 多选返回排好序的下标列表，单选返回一个下标；
- 所有渲染都走 ANSI 转义，不依赖 `curses`，所以在 macOS 自带终端 / iTerm /
  Windows Terminal 里表现一致。
"""

from __future__ import annotations

import os
import sys

# 渲染用到的控制序列：清行、上移、清屏幕下方。
CLEAR_LINE = "\r\x1b[2K"
UP = "\x1b[{}A"
CLEAR_DOWN = "\x1b[J"

_last_height = 0


def interactive() -> bool:
    """是不是「有人在终端前」：只看 TTY，不看有没有 termios。

    Windows 没有 `termios`（`available()` 为 False），但照样应该进问答流程 ——
    `multi_select()` 会自动降级成输序号。
    """
    return sys.stdin.isatty() and sys.stdout.isatty()


def available() -> bool:
    """能不能用带按键的 TUI：TTY + 有 termios（Windows 上没有）。"""
    if not (sys.stdin.isatty() and sys.stdout.isatty()):
        return False
    try:
        import termios  # noqa: F401
        import tty  # noqa: F401
    except ImportError:
        return False
    return True


class _Cbreak:
    """临时把终端切到 cbreak：按键即时到达、不回显。退出时原样恢复。"""

    def __enter__(self) -> "_Cbreak":
        import termios
        import tty

        self._fd = sys.stdin.fileno()
        self._saved = termios.tcgetattr(self._fd)
        tty.setcbreak(self._fd)
        return self

    def __exit__(self, *exc_info: object) -> None:
        import termios

        termios.tcsetattr(self._fd, termios.TCSADRAIN, self._saved)


def _read_key() -> str:
    """读一个按键，归一成 `up/down/space/enter/esc/backspace/字符`。

    必须走 `os.read()` 而不是 `sys.stdin.read()`：文本流会把整块输入先读进
    Python 的缓冲区，之后 `select()` 就看不到「还有字节没读」，方向键的后续
    字节会被判成超时，于是 `\x1b[B` 变成「取消」。
    """
    char = _read_char()
    if char != "\x1b":
        return {
            " ": "space",
            "\r": "enter",
            "\n": "enter",
            "\x7f": "backspace",
            "\x03": "esc",  # Ctrl-C 当取消
        }.get(char, char)
    # 转义序列：方向键是 `\x1b[A/B`，一次到达。用 80ms 的预算分段等，
    # 等不到后续字节才当成单独的 Esc —— 太短会把方向键误判成取消
    # （伪终端 / 串口 / 远程会话下尤其明显）。
    rest = _read_more(0.08)
    if not rest:
        return "esc"
    if rest != "[":
        return "esc"
    code = _read_more(0.08)
    return {"A": "up", "B": "down", "C": "right", "D": "left"}.get(code, "other")


def _read_char() -> str:
    """阻塞读 1 个字节（ASCII）；EOF 返回空串。"""
    data = os.read(sys.stdin.fileno(), 1)
    return data.decode("ascii", "ignore") if data else ""


def _read_more(budget: float) -> str:
    """在 `budget` 秒内等到 stdin 有字节就返回 1 个字符，否则返回空串。"""
    import select
    import time

    deadline = time.monotonic() + budget
    while True:
        left = deadline - time.monotonic()
        if left <= 0:
            return ""
        ready, _, _ = select.select([sys.stdin.fileno()], [], [], left)
        if ready:
            return _read_char()


def _draw(lines: list[str]) -> None:
    """整屏重绘：先回到上一次的第一行，再逐行覆盖，最后清掉下方残留。"""
    global _last_height
    if _last_height:
        sys.stdout.write(UP.format(_last_height))
    for line in lines:
        sys.stdout.write(CLEAR_LINE + line + "\n")
    sys.stdout.write(CLEAR_DOWN)
    sys.stdout.flush()
    _last_height = len(lines)


def _reset() -> None:
    global _last_height
    _last_height = 0


def _frame(title: str, items: list[str], cursor: int, picked: set[int],
           multi: bool, hint: str, note: str = "") -> list[str]:
    lines = [f"\x1b[1m{title}\x1b[0m"]
    for index, label in enumerate(items):
        pointer = "\x1b[36m❯\x1b[0m" if index == cursor else " "
        if multi:
            box = "\x1b[32m[×]\x1b[0m" if index in picked else "[ ]"
            line = f" {pointer} {box} {label}"
        else:
            line = f" {pointer}   {label}"
        if index == cursor:
            line = f"\x1b[7m{line}\x1b[0m"
        lines.append(line)
    if note:
        lines.append(f"\x1b[33m{note}\x1b[0m")
    lines.append(f"\x1b[2m{hint}\x1b[0m")
    return lines


def multi_select(title: str, items: list[str], preselected: list[int] | None = None,
                 hint: str = "↑/↓ 移动 · 空格 选择 · a 全选 · n 全不选 · 回车 确认 · q 取消",
                 allow_empty: bool = False) -> list[int] | None:
    """多选。返回下标列表（升序）；取消返回 `None`。"""
    picked: set[int] = set(preselected or [])
    if not available():
        return _fallback_multi(title, items, sorted(picked))
    cursor = sorted(picked)[0] if picked else 0
    note = ""
    try:
        with _Cbreak():
            _draw(_frame(title, items, cursor, picked, True, hint))
            while True:
                key = _read_key()
                if key == "up":
                    cursor = (cursor - 1) % len(items)
                elif key == "down":
                    cursor = (cursor + 1) % len(items)
                elif key == "space":
                    picked.symmetric_difference_update({cursor})
                    note = ""
                elif key == "a":
                    picked = set(range(len(items)))
                elif key == "n":
                    picked.clear()
                elif key == "enter":
                    if picked or allow_empty:
                        break
                    note = "至少选一个（n 清空后按 q 取消）"
                elif key in ("q", "esc"):
                    _draw(["\x1b[2m已取消。\x1b[0m"])
                    return None
                _draw(_frame(title, items, cursor, picked, True, hint, note))
        _draw([f"\x1b[2m{title}：已选 {len(picked)} 项\x1b[0m"])
        return sorted(picked)
    finally:
        _reset()


def single_select(title: str, items: list[str], default: int = 0,
                  hint: str = "↑/↓ 移动 · 回车 确认 · q 取消") -> int | None:
    """单选。返回下标；取消返回 `None`。"""
    if not available():
        return _fallback_single(title, items, default)
    cursor = max(0, min(default, len(items) - 1))
    try:
        with _Cbreak():
            _draw(_frame(title, items, cursor, set(), False, hint))
            while True:
                key = _read_key()
                if key == "up":
                    cursor = (cursor - 1) % len(items)
                elif key == "down":
                    cursor = (cursor + 1) % len(items)
                elif key in ("enter", "space"):
                    break
                elif key in ("q", "esc"):
                    _draw(["\x1b[2m已取消。\x1b[0m"])
                    return None
                _draw(_frame(title, items, cursor, set(), False, hint))
        _draw([f"\x1b[2m{title}：{items[cursor]}\x1b[0m"])
        return cursor
    finally:
        _reset()


def confirm(title: str, lines: list[str], default: bool = True) -> bool:
    """确认页：列出要执行的东西，回车/Y 执行，n/q 取消。"""
    if not available():
        _print_summary(title, lines)
        answer = input("继续？[Y/n] ").strip().lower()
        return answer in ("", "y", "yes")
    hint = "回车 开始 · n 取消"
    try:
        with _Cbreak():
            body = [f"\x1b[1m{title}\x1b[0m"] + ["  " + line for line in lines]
            body.append(f"\x1b[2m{hint}\x1b[0m")
            _draw(body)
            while True:
                key = _read_key()
                if key == "enter":
                    return True
                if key in ("n", "q", "esc"):
                    return False
    finally:
        _reset()


# ------------------------------------------------------------------ 非 TTY 兜底


def _print_summary(title: str, lines: list[str]) -> None:
    print(f"\n== {title}")
    for line in lines:
        print(f"   {line}")


def _fallback_multi(title: str, items: list[str], preselected: list[int]) -> list[int] | None:
    print(f"\n== {title}")
    for index, label in enumerate(items):
        mark = "*" if index in preselected else " "
        print(f"  {index + 1:2d}) [{mark}] {label}")
    default = ",".join(str(index + 1) for index in preselected)
    raw = input(f"选哪些（逗号分隔，all=全部，直接回车={default or '无'}）：").strip()
    if raw == "":
        return preselected
    if raw.lower() in ("all", "*"):
        return list(range(len(items)))
    if raw.lower() in ("q", "quit"):
        return None
    picks: list[int] = []
    for piece in raw.replace(" ", ",").split(","):
        if not piece:
            continue
        if not piece.isdigit() or not (1 <= int(piece) <= len(items)):
            print(f"忽略无效项：{piece}")
            continue
        picks.append(int(piece) - 1)
    return sorted(set(picks))


def _fallback_single(title: str, items: list[str], default: int) -> int | None:
    print(f"\n== {title}")
    for index, label in enumerate(items):
        print(f"  {index + 1:2d}) {label}")
    raw = input(f"选一个（回车={default + 1}）：").strip()
    if raw.lower() in ("q", "quit"):
        return None
    if not raw:
        return default
    if raw.isdigit() and 1 <= int(raw) <= len(items):
        return int(raw) - 1
    print(f"无效输入：{raw}，用默认值")
    return default
