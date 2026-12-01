extends Node3D
## 赛道渲染诊断探针：只加载赛道（不生成车），在指定坐标放自由相机截图，
## 并且可以拾取网格、量化“悬空”、按材质/节点名隐藏做 A/B 对照。
##
## ```bash
## # 逐张截图（坐标是 Godot 帧：x=-AC.x, z=-AC.z）
## SHOT_DIR=/tmp/vettura_track_shots SHOTS="a:-150,12,120:150,5,-84" \
##     /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 1280x720 \
##     res://probes/track_shots.tscn
## ```
##
## 环境变量：
## - `SHOT_TRACK` / `SHOT_LAYOUT`：赛道与布局（默认 Daytona roadcourse）；
## - `SHOT_DIR`：PNG 输出目录（默认 /tmp/vettura_track_shots）；
## - `SHOTS`：`名字:x,y,z:lx,ly,lz;…`，每个分号项一个机位；`SHOT_FOV` 视场角；
## - `PICK`：`x,y,z:lx,ly,lz;…` 从机位向目标发射线，打印命中的网格/材质；
## - `FLOAT_SCAN`：逗号分隔的节点名关键字（`*` = 全部），配合 `FLOAT_REGION`
##   （Godot 帧 `x0,x1,z0,z1`）与 `FLOAT_MIN_GAP`（默认 0.6 m）量化“悬空”：
##   在对象底面取 9 个点，比较最低点与脚下最高地面；
## - `HIDE_MATS` / `HIDE_NAMES`：按材质名 / 节点名隐藏，做渲染 A/B；
## - `MAT_DUMP`：逗号分隔的材质名，打印 albedo/roughness/贴图尺寸并导出 PNG；
## - `PERF`：`x,y,z:lx,ly,lz`，固定机位测平均帧时间与 draw call。
##
## 与 `game/drive.tscn` 的区别：不带车、不带 FX/天气，只验证赛道几何与材质，
## 便于逐帧对照（例如投影开关、湿层、LOD 去重）。

const DEFAULT_TRACK := "res://mods/daytona_2017"
const DEFAULT_LAYOUT := "roadcourse"
const DEFAULT_SHOT_DIR := "/tmp/vettura_track_shots"

var _shots: Array = []
var _shot_dir := DEFAULT_SHOT_DIR
var _world: WorldBody
var _cam: Camera3D
var _fov := 60.0

func _ready() -> void:
	_shot_dir = _env("SHOT_DIR", DEFAULT_SHOT_DIR)
	DirAccess.make_dir_recursive_absolute(_shot_dir)
	_fov = float(_env("SHOT_FOV", "60"))
	var spec := _env("SHOTS", "")
	for item in spec.split(";", false):
		var parts := item.split(":")
		if parts.size() != 3:
			push_error("[track-shots] bad shot spec: " + item)
			continue
		_shots.append({
			"name": parts[0],
			"eye": _vec(parts[1]),
			"look": _vec(parts[2]),
		})
	_world = WorldBody.new()
	add_child(_world)
	var t0 := Time.get_ticks_msec()
	var track := _env("SHOT_TRACK", DEFAULT_TRACK)
	var layout := _env("SHOT_LAYOUT", DEFAULT_LAYOUT)
	if not _world.load_track(track, layout):
		push_error("[track-shots] load_track failed")
		get_tree().quit(1)
		return
	print("[track-shots] loaded %s/%s in %.1f s" % [track, layout,
			(Time.get_ticks_msec() - t0) / 1000.0])
	_dump_stats()
	_dump_materials()
	var scan := _env("FLOAT_SCAN", "")
	if not scan.is_empty():
		_float_scan(scan.split(",", false))
	await get_tree().process_frame
	for pspec in _env("PICK", "").split(";", false):
		var p := pspec.split(":")
		print("[track-shots] pick from ", p[0], " toward ", p[1])
		_pick(_vec(p[0]), (_vec(p[1]) - _vec(p[0])).normalized())
	_setup_environment()
	_cam = Camera3D.new()
	_cam.far = 6000.0
	add_child(_cam)
	_cam.current = true
	_run()
	# 脚本异常时也不要让窗口一直挂着。
	get_tree().create_timer(180.0).timeout.connect(func() -> void:
		push_error("[track-shots] timeout")
		get_tree().quit(2))

