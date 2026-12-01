extends Control
## 经典（轻量）HUD：不依赖任何外部素材，作为 GT7 HUD 的兜底风格。
##
## 只显示驾驶必需信息：圈数/圈速、上一圈/最快圈、速度、挡位、转速条。
## 与 GT7 风格实现同一套接口（`setup` / `set_drive_input` / `start_countdown`），
## 由 `HudManager` 在运行期切换。

const REF_HEIGHT := 720.0
const PANEL_BG := Color(0.03, 0.04, 0.055, 0.72)
const ACCENT := Color(0.98, 0.78, 0.36, 1)
const TEXT := Color(0.94, 0.96, 1, 1)
const MUTED := Color(0.62, 0.70, 0.82, 1)

var world: Object
var player: Node3D
var _s := 1.0
var _input := Vector3.ZERO
var _countdown := -1.0
var _go := 0.0


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(true)
	get_viewport().size_changed.connect(_layout)
	resized.connect(_layout)
	_layout()


func _layout() -> void:
	# 经典 HUD 直接按 720p 设计，再等比放大到实际高度。
	var base := size.y if size.y > 0.0 else get_viewport_rect().size.y
	_s = base / 720.0
	queue_redraw()


func setup(world_node: Object, cars_meta: Array) -> void:
	world = world_node
	player = null
	for meta in cars_meta:
		if bool(meta.get("is_player", false)):
			player = meta.get("node")
			break
	queue_redraw()


func set_drive_input(throttle: float, brake: float, steer: float) -> void:
	_input = Vector3(throttle, brake, steer)


func start_countdown(seconds: float = 3.0) -> void:
	_countdown = seconds
	_go = 0.0


func countdown_active() -> bool:
	return _countdown > 0.0


func _process(delta: float) -> void:
	if not get_tree().paused:
		if _countdown > 0.0:
			var before := _countdown
			_countdown = maxf(0.0, _countdown - delta)
			if before > 0.0 and _countdown <= 0.0:
				_go = 0.8
		if _go > 0.0:
			_go = maxf(0.0, _go - delta)
	queue_redraw()


func _draw() -> void:
	var font := ThemeDB.fallback_font
	_draw_info(font)
	_draw_speed(font)
	_draw_countdown(font)


func _draw_info(font: Font) -> void:
	var panel := Rect2(_px(24), _px(24), _px(320), _px(118))
	draw_rect(panel, PANEL_BG, true)
	draw_rect(Rect2(panel.position, Vector2(_px(4), panel.size.y)), ACCENT, true)

	var laps := _call_int("laps")
	var sector_count := _call_int("sector_count")
	var sector := _call_int("current_sector")
	_text(font, "第 %d 圈" % (laps + 1), panel.position + Vector2(_px(20), _px(12)), 15, TEXT)
	if sector_count > 0:
		_text(font, "分段 %d/%d" % [sector + 1, sector_count],
				panel.position + Vector2(_px(170), _px(14)), 13, MUTED)

	_text(font, format_time(_call_float("lap_time_s")),
			panel.position + Vector2(_px(20), _px(36)), 34, TEXT)
	_text(font, "上一圈 " + format_time(_call_float("last_lap_s")),
			panel.position + Vector2(_px(20), _px(82)), 13, MUTED)
	_text(font, "最快 " + format_time(_call_float("best_lap_s")),
			panel.position + Vector2(_px(180), _px(82)), 13, ACCENT)


func _draw_speed(font: Font) -> void:
	var base := Vector2(_px(24), size.y - _px(150))
	var speed := 0.0
	var gear := 0
	var rpm := 0.0
	var redline := 8000.0
	if player != null and is_instance_valid(player) and player.has_method("telemetry"):
		var data: Dictionary = player.call("telemetry")
		speed = float(data.get("speed_kmh", 0.0))
		gear = int(data.get("gear", 0))
		rpm = float(data.get("rpm", 0.0))
		redline = maxf(1000.0, float(data.get("redline_rpm", 8000.0)))

	var panel := Rect2(base, Vector2(_px(360), _px(120)))
	draw_rect(panel, PANEL_BG, true)
	draw_rect(Rect2(panel.position, Vector2(_px(4), panel.size.y)), Color(1, 1, 1, 0.35), true)

	_text(font, str(int(round(speed))), base + Vector2(_px(20), _px(14)), 56, TEXT)
	_text(font, "km/h", base + Vector2(_px(22), _px(84)), 14, MUTED)

	var gear_text := "N" if gear == 0 else ("R" if gear < 0 else str(gear))
	var gear_box := Rect2(base + Vector2(_px(210), _px(14)), Vector2(_px(120), _px(70)))
	draw_rect(gear_box, Color(1, 1, 1, 0.08), true)
	_centered(font, gear_text, gear_box, 44, ACCENT)

	var bar := Rect2(base + Vector2(_px(210), _px(96)), Vector2(_px(120), _px(6)))
	draw_rect(bar, Color(1, 1, 1, 0.14), true)
	var ratio := clampf(rpm / redline, 0.0, 1.0)
	draw_rect(Rect2(bar.position, Vector2(bar.size.x * ratio, bar.size.y)),
			Color(1, 1, 1, 0.9) if ratio < 0.92 else Color(1, 0.25, 0.2, 1), true)


func _draw_countdown(font: Font) -> void:
	if _countdown > 0.0:
		var number := clampi(int(ceil(_countdown)), 1, 3)
		_centered(font, str(number), Rect2(0, 0, size.x, size.y), 120, Color(1, 1, 1, 0.95))
	elif _go > 0.0:
		_centered(font, "GO", Rect2(0, 0, size.x, size.y), 96,
				Color(1, 1, 1, clampf(_go / 0.8, 0.0, 1.0)))


# ---------------------------------------------------------------- 工具

func _px(value: float) -> float:
	return value * _s


func _text(font: Font, text: String, pos: Vector2, size_px: float, color: Color) -> void:
	var font_size := maxi(1, int(round(size_px * _s)))
	draw_string(font, pos + Vector2(0, font.get_ascent(font_size)), text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


func _centered(font: Font, text: String, bounds: Rect2, size_px: float, color: Color) -> void:
	var font_size := maxi(1, int(round(size_px * _s)))
	var width := font.get_string_size(text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size).x
	var ascent := font.get_ascent(font_size)
	var descent := font.get_descent(font_size)
	var pos := Vector2(bounds.position.x + (bounds.size.x - width) * 0.5,
			bounds.position.y + (bounds.size.y - (ascent + descent)) * 0.5 + ascent)
	draw_string(font, pos, text, HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, color)


func _call_float(method: String) -> float:
	if world == null or not is_instance_valid(world) or not world.has_method(method):
		return 0.0
	var value = world.call(method)
	return float(value) if value != null else 0.0


func _call_int(method: String) -> int:
	return int(_call_float(method))


static func format_time(seconds: float) -> String:
	if seconds <= 0.0 or not is_finite(seconds):
		return "--:--.---"
	var minutes := int(seconds / 60.0)
	var rest := seconds - minutes * 60.0
	return "%d:%06.3f" % [minutes, rest]
