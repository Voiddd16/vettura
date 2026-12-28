extends Node3D
## FX 冒烟探针：默认 Daytona roadcourse + 强制雨天，驱动全部 FX 节点。
##
## 运行：
##   /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fx_probe.tscn
## 桌面窗口下可截图观察雨丝/湿路面/草/灯光/水花。
##
## 环境变量：
## - `FX_TRACK` / `FX_LAYOUT` / `FX_CAR`：换赛道、布局、车（`FX_LAYOUT=auto` 用默认布局）；
## - `FX_RAIN` / `FX_WET` / `FX_FOG` / `FX_SUN` / `FX_WIND_X` / `FX_WIND_Z`：天气；
## - `FX_QUALITY`：off/low/medium/high/ultra；
## - `FX_SKIN`：涂装目录名（`<car>/skins/<id>`），不设就用默认外观；
## - `FX_SHOT_CAM="x,y,z:lx,ly,lz"`：固定机位（看草/看雨丝），默认跟车后方 7 m；
## - `FX_SHOT_AT` / `FX_QUIT_AT`：截图/退出时刻（秒）。天气是 8 s 线性过渡，
##   4 s 时 wetness 才到一半，要按稳态验收就写 `FX_SHOT_AT=13`。
## - `VETTURA_GRASS_TIMING=1` / `VETTURA_WET_DEBUG=1`：打草地重建耗时 / 湿地材质统计。
## - `VETTURA_GRASS_STATS=1`：在截图时刻打印草地流式状态（层数/实例数/LOD 网格数）。

const CAR_DIR := "res://mods/bmw_m4_gt3_acc"
const TRACK_DIR := "res://mods/daytona_2017"
const TRACK_LAYOUT := "roadcourse"

var _world: WorldBody
var _car: VehicleBody
var _camera: Camera3D
var _fx: Node3D
## `FX_SHOT_CAM="x,y,z:lx,ly,lz"`：固定机位（看草/看雨丝用），不跟车。
var _fixed_eye := Vector3.ZERO
var _fixed_look := Vector3.ZERO
var _has_fixed_cam := false
var _relative_cam := false
const WHEEL_NAMES: Array[String] = ["WHEEL_LF", "WHEEL_RF", "WHEEL_LR", "WHEEL_RR"]
var _elapsed := 0.0
## 截图/退出时刻（秒）。天气是 8 s 线性过渡，4 s 时 wetness 才到一半，
## 想按“稳态暴雨”验收就把 FX_SHOT_AT 推到 12 以上。
var _shot_at := 4.0
var _quit_at := 6.0
var _failed := false
var _shot := false
const SHOT_PATH := "user://fx_probe.png"


func _ready() -> void:
	var track_dir := OS.get_environment("FX_TRACK")
	if track_dir.is_empty():
		track_dir = TRACK_DIR
	var car_dir := OS.get_environment("FX_CAR")
	if car_dir.is_empty():
		car_dir = CAR_DIR
	var layout := OS.get_environment("FX_LAYOUT")
	if layout.is_empty():
		layout = TRACK_LAYOUT
	elif layout == "auto":
		layout = ""

	_world = WorldBody.new()
	add_child(_world)
	if not _world.load_track(track_dir, layout):
		push_error("[fx-probe] load_track failed")
		get_tree().quit(1)
		return

	# 涂装：默认取车的**第一个** skin，而不是 KN5 自带外观——自带外观往往是
	# 作者用来对照的默认贴图（有的车模那层贴图是噪点/碳纹，截图时全是脏点）。
	# `FX_SKIN=<skins/ 目录名>` 指定，`FX_SKIN=__stock__` 回到自带外观。
	# 涂装必须在生成**之前**设好（`set_livery` 只影响之后的 instantiate）。
	var skin := OS.get_environment("FX_SKIN").strip_edges()
	if skin == "__stock__":
		skin = ""
	if skin.is_empty():
		var probe_car := AcCar.new()
		if probe_car.open(car_dir):
			var available: Array = probe_car.liveries()
			if not available.is_empty():
				skin = String((available[0] as Dictionary).get("id", ""))
	if skin.is_empty():
		_car = _world.spawn_vehicle_from_path(car_dir)
	else:
		var car_resource := AcCar.new()
		if not car_resource.open(car_dir):
			push_error("[fx-probe] AcCar.open failed: %s" % car_dir)
			get_tree().quit(1)
			return
		if not car_resource.set_livery(skin):
			push_error("[fx-probe] livery '%s' not found under %s/skins" % [skin, car_dir])
			get_tree().quit(1)
			return
		_car = _world.spawn_vehicle(car_resource)
	if _car == null:
		push_error("[fx-probe] spawn_vehicle_from_path failed")
		get_tree().quit(1)
		return
	# 机位用的是 Godot 世界坐标，先把它打出来，方便写 FX_SHOT_CAM。
	print("[fx-probe] car at %s" % str(_car.global_position))

	_world.set_weather({
		"rain": _env_float("FX_RAIN", 0.85),
		"wetness": _env_float("FX_WET", 0.9),
		"fog": _env_float("FX_FOG", 0.05),
		"sun": _env_float("FX_SUN", 0.6),
		"wind": Vector3(_env_float("FX_WIND_X", 2.0), 0.0, _env_float("FX_WIND_Z", 1.0)),
	})

	_camera = Camera3D.new()
	_camera.name = "FxProbeCamera"
	_camera.fov = 65.0
	add_child(_camera)
	_camera.current = true
	_shot_at = _env_float("FX_SHOT_AT", 4.0)
	_quit_at = maxf(_shot_at + 1.0, _env_float("FX_QUIT_AT", 6.0))
	_parse_fixed_cam()
	_frame_camera()

	_fx = load("res://game/fx/fx_runtime.tscn").instantiate()
	_fx.name = "FxRuntime"
	var quality := OS.get_environment("FX_QUALITY")
	if not quality.is_empty():
		_fx.quality = quality
	add_child(_fx)
	# 故意不手动 attach：验证 FxRuntime 能自动发现 WorldBody/VehicleBody。
	print("[fx-probe] waiting for auto attach (weather 8 s 过渡后才稳态，见 FX_SHOT_AT)")


