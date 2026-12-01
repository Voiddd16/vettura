extends "res://game/hud/styles/gt7/hud_module.gd"
## 左下角：本次会话累计时间。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

func _draw() -> void:
	if state == null:
		return
	var text := RaceHudState.format_clock(state.session_time)
	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.TIMING), text, rect(0, 10, 500, 60),
			42 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)