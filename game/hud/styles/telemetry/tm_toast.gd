extends "res://game/hud/styles/telemetry/tm_module.gd"
## 顶部中央：完成超车后的短暂提示（车名 + 新名次），和计时塔互相印证。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.overtake.is_empty():
		return
	var timer := float(state.overtake.get("timer", 0.0))
	var total := maxf(0.001, float(state.overtake.get("total", 4.0)))
	if timer <= 0.0:
		return
	var appear := clampf((total - timer) / 0.18, 0.0, 1.0)
	var fade := clampf(timer / 0.35, 0.0, 1.0)
	var alpha := minf(appear, fade)
	var slide := (1.0 - appear) * -14.0

	var bounds := Rect2(0, slide, 380, 40)
	T.panel(self, bounds, T.GAIN, alpha)
	self.draw_rect(Rect2(0, slide, 4, 40), T.GAIN, true)
	var mono := T.mono()
	var sans := T.sans()

	# 只报「超过了谁」，不报名次：名次以计时塔为准，这条提示会在 4 秒里
	# 过时，写死一个 P 数会和塔里的实时名次矛盾。
	T.text_in(self, sans, "OVERTAKE", Rect2(14, slide, 96, 40), 9.0, T.GAIN)
	var arrow := PackedVector2Array([
		Vector2(116, slide + 24.0), Vector2(124, slide + 14.0), Vector2(132, slide + 24.0),
	])
	self.draw_colored_polygon(arrow, T.GAIN)

	var brand := String(state.overtake.get("brand", ""))
	var model := String(state.overtake.get("model", ""))
	var label := ("%s %s" % [brand, model]).strip_edges().to_upper()
	label = _ellipsize(mono, label, 11.0, 196.0)
	T.text_in(self, mono, label, Rect2(146, slide, 222, 40), 11.5, T.TEXT,
			HORIZONTAL_ALIGNMENT_RIGHT)


func _ellipsize(font: Font, txt: String, size: float, max_width: float) -> String:
	if T.text_width(font, txt, size) <= max_width:
		return txt
	var cut := txt
	while cut.length() > 1 and T.text_width(font, cut + "…", size) > max_width:
		cut = cut.substr(0, cut.length() - 1)
	return cut.strip_edges() + "…"
