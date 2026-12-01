extends "res://game/hud/styles/gt7/hud_module.gd"
## 发车倒计时：GT7 的圆环 + 条带 + 大数字。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

var remaining := -1.0
var total := 3.0
var go_left := 0.0


func begin(seconds: float) -> void:
	total = seconds
	remaining = seconds


func set_remaining(value: float) -> void:
	if remaining > 0.0 and value <= 0.0:
		go_left = 0.7
	remaining = value


func _process(delta: float) -> void:
	super(delta)
	if go_left > 0.0 and not get_tree().paused:
		go_left = maxf(0.0, go_left - delta)


func _draw() -> void:
	if state == null:
		return
	if remaining > 0.0:
		var number := clampi(int(ceil(remaining)), 1, 3)
		var fraction: float = remaining - floor(remaining)
		draw_circle(size * 0.5, 258.0 * s, Color(0, 0, 0, 0.28))
		_draw_ring(fraction)
		_draw_big(str(number), 0.95)
	elif go_left > 0.0:
		_draw_big("GO", clampf(go_left / 0.7, 0.0, 1.0))


func _draw_big(text: String, alpha: float) -> void:
	var center := size * 0.5
	var font := Gt7Theme.font(Gt7Theme.REGULAR)
	var font_size := int(160 * s)
	var width := Gt7Theme.text_width(font, text, font_size)
	draw_string(font, center + Vector2(-width * 0.5, font_size * 0.36), text,
			HORIZONTAL_ALIGNMENT_LEFT, -1, font_size, Color(1, 1, 1, alpha * 0.9))


func _draw_ring(fraction: float) -> void:
	var center := size * 0.5
	var radius := 240.0 * s - 6.0 * s
	var stripes := Gt7Theme.tex("countdown-stripes.png")
	if stripes != null:
		var size_px := 480.0 * s
		draw_texture_rect(stripes, Rect2(center - Vector2(size_px, size_px) * 0.5,
				Vector2(size_px, size_px)), false, Color(1, 1, 1, 0.9))
	var start := -PI * 0.5
	draw_arc(center, radius, 0.0, TAU, 96, Color(1, 1, 1, 0.18), 12.0 * s)
	draw_arc(center, radius, start, start + TAU * (1.0 - fraction), 96,
			Color(1, 1, 1, 0.95), 12.0 * s)