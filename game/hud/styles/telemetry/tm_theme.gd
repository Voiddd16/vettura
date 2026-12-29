extends RefCounted
## 遥测 HUD 的配色、字体与即时绘制工具。
##
## 设计单位是 **1080p 逻辑像素**：模块整块按屏幕高度缩放，`_paint()` 里直接用
## 12/16/40 这样的数字画，不需要到处乘缩放系数。
##
## 颜色分工跟数据语义走：绿=赚、红=亏、紫=最快、琥珀=注意、青=身份/挡位。

const REF_HEIGHT := 1080.0

## 面板：半透明炭黑 + 一条极细的亮边，像仪表叠在画面上而不是贴纸。
## 底色不能太实：手机上的紧凑信息板面积大，90% 不透明会挡住大半路面。
const PANEL := Color(0.035, 0.043, 0.054, 0.42)
const PANEL_SOFT := Color(0.035, 0.043, 0.054, 0.30)
const WELL := Color(0, 0, 0, 0.22)
const LINE := Color(1, 1, 1, 0.10)
const LINE_BRIGHT := Color(1, 1, 1, 0.22)

const TEXT := Color(0.93, 0.95, 0.97, 1.0)
const DIM := Color(0.58, 0.63, 0.68, 1.0)
const FAINT := Color(0.58, 0.63, 0.68, 0.55)

const CYAN := Color(0.30, 0.88, 1.0, 1.0)
const GAIN := Color(0.24, 0.93, 0.55, 1.0)
const LOSS := Color(1.0, 0.28, 0.34, 1.0)
const BEST := Color(0.72, 0.45, 1.0, 1.0)
const CAUTION := Color(1.0, 0.72, 0.18, 1.0)
const THROTTLE := Color(0.26, 0.90, 0.56, 1.0)
const BRAKE := Color(1.0, 0.26, 0.24, 1.0)
const STEER := Color(0.30, 0.80, 1.0, 1.0)

const COLD := Color(0.30, 0.55, 1.0, 1.0)
const IDEAL := Color(0.35, 0.95, 0.60, 1.0)
const HOT := Color(1.0, 0.40, 0.16, 1.0)
const OVERHEAT := Color(1.0, 0.18, 0.18, 1.0)

static var _mono: Font
static var _sans: Font


## 数字/计时用等宽字体：列表里的秒数不会左右跳。
static func mono() -> Font:
	if _mono == null:
		var font := SystemFont.new()
		font.font_names = PackedStringArray([
			"SF Mono", "Menlo", "JetBrains Mono", "Roboto Mono", "Consolas",
			"DejaVu Sans Mono", "Liberation Mono", "monospace",
		])
		font.antialiasing = TextServer.FONT_ANTIALIASING_GRAY
		_mono = font
	return _mono


static func sans() -> Font:
	if _sans == null:
		var font := SystemFont.new()
		font.font_names = PackedStringArray([
			"SF Pro Display", "Helvetica Neue", "Segoe UI", "Roboto",
			"Noto Sans", "DejaVu Sans", "sans-serif",
		])
		font.antialiasing = TextServer.FONT_ANTIALIASING_GRAY
		_sans = font
	return _sans


static func text_width(font: Font, txt: String, size: float) -> float:
	if txt.is_empty():
		return 0.0
	return font.get_string_size(txt, HORIZONTAL_ALIGNMENT_LEFT, -1, maxi(1, int(round(size)))).x


## 在矩形里画一行文字，垂直居中。
static func text_in(
	canvas: CanvasItem,
	font: Font,
	txt: String,
	bounds: Rect2,
	size: float,
	color: Color = TEXT,
	align: int = HORIZONTAL_ALIGNMENT_LEFT
) -> void:
	if txt.is_empty():
		return
	var font_size := maxi(1, int(round(size)))
	var ascent := font.get_ascent(font_size)
	var descent := font.get_descent(font_size)
	var baseline := bounds.position.y + (bounds.size.y - (ascent + descent)) * 0.5 + ascent
	canvas.draw_string(font, Vector2(bounds.position.x, baseline), txt, align,
			bounds.size.x, font_size, color)


