class_name VisualWeatherModel
extends RefCounted
## 连续视觉天气模型：时间与天气解耦，底层是物理量，`Clear/Rain` 只是参数快照模板。
##
## 时间层只提供太阳高度/方位与时相；天气层提供云、降水、风、雾、温压湿、雷暴；
## `derived()` 再把两者合成为天空/雾/曝光/雨量等渲染输入。任何滑块都直接写这里，
## 不按天气名称分支，也不混入会改变操控的物理状态。

signal changed

const SECONDS_PER_DAY := 86400.0
const PRESET_ORDER := ["clear_noon", "golden_hour", "overcast", "rain", "storm", "fog_night"]
const PRESET_LABELS := {
	"clear_noon": "晴日正午",
	"golden_hour": "黄昏薄云",
	"overcast": "阴天",
	"rain": "雨天",
	"storm": "雷暴",
	"fog_night": "夜雾",
}
## 模板只是完整参数快照；载入后仍可继续无级调节。
const PRESETS := {
	"clear_noon": {
		"time_of_day_s": 46800.0, "day_of_year": 172, "cloud_cover": 0.28,
		"cloud_optical_depth": 3.2, "cloud_base_m": 1200.0, "rain_rate_mm_h": 0.0,
		"drop_diameter_mm": 1.4, "fall_speed_mps": 7.0, "snow_fraction": 0.0,
		"wind_speed_mps": 3.0, "wind_direction_deg": 240.0, "gust_strength": 0.15,
		"visibility_km": 24.0, "relative_humidity": 0.48, "air_temperature_c": 24.0,
		"pressure_hpa": 1013.25, "lightning_rate_per_min": 0.0, "wetness": 0.0,
	},
	"golden_hour": {
		"time_of_day_s": 67560.0, "day_of_year": 265, "cloud_cover": 0.42,
		"cloud_optical_depth": 4.0, "cloud_base_m": 1800.0, "rain_rate_mm_h": 0.0,
		"drop_diameter_mm": 1.4, "fall_speed_mps": 7.0, "snow_fraction": 0.0,
		"wind_speed_mps": 4.0, "wind_direction_deg": 250.0, "gust_strength": 0.20,
		"visibility_km": 30.0, "relative_humidity": 0.50, "air_temperature_c": 19.0,
		"pressure_hpa": 1015.0, "lightning_rate_per_min": 0.0, "wetness": 0.0,
	},
	"overcast": {
		"time_of_day_s": 54000.0, "day_of_year": 300, "cloud_cover": 0.92,
		"cloud_optical_depth": 9.0, "cloud_base_m": 700.0, "rain_rate_mm_h": 0.0,
		"drop_diameter_mm": 1.4, "fall_speed_mps": 7.0, "snow_fraction": 0.0,
		"wind_speed_mps": 5.5, "wind_direction_deg": 230.0, "gust_strength": 0.28,
		"visibility_km": 16.0, "relative_humidity": 0.68, "air_temperature_c": 16.0,
		"pressure_hpa": 1010.0, "lightning_rate_per_min": 0.0, "wetness": 0.06,
	},
	"rain": {
		"time_of_day_s": 57600.0, "day_of_year": 300, "cloud_cover": 1.0,
		"cloud_optical_depth": 13.0, "cloud_base_m": 550.0, "rain_rate_mm_h": 9.0,
		"drop_diameter_mm": 1.8, "fall_speed_mps": 7.5, "snow_fraction": 0.0,
		"wind_speed_mps": 6.5, "wind_direction_deg": 225.0, "gust_strength": 0.35,
		"visibility_km": 6.0, "relative_humidity": 0.90, "air_temperature_c": 14.0,
		"pressure_hpa": 1004.0, "lightning_rate_per_min": 0.0, "wetness": 0.72,
	},
	"storm": {
		"time_of_day_s": 61200.0, "day_of_year": 300, "cloud_cover": 1.0,
		"cloud_optical_depth": 19.0, "cloud_base_m": 420.0, "rain_rate_mm_h": 38.0,
		"drop_diameter_mm": 3.2, "fall_speed_mps": 9.5, "snow_fraction": 0.0,
		"wind_speed_mps": 15.0, "wind_direction_deg": 210.0, "gust_strength": 0.78,
		"visibility_km": 2.4, "relative_humidity": 0.97, "air_temperature_c": 13.0,
		"pressure_hpa": 996.0, "lightning_rate_per_min": 12.0, "wetness": 1.0,
	},
	"fog_night": {
		"time_of_day_s": 81000.0, "day_of_year": 350, "cloud_cover": 0.22,
		"cloud_optical_depth": 3.0, "cloud_base_m": 900.0, "rain_rate_mm_h": 0.0,
		"drop_diameter_mm": 1.4, "fall_speed_mps": 7.0, "snow_fraction": 0.0,
		"wind_speed_mps": 1.2, "wind_direction_deg": 270.0, "gust_strength": 0.05,
		"visibility_km": 0.9, "relative_humidity": 0.96, "air_temperature_c": 7.0,
		"pressure_hpa": 1018.0, "lightning_rate_per_min": 0.0, "wetness": 0.22,
	},
}

