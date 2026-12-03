extends "res://game/hud/styles/telemetry/tm_module.gd"
## 左下：最近 5 秒的油门 / 刹车 / 转向轨迹，右侧是当前值的双柱。
##
## 轨迹的意义是「动作的形状」：刹车是斜坡还是一脚踩死、油门是渐进还是开关、
## 转向有没有多余修正，一眼就能看出来。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const WINDOW_S := 5.0
const TRACE := Rect2(10, 26, 292, 92)
const STEER := Rect2(10, 126, 292, 28)


func _paint() -> void:
	T.panel(self, Rect2(0, 0, 420, 164), T.LINE_BRIGHT)
	var mono := T.mono()
	var sans := T.sans()
	T.text_in(self, sans, "INPUT", Rect2(10, 6, 80, 14), 9.0, T.FAINT)
	T.text_in(self, mono, "%d S" % int(WINDOW_S), Rect2(320, 6, 90, 14), 9.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)

	T.well(self, TRACE)
	T.well(self, STEER)
	for step in [0.25, 0.5, 0.75]:
		var y: float = TRACE.position.y + TRACE.size.y * (1.0 - float(step))
		self.draw_line(Vector2(TRACE.position.x, y), Vector2(TRACE.end.x, y),
				Color(1, 1, 1, 0.05), 1.0)
	self.draw_line(Vector2(TRACE.position.x, TRACE.end.y),
			Vector2(TRACE.end.x, TRACE.end.y), Color(1, 1, 1, 0.12), 1.0)
	self.draw_line(Vector2(STEER.position.x, STEER.get_center().y),
			Vector2(STEER.end.x, STEER.get_center().y), Color(1, 1, 1, 0.18), 1.0)

	_draw_history()

	# 当前值：双柱
	var throttle := clampf(state.drive_input.x, 0.0, 1.0)
	var brake := clampf(state.drive_input.y, 0.0, 1.0)
	_gauge(320.0, "T", throttle, T.THROTTLE, mono, sans)
	_gauge(368.0, "B", brake, T.BRAKE, mono, sans)
	T.text_in(self, mono, "%d%%" % int(round(throttle * 100.0)), Rect2(314, 146, 44, 12), 8.0,
			T.DIM, HORIZONTAL_ALIGNMENT_CENTER)
	T.text_in(self, mono, "%d%%" % int(round(brake * 100.0)), Rect2(362, 146, 44, 12), 8.0,
			T.DIM, HORIZONTAL_ALIGNMENT_CENTER)


func _draw_history() -> void:
	var now := state.session_time
	var throttle := PackedVector2Array()
	var brake_points := PackedVector2Array()
	var steer_points := PackedVector2Array()
	var steer_centre := STEER.get_center().y
	var steer_half := STEER.size.y * 0.5 - 2.0
	for sample in state.input_history:
		var age := now - float(sample["t"])
		if age < 0.0 or age > WINDOW_S:
			continue
		var x := TRACE.end.x - TRACE.size.x * age / WINDOW_S
		throttle.append(Vector2(x, TRACE.end.y - TRACE.size.y * float(sample["throttle"])))
		brake_points.append(Vector2(x, TRACE.end.y - TRACE.size.y * float(sample["brake"])))
		steer_points.append(Vector2(x, steer_centre - steer_half * float(sample["steer"])))
	if throttle.size() >= 2:
		self.draw_polyline(throttle, T.THROTTLE, 1.8, true)
	if brake_points.size() >= 2:
		self.draw_polyline(brake_points, T.BRAKE, 1.8, true)
	if steer_points.size() >= 2:
		self.draw_polyline(steer_points, T.STEER, 1.4, true)


func _gauge(x: float, label: String, value: float, colour: Color, mono: Font, sans: Font) -> void:
	T.text_in(self, sans, label, Rect2(x, 30, 44, 12), 9.0, T.FAINT, HORIZONTAL_ALIGNMENT_CENTER)
	var track := Rect2(x + 13, 46, 18, 92)
	self.draw_rect(track, Color(1, 1, 1, 0.07), true)
	var height := track.size.y * clampf(value, 0.0, 1.0)
	if height > 0.0:
		self.draw_rect(Rect2(track.position.x, track.end.y - height, track.size.x, height),
				colour, true)
