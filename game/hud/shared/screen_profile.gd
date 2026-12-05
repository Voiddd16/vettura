extends RefCounted
## 屏幕形态判定：给 HUD 判断"这是不是手机小屏"。
##
## 不能只看 `OS.has_feature("mobile")`——平板也是移动端，但屏幕够大，桌面那套
## 信息墙能读清。所以按**物理短边**区分：手机横屏高度约 2.2–3.4 英寸，
## 小平板也在 5 英寸以上。
##
## 环境变量：
## - `VETTURA_HUD_MOBILE=1|0`：强制手机 / 桌面布局，用于桌面上预览与回归；
## - `VETTURA_FORCE_TOUCH=1`：移动端控件预览开关，同样按手机处理（否则预览时
##   控件是手机版、HUD 是桌面版，看到的画面没有参考价值）。

## 短边超过这个英寸数就按"够大，用桌面布局"处理。
const PHONE_MAX_SHORT_INCHES := 4.2

## DPI 合理区间；超出说明平台没给出可信值（部分 Android 机型返回 0）。
const MIN_DPI := 60.0
const MAX_DPI := 1200.0


static func is_phone(canvas_height: float = 0.0) -> bool:
	var force := OS.get_environment("VETTURA_HUD_MOBILE").strip_edges()
	if force == "1":
		return true
	if force == "0":
		return false
	if OS.get_environment("VETTURA_FORCE_TOUCH") == "1":
		return true
	if not has_touch_screen():
		return false
	var inches := short_side_inches()
	if inches > 0.0:
		return inches <= PHONE_MAX_SHORT_INCHES
	# DPI 拿不到时退回逻辑画布高度：1280×720 基准 + `expand` 拉伸下，手机横屏的
	# 画布高度就是 720（16:9）到 760（20:9），而 4:3 平板会到 960。
	return canvas_height > 0.0 and canvas_height <= 800.0


static func has_touch_screen() -> bool:
	return OS.has_feature("mobile") or DisplayServer.is_touchscreen_available()


## 物理短边（英寸）。DPI 不可信时返回 0，调用方需要自己退避。
static func short_side_inches() -> float:
	var screen := DisplayServer.screen_get_size()
	var dpi := float(DisplayServer.screen_get_dpi())
	if dpi < MIN_DPI or dpi > MAX_DPI:
		return 0.0
	return float(mini(screen.x, screen.y)) / dpi
