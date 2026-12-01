extends "res://game/hud/styles/gt7/hud_module.gd"
## 顶部中央：当前圈速 / 上一圈结果（BEST、差距、FINAL LAP）。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const BOX_X := 142.0
const BOX_Y := 48.0
const BOX_W := 455.0
const BOX_H := 75.0


func _draw() -> void:
	if state == null:
		return
	var font_timing := Gt7Theme.font(Gt7Theme.TIMING)
	var font_outline := Gt7Theme.font(Gt7Theme.TIMING_OUTLINE)
	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)

	var showing_event := state.session_time < state.timing_event_until and not state.timing_event.is_empty()
	var time_value := float(state.timing_event.get("time", 0.0)) if showing_event else state.lap_time
	var text := RaceHudState.format_lap(time_value)

	# 主圈速框
	Gt7Theme.fill(self, rect(BOX_X, BOX_Y, BOX_W, BOX_H), Color(0, 0, 0, 0.3), 8.0 * s)
	var bounds := rect(BOX_X, BOX_Y, BOX_W, BOX_H)
	Gt7Theme.text_in(self, font_outline, text, Rect2(bounds.position + Vector2(2, 2) * s, bounds.size), 50 * s,
			Color(0, 0, 0, 0.6), HORIZONTAL_ALIGNMENT_CENTER)
	Gt7Theme.text_in(self, font_timing, text, bounds, 50 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_CENTER)

	if not showing_event:
		return

	var is_lap := String(state.timing_event.get("kind", "")) == "lap"
	var gap := float(state.timing_event.get("gap", NAN))
	var is_best := bool(state.timing_event.get("best", false))
	var is_fastest := is_best and not is_finite(gap)

	if state.is_final_lap():
		Gt7Theme.fill(self, rect(266, 0, 222, 44), Color(1, 0, 0, 0.8), 8.0 * s)
		Gt7Theme.text_in(self, font_regular, "FINAL  LAP", rect(266, 0, 222, 44), 30 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	if not is_lap:
		return

	if is_best:
		Gt7Theme.fill(self, rect(0, BOX_Y, 138, BOX_H),
				Gt7Theme.PURPLE if is_fastest else Gt7Theme.GREEN, 8.0 * s)
		Gt7Theme.text_in(self, font_regular, "BEST", rect(0, BOX_Y, 138, BOX_H), 36 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	if is_finite(gap):
		var block_color := Gt7Theme.PURPLE if is_best else Gt7Theme.RED
		Gt7Theme.fill(self, rect(BOX_X + BOX_W + 5.0, BOX_Y, 168, BOX_H), block_color, 8.0 * s)
		Gt7Theme.text_in(self, font_regular, Gt7Theme.gap_text(gap),
				rect(BOX_X + BOX_W + 5.0, BOX_Y, 168, BOX_H), 36 * s, Gt7Theme.WHITE,
				HORIZONTAL_ALIGNMENT_CENTER)