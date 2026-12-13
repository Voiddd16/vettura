extends Node3D
## 涂装/detail 层验收探针：一次跑完"外部涂装 + 座舱内饰 + 轮毂"三组机位。
##
## 用途：确认 `detail_uv_layer=UV2` + `detail_mask` 的改动对**所有**带 detail
## 层的材质都成立，而不只是车漆。
##
## ```bash
## CAR=res://mods/bmw_m4_gt3_acc OUT_DIR=/tmp/verify \
##   godot --path . --resolution 1280x720 res://probes/verify_probe.tscn
## ```
##
## 环境变量：`CAR`（车目录）、`SKINS`（逗号分隔的涂装 id；留空取全部）、
## `OUT_DIR`（默认 /tmp/verify）、`ONLY`（只跑指定机位：exterior/cockpit/wheel）。

var _out_dir := "/tmp/verify"
var _cam: Camera3D
var _pivot: Node3D

func _ready() -> void:
	_out_dir = OS.get_environment("OUT_DIR")
	if _out_dir.is_empty():
		_out_dir = "/tmp/verify"
	DirAccess.make_dir_recursive_absolute(_out_dir)

	var car_dir := OS.get_environment("CAR").strip_edges()
	if car_dir.is_empty():
		car_dir = "res://mods/bmw_m4_gt3_acc"

	_setup_scene()
	_pivot = Node3D.new()
	add_child(_pivot)

	var cars := AcCar.new()
	if not cars.open(car_dir):
		push_error("[verify] open failed: " + car_dir)
		get_tree().quit(1)
		return

	var skins: Array[String] = []
	var wanted := OS.get_environment("SKINS").strip_edges()
	if wanted.is_empty():
		for skin: Dictionary in cars.liveries():
			skins.append(String(skin.get("id", "")))
	else:
		for part in wanted.split(",", false):
			skins.append(part.strip_edges())

	print("[verify] car=%s skins=%d (%s)" % [car_dir, skins.size(), ", ".join(skins)])

	var only := OS.get_environment("ONLY").strip_edges()
	for index in skins.size():
		var skin := skins[index]
		var tag := "%02d_%s" % [index, _slug(skin)]
		var root := await _spawn(car_dir, skin)
		if root == null:
			continue
		print("[verify] --- %s ---" % skin)
		_dump_materials(root)
		if only.is_empty() or only.contains("exterior"):
			await _shot(root, 1.0, 0.42, 1.45, 0.55, tag + "_ext")
		if only.is_empty() or only.contains("cockpit"):
			await _cockpit(root, tag)
		if only.is_empty() or only.contains("wheel"):
			await _shot(root, 0.55, 0.10, 0.80, 0.35, tag + "_wheel")
		_clear()
		await get_tree().process_frame

	print("[verify] done -> " + _out_dir)
	get_tree().quit(0)


func _setup_scene() -> void:
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-42.0, -130.0, 0.0)
	sun.light_energy = 2.0
	sun.shadow_enabled = true
	add_child(sun)
	var base: Environment = load("res://game_environment.tres") as Environment
	var env := WorldEnvironment.new()
	env.environment = base.duplicate(true) as Environment
	add_child(env)
	_cam = Camera3D.new()
	_cam.far = 200.0
	add_child(_cam)
	_cam.current = true


func _spawn(car_dir: String, skin: String) -> Node3D:
	var car := AcCar.new()
	if not car.open(car_dir):
		push_error("[verify] open failed")
		return null
	if not skin.is_empty() and not car.set_livery(skin):
		push_warning("[verify] livery '%s' not found" % skin)
	if car.instantiate(_pivot) == null:
		push_error("[verify] instantiate failed")
		return null
	await get_tree().process_frame
	await get_tree().process_frame
	return _pivot.get_child(_pivot.get_child_count() - 1) as Node3D


func _clear() -> void:
	for child in _pivot.get_children():
		_pivot.remove_child(child)
		child.queue_free()