func _dump_materials() -> void:
	# 运行时材质：按名字导出 albedo 贴图（缩到 1024 宽）和关键属性。
	var wanted := _env("MAT_DUMP", "GRASI,ROAD_DARK,OVALRDA_WET,BKB,daytona_grass").split(",", false)
	var seen := {}
	for mi in get_tree().root.find_children("*", "MeshInstance3D", true, false):
		var mesh: Mesh = mi.mesh
		if mesh == null:
			continue
		for s in mesh.get_surface_count():
			var mat := mesh.surface_get_material(s)
			if mat == null or not (mat is StandardMaterial3D):
				continue
			var mat_name := mat.resource_name
			var lower := mat_name.to_lower()
			var hit := false
			for w in wanted:
				if lower == w.to_lower():
					hit = true
			if not hit or seen.has(lower):
				continue
			seen[lower] = true
			var sm := mat as StandardMaterial3D
			print("[track-shots] material %s albedo=%s rough=%.2f metal=%.2f detail=%s uv1=%s uv2=%s transparency=%d cull=%d" % [
				mat_name, sm.albedo_color, sm.roughness, sm.metallic,
				sm.detail_enabled, sm.uv1_scale, sm.uv2_scale, sm.transparency, sm.cull_mode])
			var tex := sm.albedo_texture
			if tex != null:
				var img := tex.get_image()
				print("[track-shots]   albedo tex %dx%d fmt=%d compressed=%s" % [img.get_width(), img.get_height(), img.get_format(), img.is_compressed()])
				if img.is_compressed():
					img.decompress()
				var w := 1024
				var h := int(1024.0 * img.get_height() / maxf(1.0, img.get_width()))
				img.resize(w, h, Image.INTERPOLATE_LANCZOS)
				img.save_png("%s/tex_%s.png" % [_shot_dir, lower])
			else:
				print("[track-shots]   albedo tex: none")
			var nt := sm.normal_texture
			if nt != null:
				var nimg := nt.get_image()
				print("[track-shots]   normal tex %dx%d" % [nimg.get_width(), nimg.get_height()])
			print("[track-shots]   detail tex %s blend=%s" % [sm.get("detail_albedo"), sm.get("detail_blend_mode")])

## 射线拾取：对每个可见 MeshInstance3D 做三角形求交，打印最近的几个命中。
func _pick(origin: Vector3, dir: Vector3) -> void:
	var hits := []
	for node in get_tree().root.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		var mesh: Mesh = mi.mesh
		if not mi.is_visible_in_tree() or mesh == null:
			continue
		var xf: Transform3D = mi.global_transform
		var to_local: Transform3D = xf.affine_inverse()
		var local_o: Vector3 = to_local * origin
		var local_d: Vector3 = (to_local.basis * dir).normalized()
		var aabb: AABB = mi.get_aabb()
		if aabb.intersects_ray(local_o, local_d) == null:
			continue
		var faces: PackedVector3Array = mesh.get_faces()
		var best := INF
		for i in range(0, faces.size() - 2, 3):
			var hit = Geometry3D.ray_intersects_triangle(local_o, local_d, faces[i], faces[i + 1], faces[i + 2])
			if hit != null:
				var dist: float = (hit as Vector3).distance_to(local_o)
				if dist < best:
					best = dist
		if best < INF:
			var mats := []
			for s in mesh.get_surface_count():
				var m: Material = mesh.surface_get_material(s)
				mats.append(m.resource_name if m != null else "null")
			hits.append([best, mi.name, mats, mi.get_parent().name])
	hits.sort_custom(func(a, b): return a[0] < b[0])
	for h in hits.slice(0, 8):
		print("[track-shots] pick dist=%.1f node=%s mats=%s parent=%s" % [h[0], h[1], h[2], h[3]])
	if hits.is_empty():
		print("[track-shots] pick: no hit")

