extends "res://game/hud/styles/telemetry/tm_module.gd"
## 实时 delta：±1 s 的两半条，向左绿（比最佳圈快）、向右红（慢）；
## 两侧三角表示「此刻正在赚/亏」，用的是 0.5 s 窗口的变化率而不是绝对值。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const WINDOW_S := 0.5
const DEAD_BAND := 0.025
const RESET_JUMP_S := 0.4

var _history: Array = []
var _rate := 0.0
var _trend := 0  # -1 赚, 0 平, 1 亏


func _process(delta: float) -> void:
	super(delta)
	if state == null:
		return
	var value: float = state.delta
	var now: float = state.session_time
	if not is_finite(value):
		_history.clear()
		_rate = 0.0
		_trend = 0
		return
	if not _history.is_empty():
		var last: Dictionary = _history[_history.size() - 1]
		if absf(value - float(last["d"])) > RESET_JUMP_S:
			_history.clear()
			_rate = 0.0
	_history.append({"t": now, "d": value})
	while _history.size() > 2 and now - float(_history[0]["t"]) > WINDOW_S:
		_history.pop_front()
	var first: Dictionary = _history[0]
	var span := now - float(first["t"])
	if span > 0.12:
		_rate += ((value - float(first["d"])) / span - _rate) * 0.35
	_trend = -1 if _rate < -DEAD_BAND else (1 if _rate > DEAD_BAND else 0)


func _paint() -> void:
	var value: float = state.delta
	if is_finite(value) and absf(value) < 0.0005:
		value = 0.0
	var has := is_finite(value)
	var neutral := has and absf(value) < 0.0005
	var ahead := has and value < 0.0
	var accent := T.GAIN if ahead else (T.LOSS if (has and not neutral) else T.LINE_BRIGHT)
	var text_colour := accent if has and not neutral else T.DIM
	T.panel(self, Rect2(0, 0, 336, 42), accent)

	var track := Rect2(8, 27, 320, 7)
	self.draw_rect(track, Color(1, 1, 1, 0.07), true)
	var centre := track.position.x + track.size.x * 0.5
	if has:
		var frac := clampf(absf(value), 0.0, 1.0)
		var width := frac * track.size.x * 0.5
		var fill := Rect2(centre - width, track.position.y, width, track.size.y)
		if not ahead:
			fill = Rect2(centre, track.position.y, width, track.size.y)
		self.draw_rect(fill, accent, true)
	# 中线与 ±0.5 s 刻度
	self.draw_rect(Rect2(centre - 0.5, track.position.y - 2.0, 1.0, track.size.y + 4.0),
			Color(1, 1, 1, 0.55), true)
	for offset in [-0.5, 0.5]:
		var x: float = centre + float(offset) * track.size.x * 0.5
		self.draw_rect(Rect2(x, track.position.y, 1.0, track.size.y), Color(1, 1, 1, 0.16), true)

	var text := T.delta(value) if has else "--.---"
	T.text_in(self, T.mono(), text, Rect2(0, 2, 336, 20), 15.0,
			text_colour, HORIZONTAL_ALIGNMENT_CENTER)

	# 趋势三角：赚在左、亏在右，强度跟变化率走。
	if _trend != 0 and not neutral:
		var strength := clampf(absf(_rate) / 0.4, 0.0, 1.0)
		var color := T.GAIN if _trend < 0 else T.LOSS
		color.a = 0.45 + 0.55 * strength
		var cx := 6.0 if _trend < 0 else 330.0
		var points := PackedVector2Array()
		if _trend < 0:
			points = PackedVector2Array([
				Vector2(cx, 14), Vector2(cx + 6, 8), Vector2(cx + 6, 20),
			])
		else:
			points = PackedVector2Array([
				Vector2(cx, 14), Vector2(cx - 6, 8), Vector2(cx - 6, 20),
			])
		self.draw_colored_polygon(points, color)
