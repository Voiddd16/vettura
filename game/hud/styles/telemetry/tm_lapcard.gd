extends "res://game/hud/styles/telemetry/tm_module.gd"
## 右下：完成一圈后的摘要卡（5 秒）。圈速、与旧最佳的差、三段分段、是否有效。
##
## 只在真的跨线后出现一次；平时完全不画，避免长期占着屏幕。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.timing_event.is_empty():
		return
	var left := state.timing_event_until - state.session_time
	if left <= 0.0:
		return
	if String(state.timing_event.get("kind", "")) != "lap":
		return
	var alpha := clampf(left / 0.6, 0.0, 1.0)

	var best := bool(state.timing_event.get("best", false))
	var valid := bool(state.timing_event.get("valid", true))
	var accent := T.BEST if best else (T.LINE_BRIGHT if valid else T.LOSS)
	T.panel(self, Rect2(0, 0, 336, 202), accent, alpha)
	var mono := T.mono()
	var sans := T.sans()

	var lap_number := int(state.timing_event.get("n", state.lap_count))
	T.text_in(self, sans, "LAP %d" % lap_number, Rect2(12, 8, 120, 14), 9.0, T.FAINT)
	if best:
		T.text_in(self, sans, "PERSONAL BEST", Rect2(180, 8, 144, 14), 9.0, T.BEST,
				HORIZONTAL_ALIGNMENT_RIGHT)
	elif not valid:
		T.text_in(self, sans, "INVALID", Rect2(180, 8, 144, 14), 9.0, T.LOSS,
				HORIZONTAL_ALIGNMENT_RIGHT)

	var time := float(state.timing_event.get("time", 0.0))
	T.text_in(self, mono, T.lap(time), Rect2(12, 24, 312, 44), 34.0,
			T.BEST if best else T.TEXT, HORIZONTAL_ALIGNMENT_RIGHT)

	var difference := float(state.timing_event.get("gap", NAN))
	if is_finite(difference):
		var colour := T.DIM
		if difference < -0.0005:
			colour = T.GAIN
		elif difference > 0.0005:
			colour = T.LOSS
		T.text_in(self, sans, "DELTA", Rect2(12, 72, 60, 14), 8.0, T.FAINT)
		T.text_in(self, mono, T.delta(difference), Rect2(180, 70, 144, 16), 13.0, colour,
				HORIZONTAL_ALIGNMENT_RIGHT)

	var sectors: Array = state.timing_event.get("sectors", [])
	for index in mini(3, sectors.size()):
		var x := 12.0 + float(index) * 106.0
		var value := float(sectors[index])
		T.text_in(self, sans, "S%d" % (index + 1), Rect2(x, 96, 20, 12), 8.0, T.FAINT)
		T.text_in(self, mono, T.sector(value), Rect2(x + 18, 94, 84, 14), 10.0, T.DIM,
				HORIZONTAL_ALIGNMENT_RIGHT)

	T.text_in(self, sans, "BEST", Rect2(12, 126, 50, 14), 8.0, T.FAINT)
	T.text_in(self, mono, T.lap(state.best_lap), Rect2(180, 124, 144, 16), 11.0, T.BEST,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "OPT", Rect2(12, 148, 50, 14), 8.0, T.FAINT)
	T.text_in(self, mono, T.lap(state.optimal_lap()), Rect2(180, 146, 144, 16), 11.0, T.CYAN,
			HORIZONTAL_ALIGNMENT_RIGHT)

