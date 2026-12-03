extends "res://game/hud/styles/telemetry/tm_module.gd"
## 头对头（h2h）：前车 / 自己 / 后车三行，车距、上一圈、与自己的上一圈差。
##
## 适合单屏小 HUD：不画整张计时塔，只关心身边这一圈的战斗。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.player == null or state.cars.is_empty():
		return
	var index := -1
	for i in state.cars.size():
		if state.cars[i].is_player:
			index = i
			break
	if index < 0:
		return
	var rows: Array = []
	if index > 0:
		rows.append({"car": state.cars[index - 1], "gap": state.cars[index - 1].gap_ahead,
				"label": "AHEAD"})
	else:
		rows.append({"car": null, "gap": NAN, "label": "RACE LEADER"})
	rows.append({"car": state.player, "gap": 0.0, "label": "YOU"})
	if index + 1 < state.cars.size():
		rows.append({"car": state.cars[index + 1], "gap": -state.cars[index + 1].gap_ahead,
				"label": "BEHIND"})
	else:
		rows.append({"car": null, "gap": NAN, "label": "LAST PLACE"})

	T.panel(self, Rect2(0, 0, 380, 210), T.CYAN)
	T.text_in(self, T.sans(), "HEAD TO HEAD", Rect2(12, 6, 180, 14), 9.0, T.FAINT)
	T.text_in(self, T.mono(), "GAP", Rect2(250, 6, 50, 14), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, T.mono(), "LAST", Rect2(306, 6, 62, 14), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)

	var mono := T.mono()
	var sans := T.sans()
	var player_last := state.player.last_lap
	for row_index in rows.size():
		var row: Dictionary = rows[row_index]
		var car = row["car"]
		var y := 26.0 + float(row_index) * 58.0
		var is_player: bool = car == state.player
		if is_player:
			self.draw_rect(Rect2(0, y, 380, 56), Color(0.30, 0.88, 1.0, 0.14), true)
			self.draw_rect(Rect2(0, y, 3, 56), T.CYAN, true)
		if car == null:
			T.text_in(self, sans, String(row["label"]), Rect2(12, y, 340, 56), 10.0, T.FAINT)
			continue
		var colour := T.CYAN if is_player else T.TEXT
		T.text_in(self, mono, "P%d" % car.position, Rect2(10, y, 34, 52), 11.0, colour)
		T.text_in(self, mono, String(car.code), Rect2(48, y, 48, 52), 11.0, colour)
		var model := String(car.model)
		T.text_in(self, sans, model, Rect2(98, y, 140, 56), 8.5,
				T.TEXT if is_player else T.DIM)
		var gap := float(row["gap"])
		if is_player:
			T.text_in(self, mono, "—", Rect2(240, y, 60, 52), 11.0, T.DIM,
					HORIZONTAL_ALIGNMENT_RIGHT)
		elif is_finite(gap):
			T.text_in(self, mono, T.gap(gap), Rect2(236, y, 64, 52), 11.0,
					T.GAIN if gap < 0.0 else T.CAUTION, HORIZONTAL_ALIGNMENT_RIGHT)
		T.text_in(self, mono, T.lap(car.last_lap), Rect2(300, y, 68, 52), 9.0, T.DIM,
				HORIZONTAL_ALIGNMENT_RIGHT)
		if is_player:
			continue
		if player_last > 0.0 and car.last_lap > 0.0:
			var delta: float = car.last_lap - player_last
			T.text_in(self, mono, T.delta(delta), Rect2(10, y + 34, 120, 14), 8.0,
					T.LOSS if delta > 0.0 else T.GAIN)