## 悬空扫描：对名字匹配的网格，在其底面取 5 个采样点，找脚下最高的“其它”表面。
## 只有所有采样点下方都明显低于物体最低点时才判定悬空（台座可能是环形/局部）。
func _float_scan(patterns: PackedStringArray) -> void:
	var targets := []
	var grounds := []
	var faces_cache := {}
	for node in get_tree().root.find_children("*", "MeshInstance3D", true, false):
		var mi := node as MeshInstance3D
		if mi.mesh == null or not mi.is_visible_in_tree():
			continue
		var box: AABB = (mi.global_transform as Transform3D) * (mi.get_aabb() as AABB)
		if box.size.y <= 20.0:
			grounds.append(mi)
		targets.append(mi)
		faces_cache[mi] = (mi.mesh as Mesh).get_faces()
	print("[track-shots] float scan: targets=%d ground_candidates=%d" % [targets.size(), grounds.size()])

	var min_gap := float(_env("FLOAT_MIN_GAP", "0.6"))
	var region := _env("FLOAT_REGION", "").split(",", false)
	var checked := 0
	for mi in targets:
		var lower: String = String(mi.name).to_lower()
		var matched := patterns.has("*")
		for p in patterns:
			if lower.contains(p):
				matched = true
				break
		if not matched:
			continue
		var box: AABB = (mi.global_transform as Transform3D) * (mi.get_aabb() as AABB)
		if region.size() == 4:
			var cx := box.get_center().x
			var cz := box.get_center().z
			if cx < float(region[0]) or cx > float(region[1]) or cz < float(region[2]) or cz > float(region[3]):
				continue
		var bottom := box.position.y
		var min_x := box.position.x
		var max_x := box.end.x
		var min_z := box.position.z
		var max_z := box.end.z
		var samples: Array[Vector2] = []
		for fx in [0.5, 0.22, 0.78]:
			for fz in [0.5, 0.22, 0.78]:
				samples.append(Vector2(lerpf(min_x, max_x, fx), lerpf(min_z, max_z, fz)))
		var best_ground := -INF
		var covered := 0
		for point in samples:
			var origin := Vector3(point.x, bottom + 60.0, point.y)
			for other: MeshInstance3D in grounds:
				if other == mi:
					continue
				var other_box: AABB = (other.global_transform as Transform3D) * (other.get_aabb() as AABB)
				if point.x < other_box.position.x or point.x > other_box.end.x:
					continue
				if point.y < other_box.position.z or point.y > other_box.end.z:
					continue
				if other_box.position.y > bottom + 30.0:
					continue
				var xf: Transform3D = other.global_transform
				var inv: Transform3D = xf.affine_inverse()
				var local_o: Vector3 = inv * origin
				var local_d: Vector3 = (inv.basis * Vector3.DOWN).normalized()
				if other.get_aabb().intersects_ray(local_o, local_d) == null:
					continue
				var faces: PackedVector3Array = faces_cache[other]
				for i in range(0, faces.size() - 2, 3):
					var h = Geometry3D.ray_intersects_triangle(local_o, local_d, faces[i], faces[i + 1], faces[i + 2])
					if h != null:
						var y: float = (xf * (h as Vector3)).y
						best_ground = maxf(best_ground, y)
						covered += 1
		if best_ground == -INF:
			continue
		var gap := bottom - best_ground
		checked += 1
		if gap > min_gap:
			print("[track-shots] float %-42s gap=%+6.2f m  bottom=%.2f highest_ground=%.2f xz=(%.0f,%.0f)" % [
				mi.name, gap, bottom, best_ground, box.get_center().x, box.get_center().z])
	print("[track-shots] float scan checked=%d patterns=%s" % [checked, patterns])

