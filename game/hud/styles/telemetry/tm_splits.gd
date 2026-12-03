extends "res://game/hud/styles/telemetry/tm_module.gd"
## 三个分段芯片：已完成的分段显示时间与相对最佳分段的差，最快分段用紫色。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")


func _paint() -> void:
	if state.sector_count <= 0:
		return
	var count := mini(3, state.sector_count)
	var gap := 4.0
	var width := (336.0 - gap * float(count - 1)) / float(count)
	var mono := T.mono()
	var sans := T.sans()
	for index in count:
		var x := float(index) * (width + gap)
		var done := index < state.sector_times.size()
		var time := float(state.sector_times[index]) if done else -1.0
		# 还没跑这一段时显示这一段的个人最佳，别把芯片留成空白。
		if not done and index < state.best_sectors.size():
			time = float(state.best_sectors[index])
		var difference: float = state.sector_delta(index)
		var best := done and is_finite(difference) and difference <= 0.0005
		var accent := T.BEST if best else (T.GAIN if is_finite(difference) and difference < 0.0
				else (T.LOSS if is_finite(difference) else T.LINE_BRIGHT))
		T.panel(self, Rect2(x, 0, width, 52), accent, 0.95 if done else 0.85)
		T.text_in(self, sans, "S%d" % (index + 1), Rect2(x + 8, 5, 24, 12), 8.0, T.FAINT)
		T.text_in(self, mono, T.sector(time), Rect2(x + 8, 17, width - 46, 16), 12.0,
				T.TEXT if done else T.DIM)
		if is_finite(difference):
			T.text_in(self, mono, T.delta(difference), Rect2(x + 8, 34, width - 16, 12), 9.0,
					accent)
		elif done:
			T.text_in(self, mono, "BEST", Rect2(x + 8, 34, width - 16, 12), 8.0, T.FAINT)
