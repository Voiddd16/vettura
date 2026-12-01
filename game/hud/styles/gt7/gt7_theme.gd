extends RefCounted
## GT7 HUD 的字体、颜色与即时模式绘制工具。
##
## 所有尺寸都以 2160 px 高的参考分辨率为基准（和原 Lua HUD 的 `LBS` 一致），
## 模块拿到 `size` 后乘 `size.y / 2160.0` 就是屏幕像素。

const REF_HEIGHT := 2160.0
const ASSET_ROOT := "res://game/hud/styles/gt7/assets"

# 字体：原 HUD 用 DWrite 的 MyFont / MyTimingFont / Arkitech 三组字族。
const REGULAR := "gt7-MyFont Regular.ttf"
const MEDIUM := "gt7-MyFont Medium.ttf"
const BOLD := "gt7-MyFont Bold.ttf"
const BLACK := "gt7-MyFont Black.ttf"
const LIGHT := "gt7-MyFont Light.ttf"
const TIMING := "gt7-MyTimingFont.ttf"
const TIMING_OUTLINE := "gt7-MyTimingFontOutline.ttf"
const ARK := "arkitech_medium.ttf"
const ARK_BOLD := "arkitech_bold.ttf"

const WHITE := Color(1, 1, 1, 1)
const INK := Color(0, 0, 0, 1)
const DIM := Color(1, 1, 1, 0.2)
const BOX := Color(0, 0, 0, 0.6)
const SOFT_BOX := Color(0, 0, 0, 0.3)
const RED := Color(1, 0, 0, 0.8)
const GREEN := Color(0, 0.69, 0, 0.8)
const BLUE := Color(0, 0.38, 0.82, 0.8)
const PURPLE := Color(0.58, 0.23, 0.75, 0.7)

static var _fonts: Dictionary = {}
static var _textures: Dictionary = {}


static func font(file_name: String) -> Font:
	if _fonts.has(file_name):
		return _fonts[file_name]
	var path := "%s/fonts/%s" % [ASSET_ROOT, file_name]
	var loaded := load(path) as Font
	if loaded == null:
		push_warning("[gt7] 字体缺失：%s" % path)
		loaded = ThemeDB.fallback_font
	_fonts[file_name] = loaded
	return loaded


static func tex(relative: String) -> Texture2D:
	if _textures.has(relative):
		return _textures[relative]
	var path := "%s/img/%s" % [ASSET_ROOT, relative]
	var loaded := load(path) as Texture2D
	if loaded == null:
		push_warning("[gt7] 贴图缺失：%s" % path)
	_textures[relative] = loaded
	return loaded


static func sound(relative: String) -> AudioStream:
	return load("%s/sounds/%s" % [ASSET_ROOT, relative]) as AudioStream


## 参考像素 → 屏幕像素。
static func px(value: float, s: float) -> float:
	return value * s


static func rect(x: float, y: float, w: float, h: float, s: float) -> Rect2:
	return Rect2(x * s, y * s, w * s, h * s)


## 在矩形内画一行文本。`align` 用 HORIZONTAL_ALIGNMENT_*。
static func text_in(
	canvas: CanvasItem,
	fnt: Font,
	txt: String,
	bounds: Rect2,
	size_px: float,
	color: Color,
	align: int = HORIZONTAL_ALIGNMENT_LEFT
) -> void:
	if txt.is_empty():
		return
	var font_size := maxi(1, int(round(size_px)))
	var ascent := fnt.get_ascent(font_size)
	var descent := fnt.get_descent(font_size)
	var baseline := bounds.position.y + (bounds.size.y - (ascent + descent)) * 0.5 + ascent
	canvas.draw_string(
		fnt, Vector2(bounds.position.x, baseline), txt, align, bounds.size.x, font_size, color
	)


## 左基线文本（对齐原 HUD 的 `setCursor` + `dwriteText`）。
static func text_at(
	canvas: CanvasItem,
	fnt: Font,
	txt: String,
	pos: Vector2,
	size_px: float,
	color: Color
) -> void:
	if txt.is_empty():
		return
	var font_size := maxi(1, int(round(size_px)))
	canvas.draw_string(fnt, Vector2(pos.x, pos.y + fnt.get_ascent(font_size)), txt,
			HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


## 按可用宽度截断并补省略号（原 HUD 的 `fitStringToWidth`）。
static func ellipsize(fnt: Font, txt: String, size_px: float, max_width: float) -> String:
	if max_width <= 0.0 or txt.is_empty():
		return txt
	if text_width(fnt, txt, size_px) <= max_width:
		return txt
	var cut := txt
	while cut.length() > 1 and text_width(fnt, cut + "…", size_px) > max_width:
		cut = cut.substr(0, cut.length() - 1)
	return cut.strip_edges() + "…"


static func text_width(fnt: Font, txt: String, size_px: float) -> float:
	return fnt.get_string_size(txt, HORIZONTAL_ALIGNMENT_LEFT, -1, maxi(1, int(round(size_px)))).x


static func fill(canvas: CanvasItem, bounds: Rect2, color: Color, radius: float = 0.0) -> void:
	if radius <= 0.0:
		canvas.draw_rect(bounds, color, true)
	else:
		var box := StyleBoxFlat.new()
		box.bg_color = color
		box.corner_radius_top_left = int(radius)
		box.corner_radius_top_right = int(radius)
		box.corner_radius_bottom_left = int(radius)
		box.corner_radius_bottom_right = int(radius)
		canvas.draw_style_box(box, bounds)


static func image(
	canvas: CanvasItem,
	texture: Texture2D,
	bounds: Rect2,
	modulate: Color = WHITE,
	flip_h: bool = false
) -> void:
	if texture == null:
		return
	if flip_h:
		canvas.draw_set_transform(bounds.position, 0.0, Vector2(-1, 1))
		canvas.draw_texture_rect(texture,
				Rect2(Vector2(-bounds.size.x, 0), bounds.size), false, modulate)
		canvas.draw_set_transform(Vector2.ZERO, 0.0, Vector2.ONE)
	else:
		canvas.draw_texture_rect(texture, bounds, false, modulate)


## GT7 的胎温配色：冷蓝 → optimum 白 → 过热橙 → 红。
static func tyre_temp_color(temp: float, optimum: float) -> Color:
	if optimum <= 0.0:
		return WHITE
	var cold := Color(0.25, 0.45, 1, 1)
	var warm := Color(1, 0.55, 0.1, 1)
	var hot := Color(1, 0.2, 0.15, 1)
	if temp < optimum - 5.0:
		return cold.lerp(WHITE, clampf((temp - (optimum - 45.0)) / 40.0, 0.0, 1.0))
	if temp <= optimum:
		return WHITE
	if temp < optimum + 5.0:
		return WHITE.lerp(warm, clampf((temp - optimum) / 5.0, 0.0, 1.0))
	return warm.lerp(hot, clampf((temp - (optimum + 5.0)) / 15.0, 0.0, 1.0))


## 换挡提示/圈速条用的红→蓝渐变（原 HUD `getColorBasedOnTime`）。
static func lap_gradient_color(delta_to_best: float) -> Color:
	if delta_to_best <= 0.0:
		return Color(0.15, 0.55, 0.95, 0.95)
	return Color(0.9, 0.15, 0.15, 0.95)


static func gap_text(seconds: float) -> String:
	if not is_finite(seconds):
		return "--.---"
	var sign := "+" if seconds >= 0.0 else "-"
	var value := absf(seconds)
	return "%s%01d.%03d" % [sign, int(value), int(round((value - int(value)) * 1000.0))]
