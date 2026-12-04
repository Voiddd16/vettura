extends "res://game/hud/styles/gt7/hud_module.gd"
## 顶部中央：当前圈速 / 上一圈结果（BEST、差距、FINAL LAP）。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const BOX_X := 142.0
const BOX_Y := 48.0
const BOX_W := 455.0
const BOX_H := 75.0


func _draw() -> void:
	if state == null:
		return
	var font_timing := Gt7Theme.font(Gt7Theme.TIMING)
	var font_outline := Gt7Theme.font(Gt7Theme.TIMING_OUTLINE)
	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)

	var showing_event := state.session_time < state.timing_event_until and not state.timing_event.is_empty()
	var time_value := float(state.timing_event.get("time", 0.0)) if showing_event else state.lap_time
	var text := RaceHudState.format_lap(time_value)

	# 主圈速框
	Gt7Theme.fill(self, rect(BOX_X, BOX_Y, BOX_W, BOX_H), Color(0, 0, 0, 0.3), 8.0 * s)
	var bounds := rect(BOX_X, BOX_Y, BOX_W, BOX_H)
	Gt7Theme.text_in(self, font_outline, text, Rect2(bounds.position + Vector2(2, 2) * s, bounds.size), 50 * s,
			Color(0, 0, 0, 0.6), HORIZONTAL_ALIGNMENT_CENTER)
	Gt7Theme.text_in(self, font_timing, text, bounds, 50 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_CENTER)
	_draw_race(font_regular)

	if not showing_event:
		return

	var is_lap := String(state.timing_event.get("kind", "")) == "lap"
	var gap := float(state.timing_event.get("gap", NAN))
	var is_best := bool(state.timing_event.get("best", false))
	var is_fastest := is_best and not is_finite(gap)

	if state.is_final_lap():
		Gt7Theme.fill(self, rect(266, 0, 222, 44), Color(1, 0, 0, 0.8), 8.0 * s)
		Gt7Theme.text_in(self, font_regular, "FINAL  LAP", rect(266, 0, 222, 44), 30 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	if not is_lap:
		return

	if is_best:
		Gt7Theme.fill(self, rect(0, BOX_Y, 138, BOX_H),
				Gt7Theme.PURPLE if is_fastest else Gt7Theme.GREEN, 8.0 * s)
		Gt7Theme.text_in(self, font_regular, "BEST", rect(0, BOX_Y, 138, BOX_H), 36 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	if is_finite(gap):
		var block_color := Gt7Theme.PURPLE if is_best else Gt7Theme.RED
		Gt7Theme.fill(self, rect(BOX_X + BOX_W + 5.0, BOX_Y, 168, BOX_H), block_color, 8.0 * s)
		Gt7Theme.text_in(self, font_regular, Gt7Theme.gap_text(gap),
				rect(BOX_X + BOX_W + 5.0, BOX_Y, 168, BOX_H), 36 * s, Gt7Theme.WHITE,
				HORIZONTAL_ALIGNMENT_CENTER)

## 赛会条：分段旗帜、VSC、蓝旗、判罚、名次/圈数。GT7 风格只做一条紧凑的
## 信息带，赛会判定仍来自 Rust 的 `RaceControl`。
func _draw_race(font: Font) -> void:
	var race: Dictionary = state.race
	if race.is_empty() or not bool(race.get("active", false)):
		return
	var y := 250.0
	var sectors: PackedInt32Array = race.get("sectors", PackedInt32Array())
	var count := mini(8, sectors.size())
	var cell := minf(44.0, 300.0 / float(maxi(1, count)) - 4.0)
	for index in count:
		var x := 142.0 + float(index) * (cell + 4.0)
		var flag := int(sectors[index])
		var colour := Color(0.1, 0.55, 0.15, 0.85) if flag == 0 else (
				Color(0.95, 0.7, 0.1, 0.9) if flag == 1 else Color(0.9, 0.15, 0.1, 0.9))
		Gt7Theme.fill(self, rect(x, y, cell, 40), colour, 6.0 * s)
		Gt7Theme.text_in(self, font, str(index + 1), rect(x, y, cell, 40), 30 * s,
				Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	var text_x := 142.0 + float(count) * (cell + 4.0) + 8.0
	var text := ""
	var colour := Color(1, 1, 1, 0.9)
	var player: Dictionary = race.get("player", {})
	var phase := String(race.get("phase", ""))
	if phase.begins_with("RED"):
		text = "RED FLAG"
		colour = Color(1, 0.15, 0.1, 0.95)
	elif phase.contains("VSC"):
		text = "VSC 90 KM/H"
		colour = Color(0.95, 0.7, 0.1, 0.95)
	elif bool(player.get("blue", false)):
		text = "BLUE FLAG"
		colour = Color(0.2, 0.8, 1.0, 0.95)
	elif phase.contains("YELLOW"):
		text = "YELLOW"
		colour = Color(0.95, 0.7, 0.1, 0.95)
	elif bool(player.get("finished", false)) or bool(race.get("checkered", false)):
		text = "CHEQUERED"
		colour = Color(0.6, 0.35, 1.0, 0.95)
	if text.is_empty():
		# 编队圈/灯光等待优先于节次标签。
		text = state.formation_text()
	if text.is_empty():
		# 没旗没罚单时，这条带子用来显示「第几节/共几节」。
		text = state.session_label()
	var penalty := float(player.get("penalty_s", 0.0))
	if penalty > 0.01:
		text += "   PEN +%.1fS" % penalty
	if not text.is_empty():
		var width := maxf(160.0, 916.0 - text_x)
		Gt7Theme.fill(self, rect(text_x, y, width, 40), Color(0, 0, 0, 0.55), 6.0 * s)
		Gt7Theme.text_in(self, font, text, rect(text_x + 8.0, y, width - 16.0, 40), 24 * s, colour,
				HORIZONTAL_ALIGNMENT_RIGHT)
	var position := int(player.get("position", 0))
	var laps := int(player.get("laps", 0))
	var total := int(race.get("total_laps", 0))
	var label := "P%d" % position if position > 0 else "—"
	if total > 0:
		label += "  LAP %d/%d" % [mini(laps + 1, total), total]
	var countdown := state.session_countdown()
	if not countdown.is_empty():
		label += "  " + countdown
	Gt7Theme.fill(self, rect(936, y, 180, 40), Color(0, 0, 0, 0.55), 6.0 * s)
	Gt7Theme.text_in(self, font, label, rect(944, y, 164, 40), 24 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_RIGHT)