## 以 `pos` 为左基线画文字（`pos.y` 是文字顶部）。
static func text_at(
	canvas: CanvasItem,
	font: Font,
	txt: String,
	pos: Vector2,
	size: float,
	color: Color = TEXT
) -> void:
	if txt.is_empty():
		return
	var font_size := maxi(1, int(round(size)))
	canvas.draw_string(font, Vector2(pos.x, pos.y + font.get_ascent(font_size)), txt,
			HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


## 面板：底色 + 一圈 1 px 亮边，可选顶部 2 px 强调条。
static func panel(
	canvas: CanvasItem,
	bounds: Rect2,
	accent: Color = Color(0, 0, 0, 0),
	alpha: float = 1.0
) -> void:
	var color := PANEL
	color.a *= alpha
	canvas.draw_rect(bounds, color, true)
	canvas.draw_rect(bounds, LINE_BRIGHT if alpha > 0.9 else LINE, false, 1.0)
	if accent.a > 0.0:
		canvas.draw_rect(Rect2(bounds.position, Vector2(bounds.size.x, 2.0)), accent, true)


static func well(canvas: CanvasItem, bounds: Rect2) -> void:
	canvas.draw_rect(bounds, WELL, true)
	canvas.draw_rect(bounds, LINE, false, 1.0)


## 水平进度条；`frac` 允许超过 1（溢出的部分会用 `overflow` 画，例如转速红区）。
static func bar(
	canvas: CanvasItem,
	bounds: Rect2,
	frac: float,
	color: Color,
	overflow: Color = Color(0, 0, 0, 0)
) -> void:
	canvas.draw_rect(bounds, Color(1, 1, 1, 0.07), true)
	var value := clampf(frac, 0.0, 1.0)
	if value > 0.0:
		canvas.draw_rect(Rect2(bounds.position, Vector2(bounds.size.x * value, bounds.size.y)),
				color, true)
	if overflow.a > 0.0 and frac > 1.0:
		var extra := clampf(frac - 1.0, 0.0, 1.0)
		canvas.draw_rect(Rect2(bounds.position, Vector2(bounds.size.x * extra, bounds.size.y)),
				overflow, true)


## 法律/医务式的「刻度」：在条上画 n 个分隔。
static func ticks(canvas: CanvasItem, bounds: Rect2, count: int, color: Color) -> void:
	if count <= 1:
		return
	for index in range(1, count):
		var x := bounds.position.x + bounds.size.x * float(index) / float(count)
		canvas.draw_line(Vector2(x, bounds.position.y), Vector2(x, bounds.end.y), color, 1.0)


# ---------------------------------------------------------------- 数字格式

## m:ss.mmm；没有时间时给占位符。
static func lap(seconds: float, placeholder: String = "-:--.---") -> String:
	if seconds <= 0.0 or not is_finite(seconds):
		return placeholder
	var minutes := int(seconds / 60.0)
	var rest := seconds - float(minutes) * 60.0
	return "%d:%06.3f" % [minutes, rest]


## 分段：ss.mmm
static func sector(seconds: float) -> String:
	if seconds <= 0.0 or not is_finite(seconds):
		return "--.---"
	return "%06.3f" % seconds


## 带符号的差：+0.000 / −1.234。用真正的减号，和括号里的对齐。
static func delta(seconds: float, digits: int = 3) -> String:
	if not is_finite(seconds):
		return "--.---"
	var sign := "+"
	if seconds < 0.0:
		sign = "−"
	elif absf(seconds) < 0.0005:
		sign = "±"
	return "%s%.*f" % [sign, digits, absf(seconds)]


## 车距：+12.345 / −0.876 / 1 LAP
static func gap(seconds: float) -> String:
	if not is_finite(seconds):
		return "--.---"
	return delta(seconds)


static func clock(seconds: float) -> String:
	var total := maxi(0, int(seconds))
	return "%02d:%02d" % [total / 60, total % 60]


# ---------------------------------------------------------------- 温度 → 颜色

## 胎温：冷蓝 → 工作窗口绿 → 过热橙 → 危险红。
static func tyre_color(temp_c: float, ideal_c: float = 90.0) -> Color:
	if temp_c <= 1.0:
		return FAINT
	if temp_c < ideal_c - 20.0:
		return COLD
	if temp_c < ideal_c - 5.0:
		return COLD.lerp(IDEAL, inverse_lerp(ideal_c - 20.0, ideal_c - 5.0, temp_c))
	if temp_c <= ideal_c + 8.0:
		return IDEAL
	if temp_c <= ideal_c + 25.0:
		return IDEAL.lerp(HOT, inverse_lerp(ideal_c + 8.0, ideal_c + 25.0, temp_c))
	return HOT.lerp(OVERHEAT, clampf((temp_c - ideal_c - 25.0) / 25.0, 0.0, 1.0))


## 刹车盘：300 °C 以下暗，600 °C 橙，900 °C 以上亮黄白。
static func brake_color(temp_c: float) -> Color:
	if temp_c <= 1.0:
		return FAINT
	var cold := Color(0.45, 0.30, 0.22, 1.0)
	var warm := Color(1.0, 0.45, 0.12, 1.0)
	if temp_c < 300.0:
		return cold.lerp(warm, clampf(temp_c / 300.0, 0.0, 1.0))
	if temp_c < 700.0:
		return warm.lerp(Color(1.0, 0.78, 0.28, 1.0), inverse_lerp(300.0, 700.0, temp_c))
	return Color(1.0, 0.78, 0.28, 1.0).lerp(Color(1.0, 0.98, 0.85, 1.0),
			clampf((temp_c - 700.0) / 400.0, 0.0, 1.0))


## 胎耗剩余 0..1 → 颜色：新胎青、过半琥珀、将尽红。
static func wear_color(remaining: float) -> Color:
	if remaining > 0.6:
		return CYAN
	if remaining > 0.3:
		return CAUTION
	return LOSS