## 性能采样：固定机位跑若干帧，打印平均帧时间与 draw call。
func _perf_probe(eye: Vector3, look: Vector3) -> void:
	_cam.global_position = eye
	_cam.look_at(look, Vector3.UP)
	for i in 30:
		await get_tree().process_frame
	var frames := 120
	var start := Time.get_ticks_usec()
	for i in frames:
		await get_tree().process_frame
	var ms := (Time.get_ticks_usec() - start) / 1000.0 / frames
	var draws := Performance.get_monitor(Performance.RENDER_TOTAL_DRAW_CALLS_IN_FRAME)
	var objects := Performance.get_monitor(Performance.RENDER_TOTAL_OBJECTS_IN_FRAME)
	print("[track-shots] perf avg=%.2f ms draw_calls=%d objects=%d" % [ms, draws, objects])

func _dump_stats() -> void:
	var hide := _env("HIDE_MATS", "").to_lower().split(",", false)
	if not hide.is_empty():
		for mi in get_tree().root.find_children("*", "MeshInstance3D", true, false):
			var mesh: Mesh = mi.mesh
			if mesh == null:
				continue
			for s in mesh.get_surface_count():
				var mat := mesh.surface_get_material(s)
				if mat == null:
					continue
				var lower := mat.resource_name.to_lower()
				for h in hide:
					if lower == h:
						mi.visible = false
		print("[track-shots] hid materials: ", hide)
	var hide_names := _env("HIDE_NAMES", "").to_lower().split(",", false)
	if not hide_names.is_empty():
		for mi in get_tree().root.find_children("*", "MeshInstance3D", true, false):
			var lower := mi.name.to_lower()
			for h in hide_names:
				if lower.contains(h):
					mi.visible = false
					print("[track-shots] hid node ", mi.name)
		print("[track-shots] hid names: ", hide_names)
	var meshes := 0
	var merged := 0
	var wet := 0
	var hidden := 0
	for node in get_tree().root.find_children("*", "MeshInstance3D", true, false):
		meshes += 1
		if node.name.begins_with("merged"):
			merged += 1
		if node.has_meta("vettura_wet_layer"):
			wet += 1
		if not node.visible:
			hidden += 1
	print("[track-shots] meshes=%d merged=%d wet=%d hidden=%d" % [meshes, merged, wet, hidden])

func _setup_environment() -> void:
	var sun := DirectionalLight3D.new()
	sun.rotation_degrees = Vector3(-48.0, -125.0, 0.0)
	sun.light_energy = 2.2
	sun.light_angular_distance = 0.5
	sun.shadow_enabled = true
	sun.directional_shadow_max_distance = 300.0
	add_child(sun)
	var base := load("res://game_environment.tres") as Environment
	var world_env := WorldEnvironment.new()
	world_env.environment = base.duplicate(true) as Environment
	add_child(world_env)

func _run() -> void:
	await get_tree().process_frame
	await get_tree().process_frame
	var perf := _env("PERF", "")
	if not perf.is_empty():
		var parts := perf.split(":")
		await _perf_probe(_vec(parts[0]), _vec(parts[1]))
		_shots.clear()
	for shot in _shots:
		var eye: Vector3 = shot.eye
		var look: Vector3 = shot.look
		_cam.global_position = eye
		_cam.look_at(look, Vector3.UP)
		_cam.fov = _fov
		await get_tree().process_frame
		await RenderingServer.frame_post_draw
		var img := get_viewport().get_texture().get_image()
		var path := "%s/%s.png" % [_shot_dir, shot.name]
		var err := img.save_png(path)
		print("[track-shots] shot %s -> %s (err=%d)" % [shot.name, path, err])
	print("[track-shots] done")
	get_tree().quit(0)

func _vec(text: String) -> Vector3:
	var p := text.split(",")
	return Vector3(float(p[0]), float(p[1]), float(p[2]))

func _env(key: String, fallback: String) -> String:
	var value := OS.get_environment(key)
	return value if not value.is_empty() else fallback