# --- 时间层 ---------------------------------------------------------------
var time_of_day_s := 46800.0
var day_of_year := 172
var latitude_deg := 45.0
## 0 = 暂停；1 = 实时；更大值为加速。
var time_scale := 0.0

# --- 天气层（连续物理参数） ------------------------------------------------
var cloud_cover := 0.28
var cloud_optical_depth := 3.2
var cloud_base_m := 1200.0
var rain_rate_mm_h := 0.0
var drop_diameter_mm := 1.4
var fall_speed_mps := 7.0
## 0 = 雨，1 = 雪；中间是雨夹雪。
var snow_fraction := 0.0
var wind_speed_mps := 3.0
var wind_direction_deg := 240.0
var gust_strength := 0.15
var visibility_km := 24.0
var relative_humidity := 0.48
var air_temperature_c := 24.0
var pressure_hpa := 1013.25
var lightning_rate_per_min := 0.0

# --- 带记忆的地表状态 -------------------------------------------------------
var wetness := 0.0
## 工作台/独立预览为 true；sync_from_world 同步物理天气时置 false，避免视觉湿度自行漂移。
var surface_memory_enabled := true


func _emit() -> void:
	changed.emit()


func set_time_seconds(seconds: float) -> void:
	time_of_day_s = fposmod(seconds, SECONDS_PER_DAY)
	_emit()


func advance(delta: float) -> void:
	if delta <= 0.0 or is_nan(delta) or is_inf(delta):
		return
	if time_scale > 0.0:
		time_of_day_s = fposmod(time_of_day_s + delta * time_scale, SECONDS_PER_DAY)
		if surface_memory_enabled:
			_advance_surface(delta * time_scale)
	elif surface_memory_enabled:
		_advance_surface(delta)
	_emit()


## 视觉地表湿度：降雨升湿、蒸发/风/阳光变干；与物理 wetness 独立，不改变操控。
func _advance_surface(dt: float) -> void:
	var liquid: float = (1.0 - clampf(snow_fraction, 0.0, 1.0)) * maxf(rain_rate_mm_h, 0.0)
	if liquid > 0.02:
		var target := clampf((0.25 + 0.75 * sqrt(clampf(liquid / 42.0, 0.0, 1.0))), 0.0, 1.0)
		var soak_rate: float = 0.00045 + 0.000035 * liquid
		wetness = move_toward(wetness, target, soak_rate * dt)
	else:
		var solar = _solar_state()
		var dry_rate := 0.000010 * (0.45 + clampf(float(solar["day"]), 0.0, 1.0) * 0.9) \
			* (0.5 + wind_speed_mps / 10.0) * (1.25 - clampf(relative_humidity, 0.0, 1.0) * 0.7)
		wetness = move_toward(wetness, 0.0, dry_rate * dt)
	wetness = clampf(wetness, 0.0, 1.0)


