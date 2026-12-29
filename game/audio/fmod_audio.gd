class_name FmodAudio
extends Node
## 基于 fmod-gdextension（FmodServer）的车辆音频运行时。
##
## 取代原先的 Rust `FmodSystem` / `vettura-audio`：
## - 事件查表、实例生命周期、参数转发、3D 属性、车体遮挡与总线音量都在这里；
## - FMOD 输出走 Godot Audio Bus（项目设置 `Fmod/Mixer/output/*`，On Demand），
##   MovieWriter 录制的 AVI 自带 PCM 音轨，不再需要 WavWriterNRT / 单独 WAV。

const MASTER_BANK := "common.bank"
const STRINGS_BANK := "common.strings.bank"
const DEFAULT_MASTER_GAIN_DB := -3.0
const AIR_DENSITY := 1.2102
const ENGINE_ANCHOR_M := 2.4
const COCKPIT_ANCHOR_M := 0.5
const BODY_HALF_LENGTH := 2.2
const BODY_HALF_WIDTH := 0.95
const BODY_HALF_HEIGHT := 0.55
const BODY_CENTER_HEIGHT := 0.55
const BODY_OCCLUSION := 0.55
const DEFAULT_MAX_BOOST_BAR := 1.5
const MAX_ONESHOTS := 48
const CONTINUOUS_ROLES := [
	"engine_ext", "engine_int", "skid_ext", "skid_int",
	"wind", "wheel", "transmission", "turbo",
]
const ENGINE_BUSES := [
	"bus:/grp_engine_ext", "bus:/grp_engine_int", "bus:/grp_gear_ext",
	"bus:/grp_gear_int", "bus:/grp_transmission", "bus:/grp_turbo", "bus:/grp_limiter",
]
const TYRE_BUSES := [
	"bus:/grp_skid_ext", "bus:/grp_skid_int", "bus:/grp_wheel_open",
	"bus:/grp_wheel_closed", "bus:/grp_surfaces",
]
const EFFECT_BUSES := [
	"bus:/grp_backfire_ext", "bus:/grp_backfire_int", "bus:/grp_bodywork",
	"bus:/grp_collisions", "bus:/grp_door", "bus:/grp_horn",
	"bus:/grp_tractioncontrol_ext", "bus:/grp_tractioncontrol_int",
]

var _last_error := ""
var _started := false
var _master_banks: Array = []
var _master_bank := ""
var _master_loaded := false
var _car_bank = null
var _car_bank_path := ""
var _voices: Dictionary = {}
var _events: Array = []
var _loops: Dictionary = {}
var _oneshots: Array = []
var _held: Dictionary = {}
var _mix := {"master": 1.0, "engine": 1.0, "tyres": 1.0, "effects": 1.0}
var _car_id := ""
var _cockpit := false
var _params := {
	"rpm": 0.0, "throttle": 0.0, "load": 0.0, "speed": 0.0, "gear": 0,
	"slip": 0.0, "brake": 0.0, "tyre_load": 0.0, "turbo_bar": 0.0,
}
var _last_throttle := 0.0
var _last_gear := 0
var _last_limiter_msec := -100000
var _spatial_occlusion := 0.0
var _distance_scale := 1.0
var _car_pos := Vector3.ZERO
var _car_forward := Vector3(0.0, 0.0, -1.0)
var _listener_pos := Vector3.ZERO
var _listener_forward := Vector3(0.0, 0.0, -1.0)
var _listener_up := Vector3.UP
var _prev_car_pos: Variant = null
var _prev_car_msec := 0
var _prev_listener_pos: Variant = null
var _prev_listener_msec := 0
var _car_velocity := Vector3.ZERO
var _listener_velocity := Vector3.ZERO
var _last_rolloff := 0.0
var _body_occlusion_strength := BODY_OCCLUSION
var _redline_rpm := 0.0
var _master_gain_db := DEFAULT_MASTER_GAIN_DB
var _godot_routed := true
var _summary := ""
var _sound: FmodSoundConfig = FmodSoundConfig.new()


