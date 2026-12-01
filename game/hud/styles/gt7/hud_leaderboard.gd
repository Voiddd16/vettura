extends "res://game/hud/styles/gt7/hud_module.gd"
## 左侧排行榜：名次、车名、与前车差距，底部最快圈。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const ROW_H := 76.0
const ROW_GAP := 4.0
const POS_W := 84.0
const NAME_W := 396.0
const GAP_X := 484.0
const GAP_W := 166.0


func _draw() -> void:
	if state == null or state.cars.is_empty():
		return
	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)
	var y := 0.0
	var shown := 0
	for i in state.cars.size():
		var car = state.cars[i]
		if i == 3 and state.cars.size() > 3:
			draw_rect(rect(0, y - 6.0, GAP_X, 2), Color(1, 1, 1, 0.6), true)
		var is_player: bool = car.is_player
		var text_color := Gt7Theme.INK if is_player else Gt7Theme.WHITE
		var box_color := Color(1, 1, 1, 0.6) if is_player else Color(0, 0, 0, 0.3)
		var pos_color := Color(1, 1, 1, 0.6) if is_player else Color(0, 0, 0, 0.6)

		draw_rect(rect(0, y, POS_W, ROW_H).grow(-2.0 * s), Color(1, 1, 1, 0.8), false, 4.0 * s)
		draw_rect(rect(0, y, POS_W, ROW_H), pos_color, true)
		Gt7Theme.text_in(self, font_regular, str(car.position), rect(0, y, POS_W, ROW_H),
				36 * s, text_color, HORIZONTAL_ALIGNMENT_CENTER)

		draw_rect(rect(POS_W + 4.0, y, NAME_W, ROW_H), box_color, true)
		var label: String = car.model if not car.model.is_empty() else car.name
		if not car.brand.is_empty() and not label.to_lower().begins_with(car.brand.to_lower()):
			label = "%s %s" % [car.brand, label]
		label = Gt7Theme.ellipsize(font_regular, label, 34 * s, (GAP_X - POS_W - 24.0) * s)
		Gt7Theme.text_in(self, font_regular, label,
				rect(POS_W + 22.0, y, NAME_W - 60.0, ROW_H), 34 * s, text_color)

		# 右侧差距：玩家显示与领先者差距（红底），其他人显示与前车差距。
		if i > 0:
			var gap: float = car.gap_ahead
			if car.is_player:
				gap = car.gap_leader
			if is_finite(gap):
				var gap_color := Color(1, 0, 0, 0.8) if car.is_player else Color(0, 0, 0, 0.45)
				draw_rect(rect(GAP_X, y, GAP_W, ROW_H), gap_color, true)
				Gt7Theme.text_in(self, font_regular, Gt7Theme.gap_text(gap),
						rect(GAP_X + 10.0, y, GAP_W - 20.0, ROW_H), 30 * s, Gt7Theme.WHITE,
						HORIZONTAL_ALIGNMENT_RIGHT)

		y += ROW_H + ROW_GAP
		shown += 1
		if shown >= 12:
			break

	# 最快圈行
	var fastest = null
	for car in state.cars:
		if car.best_lap > 0.0 and (fastest == null or car.best_lap < fastest.best_lap):
			fastest = car
	if fastest != null:
		y += 52.0
		draw_rect(rect(0, y, POS_W, ROW_H), Color(0, 0, 0, 0.4), true)
		Gt7Theme.text_in(self, font_regular, "FL", rect(0, y, POS_W, ROW_H), 34 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)
		draw_rect(rect(POS_W + 4.0, y, NAME_W, ROW_H), Color(0, 0, 0, 0.4), true)
		var fast_name := Gt7Theme.ellipsize(font_regular, fastest.name, 34 * s,
				(GAP_X - POS_W - 24.0) * s)
		Gt7Theme.text_in(self, font_regular, fast_name,
				rect(POS_W + 22.0, y, NAME_W - 60.0, ROW_H), 34 * s, Gt7Theme.WHITE)
		y += ROW_H
		draw_rect(rect(0, y, GAP_X, 66), Color(0, 0, 0, 0.45), true)
		Gt7Theme.text_in(self, font_regular, RaceHudState.format_lap(fastest.best_lap),
				rect(10, y, GAP_X - 30.0, 66), 34 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_RIGHT)