func _solar_state() -> Dictionary:
	var hour := time_of_day_s / 3600.0
	var gamma := 2.0 * PI / 365.0 * (float(day_of_year) - 1.0 + (hour - 12.0) / 24.0)
	var eqtime := 229.18 * (0.000075 + 0.001868 * cos(gamma) - 0.032077 * sin(gamma) \
		- 0.014615 * cos(2.0 * gamma) - 0.040849 * sin(2.0 * gamma))
	var decl := 0.006918 - 0.399912 * cos(gamma) + 0.070257 * sin(gamma) \
		- 0.006758 * cos(2.0 * gamma) + 0.000907 * sin(2.0 * gamma) \
		- 0.002697 * cos(3.0 * gamma) + 0.00148 * sin(3.0 * gamma)
	var minutes := fposmod(time_of_day_s, 86400.0) / 60.0
	var true_solar_min := minutes + eqtime
	var hour_angle := deg_to_rad(true_solar_min / 4.0 - 180.0)
	var lat := deg_to_rad(clampf(latitude_deg, -66.0, 66.0))
	var cos_zenith := sin(lat) * sin(decl) + cos(lat) * cos(decl) * cos(hour_angle)
	var zenith := acos(clampf(cos_zenith, -1.0, 1.0))
	var elevation_deg := 90.0 - rad_to_deg(zenith)
	var azimuth := atan2(sin(hour_angle), cos(hour_angle) * sin(lat) - tan(decl) * cos(lat))
	var azimuth_deg := fposmod(rad_to_deg(azimuth) + 180.0, 360.0)
	var day := smoothstep(-6.0, 5.0, elevation_deg)
	var twilight := smoothstep(-12.0, -1.0, elevation_deg) * (1.0 - smoothstep(0.0, 12.0, elevation_deg))
	var golden := (1.0 - smoothstep(0.0, 22.0, absf(elevation_deg))) * smoothstep(-8.0, 3.0, elevation_deg)
	return {
		"elevation_deg": elevation_deg, "azimuth_deg": azimuth_deg,
		"elevation_rad": deg_to_rad(elevation_deg), "azimuth_rad": deg_to_rad(azimuth_deg),
		"day": day, "twilight": twilight, "golden": golden,
	}