func _init() -> void:
	_master_bank = OS.get_environment("VETTURA_MASTER_BANK")
	var gain := OS.get_environment("VETTURA_AUDIO_GAIN_DB")
	if gain.is_valid_float() and is_finite(gain.to_float()):
		_master_gain_db = gain.to_float()
	var occ := OS.get_environment("VETTURA_AUDIO_BODY_OCCLUSION")
	if occ.is_valid_float() and is_finite(occ.to_float()):
		_body_occlusion_strength = clampf(occ.to_float(), 0.0, 1.0)
	_godot_routed = int(ProjectSettings.get_setting("Fmod/Mixer/output/routing", 0)) == 1


func _process(_delta: float) -> void:
	if _started:
		_update_runtime()


func _exit_tree() -> void:
	if _started:
		_stop_car()


func is_linked() -> bool:
	return ClassDB.class_exists("FmodServer") and ClassDB.class_exists("FmodEvent")


func is_ready() -> bool:
	return _started


func last_error() -> String:
	return _last_error


func summary() -> String:
	return _summary


func car_id() -> String:
	return _car_id


func event_count() -> int:
	return _events.size()


func event_names() -> PackedStringArray:
	var names := PackedStringArray()
	for entry: Dictionary in _events:
		names.append(String(entry.name))
	return names


func event_name(index: int) -> String:
	if index < 0 or index >= _events.size():
		return ""
	return String(_events[index].name)


func event_guid(index: int) -> String:
	if index < 0 or index >= _events.size():
		return ""
	return String(_events[index].guid)


func soundbank_path() -> String:
	return _car_bank_path


func start(_max_channels: int = 96) -> bool:
	if not is_linked():
		return _fail("FMOD GDExtension 未加载（FmodServer 不存在）")
	# 插件在模块初始化时已按项目设置启动；这里只登记就绪状态。
	FmodServer.set_listener_number(1)
	_started = true
	_last_error = ""
	return true


func set_master_bank(path: String) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	if path.is_empty():
		return _fail("master bank path is empty")
	_master_bank = path
	return true


func use_bundled_master_bank() -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	var found := _find_master_bank()
	if found.is_empty():
		return false
	_master_bank = found
	return true


func load_car_path(car_root: String, ac_car = null) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready; call start() first")
	_stop_car()
	var manifest := _discover_manifest(car_root)
	if manifest.is_empty():
		return false
	_sound = FmodSoundConfig.for_car_dir(String(manifest.root), ac_car)
	if not _ensure_master():
		return false
	var bank_path: String = manifest.bank_path
	var bank = FmodServer.load_bank(bank_path, FmodBank.StudioLoadBankFlags.NORMAL)
	if bank == null or not bank.is_valid():
		return _fail("加载车 bank 失败：%s" % bank_path)
	_car_bank = bank
	_car_bank_path = bank_path
	_events = manifest.events
	var missing: Array = []
	for entry: Dictionary in _events:
		var description = null
		var guid: String = entry.guid
		if FmodServer.check_event_guid(guid):
			description = FmodServer.get_event_from_guid(guid)
		if description == null:
			var event_path := "event:/" + String(entry.path)
			if FmodServer.check_event_path(event_path):
				description = FmodServer.get_event(event_path)
		if description == null:
			missing.append(String(entry.name))
			continue
		var params := PackedStringArray()
		var count: int = description.get_parameter_count()
		for index in count:
			var parameter = description.get_parameter_by_index(index)
			if parameter != null and not parameter.is_read_only():
				params.append(parameter.get_name())
		_voices[String(entry.name)] = {
			"role": _role_of(String(entry.name)),
			"description": description,
			"params": params,
		}
	_car_id = String(manifest.car_id)
	_spawn_loops()
	var continuous := 0
	for name in _loops:
		continuous += 1
	_summary = "studio: %d 事件（%d 常驻）" % [_voices.size(), continuous]
	if not missing.is_empty():
		_summary += "，%d 条查不到：%s" % [missing.size(), ",".join(missing)]
	return true


func stop() -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	_stop_car()
	return true


func set_view(cockpit: bool) -> bool:
	_cockpit = cockpit
	return true


func set_redline_rpm(rpm: float) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	_redline_rpm = rpm if is_finite(rpm) and rpm > 0.0 else 0.0
	return true


func set_vehicle_state(state: Dictionary) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	for key in ["rpm", "throttle", "load", "speed", "gear", "slip", "brake", "tyre_load", "turbo_bar"]:
		if not state.has(key):
			continue
		var raw = state[key]
		if typeof(raw) != TYPE_FLOAT and typeof(raw) != TYPE_INT:
			continue
		var value := float(raw)
		if not is_finite(value):
			continue
		if key == "gear":
			_params.gear = int(round(value))
		else:
			_params[key] = value
	return true


