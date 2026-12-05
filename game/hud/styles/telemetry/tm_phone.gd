extends "res://game/hud/styles/telemetry/tm_module.gd"
## 手机布局的紧凑信息板（桌面布局不使用）。
##
## 桌面版把信息摊在四角：左上圈速、左侧计时塔、右上轮胎墙、右中状态 MFD、
## 左下踏板轨迹。这些面板的字号是 8–11 设计像素，在 6 寸屏上换算完不到 2 mm，
## 读不出来；同时左右下角被触屏踏板占着、底部中间是转向滑杆，右下的雷达与
## 左下的轨迹正好压在按钮下面。
##
## 所以手机上只留开车当下要看的四件事，合成一块：名次 + 圈速/差值、挡位、
## 速度与转速、四轮温度。事件类信息（旗语/赛会/倒计时/完赛成绩）仍由各自模块
## 负责，位置见 `telemetry_hud.gd::_layout_phone()`。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const W := 720.0
const H := 172.0
const CORNERS := ["FL", "FR", "RL", "RR"]


func _paint() -> void:
	if state.player == null:
		return
	var car = state.player
	var telemetry: Dictionary = car.telemetry
	T.panel(self, Rect2(0, 0, W, H), T.CYAN)
	var mono := T.mono()
	var sans := T.sans()

	_draw_header(mono, sans, car)
	self.draw_rect(Rect2(10, 36, W - 20, 1), T.LINE, true)
	_draw_gear(mono, sans, car)
	_draw_speed(mono, sans, car, telemetry)
	_draw_tyres(mono, sans, telemetry)


## 顶行：名次、圈数、当前圈速、与最快圈的差值。
func _draw_header(mono: Font, sans: Font, car) -> void:
	var position := int(car.position)
	var chip := "P%d" % position if position > 0 else "P—"
	self.draw_rect(Rect2(10, 6, 52, 24), Color(T.CYAN.r, T.CYAN.g, T.CYAN.b, 0.18), true)
	T.text_in(self, mono, chip, Rect2(10, 6, 52, 24), 15.0, T.CYAN,
			HORIZONTAL_ALIGNMENT_CENTER)

	var lap := "LAP %d" % state.current_lap_number()
	if state.total_laps > 0:
		lap = "LAP %d/%d" % [state.current_lap_number(), state.total_laps]
	T.text_in(self, sans, lap, Rect2(72, 6, 130, 24), 13.0, T.DIM)

	T.text_in(self, mono, T.lap(state.lap_time, "0:00.000"), Rect2(206, 4, 178, 28), 20.0, T.TEXT)

	var colour := T.FAINT
	if is_finite(state.delta):
		if state.delta < -0.0005:
			colour = T.GAIN
		elif state.delta > 0.0005:
			colour = T.LOSS
	T.text_in(self, mono, T.delta(state.delta), Rect2(392, 4, W - 402.0, 28), 20.0, colour,
			HORIZONTAL_ALIGNMENT_RIGHT)


func _draw_gear(mono: Font, sans: Font, car) -> void:
	var gear := int(car.gear())
	var text := "N"
	if gear < 0:
		text = "R"
	elif gear > 0:
		text = str(gear)
	T.text_in(self, mono, text, Rect2(10, 40, 110, 94), 80.0, T.TEXT,
			HORIZONTAL_ALIGNMENT_CENTER)
	T.text_in(self, sans, "GEAR", Rect2(10, 134, 110, 14), 10.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_CENTER)


func _draw_speed(mono: Font, sans: Font, car, telemetry: Dictionary) -> void:
	var redline := float(telemetry.get("redline_rpm", 8000.0))
	if redline <= 1.0:
		redline = 8000.0
	var rpm := clampf(car.rpm(), 0.0, redline * 1.05)
	var fraction := rpm / redline

	T.text_in(self, mono, str(int(floor(car.speed_kmh()))), Rect2(136, 36, 230, 92), 76.0,
			T.TEXT, HORIZONTAL_ALIGNMENT_RIGHT)
	T.text_in(self, sans, "KM/H", Rect2(136, 124, 230, 14), 11.0, T.DIM,
			HORIZONTAL_ALIGNMENT_RIGHT)
	T.bar(self, Rect2(136, 144, 230, 8), fraction, T.LOSS if fraction > 0.95 else T.CYAN)
	T.text_in(self, mono, "%d RPM" % int(round(rpm)), Rect2(136, 154, 230, 14), 10.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)


## 四轮温度：2×2 格，只有温度（胎压/胎耗在手机上按 8 px 画出来读不清，
## 留到以后单做一块"轮胎详情"面板再补）。颜色沿用桌面的温度→颜色映射。
func _draw_tyres(mono: Font, sans: Font, telemetry: Dictionary) -> void:
	var temps: Array = telemetry.get("tyre_temp", [])
	var optimal := float(telemetry.get("tyre_optimal_temp", 90.0))
	for index in 4:
		var cell := Rect2(384.0 + float(index % 2) * 164.0, 40.0 + float(index / 2) * 66.0,
				158.0, 62.0)
		T.well(self, cell)
		var temp := float(temps[index]) if temps.size() > index else 0.0
		var has_value := temp > 1.0
		T.text_in(self, sans, CORNERS[index], Rect2(cell.position.x + 8, cell.position.y + 4, 40, 14),
				11.0, T.DIM)
		T.text_in(self, mono, "%d°" % int(round(temp)) if has_value else "—",
				Rect2(cell.position.x + 8, cell.position.y + 16, 142, 40), 30.0,
				T.tyre_color(temp, optimal) if has_value else T.FAINT)
