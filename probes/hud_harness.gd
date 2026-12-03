extends Control
## 遥测 HUD 的无赛道夹具：用假世界 + 假车辆跑完两圈，截图并断言关键部件都出现过。
##
## 存在的意义：
## - HUD 的数据层依赖 WorldBody 的十几个方法，没有赛道时也能验证 layout / 数值格式；
## - 实时 delta、分段差、圈速卡、超车提示这些只在「跨线」时出现的部件，能被稳定触发；
## - 和浏览器模拟器的 HUD 沙箱同一思路：把界面从引擎里拆出来单独看。
##
## ```bash
## godot --path . res://probes/hud_harness.tscn --resolution 1920x1080
## ```
##
## 输出 `build/hud_harness_*.png`，最后一行 `[hud-harness] PASS`。

const Telemetry := preload("res://game/hud/styles/telemetry/telemetry_hud.gd")

const LAP_M := 2400.0
const SPEED_MPS := 42.0
const SIM_SPEED := 10.0
const SHOT_TIMES := [22.0, 61.0, 75.0, 115.0]
const LIGHT_SHOT_AT := 1.2

var hud: Control
var _world := FakeWorld.new()
var _cars: Array = []
var _t := 0.0
var _wall := 0.0
var _shot_lights := false
var _debugged := false
var _shots := 0
var _ok := true
var _delta_seen := false
var _card_seen := false


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	set_anchors_preset(Control.PRESET_FULL_RECT)
	_build_cars()
	hud = Telemetry.new()
	add_child(hud)
	hud.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	hud.setup(_world, _cars)
	hud.start_countdown(3.0)
	set_process(true)


func _build_cars() -> void:
	var names := ["Porsche 992 GT3 R", "BMW M4 GT3", "Ferrari 296 GT3", "Audi R8 LMS"]
	var brands := ["Porsche", "BMW", "Ferrari", "Audi"]
	for index in names.size():
		var car := FakeCar.new()
		car.name = "Car%d" % index
		car.base_progress = float(index) * 0.06
		car.is_player = index == 0
		add_child(car)
		_cars.append({
			"node": car,
			"name": names[index],
			"brand": brands[index],
			"model": names[index],
			"car_path": "",
			"is_player": index == 0,
		})
		_world.register(car, index)


func _process(delta: float) -> void:
	_wall += delta
	_t += delta * SIM_SPEED
	_world.advance(_t, _cars)
	hud.set_drive_input(
		0.5 + 0.5 * sin(_t * 0.9),
		pow(maxf(0.0, sin(_t * 0.45 + 1.2)), 3.0),
		sin(_t * 0.6) * 0.8
	)
	for entry in _cars:
		var car: FakeCar = entry["node"]
		car.telemetry_data = _telemetry(car)

	if is_finite(hud.state.delta):
		_delta_seen = true
	if hud.state.session_time < hud.state.timing_event_until:
		_card_seen = true

	if _shots == 1 and not _debugged:
		_debugged = true
		for entry in _cars:
			var node: FakeCar = entry["node"]
			print("[hud-harness] %s pos=%s prog=%.3f" % [entry["name"], node.global_position, node.progress])
		print("[hud-harness] player local of car1: %s" % (_cars[0]["node"].global_transform.affine_inverse() * _cars[1]["node"].global_position))
	if not _shot_lights and _wall >= LIGHT_SHOT_AT:
		_shot_lights = true
		_save("hud_harness_lights")
	if _shots < SHOT_TIMES.size() and _t >= float(SHOT_TIMES[_shots]):
		_save("hud_harness_%d" % _shots)
		_shots += 1
	if _shots >= SHOT_TIMES.size():
		_finish()


func _telemetry(car: FakeCar) -> Dictionary:
	var wobble := sin(_t * 0.7 + car.base_progress * 40.0)
	var speed := 150.0 + 60.0 * sin(_t * 0.13 + car.base_progress * 10.0)
	var rpm := 4200.0 + 3600.0 * (0.5 + 0.5 * sin(_t * 1.3))
	return {
		"speed_kmh": speed,
		"speed_mps": speed / 3.6,
		"rpm": rpm,
		"gear": 3 + int(floor(2.0 + 2.0 * sin(_t * 0.4))),
		"redline_rpm": 9000.0,
		"steer": sin(_t * 0.6) * 0.5,
		"tyre_temp": [88.0 + 6.0 * wobble, 92.0 - 5.0 * wobble, 76.0, 78.0],
		"tyre_surface_temp": [96.0 + 4.0 * wobble, 101.0 - 3.0 * wobble, 62.0, 64.0],
		"tyre_core_temp": [84.0 + 5.0 * wobble, 88.0 - 4.0 * wobble, 72.0, 74.0],
		"tyre_pressure": [26.4, 26.6, 25.1, 25.0],
		"tyre_ideal_pressure": 26.0,
		"tyre_optimal_temp": 90.0,
		"tyre_wear": [0.18 + 0.02 * wobble, 0.20, 0.12, 0.13],
		"brake_temp": [420.0 + 80.0 * wobble, 430.0 - 60.0 * wobble, 300.0, 310.0],
		"brake_core_temp": [500.0, 510.0, 340.0, 350.0],
		"fuel_kg": 42.0 - _t * 0.02,
		"fuel_fraction": 0.55,
		"ers_soc": 0.72,
		"ers_deploy_j": 1000.0,
		"coolant_c": 92.0,
		"oil_c": 104.0,
		"contact": PackedByteArray([1, 1, 1, 1]),
	}