func set_spatial(car: Transform3D, listener: Transform3D, distance_scale: float) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	_car_pos = car.origin
	_car_forward = _normalize_or(-car.basis.z, Vector3(0.0, 0.0, -1.0))
	_listener_pos = listener.origin
	_listener_forward = _normalize_or(-listener.basis.z, Vector3(0.0, 0.0, -1.0))
	_listener_up = _normalize_or(listener.basis.y, Vector3.UP)
	_distance_scale = distance_scale
	return true


func set_occlusion(value: float) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	_spatial_occlusion = clampf(value, 0.0, 1.0)
	return true


func set_volume(group: String, volume: float) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	var level := clampf(volume, 0.0, 1.0) if is_finite(volume) else 1.0
	if not _mix.has(group):
		return _fail("未知音量分组：%s" % group)
	_mix[group] = level
	_apply_mix()
	return true


func set_paused(paused: bool) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	var bus = FmodServer.get_bus("bus:/")
	if bus != null:
		bus.paused = paused
	return true


func start_event(name: String) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	if _held.has(name):
		return true
	var voice: Dictionary = _voices.get(name, {})
	if voice.is_empty() or _is_continuous(String(voice.role)):
		return true
	var instance = _create_instance(voice.description)
	if instance == null:
		return true
	var anchor := _engine_anchor()
	_set_event_3d(instance, anchor)
	instance.volume = 1.0 - _instance_occlusion(anchor)
	instance.start()
	if int(instance.get_playback_state()) != FmodEvent.StudioPlaybackState.PLAYBACK_STOPPED:
		_held[name] = instance
	else:
		instance.release()
	return true


func stop_event(name: String) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	if _held.has(name):
		var instance = _held[name]
		_held.erase(name)
		if instance != null:
			instance.stop(FmodEvent.StudioStopMode.IMMEDIATE)
			instance.release()
	return true


func trigger_event(name: String) -> bool:
	if not _started:
		return _fail("FMOD runtime is not ready")
	_play(name, [["state", 1.0]], 1.0, false)
	return true


func peak_db() -> float:
	if not _started or not ClassDB.class_exists("AudioServer"):
		return -INF
	var bus := AudioServer.get_bus_index("Master")
	if bus < 0:
		return -INF
	# headless 的 Dummy 驱动下 Master 只有一个声道，右声道读数会越界。
	return AudioServer.get_bus_peak_volume_left_db(bus, 0)


# ------------------------------------------------------------------ 每帧更新

func _update_runtime() -> void:
	_reap_oneshots()
	_trigger_state_events()
	_update_space()
	_update_loops()
	_update_oneshots()


func _reap_oneshots() -> void:
	var alive: Array = []
	for shot: Dictionary in _oneshots:
		var instance = shot.instance
		if instance == null:
			continue
		if int(instance.get_playback_state()) == FmodEvent.StudioPlaybackState.PLAYBACK_STOPPED:
			instance.release()
		else:
			alive.append(shot)
	_oneshots = alive


func _trigger_state_events() -> void:
	var gear: int = int(_params.gear)
	if gear != _last_gear and gear != 0 and _last_gear != 0:
		var state := 1.0 if gear > _last_gear else 0.0
		var gear_event := "gear_int" if _cockpit else "gear_ext"
		_play(gear_event, [["state", state]], 1.0, true)
	_last_gear = gear

	var throttle: float = float(_params.throttle)
	if _last_throttle > _sound.backfire_trigger_gas \
			and throttle < _sound.backfire_max_gas \
			and float(_params.rpm) >= _sound.backfire_min_rpm \
			and float(_params.rpm) <= _sound.backfire_max_rpm:
		var backfire_event := "backfire_int" if _cockpit else "backfire_ext"
		_play(backfire_event, [["throttle", throttle]], _sound.backfire_volume_out, true)
	_last_throttle = throttle

	if _redline_rpm > 0.0 and float(_params.rpm) >= _redline_rpm - 25.0:
		var now := Time.get_ticks_msec()
		if _last_limiter_msec < 0 or now - _last_limiter_msec >= 120:
			_play("limiter", [], 1.0, true)
			_last_limiter_msec = now
	else:
		_last_limiter_msec = -100000