func _physics_process(delta: float) -> void:
	if _car == null or _world == null:
		return
	_elapsed += delta
	var braking := _elapsed >= 3.0 and _elapsed < 4.5
	_car.set_controls(0.0 if braking else 0.55, 1.0 if braking else 0.0, 0.0, false, false, true, true)
	_frame_camera()
	if _elapsed >= _shot_at and not _shot:
		_shot = true
		_report_ground_gap()
		if OS.get_environment("VETTURA_GRASS_STATS") == "1":
			var grass: Node = _fx.get("_grass_fx") as Node
			if grass != null and grass.has_method("debug_stats"):
				print("[fx-probe] grass_stats=%s" % str(grass.debug_stats()))
		if DisplayServer.get_name() != "headless":
			var image := get_viewport().get_texture().get_image()
			image.save_png(SHOT_PATH)
			print("[fx-probe] screenshot -> ", ProjectSettings.globalize_path(SHOT_PATH))
	if _elapsed >= _quit_at and not _failed:
		print("[fx-probe] PASS elapsed=%.1f speed=%.1f km/h" % [_elapsed, _car.speed_kmh()])
		get_tree().quit(0)


func _env_float(name: String, fallback: float) -> float:
	var text := OS.get_environment(name)
	return text.to_float() if text.is_valid_float() else fallback


