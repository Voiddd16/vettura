extends "res://game/hud/styles/telemetry/tm_module.gd"
## 左侧计时塔：名次、车名、与前车差距、最快圈；轮胎剩余量是行首的一条色条。
## 车辆多于六台时显示领先者 + 玩家附近的一窗，保证玩家的位置永远可见。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const ROWS := 6
const ROW_H := 38.0


func _paint() -> void:
	if state.cars.is_empty():
		return
	var rows := _window()
	T.panel(self, Rect2(0, 0, 336, 26.0 + float(rows.size()) * ROW_H), T.LINE_BRIGHT)
	var mono := T.mono()
	var sans := T.sans()

	T.text_in(self, sans, "POS", Rect2(12, 6, 40, 14), 8.0, T.FAINT)
	T.text_in(self, sans, "DRV", Rect2(44, 6, 36, 14), 8.0, T.FAINT)
	T.text_in(self, sans, "CAR", Rect2(84, 6, 60, 14), 8.0, T.FAINT)
	T.text_in(self, sans, "INT", Rect2(236, 6, 34, 14), 8.0, T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "BEST", Rect2(276, 6, 52, 14), 8.0, T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)

	for index in rows.size():
		var car = rows[index]
		var y := 22.0 + float(index) * ROW_H
		if car.is_player:
			self.draw_rect(Rect2(0, y, 336, ROW_H), Color(0.30, 0.88, 1.0, 0.13), true)
			self.draw_rect(Rect2(0, y, 2.0, ROW_H), T.CYAN, true)

		# 行首：平均胎耗的剩余量。
		var wear: Array = car.telemetry.get("tyre_wear", [])
		var used := 0.0
		for value in wear:
			used = maxf(used, float(value))
		if wear.size() >= 4:
			self.draw_rect(Rect2(5, y + 10, 3, ROW_H - 20), T.wear_color(1.0 - used), true)

		T.text_in(self, mono, str(car.position), Rect2(12, y, 28, ROW_H), 15.0,
				T.CYAN if car.is_player else T.TEXT, HORIZONTAL_ALIGNMENT_CENTER)
		var label: String = car.model if not car.model.is_empty() else car.name
		if label.is_empty():
			label = "CAR"
		label = _short_model(label.to_upper(), String(car.code))
		T.text_in(self, mono, String(car.code), Rect2(44, y, 36, ROW_H), 9.5,
				T.CYAN if car.is_player else T.TEXT)
		label = _ellipsize(mono, label, 10.5, 112.0)
		T.text_in(self, mono, label, Rect2(82, y, 114, ROW_H), 10.5,
				T.TEXT if car.is_player else T.DIM)

		var gap_text := "LEADER"
		if car.position > 1 and is_finite(car.gap_ahead):
			gap_text = T.gap(car.gap_ahead)
		T.text_in(self, mono, gap_text, Rect2(196, y, 68, ROW_H), 11.5,
				T.CAUTION if car.is_player else T.DIM, HORIZONTAL_ALIGNMENT_RIGHT)
		T.text_in(self, mono, T.lap(car.best_lap, "--.---"), Rect2(270, y, 58, ROW_H), 10.5,
				T.BEST if car.best_lap > 0.0 else T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)


## 车少时显示全部；车多时留领先者 + 玩家附近的五行。
func _window() -> Array:
	if state.cars.size() <= ROWS:
		return state.cars
	var me := 0
	for index in state.cars.size():
		if state.cars[index].is_player:
			me = index
			break
	var span := ROWS - 1
	var start := clampi(me - int(floor(float(span - 1) * 0.5)), 1, state.cars.size() - span)
	var rows: Array = [state.cars[0]]
	for index in range(start, start + span):
		rows.append(state.cars[index])
	return rows


## 车型名里已经带了品牌（"PORSCHE 992 GT3 R"），代号列会重复；把第一段品牌
## 去掉，保留车型本身。
func _short_model(label: String, code: String) -> String:
	var text := label.strip_edges()
	var space := text.find(" ")
	if space > 2 and code.length() >= 2:
		var first := text.substr(0, space)
		if first.begins_with(code.substr(0, 2)):
			return text.substr(space + 1).strip_edges()
	return text


func _ellipsize(font: Font, txt: String, size: float, max_width: float) -> String:
	if T.text_width(font, txt, size) <= max_width:
		return txt
	var cut := txt
	while cut.length() > 1 and T.text_width(font, cut + "…", size) > max_width:
		cut = cut.substr(0, cut.length() - 1)
	return cut.strip_edges() + "…"