func _update_space() -> void:
	var now := Time.get_ticks_msec()
	_car_velocity = _estimate_velocity(_prev_car_pos, _prev_car_msec, _car_pos, now)
	_prev_car_pos = _car_pos
	_prev_car_msec = now
	_listener_velocity = _estimate_velocity(_prev_listener_pos, _prev_listener_msec, _listener_pos, now)
	_prev_listener_pos = _listener_pos
	_prev_listener_msec = now

	var scale := clampf(_distance_scale, 0.01, 64.0)
	if absf(scale - _last_rolloff) > 1e-4:
		FmodServer.set_spatialization(1.0, scale)
		_last_rolloff = scale
	FmodServer.set_listener_transform_3d(0, _look_transform(_listener_pos, _listener_forward, _listener_up))


func _estimate_velocity(previous: Variant, previous_msec: int, position: Vector3, now_msec: int) -> Vector3:
	if previous == null:
		return Vector3.ZERO
	var dt := float(now_msec - previous_msec) / 1000.0
	if dt >= 0.001 and dt < 0.5:
		var velocity: Vector3 = (position - previous) / dt
		velocity.x = clampf(velocity.x, -200.0, 200.0)
		velocity.y = clampf(velocity.y, -200.0, 200.0)
		velocity.z = clampf(velocity.z, -200.0, 200.0)
		return velocity
	return Vector3.ZERO


func _update_loops() -> void:
	var speed_ms := float(_params.speed) / 3.6
	var rpm_norm := clampf(float(_params.rpm) / 9000.0, 0.0, 1.0)
	var speed_norm := clampf(float(_params.speed) / 300.0, 0.0, 1.0)
	var engine_volume := _sound.mix_volume(_cockpit)
	var explicit := clampf(_spatial_occlusion, 0.0, 1.0)
	var gain := 1.0 - explicit
	var anchor := _engine_anchor()
	var engine_occlusion := maxf(explicit, _body_occlusion(anchor))
	var max_boost := _sound.max_boost_bar if _sound.max_boost_bar > 0.0 else DEFAULT_MAX_BOOST_BAR

	for name in _loops:
		var voice: Dictionary = _voices.get(name, {})
		var instance = _loops[name]
		if voice.is_empty() or instance == null:
			continue
		var role: String = voice.role
		match role:
			"engine_ext", "engine_int":
				var active := (role == "engine_ext") != _cockpit
				_voice_set(voice, instance, "rpms", float(_params.rpm))
				_voice_set(voice, instance, "throttle", float(_params.throttle))
				_set_event_3d(instance, anchor)
				var occlusion := engine_occlusion if role == "engine_ext" else explicit
				instance.volume = engine_volume * (1.0 - occlusion) if active else 0.0
			"skid_ext", "skid_int":
				var active := (role == "skid_ext") != _cockpit
				var slip_norm := clampf((float(_params.slip) - 0.05) / 0.30, 0.0, 1.0)
				var load_gate := 1.0
				if float(_params.tyre_load) > 0.0:
					load_gate = clampf((float(_params.tyre_load) - _sound.skid_entry_point)
							/ maxf(1.0 - _sound.skid_entry_point, 0.05), 0.0, 1.0)
				var pitch := clampf(_sound.skid_pitch_base + _sound.skid_pitch_gain * speed_norm,
						0.3, 2.0)
				instance.pitch = pitch
				_set_event_3d(instance, _car_pos)
				instance.volume = (_sound.skid_mix_volume * slip_norm * load_gate * gain) if active else 0.0
			"wind":
				_voice_set(voice, instance, "speed", float(_params.speed))
				_voice_set(voice, instance, "air_pressure", AIR_DENSITY)
				instance.pitch = _sound.speed_pitch(speed_ms, _sound.wind_pitch_reference,
						_sound.wind_pitch_gain)
				_set_event_3d(instance, _car_pos)
				instance.volume = _sound.wind_volume(speed_ms) * gain
			"wheel":
				_voice_set(voice, instance, "speed", float(_params.speed))
				_voice_set(voice, instance, "brake", float(_params.brake))
				instance.pitch = _sound.speed_pitch(speed_ms, _sound.tyre_pitch_reference,
						_sound.tyre_pitch_gain)
				_set_event_3d(instance, _car_pos)
				instance.volume = _sound.tyre_volume(speed_ms) * gain
			"transmission":
				_voice_set(voice, instance, "drivetrain_speed", float(_params.speed))
				_voice_set(voice, instance, "throttle", float(_params.throttle))
				_set_event_3d(instance, _car_pos)
				instance.volume = gain
			"turbo":
				var boost := float(_params.throttle) * rpm_norm
				if float(_params.turbo_bar) > 0.0:
					boost = clampf(float(_params.turbo_bar) / max_boost, 0.0, 1.0)
				_voice_set(voice, instance, "boost", boost)
				_voice_set(voice, instance, "bov", 0.0)
				_set_event_3d(instance, _car_pos)
				instance.volume = gain


