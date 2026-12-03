extends "res://game/hud/styles/telemetry/tm_module.gd"
## 转播风格的下三分之一：名次、车手代号、车型、圈数、上一圈/最快圈、胎耗、燃油。
##
## 只在 broadcast 风格使用；它替代了遥测风格左下角的输入轨迹，给画面留出
## 电视转播的字幕区。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.player == null:
		return
	var car = state.player
	var race: Dictionary = state.race
	var player: Dictionary = race.get("player", {}) if not race.is_empty() else {}
	var position := int(player.get("position", car.position))
	var laps := int(player.get("laps", state.lap_count))
	var total := int(race.get("total_laps", state.total_laps)) if not race.is_empty() else state.total_laps

	T.panel(self, Rect2(0, 0, 700, 120), T.CYAN, 0.94)
	var mono := T.mono()
	var sans := T.sans()

	# 名次块
	self.draw_rect(Rect2(0, 0, 104, 120), Color(0.30, 0.88, 1.0, 0.18), true)
	self.draw_rect(Rect2(104, 0, 2, 120), T.CYAN, true)
	T.text_in(self, sans, "POS", Rect2(12, 8, 80, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "P%d" % position, Rect2(6, 24, 92, 70), 54.0, T.CYAN,
			HORIZONTAL_ALIGNMENT_CENTER)
	T.text_in(self, sans, "LAP %d/%d" % [mini(laps + 1, maxi(1, total)), total]
			if total > 0 else "LAP %d" % (laps + 1),
			Rect2(8, 100, 90, 12), 7.5, T.FAINT, HORIZONTAL_ALIGNMENT_CENTER)

	T.text_in(self, mono, String(car.code), Rect2(120, 10, 60, 18), 14.0, T.CYAN)
	T.text_in(self, sans, car.model, Rect2(180, 10, 330, 18), 12.0, T.TEXT)
	T.text_in(self, mono, "LAST %s" % T.lap(state.last_lap), Rect2(120, 34, 170, 18), 10.0, T.DIM)
	T.text_in(self, mono, "BEST %s" % T.lap(state.best_lap), Rect2(300, 34, 170, 18), 10.0,
			T.BEST)
	var gap := float(car.gap_ahead) if car.position > 1 else NAN
	T.text_in(self, mono, "INT %s" % (T.gap(gap) if is_finite(gap) else "LEADER"),
			Rect2(480, 10, 200, 18), 10.0, T.DIM, HORIZONTAL_ALIGNMENT_RIGHT)

	# 胎耗 / 燃油
	var wear: Array = car.telemetry.get("tyre_wear", [])
	var worst := 0.0
	for value in wear:
		worst = maxf(worst, float(value))
	T.text_in(self, sans, "TYRES", Rect2(120, 66, 50, 12), 8.0, T.FAINT)
	T.bar(self, Rect2(172, 69, 180, 6), 1.0 - worst, T.wear_color(1.0 - worst))
	T.text_in(self, mono, "%d%%" % int(round((1.0 - worst) * 100.0)), Rect2(358, 64, 40, 14),
			8.5, T.DIM)
	var fuel := float(car.telemetry.get("fuel_kg", 0.0))
	T.text_in(self, sans, "FUEL", Rect2(420, 66, 50, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%.1f KG" % fuel, Rect2(500, 64, 180, 14), 9.0, T.DIM,
			HORIZONTAL_ALIGNMENT_RIGHT)

	var status := String(race.get("phase", "")) if not race.is_empty() else ""
	if not status.is_empty():
		T.text_in(self, mono, status, Rect2(120, 92, 560, 16), 9.0,
				T.CAUTION if status.contains("YELLOW") or status.contains("VSC") else T.FAINT,
				HORIZONTAL_ALIGNMENT_RIGHT)
