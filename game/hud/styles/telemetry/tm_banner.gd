extends "res://game/hud/styles/telemetry/tm_module.gd"
## 顶部中央：赛会/车辆消息条。
##
## 优先级：红旗 > VSC > 黄旗 > 蓝旗 > 格子旗 > 赛会事件 > 车辆状态（低油量/
## 胎耗/刹车温度）。赛会没有新消息时保留阶段提示，不会一闪就消失。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	var text := ""
	var colour := T.CAUTION
	var label := "RACE CONTROL"

	var race: Dictionary = state.race
	if not race.is_empty() and bool(race.get("active", false)):
		var phase := String(race.get("phase", "GREEN"))
		var player: Dictionary = race.get("player", {})
		var sectors: PackedInt32Array = race.get("sectors", PackedInt32Array())
		if phase.begins_with("RED"):
			text = "RED FLAG · RACE STOPPED"
			colour = T.LOSS
		elif phase.contains("VSC"):
			text = "VSC · 90 KM/H · NO OVERTAKING"
			colour = T.CAUTION
		elif phase.contains("YELLOW"):
			var sector := 0
			for index in sectors.size():
				if int(sectors[index]) != 0:
					sector = index
					break
			var double := sectors.size() > sector and int(sectors[sector]) == 2
			text = "%s · SECTOR %d" % ["DOUBLE YELLOW" if double else "YELLOW", sector + 1]
			colour = T.CAUTION
		elif bool(player.get("blue", false)):
			text = "BLUE FLAG · LET THE LAPPER BY"
			colour = T.STEER
		elif bool(player.get("finished", false)) or bool(race.get("checkered", false)):
			text = "CHEQUERED FLAG"
			colour = T.BEST
		elif not String(race.get("message", "")).is_empty():
			text = String(race.get("message", ""))
			var tone := String(race.get("tone", "info"))
			colour = T.LOSS if tone == "bad" else (T.CAUTION if tone == "warn"
					else (T.GAIN if tone == "gain" else T.CYAN))
			label = "RACE CONTROL"
	if text.is_empty() and not state.message.is_empty() and state.session_time < state.message_until:
		text = state.message
		colour = T.CAUTION if state.message_tone == "warn" else T.CYAN
		label = "CAR STATUS"
	if text.is_empty():
		return

	T.panel(self, Rect2(0, 0, 720, 40), colour, 0.94)
	self.draw_rect(Rect2(0, 0, 4, 40), colour, true)
	T.text_in(self, T.sans(), label, Rect2(14, 0, 130, 40), 9.0, T.FAINT)
	T.text_in(self, T.mono(), text, Rect2(140, 0, 566, 40), 13.5, colour,
			HORIZONTAL_ALIGNMENT_RIGHT)
