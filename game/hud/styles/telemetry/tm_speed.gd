extends "res://game/hud/styles/telemetry/tm_module.gd"
## 底部中央：换挡灯、挡位、速度、转速与油门/刹车/能量条。
##
## 换挡灯从 70% 红线开始逐个点亮，最后 15% 转红；到断油区时整排闪烁。
## 颜色只表达「还有多少余量」，不做花哨的彩虹。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const LEDS := 18
const LED_START := 0.70


func _paint() -> void:
	if state.player == null:
		return
	var car = state.player
	var telemetry: Dictionary = car.telemetry
	T.panel(self, Rect2(0, 0, 640, 224), T.CYAN)
	var mono := T.mono()
	var sans := T.sans()

	var redline := float(telemetry.get("redline_rpm", 8000.0))
	if redline <= 1.0:
		redline = 8000.0
	var rpm := clampf(car.rpm(), 0.0, redline * 1.05)
	var fraction := rpm / redline

	# 换挡闪灯阈值按**升挡转速**（AC 的 `AUTO_SHIFTER UP`），不是红线：
	# AI 在 7400 就换挡，等 fraction >= 0.985 永远不会发生。
	var shift_up := float(telemetry.get("shift_up_rpm", 0.0))
	if shift_up <= 1.0:
		shift_up = redline * 0.94
	var limiter := rpm >= shift_up * 0.97
	_draw_shift_lights(fraction, limiter)

	# 挡位
	var gear := car.gear()
	var gear_text := "N"
	if gear < 0:
		gear_text = "R"
	elif gear > 0:
		gear_text = str(gear)
	var gear_colour := T.TEXT
	if fraction > 0.985:
		gear_colour = T.CYAN if fmod(state.session_time, 0.16) > 0.08 else T.LOSS
	T.text_in(self, mono, gear_text, Rect2(14, 26, 156, 150), 132.0, gear_colour,
			HORIZONTAL_ALIGNMENT_CENTER)
	T.text_in(self, sans, "GEAR", Rect2(14, 178, 156, 14), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_CENTER)
	self.draw_rect(Rect2(176, 34, 1, 150), T.LINE, true)

	# 速度
	T.text_in(self, mono, str(int(floor(car.speed_kmh()))), Rect2(196, 34, 216, 100), 84.0, T.TEXT,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "KM/H", Rect2(196, 136, 216, 16), 11.0, T.DIM,
			HORIZONTAL_ALIGNMENT_RIGHT)
	if state.delta < -0.0005:
		T.text_in(self, mono, T.delta(state.delta), Rect2(196, 158, 216, 16), 12.0, T.GAIN,
				HORIZONTAL_ALIGNMENT_RIGHT)
	elif state.delta > 0.0005:
		T.text_in(self, mono, T.delta(state.delta), Rect2(196, 158, 216, 16), 12.0, T.LOSS,
				HORIZONTAL_ALIGNMENT_RIGHT)
	else:
		T.text_in(self, mono, "±0.000", Rect2(196, 158, 216, 16), 12.0, T.FAINT,
				HORIZONTAL_ALIGNMENT_RIGHT)

	# 右列：转速 + 三个条
	T.text_in(self, sans, "RPM", Rect2(428, 32, 40, 12), 8.0, T.FAINT)
	T.text_in(self, mono, str(int(round(rpm))), Rect2(428, 42, 196, 26), 23.0,
			T.LOSS if fraction > 0.985 else T.TEXT, HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "LIMIT %d" % int(round(redline)), Rect2(428, 68, 196, 12), 8.0,
			T.FAINT, HORIZONTAL_ALIGNMENT_RIGHT)
	self.draw_rect(Rect2(428, 84, 196, 3), Color(1, 1, 1, 0.07), true)
	self.draw_rect(Rect2(428, 84, 196 * clampf(fraction, 0.0, 1.0), 3),
			T.LOSS if fraction > 0.95 else T.CYAN, true)

	var throttle := clampf(state.drive_input.x, 0.0, 1.0)
	var brake := clampf(state.drive_input.y, 0.0, 1.0)
	_bar_row(110.0, "THROTTLE", throttle, T.THROTTLE, mono, sans)
	_bar_row(142.0, "BRAKE", brake, T.BRAKE, mono, sans)
	var soc := float(telemetry.get("ers_soc", 0.0))
	if soc > 0.0:
		_bar_row(174.0, "ERS", soc, T.GAIN, mono, sans)
	else:
		_bar_row(174.0, "FUEL", float(telemetry.get("fuel_fraction", 0.0)), T.CYAN, mono, sans)


func _draw_shift_lights(fraction: float, limiter: bool) -> void:
	self.draw_rect(Rect2(12, 8, 616, 13), Color(1, 1, 1, 0.04), true)
	var margin := 14.0
	var width := (640.0 - margin * 2.0) / float(LEDS) - 2.0
	var lit := int(floor((fraction - LED_START) / (1.0 - LED_START) * float(LEDS))) + 1
	lit = clampi(lit, 0, LEDS) if fraction >= LED_START else 0
	var blink := fmod(state.session_time, 0.16) > 0.08
	for index in LEDS:
		var colour := T.CYAN
		if index >= LEDS - 6:
			colour = T.LOSS
		elif index >= LEDS - 10:
			colour = T.CAUTION
		if index >= lit:
			colour = Color(1, 1, 1, 0.09)
		elif limiter and not blink:
			colour = Color(1, 1, 1, 0.12)
		self.draw_rect(Rect2(margin + float(index) * (width + 2.0), 10, width, 9), colour, true)


func _bar_row(y: float, label: String, value: float, colour: Color, mono: Font, sans: Font) -> void:
	T.text_in(self, sans, label, Rect2(428, y, 120, 13), 9.0, T.DIM)
	T.text_in(self, mono, "%d%%" % int(round(value * 100.0)), Rect2(540, y, 84, 13), 9.0,
			T.TEXT, HORIZONTAL_ALIGNMENT_RIGHT)
	T.bar(self, Rect2(428, y + 15, 196, 6), value, colour)
