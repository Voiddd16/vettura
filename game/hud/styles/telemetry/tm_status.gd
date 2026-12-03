extends "res://game/hud/styles/telemetry/tm_module.gd"
## 右中：车辆状态面板 —— 燃油、ERS、胎耗、刹车、水温油温、天气与当前路面。
##
## 不做 pit 策略：这一版引擎没有进站流程，写「建议进站」只会是假数据。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

var _surface := ""
var _surface_clock := 0.0


func _process(delta: float) -> void:
	super(delta)
	_surface_clock -= delta
	if _surface_clock > 0.0 or state == null or state.player == null:
		return
	_surface_clock = 0.25
	if state.world != null and state.world.has_method("surface_kind_at"):
		var position: Vector3 = state.player.node.global_position \
				if state.player.node != null else Vector3.ZERO
		_surface = String(state.world.call("surface_kind_at", position.x, position.z))


func _paint() -> void:
	if state.player == null:
		return
	T.panel(self, Rect2(0, 0, 336, 268), T.LINE_BRIGHT)
	var mono := T.mono()
	var sans := T.sans()
	var telemetry: Dictionary = state.player.telemetry

	T.text_in(self, sans, "CAR STATUS", Rect2(10, 6, 120, 14), 9.0, T.FAINT)

	var fuel := float(telemetry.get("fuel_kg", 0.0))
	var fraction := float(telemetry.get("fuel_fraction", 0.0))
	var fuel_detail := "NO FUEL DATA"
	if state.fuel_per_lap > 0.01:
		fuel_detail = "%.1f LAPS LEFT" % (fuel / state.fuel_per_lap)
	elif fuel > 0.0:
		fuel_detail = "MEASURING"
	_row(0, "FUEL", "%.1f KG" % fuel, T.CYAN, fuel_detail, clampf(fraction, 0.0, 1.0))

	var soc := float(telemetry.get("ers_soc", 0.0))
	var ers_available := soc > 0.0 or float(telemetry.get("ers_deploy_j", 0.0)) > 0.0
	_row(1, "ERS", "%d%%" % int(round(soc * 100.0)) if ers_available else "—",
			T.GAIN, "" if ers_available else "NOT FITTED", soc if ers_available else 0.0)

	var wear: Array = telemetry.get("tyre_wear", [])
	var worst := 0.0
	for value in wear:
		worst = maxf(worst, float(value))
	var remaining := clampf(1.0 - worst, 0.0, 1.0)
	_row(2, "TYRES", "%d%%" % int(round(remaining * 100.0)),
			T.wear_color(remaining), "TREAD LEFT", remaining)

	var brakes: Array = telemetry.get("brake_temp", [])
	var hottest := 0.0
	for value in brakes:
		hottest = maxf(hottest, float(value))
	_row(3, "BRAKES", "%d C" % int(round(hottest)),
			T.brake_color(hottest), "", clampf(hottest / 1000.0, 0.0, 1.0))

	var water := float(telemetry.get("coolant_c", 0.0))
	var oil := float(telemetry.get("oil_c", 0.0))
	_row(4, "ENGINE", "%d / %d C" % [int(round(water)), int(round(oil))],
			T.CAUTION if water > 110.0 else T.CYAN, "WATER / OIL",
			clampf(water / 130.0, 0.0, 1.0))

	var wetness := float(state.weather.get("wetness", 0.0))
	var track_c := float(state.weather.get("track_c", 0.0))
	var word := "DRY"
	if wetness >= 0.55:
		word = "FLOODED"
	elif wetness >= 0.15:
		word = "WET"
	elif wetness >= 0.03:
		word = "DAMP"
	_row(5, "WEATHER", "%s  %d C" % [word, int(round(track_c))],
			T.STEER if wetness < 0.03 else T.CAUTION, "TRACK TEMP",
			clampf(wetness, 0.0, 1.0))

	var surface := _surface.to_upper() if not _surface.is_empty() else "—"
	_row(6, "SURFACE", surface, T.DIM, "", 0.0)


func _row(
	index: int,
	label: String,
	value: String,
	colour: Color,
	detail: String,
	bar_fraction: float
) -> void:
	var y := 28.0 + float(index) * 34.0
	var mono := T.mono()
	var sans := T.sans()
	T.text_in(self, sans, label, Rect2(10, y, 80, 14), 8.0, T.FAINT)
	T.text_in(self, mono, value, Rect2(150, y - 2, 176, 16), 12.0, colour,
			HORIZONTAL_ALIGNMENT_RIGHT)
	var bar_width := 316.0
	if not detail.is_empty():
		bar_width = 180.0
		T.text_in(self, sans, detail, Rect2(196, y + 13, 130, 10), 7.0, T.FAINT,
				HORIZONTAL_ALIGNMENT_RIGHT)
	if bar_fraction > 0.001:
		T.bar(self, Rect2(10, y + 16, bar_width, 4), bar_fraction, colour)
	else:
		self.draw_rect(Rect2(10, y + 17, bar_width, 1), T.LINE, true)