func _update_oneshots() -> void:
	var anchor := _engine_anchor()
	var gain := 1.0 - _instance_occlusion(anchor)
	for shot: Dictionary in _oneshots:
		var instance = shot.instance
		if instance == null:
			continue
		instance.volume = float(shot.base_volume) * gain
		_set_event_3d(instance, anchor)
	for name in _held:
		var instance = _held[name]
		if instance == null:
			continue
		instance.volume = gain
		_set_event_3d(instance, anchor)


# ------------------------------------------------------------------ 事件与实例

func _play(name: String, params: Array, volume: float, create_always: bool) -> void:
	var voice: Dictionary = _voices.get(name, {})
	if voice.is_empty():
		return
	if not create_always and _is_continuous(String(voice.role)):
		return
	var instance = _create_instance(voice.description)
	if instance == null:
		return
	for pair in params:
		_voice_set(voice, instance, String(pair[0]), float(pair[1]))
	var anchor := _engine_anchor()
	_set_event_3d(instance, anchor)
	instance.volume = volume * (1.0 - _instance_occlusion(anchor))
	instance.start()
	if int(instance.get_playback_state()) != FmodEvent.StudioPlaybackState.PLAYBACK_STOPPED:
		_push_oneshot(instance, volume)
	else:
		instance.release()


func _push_oneshot(instance, base_volume: float) -> void:
	if _oneshots.size() >= MAX_ONESHOTS:
		var oldest: Dictionary = _oneshots.pop_front()
		if oldest.instance != null:
			oldest.instance.stop(FmodEvent.StudioStopMode.IMMEDIATE)
			oldest.instance.release()
	_oneshots.append({"instance": instance, "base_volume": base_volume})


func _create_instance(description):
	return FmodServer.create_event_instance_from_description(description)


func _voice_set(voice: Dictionary, instance, name: String, value: float) -> void:
	if not is_finite(value):
		return
	if String(name) in voice.params:
		instance.set_parameter_by_name(name, value)


func _spawn_loops() -> void:
	for name in _voices:
		var voice: Dictionary = _voices[name]
		if not _is_continuous(String(voice.role)):
			continue
		var instance = _create_instance(voice.description)
		if instance == null:
			continue
		voice.description.load_sample_data()
		instance.start()
		if int(instance.get_playback_state()) == FmodEvent.StudioPlaybackState.PLAYBACK_STOPPED:
			instance.release()
			continue
		instance.volume = 0.0
		_loops[name] = instance


func _stop_car() -> void:
	for name in _loops:
		var instance = _loops[name]
		if instance != null:
			instance.stop(FmodEvent.StudioStopMode.IMMEDIATE)
			instance.release()
	_loops.clear()
	for shot: Dictionary in _oneshots:
		var instance = shot.instance
		if instance != null:
			instance.stop(FmodEvent.StudioStopMode.IMMEDIATE)
			instance.release()
	_oneshots.clear()
	for name in _held:
		var instance = _held[name]
		if instance != null:
			instance.stop(FmodEvent.StudioStopMode.IMMEDIATE)
			instance.release()
	_held.clear()
	# 插件这一版没有绑定 FmodServer.unload_bank：停止并释放全部实例，旧 bank
	# 留在 Fmod 缓存里（换车不重复加载同路径；同一局内反复换车才累积）。
	_car_bank = null
	_car_bank_path = ""
	_voices.clear()
	_events.clear()
	_car_id = ""
	_summary = ""
	_last_gear = 0
	_last_throttle = 0.0
	_last_limiter_msec = -100000
	_loops.clear()


# ------------------------------------------------------------------ 空间与遮挡

