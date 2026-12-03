extends "res://game/hud/styles/telemetry/tm_module.gd"
## 左上：圈数、当前圈计时、上一圈 / 最快圈 / 理论最快圈。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	T.panel(self, Rect2(0, 0, 336, 76), T.CYAN)
	var mono := T.mono()
	var sans := T.sans()

	var lap_label := "LAP %d" % state.current_lap_number()
	if state.total_laps > 0:
		lap_label = "LAP %d/%d" % [state.current_lap_number(), state.total_laps]
	var tag := state.session_label()
	if not tag.is_empty():
		lap_label = "%s  %s" % [tag, lap_label]
	T.text_in(self, sans, lap_label, Rect2(12, 6, 232, 16), 10.0, T.DIM)
	# 计时会话看剩余时间，圈赛看已用时。
	var clock := state.session_countdown()
	if clock.is_empty():
		clock = T.clock(state.session_time)
	T.text_in(self, mono, clock, Rect2(196, 6, 128, 16), 11.0,
			T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)

	T.text_in(self, mono, T.lap(state.lap_time, "0:00.000"), Rect2(12, 21, 220, 36), 29.0, T.TEXT)

	var best := state.best_lap
	var columns := [
		{"label": "LAST", "value": T.lap(state.last_lap), "color": T.TEXT},
		{"label": "BEST", "value": T.lap(best), "color": T.BEST if best > 0.0 else T.DIM},
	]
	for index in columns.size():
		var column: Dictionary = columns[index]
		var x := 12.0 + 158.0 * float(index)
		T.text_in(self, sans, String(column["label"]), Rect2(x, 58, 32, 12), 8.0, T.FAINT)
		T.text_in(self, mono, String(column["value"]), Rect2(x + 34, 56, 118, 16), 12.0,
				column["color"], HORIZONTAL_ALIGNMENT_RIGHT)