## 由时间层与天气层合成渲染输入。每次调用只读，不修改状态。
func derived() -> Dictionary:
	var solar := _solar_state()
	var cover := clampf(cloud_cover, 0.0, 1.0)
	var optical := clampf(cloud_optical_depth, 0.1, 24.0)
	var day := clampf(float(solar["day"]), 0.0, 1.0)
	var twilight := clampf(float(solar["twilight"]), 0.0, 1.0)
	var golden := clampf(float(solar["golden"]), 0.0, 1.0)
	var elevation := float(solar["elevation_deg"])

	# 云的光学厚度决定透过率；和云量分开控制，薄云与厚云不是同一个维度。
	var cloud_transmittance := exp(-0.030 * cover * optical)
	var cloud_darkness := clampf(cover * clampf(optical / 16.0, 0.0, 1.0), 0.0, 1.0)
	var cloud_coverage_eff := clampf(cover * (0.78 + 0.22 * clampf(optical / 10.0, 0.0, 1.0)), 0.0, 1.0)
	var cloud_opacity := clampf(0.38 + 0.052 * optical, 0.38, 1.0)

	# 太阳高度直接决定能量；云层只做透过率，不伪造时相。
	var sun_height := clampf(sin(deg_to_rad(elevation)), 0.0, 1.0)
	var sun_energy := 3.4 * pow(sun_height, 0.52) * cloud_transmittance
	sun_energy += 0.055 * twilight
	sun_energy = clampf(sun_energy, 0.035, 3.8)
	var sun_actual_w_m2 := 1050.0 * sun_height * cloud_transmittance

	# 天空色：正午蓝、低角度暖、夜里深蓝；云量只压暗和去饱和。
	var sky_top_day := Color(0.13, 0.32, 0.66)
	var sky_horizon_day := Color(0.62, 0.76, 0.90)
	var sky_top_dusk := Color(0.18, 0.20, 0.43)
	var sky_horizon_dusk := Color(0.95, 0.50, 0.28)
	var sky_top_night := Color(0.018, 0.028, 0.075)
	var sky_horizon_night := Color(0.055, 0.075, 0.135)
	var sky_top := sky_top_night.lerp(sky_top_day, day).lerp(sky_top_dusk, twilight * 0.62)
	var sky_horizon := sky_horizon_night.lerp(sky_horizon_day, day).lerp(sky_horizon_dusk, golden * 0.78)
	var overcast_top := Color(0.25, 0.29, 0.35).lerp(Color(0.49, 0.52, 0.57), day)
	var overcast_horizon := Color(0.34, 0.38, 0.44).lerp(Color(0.63, 0.66, 0.70), day)
	sky_top = sky_top.lerp(overcast_top, cloud_darkness * 0.86)
	sky_horizon = sky_horizon.lerp(overcast_horizon, cloud_darkness * 0.80)

	var sun_color_day := Color(1.0, 0.94, 0.84)
	var sun_color_low := Color(1.0, 0.57, 0.30)
	var sun_color := sun_color_low.lerp(sun_color_day, smoothstep(2.0, 24.0, elevation))
	sun_color = sun_color.lerp(Color(0.62, 0.69, 0.80), cloud_darkness * 0.55)
	# 夜里 DirectionalLight 是微弱的月光补光，避免把世界变成纯黑。
	if day < 0.02:
		sun_color = Color(0.42, 0.52, 0.78)
		sun_energy = 0.11
		sun_actual_w_m2 = 0.0

	var cloud_lit := Color(0.97, 0.98, 1.0).lerp(Color(0.58, 0.63, 0.70), cloud_darkness)\
		.lerp(Color(0.30, 0.36, 0.50), 1.0 - day)
	cloud_lit = cloud_lit.lerp(Color(0.96, 0.62, 0.40), golden * 0.38 * (1.0 - cloud_darkness * 0.45))
	var cloud_shadow := Color(0.43, 0.47, 0.54).lerp(Color(0.25, 0.29, 0.35), cloud_darkness)
	cloud_shadow = cloud_shadow.lerp(Color(0.04, 0.06, 0.11), 1.0 - day)

	var ambient := Color(0.78, 0.83, 0.90) * (0.34 + 0.66 * day)
	ambient = ambient.lerp(Color(0.62, 0.64, 0.70) * (0.38 + 0.62 * day), cloud_darkness * 0.75)
	ambient = ambient.lerp(Color(0.24, 0.31, 0.52), (1.0 - day) * 0.55)
	ambient.a = 1.0
	var ambient_energy := lerpf(0.62, 1.90, day) + cloud_darkness * 0.18
	ambient_energy += twilight * 0.12

	var rain_norm := clampf(pow(maxf(rain_rate_mm_h, 0.0) / 42.0, 0.62), 0.0, 1.0)
	var snow := clampf(snow_fraction, 0.0, 1.0)
	var rain_liquid := rain_norm * (1.0 - snow)
	var fog_vis := clampf(visibility_km, 0.05, 60.0)
	var fog_density := 0.0006 + 0.0048 / fog_vis + 0.00125 * rain_liquid
	var aerial := clampf(0.18 + 0.009 * fog_vis * 0.0 + (1.0 - fog_vis / 24.0) * 0.42 + rain_liquid * 0.18, 0.18, 0.88)
	var fog_sky_affect := clampf(0.10 + (1.0 - fog_vis / 24.0) * 0.38, 0.10, 0.58)
	var fog_energy := lerpf(0.55, 1.0, day) * (1.0 - cloud_darkness * 0.18)
	var fog_color := Color(0.62, 0.68, 0.76).lerp(Color(0.55, 0.60, 0.66), cloud_darkness)\
		.lerp(Color(0.12, 0.16, 0.25), 1.0 - day)
	fog_color.a = 1.0

	var night := 1.0 - day
	var star_intensity := night * (1.0 - cloud_coverage_eff * 0.95) * clampf(fog_vis / 10.0, 0.0, 1.0) * 1.25
	var moon_intensity := night * (0.30 + 0.55 * (1.0 - cloud_coverage_eff))
	var lightning_flash := 0.0
	var exposure := 1.42 + 0.10 * rain_liquid + 0.08 * (1.0 - day) + 0.05 * snow
	exposure += 0.06 * twilight
	# 亮云/雪地会推高平均亮度，压低曝光；深夜反之。
	exposure -= 0.08 * clampf(cloud_coverage_eff * (1.0 - day), 0.0, 1.0)
	exposure = clampf(exposure, 1.15, 1.72)

	var wind_rad := deg_to_rad(wind_direction_deg)
	var wind_vec := Vector2(-sin(wind_rad), -cos(wind_rad)) * wind_speed_mps
	# 太阳方向与天空 shader / 3D 灯光共享同一套时相计算。
	var az := float(solar["azimuth_rad"])
	var el := float(solar["elevation_rad"])
	var sun_dir := Vector3(cos(el) * sin(az), sin(el), cos(el) * cos(az))
	var moon_dir := Vector3(-sun_dir.x, maxf(-sun_dir.y, 0.18), -sun_dir.z).normalized()

	return {
		"time_of_day_s": time_of_day_s,
		"hour": time_of_day_s / 3600.0,
		"sun_elevation_deg": elevation,
		"sun_azimuth_deg": float(solar["azimuth_deg"]),
		"sun_direction": sun_dir,
		"day": day, "twilight": twilight, "golden": golden, "night": night,
		"sun_energy": sun_energy,
		"sun_actual_w_m2": sun_actual_w_m2,
		"sun_color": sun_color,
		"sky_top": sky_top, "sky_horizon": sky_horizon,
		"ground_color": Color(0.10, 0.10, 0.11).lerp(Color(0.025, 0.03, 0.045), night),
		"ambient_color": ambient, "ambient_energy": ambient_energy,
		"cloud_coverage": cloud_coverage_eff, "cloud_opacity": cloud_opacity,
		"cloud_sharpness": lerpf(0.24, 0.11, cloud_darkness),
		"cloud_altitude": clampf(1.0 + (cloud_base_m - 1200.0) / 2600.0, 0.55, 2.6),
		"cloud_lit_color": cloud_lit, "cloud_shadow_color": cloud_shadow,
		"cloud_transmittance": cloud_transmittance,
		"sky_exposure": clampf(1.0 - 0.08 * cloud_darkness + 0.06 * (1.0 - day), 0.86, 1.08),
		"horizon_haze": clampf(0.28 + 0.30 * cloud_darkness + 0.20 * (1.0 - fog_vis / 24.0), 0.20, 0.82),
		"star_intensity": star_intensity, "moon_intensity": moon_intensity,
		"moon_direction": moon_dir,
		"sun_disc_intensity": (1.0 - cloud_coverage_eff * 0.98) * (1.0 - 0.35 * cloud_darkness),
		"sun_glow_intensity": (0.82 - cloud_coverage_eff * 0.72) * lerpf(1.0, 0.35, cloud_darkness),
		"fog_density": fog_density, "fog_aerial": aerial,
		"fog_sky_affect": fog_sky_affect, "fog_light_color": fog_color,
		"fog_light_energy": fog_energy,
		"rain_amount": clampf(rain_liquid, 0.0, 1.0),
		"rain_rate_mm_h": maxf(rain_rate_mm_h, 0.0),
		"rain_fall_speed_mps": clampf(fall_speed_mps, 1.0, 16.0),
		"snow_fraction": snow,
		"wind_speed_mps": wind_speed_mps, "wind_vector": wind_vec,
		"wetness": clampf(wetness, 0.0, 1.0),
		"visibility_km": fog_vis,
		"lightning_rate_per_min": maxf(lightning_rate_per_min, 0.0),
		"exposure": exposure,
		"contrast": clampf(1.04 - 0.06 * cloud_darkness - 0.02 * rain_liquid, 0.94, 1.06),
		"saturation": clampf(1.0 - 0.15 * rain_liquid - 0.08 * cloud_darkness + 0.05 * golden, 0.75, 1.12),
		"sun_angular_deg": lerpf(0.5, 6.0, cloud_darkness),
		"shadow_opacity": lerpf(1.0, 0.55, cloud_darkness),
		"shadow_blur": lerpf(1.0, 3.4, cloud_darkness),
		"glow_threshold": lerpf(1.55, 1.18, maxf(cloud_darkness, rain_norm)),
		"glow_intensity": lerpf(0.18, 0.42, maxf(maxf(cloud_darkness * 0.75, snow * 0.6), night * 0.45)),
		"glow_bloom": lerpf(0.015, 0.07, maxf(rain_norm * 0.8, cloud_darkness * 0.4)),
		"shadow_distance": lerpf(120.0, 68.0, cloud_darkness),
		"lightning_flash": lightning_flash,
	}


