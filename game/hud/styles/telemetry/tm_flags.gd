extends "res://game/hud/styles/telemetry/tm_module.gd"
## 顶部旗帜条：三个分段的颜色、VSC、蓝旗、判罚和名次。
##
## 只在赛会激活时出现；没有比赛时整条不画，避免自由驾驶时挂着一排绿灯。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.race.is_empty() or not bool(state.race.get("active", false)):
		return
	var mono := T.mono()
	var sans := T.sans()
	var phase := String(state.race.get("phase", "GREEN"))
	var player: Dictionary = state.race.get("player", {})
	var sectors: PackedInt32Array = state.race.get("sectors", PackedInt32Array())

	T.panel(self, Rect2(0, 0, 720, 28), T.LINE_BRIGHT, 0.92)

	# 赛道的计时分段可能不止 3 个（Daytona 有 8 个）；全部画出来，宽度自适应。
	var count := mini(8, sectors.size())
	var cell_width := minf(44.0, 150.0 / float(maxi(1, count)))
	for index in count:
		var cell := Rect2(8.0 + float(index) * (cell_width + 4.0), 5.0, cell_width, 18.0)
		var flag := int(sectors[index])
		var colour := T.GAIN if flag == 0 else (T.CAUTION if flag == 1 else T.LOSS)
		self.draw_rect(cell, Color(colour.r, colour.g, colour.b, 0.16), true)
		self.draw_rect(cell, colour, false, 1.0)
		T.text_in(self, mono, "S%d" % (index + 1), cell, 8.0 if count > 4 else 9.0, colour,
				HORIZONTAL_ALIGNMENT_CENTER)
	var cursor := 8.0 + float(count) * (cell_width + 4.0) + 6.0

	# VSC：闪烁的限速牌。
	if phase.contains("VSC"):
		var flash := fmod(state.session_time, 0.6) > 0.15
		var colour := T.CAUTION if flash else T.CAUTION.darkened(0.45)
		self.draw_rect(Rect2(cursor, 5, 118, 18), Color(colour.r, colour.g, colour.b, 0.18), true)
		T.text_in(self, mono, "VSC  90 KM/H", Rect2(cursor, 5, 118, 18), 8.5, colour,
				HORIZONTAL_ALIGNMENT_CENTER)
		cursor += 124.0
	if bool(player.get("blue", false)):
		var colour := T.STEER
		self.draw_rect(Rect2(cursor, 5, 74, 18), Color(colour.r, colour.g, colour.b, 0.18), true)
		T.text_in(self, mono, "BLUE", Rect2(cursor, 5, 74, 18), 9.0, colour,
				HORIZONTAL_ALIGNMENT_CENTER)
		cursor += 80.0

	var penalty := float(player.get("penalty_s", 0.0))
	if penalty > 0.01:
		T.text_in(self, mono, "PEN +%.1fS" % penalty, Rect2(378, 5, 110, 18), 9.0, T.LOSS)

	var position := int(player.get("position", 0))
	var laps := int(player.get("laps", 0))
	var total := int(state.race.get("total_laps", 0))
	var label := "P%d" % position if position > 0 else "—"
	if total > 0:
		label += "   LAP %d/%d" % [mini(laps + 1, total), total]
	T.text_in(self, mono, label, Rect2(500, 5, 212, 18), 9.5, T.TEXT,
			HORIZONTAL_ALIGNMENT_RIGHT)
