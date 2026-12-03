extends "res://game/hud/styles/telemetry/tm_module.gd"
## 右上：四个车轮的胎温 / 胎压 / 剩余胎面 / 刹车盘温度。
##
## 数据只有胎体与表面两个温度、一个胎压，没有三带胎面；这里就不画三条带，
## 而是把胎体（C）和表面（S）分开写，并给出相对最优胎压的差值。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const CORNERS := ["FL", "FR", "RL", "RR"]


func _paint() -> void:
	if state.player == null:
		return
	var telemetry: Dictionary = state.player.telemetry
	var temps: Array = telemetry.get("tyre_temp", [])
	if temps.size() < 4:
		return
	T.panel(self, Rect2(0, 0, 336, 196), T.LINE_BRIGHT)

	var surface: Array = telemetry.get("tyre_surface_temp", [])
	var core: Array = telemetry.get("tyre_core_temp", [])
	var pressure: Array = telemetry.get("tyre_pressure", [])
	var wear: Array = telemetry.get("tyre_wear", [])
	var brakes: Array = telemetry.get("brake_temp", [])
	var ideal_pressure := float(telemetry.get("tyre_ideal_pressure", 26.0))
	var optimal := float(telemetry.get("tyre_optimal_temp", 90.0))

	for index in 4:
		var column := index % 2
		var row := index / 2
		var card := Rect2(4.0 + float(column) * 166.0, 4.0 + float(row) * 94.0, 162.0, 90.0)
		_draw_corner(card, index, float(temps[index]),
				float(surface[index]) if surface.size() > index else 0.0,
				float(core[index]) if core.size() > index else 0.0,
				float(pressure[index]) if pressure.size() > index else 0.0,
				float(wear[index]) if wear.size() > index else 0.0,
				float(brakes[index]) if brakes.size() > index else 0.0,
				ideal_pressure, optimal)


func _draw_corner(
	card: Rect2,
	index: int,
	temp: float,
	surface: float,
	core: float,
	psi: float,
	used: float,
	brake: float,
	ideal_pressure: float,
	optimal: float
) -> void:
	T.well(self, card)
	var mono := T.mono()
	var sans := T.sans()
	var x := card.position.x
	var y := card.position.y

	T.text_in(self, sans, CORNERS[index], Rect2(x + 7, y + 3, 30, 14), 9.5, T.DIM)
	if brake > 1.0:
		T.text_in(self, mono, "B%d" % int(round(brake)), Rect2(x + 92, y + 3, 62, 14), 8.5,
				T.brake_color(brake), HORIZONTAL_ALIGNMENT_RIGHT)
		# 卡片右缘的刹车盘热条：颜色就是温度，长度固定，不和数据抢空间。
		self.draw_rect(Rect2(x + card.size.x - 3.0, y + 20, 2.5, 42), T.brake_color(brake), true)

	var colour := T.tyre_color(temp, optimal)
	T.text_in(self, mono, "%d°" % int(round(temp)), Rect2(x + 6, y + 15, 72, 30), 24.0, colour)
	# 只有胎核/胎体/表面三层真实温度，没有周向三带：大数字是胎体，下面一行
	# 写 C（胎核）与 S（表面），各自按温度上色。
	T.text_in(self, mono, "C %d" % int(round(core)) if core > 1.0 else "C —",
			Rect2(x + 7, y + 58, 42, 12), 8.0,
			T.tyre_color(core, optimal) if core > 1.0 else T.FAINT)
	if surface > 1.0:
		T.text_in(self, mono, "S %d" % int(round(surface)), Rect2(x + 50, y + 58, 44, 12), 8.0,
				T.tyre_color(surface, optimal))

	if psi > 0.5:
		var difference := psi - ideal_pressure
		var psi_colour := T.IDEAL
		if absf(difference) > 1.5:
			psi_colour = T.LOSS
		elif absf(difference) > 0.5:
			psi_colour = T.CAUTION
		T.text_in(self, mono, "%.1f PSI" % psi, Rect2(x + 7, y + 44, 78, 13), 8.5, T.DIM)
		var signed := "+%.1f" % difference
		if difference < -0.05:
			signed = "−%.1f" % absf(difference)
		elif absf(difference) <= 0.05:
			signed = "±0.0"
		T.text_in(self, mono, signed, Rect2(x + 88, y + 44, 66, 13), 8.5, psi_colour,
				HORIZONTAL_ALIGNMENT_RIGHT)

	var remaining := clampf(1.0 - used, 0.0, 1.0)
	T.bar(self, Rect2(x + 7, y + 74, 106, 6), remaining, T.wear_color(remaining))
	T.text_in(self, mono, "%d%%" % int(round(remaining * 100.0)), Rect2(x + 116, y + 70, 40, 14),
			9.0, T.DIM, HORIZONTAL_ALIGNMENT_RIGHT)
