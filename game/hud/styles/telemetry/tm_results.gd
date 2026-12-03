extends "res://game/hud/styles/telemetry/tm_module.gd"
## 完赛后的成绩单：名次、车手代号、圈数/总时间、最快圈、判罚。
##
## 只在格子旗后出现；玩家按 R 重置（drive.gd）重新开始一场。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.race.is_empty():
		return
	var race: Dictionary = state.race
	var player: Dictionary = race.get("player", {})
	var phase := String(race.get("phase", ""))
	var show := bool(player.get("finished", false)) or bool(race.get("checkered", false)) \
			or phase.contains("CHEQUERED") or phase.contains("FINISHED")
	if not show:
		return

	var standings: Array = race.get("standings", [])
	var rows := mini(10, standings.size())
	var height := 78.0 + float(maxi(1, rows)) * 32.0
	T.panel(self, Rect2(0, 0, 640, height), T.BEST)
	var mono := T.mono()
	var sans := T.sans()
	T.text_in(self, sans, "CLASSIFICATION", Rect2(18, 10, 260, 18), 13.0, T.TEXT)
	T.text_in(self, sans, "RACE COMPLETE", Rect2(400, 10, 222, 18), 10.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "POS", Rect2(18, 36, 40, 12), 8.0, T.FAINT)
	T.text_in(self, sans, "DRIVER", Rect2(70, 36, 120, 12), 8.0, T.FAINT)
	T.text_in(self, sans, "TIME / LAPS", Rect2(300, 36, 120, 12), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "BEST", Rect2(430, 36, 100, 12), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "PEN", Rect2(536, 36, 86, 12), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)

	var by_index: Dictionary = {}
	for car in state.cars:
		by_index[car.index] = car
	for index in rows:
		var row: Dictionary = standings[index]
		var car_index := int(row.get("car", -1))
		var car = by_index.get(car_index)
		var y := 54.0 + float(index) * 32.0
		var is_player: bool = car != null and car.is_player
		if is_player:
			self.draw_rect(Rect2(8, y - 3, 624, 30), Color(0.30, 0.88, 1.0, 0.14), true)
		var colour := T.CYAN if is_player else T.TEXT
		if bool(row.get("retired", false)):
			colour = T.FAINT
		T.text_in(self, mono, str(int(row.get("position", index + 1))), Rect2(18, y, 36, 26),
				13.0, colour, HORIZONTAL_ALIGNMENT_CENTER)
		var code := String(car.code) if car != null else "CAR"
		T.text_in(self, mono, code, Rect2(70, y, 60, 26), 11.0, colour)
		var model := String(car.model) if car != null else ""
		T.text_in(self, sans, model, Rect2(130, y, 150, 26), 8.5, T.DIM)
		var time_text := "—"
		var finish := float(row.get("finish_time_s", 0.0))
		if finish > 0.0:
			time_text = T.lap(finish)
		elif bool(row.get("retired", false)):
			time_text = "DNF"
		else:
			time_text = "%d LAPS" % int(row.get("laps", 0))
		T.text_in(self, mono, time_text, Rect2(280, y, 140, 26), 10.0, colour,
				HORIZONTAL_ALIGNMENT_RIGHT)
		T.text_in(self, mono, T.lap(float(row.get("best_lap_s", 0.0))),
				Rect2(426, y, 104, 26), 9.0, T.BEST if float(row.get("best_lap_s", 0.0)) > 0.0
						else T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)
		var penalty := float(row.get("penalty_s", 0.0))
		T.text_in(self, mono, "+%.1fS" % penalty if penalty > 0.01 else "—",
				Rect2(536, y, 86, 26), 9.0, T.LOSS if penalty > 0.01 else T.FAINT,
				HORIZONTAL_ALIGNMENT_RIGHT)

	T.text_in(self, mono, "R · RESTART", Rect2(18, height - 24.0, 604, 20), 9.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)
