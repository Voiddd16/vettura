extends "res://game/hud/styles/telemetry/tm_module.gd"
## 左侧：赛会事件流；玩家在维修区时换成进站面板（限速/车位进度/服务计时）。
##
## 事件流保留最近 5 条：黄旗、VSC、判罚、碰撞、进站。所有文本来自 Rust 赛会，
## HUD 不改写判定。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const ROWS := 5


func _paint() -> void:
	if state.race.is_empty() or not bool(state.race.get("active", false)):
		return
	var player: Dictionary = state.race.get("player", {})
	var in_pit := bool(player.get("in_pit", false)) or bool(player.get("pit_requested", false))
	if in_pit:
		_draw_pit(player)
	else:
		_draw_feed()


func _draw_feed() -> void:
	var events: Array = state.race.get("events", [])
	var rows := mini(ROWS, events.size())
	T.panel(self, Rect2(0, 0, 336, 34.0 + float(maxi(1, rows)) * 35.0), T.LINE_BRIGHT)
	T.text_in(self, T.sans(), "RACE CONTROL", Rect2(10, 6, 150, 14), 9.0, T.FAINT)
	T.text_in(self, T.mono(), "LAST 5", Rect2(230, 6, 96, 14), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)

	if events.is_empty():
		T.text_in(self, T.mono(), "NO INCIDENTS", Rect2(10, 34, 316, 16), 10.0, T.FAINT)
		return
	var mono := T.mono()
	for index in mini(ROWS, events.size()):
		var event: Dictionary = events[index]
		var tone := String(event.get("tone", "info"))
		var colour := T.CYAN
		if tone == "warn":
			colour = T.CAUTION
		elif tone == "bad":
			colour = T.LOSS
		elif tone == "gain":
			colour = T.GAIN
		var y := 28.0 + float(index) * 35.0
		if index > 0:
			self.draw_rect(Rect2(10, y - 6, 316, 1), T.LINE, true)
		self.draw_rect(Rect2(12, y + 10, 3, 12), colour, true)
		var text := String(event.get("text", ""))
		T.text_in(self, mono, text, Rect2(22, y, 304, 32), 10.0, colour)


func _draw_pit(player: Dictionary) -> void:
	T.panel(self, Rect2(0, 0, 336, 210), T.BEST)
	T.text_in(self, T.sans(), "PIT LANE", Rect2(10, 6, 150, 14), 9.0, T.BEST)
	var telemetry: Dictionary = state.player.telemetry
	var speed := float(telemetry.get("speed_kmh", 0.0))
	var limit := 80.0
	var service := float(player.get("pit_service_progress", 0.0))
	var in_box := bool(player.get("pit_in_box", false))

	var mono := T.mono()
	var sans := T.sans()
	T.text_in(self, sans, "LIMIT", Rect2(10, 28, 60, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%d KM/H" % int(limit), Rect2(190, 26, 136, 16), 11.0, T.DIM,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "SPEED", Rect2(10, 48, 60, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%d" % int(round(speed)), Rect2(190, 46, 136, 16), 11.0,
			T.LOSS if speed > limit else T.GAIN, HORIZONTAL_ALIGNMENT_RIGHT)

	var progress := float(player.get("pit_progress", 0.0))
	T.text_in(self, sans, "BOX", Rect2(10, 70, 60, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%d%%" % int(round(progress * 100.0)), Rect2(190, 68, 136, 16), 10.0,
			T.DIM, HORIZONTAL_ALIGNMENT_RIGHT)
	T.bar(self, Rect2(10, 86, 316, 5), progress, T.BEST)

	if in_box:
		T.text_in(self, sans, "SERVICE", Rect2(10, 100, 70, 12), 8.0, T.FAINT)
		if service >= 1.0:
			T.text_in(self, mono, "COMPLETE", Rect2(160, 98, 166, 16), 11.0, T.GAIN,
					HORIZONTAL_ALIGNMENT_RIGHT)
		else:
			T.text_in(self, mono, "%d%%" % int(round(service * 100.0)), Rect2(160, 98, 166, 16),
					11.0, T.CAUTION, HORIZONTAL_ALIGNMENT_RIGHT)
			T.bar(self, Rect2(10, 116, 316, 5), service, T.CAUTION)
	else:
		T.text_in(self, mono, "STOP IN THE BOX", Rect2(10, 100, 316, 16), 10.0, T.DIM)

	var fuel := float(telemetry.get("fuel_kg", 0.0))
	var wear: Array = telemetry.get("tyre_wear", [])
	var worst := 0.0
	for value in wear:
		worst = maxf(worst, float(value))
	T.text_in(self, sans, "FUEL", Rect2(10, 136, 50, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%.1f KG" % fuel, Rect2(120, 134, 206, 14), 9.0, T.DIM,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "TYRES", Rect2(10, 156, 50, 12), 8.0, T.FAINT)
	T.text_in(self, mono, "%d%% USED" % int(round(worst * 100.0)), Rect2(120, 154, 206, 14),
			9.0, T.DIM, HORIZONTAL_ALIGNMENT_RIGHT)
	# 进站时仍保留两条赛会事件，避免看不到外面的黄旗/VSC。
	var events: Array = state.race.get("events", [])
	for index in mini(2, events.size()):
		var event: Dictionary = events[index]
		T.text_in(self, mono, String(event.get("text", "")), Rect2(10, 178 + float(index) * 14, 316, 14),
				8.0, T.FAINT)