func _engine_anchor() -> Vector3:
	var forward := _normalize_or(_car_forward, Vector3(0.0, 0.0, -1.0))
	var sign := 1.0 if _sound.engine_position_front else -1.0
	var base := _listener_pos if _cockpit else _car_pos
	var distance_m := COCKPIT_ANCHOR_M if _cockpit else ENGINE_ANCHOR_M
	return base + forward * (sign * distance_m)


func _set_event_3d(instance, position: Vector3) -> void:
	instance.transform_3d = _look_transform(position, _car_forward, Vector3.UP)
	instance.velocity_3d = _car_velocity


func _body_occlusion(anchor: Vector3) -> float:
	if _body_occlusion_strength <= 0.0:
		return 0.0
	var forward := _normalize_or(_car_forward, Vector3(0.0, 0.0, -1.0))
	var right := _normalize_or(forward.cross(Vector3.UP), Vector3(1.0, 0.0, 0.0))
	var up := right.cross(forward)
	var origin := _car_pos + up * BODY_CENTER_HEIGHT
	var half := Vector3(BODY_HALF_WIDTH, BODY_HALF_HEIGHT, BODY_HALF_LENGTH)
	var listener := _to_body_local(_listener_pos - origin, right, up, forward)
	var local_anchor := _to_body_local(anchor - origin, right, up, forward)
	if _inside_box(listener, half) or _inside_box(local_anchor, half):
		return 0.0
	return _body_occlusion_strength if _segment_hits_box(listener, local_anchor, half) else 0.0


func _instance_occlusion(anchor: Vector3) -> float:
	return maxf(clampf(_spatial_occlusion, 0.0, 1.0), _body_occlusion(anchor))


func _to_body_local(delta: Vector3, right: Vector3, up: Vector3, forward: Vector3) -> Vector3:
	return Vector3(delta.dot(right), delta.dot(up), delta.dot(forward))


func _inside_box(point: Vector3, half: Vector3) -> bool:
	return absf(point.x) <= half.x and absf(point.y) <= half.y and absf(point.z) <= half.z


func _segment_hits_box(a: Vector3, b: Vector3, half: Vector3) -> bool:
	var enter := 0.0
	var exit := 1.0
	var aa := [a.x, a.y, a.z]
	var bb := [b.x, b.y, b.z]
	var hh := [half.x, half.y, half.z]
	for axis in 3:
		var a_axis: float = aa[axis]
		var b_axis: float = bb[axis]
		var extent: float = hh[axis]
		var direction: float = b_axis - a_axis
		if absf(direction) < 1e-6:
			if absf(a_axis) > extent:
				return false
			continue
		var near: float = (-extent - a_axis) / direction
		var far: float = (extent - a_axis) / direction
		if near > far:
			var swap: float = near
			near = far
			far = swap
		enter = maxf(enter, near)
		exit = minf(exit, far)
		if enter > exit:
			return false
	return true


func _look_transform(position: Vector3, forward: Vector3, up: Vector3) -> Transform3D:
	var direction := _normalize_or(forward, Vector3(0.0, 0.0, -1.0))
	var up_hint := _normalize_or(up, Vector3.UP)
	if absf(direction.dot(up_hint)) > 0.999:
		up_hint = Vector3(0.0, 0.0, 1.0) if absf(direction.z) < 0.9 else Vector3(1.0, 0.0, 0.0)
	return Transform3D(Basis.looking_at(direction, up_hint), position)


# ------------------------------------------------------------------ 总线与电平

## master bank 的位置因平台/安装方式而异：
## - 桌面开发机：res://bundled/audio 或 .cache/ac/sfx；
## - 桌面导出版：可执行文件旁的 bundled/audio；
## - Android：`--no-bundle` 的 CI 包没有内置音频，玩家把 bundled/ 或 AC 的
##   content/ 放进自选的共享模组根目录（`<root>/mods/bundled/audio/` 或任意
##   车包里的 `content/sfx/`），`user://mods/bundled` 并不在共享存储里。
static var _master_bank_cache := ""

func _master_bank_bases() -> Array:
	var bases: Array = []
	var mod_roots := get_node_or_null("/root/ModRoots")
	if mod_roots != null:
		if mod_roots.has_method("mods_dir"):
			var shared_mods := String(mod_roots.call("mods_dir"))
			if not shared_mods.is_empty():
				bases.append(shared_mods)
		if mod_roots.has_method("root"):
			var shared_root := String(mod_roots.call("root"))
			if not shared_root.is_empty() and not bases.has(shared_root):
				bases.append(shared_root)
	var exe_dir := OS.get_executable_path().get_base_dir()
	for extra in ["user://mods", "res://mods", exe_dir.path_join("mods")]:
		if not bases.has(extra) and DirAccess.dir_exists_absolute(extra):
			bases.append(extra)
	return bases