func _save(suffix: String) -> void:
	var image := get_viewport().get_texture().get_image()
	var path := ProjectSettings.globalize_path("res://build/%s.png" % suffix)
	var error := image.save_png(path)
	if error != OK:
		_fail("screenshot %s failed (%d)" % [suffix, error])
	else:
		print("[hud-harness] shot %s" % path)


func _finish() -> void:
	if hud.state.best_lap <= 0.0:
		_fail("没有产生最佳圈")
	if not _delta_seen:
		_fail("实时 delta 从未出现")
	if not _card_seen:
		_fail("圈速卡从未出现")
	if HudManager.available_ids().is_empty():
		_fail("没有可用 HUD 风格")
	print("[hud-harness] %s best=%.3f delta=%.3f" % [
		"PASS" if _ok else "FAIL", hud.state.best_lap, hud.state.delta,
	])
	get_tree().quit(0 if _ok else 1)


func _fail(message: String) -> void:
	_ok = false
	push_error("[hud-harness] " + message)


# ---------------------------------------------------------------- 假世界 / 假车

class FakeCar extends Node3D:
	var base_progress := 0.0
	var is_player := false
	var telemetry_data: Dictionary = {}
	var progress := 0.0

	func telemetry() -> Dictionary:
		return telemetry_data


class FakeWorld extends RefCounted:
	var _player: FakeCar
	var _others: Array = []
	var _laps := -1
	var _lap_time := 0.0
	var _last_lap := -1.0
	var _best_lap := -1.0
	var _sector_times: Array = []
	var _last_sectors: Array = []
	var _next_boundary := 1
	var _boundary_time := 0.0
	var _valid := true
	var _race_time := 0.0

	func register(car: FakeCar, index: int) -> void:
		if index == 0:
			_player = car
		else:
			_others.append(car)

	func advance(t: float, cars: Array) -> void:
		_race_time = t
		var distance := t * SPEED_MPS
		var lap_index := int(floor(distance / LAP_M))
		var lap_metres := distance - float(lap_index) * LAP_M
		var lap_progress := lap_metres / LAP_M
		_player.progress = lap_progress
		_player.global_position = _pose(lap_progress)
		for index in range(1, cars.size()):
			var car: FakeCar = cars[index]["node"]
			var p := fmod(lap_progress + float(index) * 0.018, 1.0)
			car.progress = p
			car.global_position = _pose(p)

		if lap_index != _laps:
			if _laps >= 0:
				var completed := _sector_times.duplicate()
				completed.append(maxf(0.0, LAP_M / SPEED_MPS - _boundary_time))
				_last_sectors = completed
				_last_lap = LAP_M / SPEED_MPS
				if _best_lap <= 0.0 or _last_lap < _best_lap:
					_best_lap = _last_lap
			_laps = lap_index
			_sector_times.clear()
			_next_boundary = 1
			_boundary_time = 0.0

		_lap_time = lap_metres / SPEED_MPS
		var boundary_metres := LAP_M / 3.0 * float(_next_boundary)
		while _next_boundary <= 2 and lap_metres >= boundary_metres:
			_sector_times.append(_lap_time - _boundary_time)
			_boundary_time = _lap_time
			_next_boundary += 1
			boundary_metres = LAP_M / 3.0 * float(_next_boundary)

	func _pose(progress: float) -> Vector3:
		var angle := progress * TAU
		return Vector3(cos(angle) * 180.0, 0.0, sin(angle) * 260.0)

	func lap_time_s() -> float:
		return _lap_time

	func last_lap_s() -> float:
		return _last_lap

	func best_lap_s() -> float:
		return _best_lap

	func last_lap_valid() -> bool:
		return _valid

	func laps() -> int:
		return maxi(0, _laps)

	func sector_count() -> int:
		return 3

	func current_sector() -> int:
		return _next_boundary

	func sector_times_s() -> PackedFloat32Array:
		return PackedFloat32Array(_sector_times)

	func last_sector_times_s() -> PackedFloat32Array:
		return PackedFloat32Array(_last_sectors)

	func ai_line_length() -> float:
		return LAP_M

	func ai_line_points(_step: int) -> PackedVector3Array:
		var points := PackedVector3Array()
		for index in 160:
			points.append(_pose(float(index) / 160.0))
		return points

	func track_progress(position: Vector3) -> float:
		var angle := atan2(position.z / 260.0, position.x / 180.0)
		return fmod(angle / TAU + 1.0, 1.0)

	func get_weather() -> Dictionary:
		return {"wetness": 0.0, "track_c": 24.0, "air_c": 21.0, "rain": 0.0}

	## 夹具里的赛会：按模拟时间切换 黄旗 → VSC → 进站 → 格子旗，
	## 让 HUD 的旗帜条/事件流/进站面板/成绩单都能被截图。
	func race_info() -> Dictionary:
		var phase := "GREEN"
		var message := "GREEN FLAG · 3 LAPS"
		var tone := "gain"
		var sectors := PackedInt32Array([0, 0, 0])
		var blue := false
		var in_pit := false
		var finished := false
		var checkered := false
		if _race_time >= 90.0:
			phase = "CHEQUERED"
			message = "CHEQUERED FLAG"
			tone = "gain"
			finished = true
			checkered = true
		elif _race_time >= 70.0:
			phase = "GREEN"
			message = "PIT ENTRY"
			tone = "info"
			in_pit = true
		elif _race_time >= 45.0:
			phase = "VSC"
			message = "VSC DEPLOYED · 90 KM/H"
			tone = "warn"
			sectors = PackedInt32Array([1, 1, 0])
			blue = true
		elif _race_time >= 20.0:
			phase = "YELLOW"
			message = "DOUBLE YELLOW · SECTOR 2"
			tone = "warn"
			sectors = PackedInt32Array([0, 2, 0])
		var player := {
			"position": 4, "laps": mini(_laps, 3), "blue": blue,
			"in_pit": in_pit, "pit_requested": false, "pit_serviced": false,
			"pit_elapsed_s": 4.0 if in_pit else 0.0,
			"pit_progress": 0.58 if in_pit else 0.0, "pit_in_box": in_pit,
			"pit_service_progress": 0.6 if in_pit else 0.0,
			"penalty_s": 5.0, "strikes": 3, "lap_invalid": false,
			"finished": finished, "retired": false,
		}
		var standings: Array = []
		for index in 4:
			standings.append({
				"car": index, "position": index + 1, "laps": mini(_laps, 3),
				"last_lap_s": 57.143, "best_lap_s": 57.143,
				"penalty_s": 5.0 if index == 0 else 0.0,
				"finished": finished, "retired": false, "finish_position": index + 1,
				"finish_time_s": 171.429 + float(index) * 2.4 if finished else 0.0,
				"gap_leader_s": float(index) * 2.4,
			})
		var events: Array = []
		if finished:
			events = [
				{"text": "CHEQUERED FLAG · CAR 1 P1", "tone": "gain", "at_s": _race_time, "kind": "Finish", "car": 0},
				{"text": "TRACK LIMITS +3S", "tone": "bad", "at_s": _race_time, "kind": "Penalty", "car": 0},
			]
		elif in_pit:
			events = [
				{"text": "PIT ENTRY", "tone": "info", "at_s": _race_time, "kind": "Pit", "car": 0},
				{"text": "PIT SPEEDING +5S", "tone": "bad", "at_s": _race_time, "kind": "Penalty", "car": 0},
			]
		elif phase == "VSC":
			events = [
				{"text": "VSC DEPLOYED · 90 KM/H", "tone": "warn", "at_s": _race_time, "kind": "Flag", "car": -1},
				{"text": "BLUE FLAG · LET THE LAPPER BY", "tone": "warn", "at_s": _race_time, "kind": "Blue", "car": 0},
			]
		elif phase == "YELLOW":
			events = [
				{"text": "DOUBLE YELLOW · SECTOR 2", "tone": "warn", "at_s": _race_time, "kind": "Flag", "car": -1},
				{"text": "CONTACT · BARRIER", "tone": "warn", "at_s": _race_time, "kind": "Incident", "car": 2},
			]
		else:
			events = [{"text": "GREEN FLAG · 3 LAPS", "tone": "gain", "at_s": _race_time, "kind": "Flag", "car": -1}]
		return {
			"active": true, "phase": phase, "total_laps": 3,
			"leader_lap": mini(_laps, 3), "checkered": checkered,
			"sectors": sectors, "message": message, "tone": tone,
			"player": player, "standings": standings, "events": events,
		}

	func surface_kind_at(_x: float, _z: float) -> String:
		return "Asphalt"
