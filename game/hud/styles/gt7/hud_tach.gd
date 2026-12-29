extends "res://game/hud/styles/gt7/hud_module.gd"
## 底部中央：GT7 转速条 + 大挡位 + 速度 + 油门/刹车表 + 胎温胎耗。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const CENTER := 1380.0
const REV_W := 800.0
const REV_H := 62.0
const REV_Y := 50.0

## drive.gd 每帧写入：x = 油门, y = 刹车, z = 转向（-1..1）。
var drive_input := Vector3.ZERO
var _rev_textures: Dictionary = {}


func _draw() -> void:
	if state == null or state.player == null:
		return
	var car := state.player
	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)
	var font_ark := Gt7Theme.font(Gt7Theme.ARK)
	var font_ark_bold := Gt7Theme.font(Gt7Theme.ARK_BOLD)
	var cx := CENTER

	_draw_rev_bar(cx, car)

	# 背景板 + 中央信息
	Gt7Theme.image(self, Gt7Theme.tex("tach/background.png"),
			rect(cx - 400.0, REV_Y, 800.0, 196.0), Color(1, 1, 1, 1))

	var speed_kmh := car.speed_kmh()
	Gt7Theme.text_in(self, font_ark, str(int(floor(speed_kmh))),
			rect(cx - 290.0, 112.0, 260.0, 68.0), 68 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_RIGHT)
	Gt7Theme.text_in(self, font_regular, "km/h",
			rect(cx - 170.0, 185.0, 70.0, 48.0), 27 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_RIGHT)

	# 分隔线
	draw_line(Vector2(cx * s, 152 * s), Vector2(cx * s, 277 * s), Gt7Theme.WHITE,
			maxf(1.0, 1.0 * s))

	var gear := car.gear()
	var gear_text := "N" if gear == 0 else ("R" if gear < 0 else str(gear))
	Gt7Theme.text_in(self, font_ark_bold, gear_text,
			rect(cx + 18.0, 98.0, 140.0, 120.0), 116 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_RIGHT)

	# 建议挡位：物理层没有弯道预测，这里保持 GT7 的暗底占位。
	var hint := Gt7Theme.tex("tach/gear_indicator_blank.png")
	Gt7Theme.image(self, hint, rect(cx + 177.0, 117.0, 86.0, 66.0), Color(0, 0, 0, 0.14))
	Gt7Theme.text_in(self, font_regular, "AT", rect(cx + 177.0, 190.0, 86.0, 40.0),
			27 * s, Color(1, 1, 1, 0.7), HORIZONTAL_ALIGNMENT_CENTER)

	_draw_input_gauges(cx)
	_draw_icons(cx, font_regular)
	_draw_tyres(cx, car, font_regular)

	# 转向点：贴在上方转速条上
	var dot := 6.0 * s
	var steer := clampf(drive_input.z, -1.0, 1.0)
	var base := Vector2(cx * s, (REV_Y - 20.0) * s)
	draw_circle(base, dot, Color(1, 1, 1, 0.3))
	draw_circle(base + Vector2(steer * (REV_W * 0.5 - dot * 1.5) * s,
			absf(steer) * absf(steer) * (REV_H * 0.25) * s), dot, Color(1, 0, 0, 0.75))


func _draw_rev_bar(cx: float, car) -> void:
	var line := Gt7Theme.tex("tach/line.png")
	Gt7Theme.image(self, line, rect(cx - 400.0, REV_Y, REV_W, REV_H + 1.0),
			Color(1, 1, 1, 0.15))

	var redline := float(car.telemetry.get("redline_rpm", 8000.0))
	if redline <= 0.0:
		redline = 8000.0
	var rpm := clampf(car.rpm(), 0.0, redline)
	var progress := clampf(rpm / redline * 100.0, 0.0, 100.0) * 0.8
	var level := clampi(int(round(progress)), 0, 80)
	var texture := _rev_texture(level)
	var color_progress := clampf((progress - 40.0) / 40.0, 0.0, 1.0)
	var color := Color(1.0 - color_progress * 0.2, color_progress * 0.6,
			color_progress * 0.9, 1.0)
	if progress >= 79.5:
		color = Color(0.5, 0.95, 0.9, 1.0 if fmod(state.session_time, 0.1) > 0.05 else 0.0)
	Gt7Theme.image(self, texture, rect(cx - 400.0, REV_Y, REV_W, REV_H), color)
	Gt7Theme.image(self, Gt7Theme.tex("tach/dashes.png"),
			rect(cx - 400.0, REV_Y, REV_W, REV_H), Color(0, 0, 0, 0.18))


func _rev_texture(level: int) -> Texture2D:
	if _rev_textures.has(level):
		return _rev_textures[level]
	var texture := Gt7Theme.tex("tach/rev/rev_back_%02d.png" % level)
	_rev_textures[level] = texture
	return texture