## 外部 3/4 机位（相对车体 AABB 的归一化方向）。
func _shot(root: Node3D, dx: float, dy: float, dz: float, dist: float, tag: String) -> void:
	var box := _aabb(root)
	var center := box.get_center()
	var radius := maxf(box.size.length() * 0.5, 1.0)
	_cam.fov = 42.0
	_cam.global_position = center + Vector3(dx, dy, dz).normalized() * radius * (1.6 + dist)
	_cam.look_at(center, Vector3.UP)
	await _save(tag)


## 座舱机位：从车内往车头方向看，检查内饰的碳纤维/Alcantara detail 层。
##
## 必须在座舱里补一盏光：外部阳光被车顶挡住，只靠环境光拍出来是全黑的，
## 看不出 detail 层有没有被改坏。
func _cockpit(root: Node3D, tag: String) -> void:
	var box := _aabb(root)
	var center := box.get_center()
	var radius := maxf(box.size.length() * 0.5, 1.0)
	_cam.fov = 78.0
	# 座舱中心略偏后上方——M4 的 DRIVEREYES 未接入，用 AABB 比例近似。
	var eye := center + Vector3(0.0, box.size.y * 0.10, -box.size.z * 0.10)
	_cam.global_position = eye
	_cam.look_at(center + Vector3(0.0, box.size.y * 0.02, radius * 0.45), Vector3.UP)

	var fill := OmniLight3D.new()
	fill.light_energy = 1.6
	fill.omni_range = maxf(box.size.length(), 2.0)
	fill.light_color = Color(1.0, 0.96, 0.90)
	add_child(fill)
	fill.global_position = eye + Vector3(0.0, box.size.y * 0.06, 0.20)
	await _save(tag + "_cockpit")
	fill.queue_free()


func _save(tag: String) -> void:
	await RenderingServer.frame_post_draw
	await RenderingServer.frame_post_draw
	var path := "%s/%s.png" % [_out_dir, tag]
	var err := get_viewport().get_texture().get_image().save_png(path)
	print("[verify] shot %s (err=%d)" % [path, err])


## 把每个带 detail 层的材质状态打出来：UV 层、mask、detail 贴图尺寸。
func _dump_materials(root: Node3D) -> void:
	var seen := {}
	for node in root.find_children("*", "MeshInstance3D", true, false):
		var mi: MeshInstance3D = node as MeshInstance3D
		if mi == null or mi.mesh == null:
			continue
		for surface in mi.mesh.get_surface_count():
			var mat: BaseMaterial3D = mi.mesh.surface_get_material(surface) as BaseMaterial3D
			if mat == null:
				continue
			var mat_name := mat.resource_name
			if seen.has(mat_name):
				continue
			seen[mat_name] = true
			if not bool(mat.get("detail_enabled")):
				continue
			var det: Texture2D = mat.get("detail_albedo") as Texture2D
			var mask: Texture2D = mat.get("detail_mask") as Texture2D
			print("[verify]   detail %-26s uv_layer=%s uv2=%s det=%s mask=%s" % [
				mat_name,
				str(mat.get("detail_uv_layer")),
				str(mat.get("uv2_scale")),
				("%dx%d" % [det.get_width(), det.get_height()]) if det else "-",
				("%dx%d" % [mask.get_width(), mask.get_height()]) if mask else "-"])


func _aabb(root: Node) -> AABB:
	var box := AABB()
	var first := true
	for node in root.find_children("*", "MeshInstance3D", true, false):
		var mi: MeshInstance3D = node as MeshInstance3D
		if mi == null or mi.mesh == null or not mi.is_visible_in_tree():
			continue
		var mesh_box: AABB = mi.global_transform * mi.get_aabb()
		box = mesh_box if first else box.merge(mesh_box)
		first = false
	return box


func _slug(text: String) -> String:
	var out := ""
	for ch in text:
		if ch.is_valid_identifier() or ch.is_valid_int() or ch == "_" or ch == "-":
			out += ch
		else:
			out += "_"
	return out