func _find_master_bank() -> String:
	if not _master_bank_cache.is_empty() and FileAccess.file_exists(_master_bank_cache):
		return _master_bank_cache
	var exe_dir := OS.get_executable_path().get_base_dir()
	var candidates: Array = [
		"user://mods/bundled/audio/common.bank",
		"res://bundled/audio/common.bank",
		exe_dir.path_join("bundled/audio/common.bank"),
		exe_dir.path_join("common.bank"),
		ProjectSettings.globalize_path("res://.cache/ac/sfx/common.bank"),
	]
	for base in _master_bank_bases():
		var b := String(base)
		candidates.append_array([
			b.path_join("bundled/audio/common.bank"),
			b.path_join("mods/bundled/audio/common.bank"),
			b.path_join("audio/common.bank"),
			b.path_join("content/sfx/common.bank"),
			b.path_join("assettocorsa/content/sfx/common.bank"),
		])
	for candidate in candidates:
		if FileAccess.file_exists(candidate):
			_master_bank_cache = candidate
			return candidate
	# 深层的 mod 包（例如 `mods/某车包/assettocorsa/content/sfx/`）：有限深度递归兜底。
	for base in _master_bank_bases():
		var found := _find_common_bank_recursive(String(base), 0)
		if not found.is_empty():
			_master_bank_cache = found
			return found
	return ""

func _find_common_bank_recursive(directory: String, depth: int) -> String:
	if depth > 8 or not DirAccess.dir_exists_absolute(directory):
		return ""
	var direct := directory.path_join(MASTER_BANK)
	if FileAccess.file_exists(direct):
		return direct
	var dir := DirAccess.open(directory)
	if dir == null:
		return ""
	dir.list_dir_begin()
	var names: Array = []
	var name := dir.get_next()
	while not name.is_empty():
		if not name.begins_with(".") and dir.current_is_dir():
			names.append(name)
		name = dir.get_next()
	dir.list_dir_end()
	for child in names:
		var found := _find_common_bank_recursive(directory.path_join(String(child)), depth + 1)
		if not found.is_empty():
			return found
	return ""


func _ensure_master() -> bool:
	if _master_loaded:
		return true
	var path := ""
	if not _master_bank.is_empty() and FileAccess.file_exists(_master_bank):
		path = _master_bank
	else:
		path = _find_master_bank()
	if path.is_empty():
		return _fail("MissingBank: 找不到 common.bank（master bank）；"
				+ "请把 bundled/audio/ 或 AC 的 content/sfx/common.bank + common.strings.bank "
				+ "放到 <模组根目录>/mods/bundled/audio/，或随车包放在 content/sfx/ 下")
	# 必须先加载 strings bank：插件在 bank 加载时按 wrapper 的 getPath() 建
	# 路径→GUID 表，master bank 只有趁 strings 表已就位才能被 `get_bus("bus:/…")`
	# 按路径找到（上游测试也按 Master.strings → Master 的顺序加载）。
	var parent := path.get_base_dir()
	var strings := parent.path_join(STRINGS_BANK)
	if FileAccess.file_exists(strings):
		var strings_bank = FmodServer.load_bank(strings, FmodBank.StudioLoadBankFlags.NORMAL)
		if strings_bank != null and strings_bank.is_valid():
			_master_banks.append(strings_bank)
	var bank = FmodServer.load_bank(path, FmodBank.StudioLoadBankFlags.NORMAL)
	if bank == null or not bank.is_valid():
		return _fail("加载 master bank 失败：%s" % path)
	_master_banks.append(bank)
	_master_loaded = true
	_master_bank = path
	_apply_mix()
	return true


func _apply_mix() -> void:
	if not _master_loaded:
		return
	var master := FmodServer.get_bus("bus:/")
	if master != null:
		var player := 1.0 if _godot_routed else float(_mix.master)
		master.volume = _db_to_linear(_master_gain_db) * player
	for item in [[ENGINE_BUSES, "engine"], [TYRE_BUSES, "tyres"], [EFFECT_BUSES, "effects"]]:
		var paths: Array = item[0]
		var level := float(_mix[item[1]])
		for bus_path in paths:
			var bus = FmodServer.get_bus(bus_path)
			if bus != null:
				bus.volume = level


