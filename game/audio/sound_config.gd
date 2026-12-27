class_name FmodSoundConfig
extends RefCounted
## AC 车模的 `data/sounds.ini` / `sfx/engine*.ini` 配置。
##
## 这是原 `audio/src/sound.rs` 的 GDScript 版本：车模自己的音量、音高、
## 回火阈值等参数决定混音语义，缺字段时用官方默认值。`data/sounds.ini`
## 可能在 `data.acd` 里，所以有 `AcCar` 时优先用它解密后的文本。

const MIN_RECOGNISED_KEYS := 1

# [SKIDS]
var skid_entry_point := 0.45
var skid_mix_volume := 0.7
var skid_pitch_base := 0.43
var skid_pitch_gain := 0.12

# [WIND]
var wind_speed_gain_0 := 0.0005
var wind_speed_gain_1 := 0.0002
var wind_volume_gain := 0.95
var wind_pitch_reference := 30.0
var wind_pitch_gain := 0.3

# [TYRE_ROLLING]
var tyre_speed_gain_0 := 0.0
var tyre_speed_gain_1 := 0.0002
var tyre_volume_gain := 0.6
var tyre_pitch_reference := 45.0
var tyre_pitch_gain := 0.2

# [BACKFIRE]
var backfire_max_gas := 0.4
var backfire_min_rpm := 3500.0
var backfire_max_rpm := 15000.0
var backfire_trigger_gas := 0.8
var backfire_volume_in := 1.0
var backfire_volume_out := 0.5

# [BODY_WORK]
var bodywork_min := 0.2
var bodywork_gain := 1.0

# [GEAR_EXT] / [ENGINE]
var gear_distance_scale := 7.0
## `[ENGINE] POSITION=front`；默认排气在车尾。
var engine_position_front := false

# sfx/engine.ini + engineINT.ini
var engine_mix_volume_exterior := 1.0
var engine_mix_volume_cockpit := 0.75
var engine_crossfade_exterior := 500.0
var engine_crossfade_cockpit := 400.0
var cockpit_occlusion := 0.65
var engine_distance_scale := 6.0
var max_boost_bar := 0.0
var pedal_gamma := 0.5
var coast_gamma := 1.1


static func for_car_dir(car_root: String, ac_car = null) -> FmodSoundConfig:
	var config := FmodSoundConfig.new()
	var root := car_root.trim_suffix("/")
	var sounds_text := ""
	var from_archive := false
	var loose := root.path_join("data/sounds.ini")
	if FileAccess.file_exists(loose):
		sounds_text = FileAccess.get_file_as_string(loose)
	elif ac_car != null and ac_car.has_method("read_data_text"):
		sounds_text = String(ac_car.read_data_text("sounds.ini"))
		from_archive = not sounds_text.is_empty()
	elif FileAccess.file_exists(root.path_join("data.acd")) \
			and ClassDB.class_exists("AcCar"):
		var opened: Variant = ClassDB.instantiate("AcCar")
		if opened != null and opened.open(root):
			sounds_text = String(opened.read_data_text("sounds.ini"))
			from_archive = not sounds_text.is_empty()
		opened = null
	if not sounds_text.is_empty():
		if from_archive:
			var scored := FmodSoundConfig.from_ini_scored(sounds_text)
			if scored.matched >= MIN_RECOGNISED_KEYS and FmodSoundConfig.looks_like_text(sounds_text):
				config = scored.config
		else:
			config = FmodSoundConfig.from_ini(sounds_text)
	for pair in [["sfx/engine.ini", false], ["sfx/engineINT.ini", true]]:
		var file: String = pair[0]
		var path := root.path_join(file)
		if FileAccess.file_exists(path):
			config.apply_engine_ini(FileAccess.get_file_as_string(path), bool(pair[1]))
	return config


static func from_ini(text: String) -> FmodSoundConfig:
	return from_ini_scored(text).config


## 返回 `{ "config": FmodSoundConfig, "matched": int }`，用于识别解密失败的 ACD。
static func from_ini_scored(text: String) -> Dictionary:
	var config := FmodSoundConfig.new()
	var section := ""
	var matched := 0
	for raw_line in text.split("\n"):
		var line := raw_line.strip_edges()
		if line.is_empty() or line.begins_with(";") or line.begins_with("#") \
				or line.begins_with("//"):
			continue
		if line.begins_with("[") and line.ends_with("]"):
			section = line.substr(1, line.length() - 2).strip_edges().to_upper()
			continue
		var eq := line.find("=")
		if eq < 0:
			continue
		var key := line.substr(0, eq).strip_edges()
		var value := line.substr(eq + 1).strip_edges()
		if config.apply(section, key, value):
			matched += 1
	return {"config": config, "matched": matched}


