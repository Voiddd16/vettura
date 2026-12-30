extends SceneTree
## 天气工作台 UI 结构冒烟：无窗口也能搭建控件、选中模板并检查滑块存在。
## 运行：Godot --headless --path . -s res://game/render/weather_studio_smoke.gd

const Model := preload("res://game/render/visual_weather_model.gd")
const Studio := preload("res://game/render/weather_studio.gd")
var _failed := 0


func _check(ok: bool, message: String) -> void:
	if not ok:
		_failed += 1
		printerr("[weather-studio] FAIL: " + message)


func _init() -> void:
	var model: Model = Model.new()
	model.apply_preset("clear_noon", false)
	var studio: CanvasLayer = Studio.new()
	root.add_child(studio)
	studio.setup(null, model)
	_check(studio.get_node_or_null("WeatherStudioPanel") != null, "panel exists")
	var sliders: Dictionary = studio.get("_sliders")
	_check(sliders.size() >= 21, "basic + advanced sliders created")
	for id in ["basic_cloud", "basic_rain", "basic_wind", "wind_direction_deg", "basic_fog", "basic_thunder",
			"rain_rate_mm_h", "fall_speed_mps", "visibility_km", "pressure_hpa", "wetness"]:
		_check(sliders.has(id), "slider " + id)
	# 模板选择走同一套模型状态，控件之后仍可无级调节。
	var picker: OptionButton = studio.get("_preset_picker")
	var index := Model.PRESET_ORDER.find("storm")
	picker.select(index)
	picker.item_selected.emit(index)
	_check(model.lightning_rate_per_min > 1.0, "storm template loads lightning")
	_check(model.rain_rate_mm_h > 10.0, "storm template loads rain")
	var rain_slider: HSlider = sliders["basic_rain"]
	rain_slider.value = 0.25
	studio.call("_on_slider_changed", 0.25, "basic_rain")
	_check(absf(model.rain_rate_mm_h - 80.0 * pow(0.25, 2.2)) < 0.01, "slider writes physical rain rate")
	# 时间文本 19:31 精确跳转。
	studio.call("_on_time_text_submitted", "19:31")
	_check(absf(model.time_of_day_s - (19.0 * 3600.0 + 31.0 * 60.0)) < 0.5, "19:31 jump")
	studio.queue_free()
	if _failed == 0:
		print("[weather-studio] PASS (panel, sliders, template snapshot, 19:31 jump)")
		quit(0)
	else:
		printerr("[weather-studio] %d check(s) failed" % _failed)
		quit(1)