func _draw_input_gauges(cx: float) -> void:
	var side := Gt7Theme.tex("gauge_left.png")
	var gauge_y := 67.0
	var gauge_h := 190.0
	var gauge_w := 62.0
	var bar_x := 15.0
	var bar_y := 11.0
	var bar_w := 24.0
	var bar_h := 168.0

	# 刹车（左）
	Gt7Theme.image(self, side, rect(cx - 466.0 - gauge_w, gauge_y, gauge_w, gauge_h))
	var brake_rect := rect(cx - 466.0 - gauge_w + bar_x, gauge_y + bar_y, bar_w, bar_h)
	draw_rect(brake_rect, Color(0, 0, 0, 0.22), true)
	var brake := clampf(drive_input.y, 0.0, 1.0)
	draw_rect(Rect2(brake_rect.position + Vector2(0, bar_h * (1.0 - brake) * s),
			Vector2(bar_w * s, bar_h * brake * s)), Color(1, 0.15, 0.1, 0.95), true)
	Gt7Theme.image(self, Gt7Theme.tex("icons/brakes_icon.png"),
			rect(cx - 466.0 - gauge_w - 8.0, gauge_y + gauge_h * 0.32, 44.0, 44.0),
			Color(1, 1, 1, 0.75))

	# 油门（右）
	Gt7Theme.image(self, side, rect(cx + 466.0, gauge_y, gauge_w, gauge_h), Color(1, 1, 1, 1))
	var throttle_rect := rect(cx + 466.0 + bar_x, gauge_y + bar_y, bar_w, bar_h)
	draw_rect(throttle_rect, Color(0, 0, 0, 0.22), true)
	var throttle := clampf(drive_input.x, 0.0, 1.0)
	draw_rect(Rect2(throttle_rect.position + Vector2(0, bar_h * (1.0 - throttle) * s),
			Vector2(bar_w * s, bar_h * throttle * s)), Color(1, 1, 1, 0.95), true)
	Gt7Theme.image(self, Gt7Theme.tex("icons/throttle_icon.png"),
			rect(cx + 466.0 + gauge_w - 36.0, gauge_y + gauge_h * 0.32, 44.0, 44.0),
			Color(1, 1, 1, 0.75))


func _draw_icons(cx: float, _font_regular: Font) -> void:
	var icon_size := 32.0 * s
	var image_size := 64.0 * s
	var positions := [
		Vector2(cx + 576.0, 90.0),
		Vector2(cx + 576.0, 170.0),
		Vector2(cx - 576.0, 90.0),
		Vector2(cx - 576.0, 170.0),
	]
	var tcs_on := bool(GameSettings.get_value("race", "tc", true))
	var abs_on := bool(GameSettings.get_value("race", "abs", true))
	var states := [
		{"texture": "icons/tcs-hq.png", "on": tcs_on},
		{"texture": "icons/wheel-hq.png", "on": false},
		{"texture": "icons/abs-hq.png", "on": abs_on},
		{"texture": "icons/handbrake-hq.png", "on": false},
	]
	for i in positions.size():
		var data: Dictionary = states[i]
		var pos: Vector2 = positions[i] * s
		var lit := bool(data["on"])
		draw_circle(pos, icon_size, Color(1, 1, 1, 0.75 if lit else 0.2))
		Gt7Theme.image(self, Gt7Theme.tex(String(data["texture"])),
				Rect2(pos - Vector2(image_size, image_size) * 0.5, Vector2(image_size, image_size)),
				Color(1, 1, 1, 0.9))


func _draw_tyres(cx: float, car, font_regular: Font) -> void:
	var temps: Array = car.telemetry.get("tyre_temp", [])
	var wear: Array = car.telemetry.get("tyre_wear", [])
	var brakes: Array = car.telemetry.get("brake_temp", [])
	if temps.size() < 4:
		return
	var rows := [
		{"x": cx - 700.0, "y": 96.0, "index": 0},
		{"x": cx + 654.0, "y": 96.0, "index": 1},
		{"x": cx - 700.0, "y": 214.0, "index": 2},
		{"x": cx + 654.0, "y": 214.0, "index": 3},
	]
	for row in rows:
		var index := int(row["index"])
		var temp := float(temps[index])
		if temp <= 1.0:
			temp = 0.0
		var colour := Gt7Theme.tyre_temp_color(temp, 90.0)
		var x := float(row["x"])
		var y := float(row["y"])
		Gt7Theme.image(self, Gt7Theme.tex("tyre-outline.png"),
				rect(x, y, 46.0, 94.0), colour)
		var wear_value := float(wear[index]) if wear.size() > index else 0.0
		if wear_value > 0.0:
			var fill_h := 94.0 * clampf(wear_value, 0.0, 1.0)
			draw_rect(rect(x, y + 94.0 - fill_h, 46.0, fill_h), Color(1, 1, 1, 0.35), true)
		Gt7Theme.text_in(self, font_regular, str(int(round(temp))),
				rect(x, y + 94.0, 46.0, 30.0), 24 * s, colour, HORIZONTAL_ALIGNMENT_CENTER)
		if brakes.size() > index:
			var brake_temp := float(brakes[index])
			var brake_colour := Color(1, 1, 1, 0.75).lerp(Color(1, 0.35, 0.1, 1),
					clampf((brake_temp - 150.0) / 500.0, 0.0, 1.0))
			Gt7Theme.text_in(self, font_regular, str(int(round(brake_temp))),
					rect(x, y + 120.0, 46.0, 26.0), 20 * s, brake_colour,
					HORIZONTAL_ALIGNMENT_CENTER)