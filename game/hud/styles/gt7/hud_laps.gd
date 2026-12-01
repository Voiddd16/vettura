extends "res://game/hud/styles/gt7/hud_module.gd"
## 右侧：最近 10 圈的圈速列表（白底圈号 + 时间色带 + 圈速）。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const ROW_H := 68.0


func _draw() -> void:
	if state == null or state.lap_history.is_empty():
		return
	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)
	var y := 0.0
	for entry in state.lap_history:
		var lap_time := float(entry.get("time", -1.0))
		var gap := lap_time - state.best_lap if state.best_lap > 0.0 and lap_time > 0.0 else 0.0
		var color := Gt7Theme.lap_gradient_color(gap)

		Gt7Theme.fill(self, rect(0, y, 88, 65), Color(1, 1, 1, 0.9), 5.0 * s)
		Gt7Theme.text_in(self, font_regular, str(entry.get("n", "")), rect(0, y, 88, 65),
				34 * s, Gt7Theme.INK, HORIZONTAL_ALIGNMENT_CENTER)

		draw_rect(rect(93, y, 300, 65), Color(color, 0.55), true)

		var text := RaceHudState.format_lap(lap_time)
		var alpha := 1.0
		if lap_time <= 0.0:
			alpha = 0.4 + 0.6 * absf(sin(state.session_time * 4.0))
		Gt7Theme.text_at(self, font_regular, text, Vector2(115 * s, (y + 10.0) * s), 34 * s,
				Color(1, 1, 1, alpha))
		if not bool(entry.get("valid", true)):
			Gt7Theme.text_at(self, font_regular, "INV", Vector2(310 * s, (y + 16.0) * s), 24 * s,
					Color(1, 0.4, 0.4, 0.95))
		y += ROW_H