func to_dict() -> Dictionary:
	return {
		"time_of_day_s": time_of_day_s, "day_of_year": day_of_year,
		"latitude_deg": latitude_deg, "time_scale": time_scale,
		"cloud_cover": cloud_cover, "cloud_optical_depth": cloud_optical_depth,
		"cloud_base_m": cloud_base_m, "rain_rate_mm_h": rain_rate_mm_h,
		"drop_diameter_mm": drop_diameter_mm, "fall_speed_mps": fall_speed_mps,
		"snow_fraction": snow_fraction, "wind_speed_mps": wind_speed_mps,
		"wind_direction_deg": wind_direction_deg, "gust_strength": gust_strength,
		"visibility_km": visibility_km, "relative_humidity": relative_humidity,
		"air_temperature_c": air_temperature_c, "pressure_hpa": pressure_hpa,
		"lightning_rate_per_min": lightning_rate_per_min, "wetness": wetness,
	}


func from_dict(values: Dictionary, emit: bool = true) -> void:
	for key in to_dict().keys():
		if values.has(key):
			set(key, float(values[key]))
	clamp_all()
	surface_memory_enabled = true
	if emit:
		_emit()


func apply_preset(name: String, emit: bool = true) -> bool:
	if not PRESETS.has(name):
		return false
	from_dict(PRESETS[name], false)
	if emit:
		_emit()
	return true


