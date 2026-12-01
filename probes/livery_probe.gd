extends Node3D
## 涂装验证探针：同一台车分别用原厂/两套涂装实例化并截图，确认贴图覆盖生效。
##
## ```bash
## LIVERY_CAR=res://mods/trr_porsche_992_gt3r LIVERY_A="ROWE 4" LIVERY_B="#80 Rexy" \
##   /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 960x540 \
##   res://probes/livery_probe.tscn
## ```
##
## 环境变量：`LIVERY_CAR`（默认 Porsche 992 GT3 R）、`LIVERY_A` / `LIVERY_B`
## （涂装目录名，留空取列表前两套）、`OUT_DIR`（默认 /tmp/vettura_livery）。
## `PICKER=1` 时改成截一张 `game/livery_picker.tscn` 的面板图（`PICKER_SKIN`
## 指定初始选中项），用来验收选择界面本身。

var OUT_DIR := "/tmp/vettura_livery"

var _pivot: Node3D
var _cam: Camera3D

func _ready() -> void:
	OUT_DIR = OS.get_environment("OUT_DIR")
	if OUT_DIR.is_empty():
		OUT_DIR = "/tmp/vettura_livery"
	DirAccess.make_dir_recursive_absolute(OUT_DIR)
	var car_path := OS.get_environment("LIVERY_CAR")
	if car_path.is_empty():
		car_path = "res://mods/trr_porsche_992_gt3r"
	_pivot = Node3D.new()
	add_child(_pivot)
	_setup_environment()
	_cam = Camera3D.new()
	_cam.far = 200.0
	add_child(_cam)
	_cam.current = true

	var car := AcCar.new()
	if not car.open(car_path):
		push_error("[livery-probe] open failed: " + car_path)
		get_tree().quit(1)
		return
	var names := PackedStringArray()
	for skin: Dictionary in car.liveries():
		names.append("%s=%s" % [skin.get("name", ""), skin.get("id", "")])
	print("[livery-probe] liveries(%d): %s" % [names.size(), ", ".join(names)])

	if OS.get_environment("PICKER") == "1":
		var layer := CanvasLayer.new()
		layer.layer = 5
		add_child(layer)
		var picker := (load("res://game/livery_picker.tscn") as PackedScene).instantiate() as Control
		picker.setup(car_path, OS.get_environment("PICKER_SKIN"))
		layer.add_child(picker)
		await get_tree().process_frame
		await RenderingServer.frame_post_draw
		await RenderingServer.frame_post_draw
		get_viewport().get_texture().get_image().save_png(OUT_DIR + "/picker.png")
		print("[livery-probe] picker shot -> %s/picker.png" % OUT_DIR)
		get_tree().quit(0)
		return

	await _shot(car, "", "00_stock")
	var a := OS.get_environment("LIVERY_A")
	if a.is_empty() and not names.is_empty():
		a = String(car.liveries()[0].get("id", ""))
	await _shot(car, a, "01_a")
	var b := OS.get_environment("LIVERY_B")
	if b.is_empty() and names.size() > 1:
		b = String(car.liveries()[1].get("id", ""))
	await _shot(car, b, "02_b")
	print("[livery-probe] done")
	get_tree().quit(0)


func _shot(car: AcCar, skin_id: String, tag: String) -> void:
	for child in _pivot.get_children():
		_pivot.remove_child(child)
		child.queue_free()
	await get_tree().process_frame
	car.set_livery(skin_id)
	print("[livery-probe] %s: set_livery=%s name=%s" % [tag, skin_id, car.livery_name()])
	var root := car.instantiate(_pivot)
	if root == null:
		push_error("[livery-probe] instantiate failed for " + tag)
		return
	await get_tree().process_frame
	await get_tree().process_frame
	var box := _combined_aabb(root)
	var center := box.get_center()
	var radius := maxf(box.size.length() * 0.5, 1.0)
	_cam.global_position = center + Vector3(1.0, 0.42, 1.45).normalized() * radius * 1.9
	_cam.look_at(center, Vector3.UP)
	await RenderingServer.frame_post_draw
	await RenderingServer.frame_post_draw
	var path := "%s/%s.png" % [OUT_DIR, tag]
	var err := get_viewport().get_texture().get_image().save_png(path)
	print("[livery-probe] shot %s -> %s (err=%d)" % [tag, path, err])


func _setup_environment() -> void:
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-42.0, -130.0, 0.0)
	sun.light_energy = 2.0
	sun.shadow_enabled = true
	add_child(sun)
	var base := load("res://game_environment.tres") as Environment
	var env := WorldEnvironment.new()
	env.environment = base.duplicate(true) as Environment
	add_child(env)


func _combined_aabb(root: Node) -> AABB:
	var box := AABB()
	var first := true
	for node in root.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi.mesh == null or not mi.is_visible_in_tree():
			continue
		var mesh_box: AABB = mi.global_transform * mi.get_aabb()
		box = mesh_box if first else box.merge(mesh_box)
		first = false
	return box