## 车模贴地诊断：物理节点 y / 车模最低点 / 轮心，三者对不上就是“车飘着”。
##
## 2026-12-13 实测（Daytona 倾斜 31°、纽北平地）：`gap` 都是 0.00，
## `wheel* d` 都是 0.00——车模和悬架本身是对的，漂浮感来自没有接地的影子。
func _report_ground_gap() -> void:
	if _car == null:
		return
	var pos := _car.global_position
	var sample: Vector2 = _world.surface_sample_at(pos.x, pos.z)
	# 车模最低点：所有 MeshInstance3D 的世界 AABB 取 min y（含轮胎，所以会比
	# 路面略低——胎壁被压扁那部分本来就是插进地面的）。
	var lowest := INF
	for node in _car.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance == null or mesh_instance.mesh == null:
			continue
		var box: AABB = mesh_instance.global_transform * mesh_instance.mesh.get_aabb()
		lowest = minf(lowest, box.position.y)
	var wheel_error := 0.0
	for i in 4:
		var physics := _car.wheel_world_position(i)
		var node := _car.find_child(WHEEL_NAMES[i], true, false)
		if node is Node3D:
			wheel_error = maxf(wheel_error, absf((node as Node3D).global_position.y - physics.y))
	if OS.get_environment("FX_DUMP_MIRROR") == "1":
		var mirror := get_tree().current_scene.find_child("CarMirror", true, false)
		if mirror != null:
			var vp := mirror.find_child("MirrorViewport", true, false) as SubViewport
			if vp != null:
				var img := vp.get_texture().get_image()
				if img != null and not img.is_empty():
					var copy := Image.new()
					copy.copy_from(img)
					copy.resize(1, 1, Image.INTERPOLATE_BILINEAR)
					print("[fx-probe] mirror size=%s avg=%s" % [str(vp.size), str(copy.get_pixel(0, 0))])
					img.save_png("/tmp/mirror_view.png")
	if OS.get_environment("FX_TYRE_GAP") == "1":
		for node in _car.find_children("*EXT_TYRE_*", "MeshInstance3D", true, false):
			var tyre := node as MeshInstance3D
			if tyre == null or tyre.mesh == null:
				continue
			var box: AABB = tyre.global_transform * tyre.mesh.get_aabb()
			var centre := tyre.global_position
			var ground: Vector2 = _world.surface_sample_at(centre.x, centre.z)
			print("[fx-probe] %s hub=%.2f bottom=%.2f ground=%.2f gap=%.2f h=%.2f" % [
				tyre.name, centre.y, box.position.y, ground.y,
				box.position.y - ground.y, box.size.y])
	if OS.get_environment("FX_DUMP_SHADOW") == "1":
		var counts := {}
		for node in _car.find_children("*", "MeshInstance3D", true, false):
			var mi := node as MeshInstance3D
			if mi == null:
				continue
			var key := int(mi.cast_shadow)
			counts[key] = int(counts.get(key, 0)) + 1
		print("[fx-probe] car cast_shadow histogram=%s" % str(counts))
	if OS.get_environment("FX_DUMP_MATS") == "1":
		for node in _car.find_children("*", "MeshInstance3D", true, false):
			var mi := node as MeshInstance3D
			if mi == null or mi.mesh == null:
				continue
			for surface in mi.mesh.get_surface_count():
				var mat := mi.get_surface_override_material(surface)
				if mat == null:
					mat = mi.mesh.surface_get_material(surface)
				var base := mat as BaseMaterial3D
				if base != null and base.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
					print("[fx-probe] transparent: %s[%d] %s mode=%d alpha=%.2f" % [
						mi.name, surface, base.resource_name, base.transparency,
						base.albedo_color.a])
	if OS.get_environment("FX_SLIP_DEBUG") == "1":
		print("[fx-probe] slip ratio=%.2f angle=%.2f speed=%.1f" % [
			_car.max_wheel_slip_ratio(), _car.max_wheel_slip_angle(), _car.speed_kmh()])
	if _car.has_method("ambient_shadow_size"):
		print("[fx-probe] ambient_shadow=%s cockpit_hr=%.1f driver_hr=%.1f" % [
			str(_car.ambient_shadow_size()), _car.cockpit_hr_distance(), _car.driver_hr_distance()])
	print("[fx-probe] ground gap=%.2f model_gap=%.2f wheel_err=%.2f shadows=%d" % [
		pos.y - sample.y,
		lowest - sample.y if lowest < INF else NAN,
		wheel_error,
		get_tree().current_scene.find_children("*CarContactShadow*", "MeshInstance3D", true, false).size()])


## `-60,1.6,120:-30,0.2,140` → 眼睛与注视点（Godot 世界坐标）。
func _parse_fixed_cam() -> void:
	var spec := OS.get_environment("FX_SHOT_CAM").strip_edges()
	# `rel:` 前缀 = 相对车辆的偏移（第一次运行用绝对坐标太难找机位）。
	if spec.begins_with("rel:"):
		spec = spec.trim_prefix("rel:")
		_relative_cam = true
	var parts := spec.split(":", false)
	if parts.size() != 2:
		return
	_fixed_eye = _vec3(parts[0])
	_fixed_look = _vec3(parts[1])
	_has_fixed_cam = true


func _vec3(text: String) -> Vector3:
	var items := text.split(",", false)
	if items.size() != 3:
		return Vector3.ZERO
	return Vector3(items[0].to_float(), items[1].to_float(), items[2].to_float())


func _frame_camera() -> void:
	if _camera == null or _car == null:
		return
	if _has_fixed_cam:
		if _relative_cam:
			_camera.global_position = _car.global_position + _fixed_eye
			_camera.look_at(_car.global_position + _fixed_look, Vector3.UP)
		else:
			_camera.global_position = _fixed_eye
			_camera.look_at(_fixed_look, Vector3.UP)
		return
	var behind := _car.global_transform.basis.z * 7.0
	var up := _car.global_transform.basis.y * 2.2
	_camera.global_position = _car.global_position + behind + up
	_camera.look_at(_car.global_position + Vector3(0.0, 0.4, 0.0), Vector3.UP)
