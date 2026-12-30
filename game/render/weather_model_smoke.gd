extends SceneTree
## 视觉天气模型纯数据冒烟：不依赖场景/渲染，验证时间×天气解耦和连续行为。
## 运行：Godot --headless --path . -s res://game/render/weather_model_smoke.gd

const Model := preload("res://game/render/visual_weather_model.gd")
var _failed := 0


func _check(condition: bool, message: String) -> void:
	if not condition:
		_failed += 1
		printerr("[weather-model] FAIL: " + message)


func _init() -> void:
	var m: Model = Model.new()
	_check(m.apply_preset("clear_noon"), "default preset applies")
	var d := m.derived()
	for key in ["sun_elevation_deg", "sun_energy", "day", "exposure", "fog_density", "rain_amount", "wetness"]:
		_check(d.has(key), "derived has " + key)
	_check(not is_nan(float(d["sun_energy"])) and not is_inf(float(d["sun_energy"])), "sun energy finite")
	_check(float(d["day"]) > 0.9, "noon is day")

	# 时间与天气解耦：同一时刻调整云层光学厚度，不改太阳高度，只改辐照。
	m.set_time_seconds(19.0 * 3600.0 + 31.0 * 60.0)
	m.rain_rate_mm_h = 0.0
	m.cloud_cover = 0.30
	m.cloud_optical_depth = 2.0
	var thin := m.derived()
	m.cloud_optical_depth = 18.0
	var thick := m.derived()
	_check(absf(float(thin["sun_elevation_deg"]) - float(thick["sun_elevation_deg"])) < 0.0001,
		"cloud optical depth must not change solar elevation")
	_check(float(thick["sun_energy"]) < float(thin["sun_energy"]), "thicker cloud reduces irradiance")
	_check(float(thin["sun_elevation_deg"]) < 25.0, "19:31 is low sun")

	# 云量和光学厚度是两个维度。
	m.cloud_cover = 0.20
	m.cloud_optical_depth = 16.0
	var small_thick := m.derived()
	m.cloud_cover = 0.90
	m.cloud_optical_depth = 16.0
	var big_thick := m.derived()
	_check(float(big_thick["sun_energy"]) < float(small_thick["sun_energy"]),
		"cloud cover changes how much sky is blocked")

	# 夜间：太阳熄灭、星空出现、昼夜状态连续。
	m.apply_preset("fog_night", false)
	var night := m.derived()
	_check(float(night["night"]) > 0.9, "fog_night is night")
	_check(float(night["sun_energy"]) < 0.2, "night sun energy is tiny")
	_check(float(night["moon_intensity"]) > 0.0, "moon visible at night")
	m.apply_preset("clear_noon", false)
	var clear_night := m.derived()
	m.time_of_day_s = 2.0 * 3600.0
	var dark_clear := m.derived()
	_check(dark_clear.has("star_intensity"), "night includes stars channel")

	# 基础总控映射到连续物理量；雨势联动雨滴直径和下落速度。
	m.apply_preset("clear_noon", false)
	m.set_basic_rain(0.0)
	_check(m.rain_rate_mm_h == 0.0, "zero rain macro means dry")
	m.set_basic_rain(0.5)
	_check(m.rain_rate_mm_h > 5.0 and m.rain_rate_mm_h < 20.0, "mid rain is plausible mm/h")
	_check(m.drop_diameter_mm > 1.0 and m.fall_speed_mps > 5.0, "rain macro derives drop size and fall speed")

	# 地表记忆：持续降雨升湿，雨停后缓慢变干。
	m.wetness = 0.0
	m.rain_rate_mm_h = 18.0
	m.snow_fraction = 0.0
	for i in 600:
		m.advance(1.0)
	_check(m.wetness > 0.5, "sustained rain wets the surface")
	var soaked := m.wetness
	m.rain_rate_mm_h = 0.0
	m.time_scale = 0.0
	for i in 600:
		m.advance(1.0)
	_check(m.wetness < soaked and m.wetness >= 0.0, "dry interval dries slowly")

	# 保存/读取与槽位值钳制。
	var saved := m.to_dict()
	var copy: Model = Model.new()
	copy.from_dict(saved, false)
	_check(is_equal_approx(copy.rain_rate_mm_h, m.rain_rate_mm_h), "roundtrip rain")
	_check(is_equal_approx(copy.wind_speed_mps, m.wind_speed_mps), "roundtrip wind")
	copy.from_dict({"cloud_cover": 9.0, "visibility_km": -10.0, "wind_direction_deg": 725.0}, false)
	_check(copy.cloud_cover == 1.0 and copy.visibility_km == 0.05 and copy.wind_direction_deg < 360.0,
		"invalid values are clamped")

	if _failed == 0:
		print("[weather-model] PASS (time x weather, continuous controls, surface memory)")
		quit(0)
	else:
		printerr("[weather-model] %d check(s) failed" % _failed)
		quit(1)