func clamp_all() -> void:
	time_of_day_s = fposmod(time_of_day_s, SECONDS_PER_DAY)
	day_of_year = clampi(int(round(day_of_year)), 1, 365)
	latitude_deg = clampf(latitude_deg, -66.0, 66.0)
	time_scale = clampf(time_scale, 0.0, 3600.0)
	cloud_cover = clampf(cloud_cover, 0.0, 1.0)
	cloud_optical_depth = clampf(cloud_optical_depth, 0.1, 24.0)
	cloud_base_m = clampf(cloud_base_m, 100.0, 5000.0)
	rain_rate_mm_h = clampf(rain_rate_mm_h, 0.0, 100.0)
	drop_diameter_mm = clampf(drop_diameter_mm, 0.2, 6.0)
	fall_speed_mps = clampf(fall_speed_mps, 1.0, 16.0)
	snow_fraction = clampf(snow_fraction, 0.0, 1.0)
	wind_speed_mps = clampf(wind_speed_mps, 0.0, 40.0)
	wind_direction_deg = fposmod(wind_direction_deg, 360.0)
	gust_strength = clampf(gust_strength, 0.0, 1.0)
	visibility_km = clampf(visibility_km, 0.05, 60.0)
	relative_humidity = clampf(relative_humidity, 0.0, 1.0)
	air_temperature_c = clampf(air_temperature_c, -40.0, 55.0)
	pressure_hpa = clampf(pressure_hpa, 850.0, 1080.0)
	lightning_rate_per_min = clampf(lightning_rate_per_min, 0.0, 30.0)
	wetness = clampf(wetness, 0.0, 1.0)


