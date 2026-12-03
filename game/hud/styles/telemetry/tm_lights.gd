extends "res://game/hud/styles/telemetry/tm_module.gd"
## 顶部中央：五灯发车架。倒计时里逐个点亮，归零时全灭并闪 GO；结束后隐藏。
##
## 不做「起步转速窗口」提示：引擎没有离合/弹射模型，画一个窗口只会误导。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const PODS := 5

var _total := 0.0
var _remaining := 0.0
var _armed := false
var _go_until := -10.0


func begin(seconds: float) -> void:
	_total = maxf(0.0, seconds)
	_remaining = _total
	_armed = _total > 0.0
	_go_until = -10.0
	queue_redraw()


func set_remaining(seconds: float) -> void:
	_remaining = maxf(0.0, seconds)
	if _remaining <= 0.0 and _armed:
		_armed = false
		_go_until = (state.session_time if state != null else 0.0) + 1.3
	queue_redraw()


func _paint() -> void:
	if state == null:
		return
	var remaining := _remaining if _armed else 0.0
	var showing_go := state.session_time < _go_until
	if not _armed and not showing_go:
		return

	if showing_go:
		var flash := fmod(state.session_time, 0.24) > 0.08
		T.panel(self, Rect2(90, 34, 180, 64), T.GAIN, 1.0 if flash else 0.5)
		T.text_in(self, T.mono(), "GO", Rect2(90, 34, 180, 64), 46.0, T.GAIN,
				HORIZONTAL_ALIGNMENT_CENTER)
		return

	var lit := 0
	if _total > 0.0:
		var elapsed := _total - remaining
		lit = clampi(int(floor(elapsed / 0.45)) + 1, 0, PODS)
	# 最后 1.2 秒五灯全亮，和真发车一样「全红等灭」。
	if remaining <= 1.2:
		lit = PODS

	self.draw_rect(Rect2(16, 30, 328, 8), Color(0.04, 0.05, 0.06, 0.85), true)
	for index in PODS:
		var x := 34.0 + float(index) * 60.0
		self.draw_rect(Rect2(x, 38, 44, 62), Color(0.04, 0.05, 0.06, 0.9), true)
		self.draw_rect(Rect2(x, 38, 44, 62), T.LINE_BRIGHT, false, 1.0)
		var centre := Vector2(x + 22, 69)
		if index < lit:
			self.draw_circle(centre, 15.0, T.LOSS)
			self.draw_circle(centre, 9.0, Color(1.0, 0.55, 0.5, 0.85))
		else:
			self.draw_circle(centre, 15.0, Color(0.12, 0.06, 0.07, 1.0))
			self.draw_circle(centre, 15.0, Color(1, 1, 1, 0.08), false, 1.0)