# ------------------------------------------------------------------ 清单与工具

func _discover_manifest(car_root: String) -> Dictionary:
	var root := car_root.trim_suffix("/")
	var sfx_dir := root.path_join("sfx")
	if not DirAccess.dir_exists_absolute(sfx_dir):
		_fail("no car sound under %s" % root)
		return {}
	var dir_id := root.get_file()
	if dir_id.is_empty():
		_fail("no car sound under %s" % root)
		return {}
	var bank_path := sfx_dir.path_join(dir_id + ".bank")
	var car_id := dir_id
	if not FileAccess.file_exists(bank_path):
		var candidates: Array = []
		var dir := DirAccess.open(sfx_dir)
		if dir == null:
			_fail("no car sound under %s" % root)
			return {}
		dir.list_dir_begin()
		var file_name := dir.get_next()
		while not file_name.is_empty():
			if not dir.current_is_dir() and file_name.ends_with(".bank") \
					and file_name != MASTER_BANK and file_name.count(".") == 1:
				candidates.append(file_name)
			file_name = dir.get_next()
		dir.list_dir_end()
		candidates.sort()
		if candidates.is_empty():
			_fail("no car bank under %s" % sfx_dir)
			return {}
		if candidates.size() > 1:
			_fail("ambiguous car banks under %s: %s" % [sfx_dir, ",".join(candidates)])
			return {}
		car_id = String(candidates[0]).get_basename()
		bank_path = sfx_dir.path_join(String(candidates[0]))
	if not _is_designer_bank(bank_path):
		_fail("UnsupportedBank: %s 不是 AC1 的 RIFF/FEV bank" % bank_path)
		return {}
	var events: Array = []
	var guids_path := sfx_dir.path_join("GUIDs.txt")
	if FileAccess.file_exists(guids_path):
		var text := FileAccess.get_file_as_string(guids_path)
		for raw_line in text.split("\n"):
			var line := raw_line.trim_prefix("\ufeff").strip_edges()
			if line.is_empty() or line.begins_with("#") or line.begins_with("//") \
					or not line.begins_with("{"):
				continue
			var close := line.find("}")
			if close <= 1:
				continue
			var guid := line.substr(1, close - 1)
			if guid.length() < 32 or guid.contains(",") \
					or guid.contains(" ") or guid.contains("\t"):
				continue
			var rest := line.substr(close + 1).strip_edges()
			if not rest.begins_with("event:"):
				continue
			var path := rest.substr(6).strip_edges().trim_prefix("/")
			var parts := path.split("/")
			var event_car := ""
			var event_name := path.get_file()
			if parts.size() >= 3 and parts[0] == "cars":
				event_car = String(parts[1])
				event_name = String(parts[2])
			if event_car != car_id:
				continue
			events.append({"name": event_name, "path": path, "guid": "{" + guid + "}"})
	return {"root": root, "car_id": car_id, "bank_path": bank_path, "events": events}


func _is_designer_bank(path: String) -> bool:
	var file := FileAccess.open(path, FileAccess.READ)
	if file == null:
		return false
	var head := file.get_buffer(12)
	file.close()
	return head.size() == 12 and head.slice(0, 4).get_string_from_ascii() == "RIFF" \
			and head.slice(8, 12).get_string_from_ascii() == "FEV "


func _role_of(name: String) -> String:
	if name in CONTINUOUS_ROLES:
		return name
	for known in ["gear_ext", "gear_int", "gear_grind", "backfire_ext", "backfire_int",
			"limiter", "horn", "door", "bodywork", "tractioncontrol_ext",
			"tractioncontrol_int"]:
		if name == known:
			return name
	return "other"


func _is_continuous(role: String) -> bool:
	return role in CONTINUOUS_ROLES


func _fail(message: String) -> bool:
	_last_error = message
	push_error("[fmod] " + message)
	return false


func _db_to_linear(db: float) -> float:
	return pow(10.0, db / 20.0)


func _normalize_or(vector: Vector3, fallback: Vector3) -> Vector3:
	if vector.length_squared() > 1e-12:
		return vector.normalized()
	return fallback