# --- 基础控件映射（UI 只暴露语义总控，底层仍是连续物理量） -------------------
func basic_cloud() -> float:
	return clampf(cloud_cover, 0.0, 1.0)


func set_basic_cloud(value: float) -> void:
	var x := clampf(value, 0.0, 1.0)
	cloud_cover = x
	cloud_optical_depth = 0.6 + 14.4 * pow(x, 1.35)
	cloud_base_m = lerpf(2400.0, 480.0, pow(x, 1.4))
	_emit()


func basic_rain() -> float:
	return clampf(pow(maxf(rain_rate_mm_h, 0.0) / 80.0, 1.0 / 2.2), 0.0, 1.0)


func set_basic_rain(value: float) -> void:
	var x := clampf(value, 0.0, 1.0)
	rain_rate_mm_h = 80.0 * pow(x, 2.2)
	drop_diameter_mm = 0.5 + 4.6 * sqrt(x)
	fall_speed_mps = 3.0 + 8.0 * sqrt(clampf(drop_diameter_mm / 5.1, 0.0, 1.0))
	# 基础档自动保持“下雨必有云”，高级档仍可手动拆开。
	if rain_rate_mm_h > 0.01:
		cloud_cover = maxf(cloud_cover, 0.55 + 0.4 * sqrt(x))
		cloud_optical_depth = maxf(cloud_optical_depth, 4.0 + 12.0 * x)
	_emit()


func basic_wind() -> float:
	return clampf(pow(maxf(wind_speed_mps, 0.0) / 35.0, 1.0 / 1.4), 0.0, 1.0)


func set_basic_wind(value: float) -> void:
	var x := clampf(value, 0.0, 1.0)
	wind_speed_mps = 35.0 * pow(x, 1.4)
	gust_strength = clampf(0.05 + 0.75 * x, 0.05, 0.8)
	_emit()


func basic_fog() -> float:
	return clampf(1.0 - pow(clampf(visibility_km / 50.0, 0.0, 1.0), 1.0 / 2.3), 0.0, 1.0)


func set_basic_fog(value: float) -> void:
	var x := clampf(value, 0.0, 1.0)
	visibility_km = 50.0 * pow(1.0 - x, 2.3) + 0.05
	if x > 0.02:
		relative_humidity = maxf(relative_humidity, 0.55 + 0.42 * x)
	_emit()


func basic_thunder() -> float:
	return clampf(sqrt(maxf(lightning_rate_per_min, 0.0) / 30.0), 0.0, 1.0)


func set_basic_thunder(value: float) -> void:
	var x := clampf(value, 0.0, 1.0)
	lightning_rate_per_min = 30.0 * x * x
	if x > 0.01:
		cloud_cover = maxf(cloud_cover, 0.82)
		cloud_optical_depth = maxf(cloud_optical_depth, 11.0)
		rain_rate_mm_h = maxf(rain_rate_mm_h, 6.0 + 26.0 * x)
		wind_speed_mps = maxf(wind_speed_mps, 6.0 + 10.0 * x)
	_emit()