func apply(section: String, key: String, raw_value: String) -> bool:
	var value := raw_value.split(";")[0].strip_edges()
	var token := key.strip_edges().to_upper()
	var number := _parse_number(value)
	match [section, token]:
		["SKIDS", "ENTRY_POINT"]:
			return _set_num("skid_entry_point", number)
		["SKIDS", "MIX_VOLUME"]:
			return _set_num("skid_mix_volume", number)
		["SKIDS", "PITCH_BASE"]:
			return _set_num("skid_pitch_base", number)
		["SKIDS", "PITCH_GAIN"]:
			return _set_num("skid_pitch_gain", number)
		["WIND", "SPEED_GAIN_0"]:
			return _set_num("wind_speed_gain_0", number)
		["WIND", "SPEED_GAIN_1"]:
			return _set_num("wind_speed_gain_1", number)
		["WIND", "VOLUME_GAIN"]:
			return _set_num("wind_volume_gain", number)
		["WIND", "PITCH_REFERENCE"]:
			return _set_num("wind_pitch_reference", number)
		["WIND", "PITCH_GAIN"]:
			return _set_num("wind_pitch_gain", number)
		["TYRE_ROLLING", "SPEED_GAIN_0"]:
			return _set_num("tyre_speed_gain_0", number)
		["TYRE_ROLLING", "SPEED_GAIN_1"]:
			return _set_num("tyre_speed_gain_1", number)
		["TYRE_ROLLING", "VOLUME_GAIN"]:
			return _set_num("tyre_volume_gain", number)
		["TYRE_ROLLING", "PITCH_REFERENCE"]:
			return _set_num("tyre_pitch_reference", number)
		["TYRE_ROLLING", "PITCH_GAIN"]:
			return _set_num("tyre_pitch_gain", number)
		["BACKFIRE", "MAXGAS"]:
			return _set_num("backfire_max_gas", number)
		["BACKFIRE", "MINRPM"]:
			return _set_num("backfire_min_rpm", number)
		["BACKFIRE", "MAXRPM"]:
			return _set_num("backfire_max_rpm", number)
		["BACKFIRE", "TRIGGERGAS"]:
			return _set_num("backfire_trigger_gas", number)
		["BACKFIRE", "VOLUME_IN"]:
			return _set_num("backfire_volume_in", number)
		["BACKFIRE", "VOLUME_OUT"]:
			return _set_num("backfire_volume_out", number)
		["BODY_WORK", "MIN"]:
			return _set_num("bodywork_min", number)
		["BODY_WORK", "GAIN"]:
			return _set_num("bodywork_gain", number)
		["GEAR_EXT", "DISTANCE_SCALE"]:
			return _set_num("gear_distance_scale", number)
		["ENGINE", "POSITION"]:
			engine_position_front = value.to_lower() == "front"
			return true
	return false


func apply_engine_ini(text: String, cockpit: bool) -> int:
	var section := ""
	var applied := 0
	for raw_line in text.split("\n"):
		var line := raw_line.strip_edges()
		if line.is_empty() or line.begins_with("//") or line.begins_with(";") \
				or line.begins_with("#"):
			continue
		if line.begins_with("[") and line.ends_with("]"):
			section = line.substr(1, line.length() - 2).strip_edges().to_upper()
			continue
		var eq := line.find("=")
		if eq < 0:
			continue
		var raw := line.substr(eq + 1)
		# 两种行尾注释都可能出现：`6 // VOLUME SCALING`、`0.5 ; gas mix`。
		var cut := raw.find("//")
		if cut >= 0:
			raw = raw.substr(0, cut)
		cut = raw.find(";")
		if cut >= 0:
			raw = raw.substr(0, cut)
		var number := _parse_number(raw.strip_edges())
		if is_nan(number):
			continue
		var token := line.substr(0, eq).strip_edges().to_upper()
		var recognised := true
		match [section, token]:
			["HEADER", "MIX_VOLUME"]:
				if cockpit:
					engine_mix_volume_cockpit = number
				else:
					engine_mix_volume_exterior = number
			["HEADER", "CROSSFADE_RANGE"]:
				if cockpit:
					engine_crossfade_cockpit = number
				else:
					engine_crossfade_exterior = number
			["HEADER", "COCKPIT_OCCLUSION"]:
				cockpit_occlusion = number
			["HEADER", "DISTANCE_SCALE"]:
				engine_distance_scale = number
			["PEDAL_MIX", "GAMMA"]:
				pedal_gamma = number
			["PEDAL_MIX", "COAST_GAMMA"]:
				coast_gamma = number
			_:
				if section.begins_with("TURBO") and token == "MAX_BOOST":
					max_boost_bar = maxf(max_boost_bar, number)
				else:
					recognised = false
		if recognised:
			applied += 1
	return applied


func mix_volume(cockpit: bool) -> float:
	return engine_mix_volume_cockpit if cockpit else engine_mix_volume_exterior


func wind_volume(speed_ms: float) -> float:
	var v := maxf(speed_ms, 0.0)
	return minf(wind_speed_gain_0 * v + wind_speed_gain_1 * v * v, wind_volume_gain)


func tyre_volume(speed_ms: float) -> float:
	var v := maxf(speed_ms, 0.0)
	return minf(tyre_speed_gain_0 * v + tyre_speed_gain_1 * v * v, tyre_volume_gain)


func speed_pitch(speed_ms: float, reference: float, gain: float) -> float:
	if reference <= 0.0:
		return 1.0
	return clampf(1.0 + gain * (maxf(speed_ms, 0.0) / reference - 1.0), 0.5, 2.0)


static func looks_like_text(text: String) -> bool:
	var total: int = maxi(text.length(), 1)
	var bad := 0
	for index in text.length():
		var code := text.unicode_at(index)
		if code == 0xFFFD or (code < 32 and code != 9 and code != 10 and code != 13) \
				or code == 127:
			bad += 1
	return bad * 20 <= total


static func _parse_number(text: String) -> float:
	if not text.is_valid_float():
		return NAN
	var value := text.to_float()
	return value if is_finite(value) else NAN


func _set_num(property: String, number: float) -> bool:
	if is_nan(number):
		return false
	set(property, number)
	return true
