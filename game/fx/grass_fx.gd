extends Node3D
## GrassFX v4：按赛道草材质三角形分块的实例化草。
## 扫描 track MeshInstance3D 中 GRASS_MATERIALS 匹配的三角形按世界坐标分块缓存，
## 相机周围按 chunk 取三角形做重心采样（覆盖真正有草贴图的区域）；不再只靠 SurfaceMap 撒点。
## 图集草卡片 + alpha-to-coverage；风/成簇/枯草用一张程序化可平铺噪声场（不在 shader 逐顶点算 hash）。
## 车推草：最近两辆车按半径推倒，贴车倒伏、外缘收住。读取 GRASS_MATERIALS / TEXTURE /
## TEXTURE_GRID / COLOR_FACTOR / density，基础草材质轻微压暗避免抢戏。
## 未实现 CSP 逐像素 mask/纹理组权重；无草材质三角形时回退 SurfaceMap 采样。

const BUILD_RADIUS := 78.0
const REBUILD_MOVE := 9.0
const CHUNK_SIZE := 24.0
const MAX_GRASS_TRIANGLES := 120_000
## 草卡片尺寸（米）。赛道边是草坪，矮宽卡片才有「草皮」厚度；过高过窄会读成黑色毛发。
const BLADE_WIDTH := 0.62
const BLADE_HEIGHT := 0.58
## 叶片纵向分段：弯曲量按 height² 加权，只有两端点会成「斜切纸片」，分段才弧形倒伏。
## 3 段 = 8 顶点 / 6 三角形。
const BLADE_SEGMENTS := 3
const GRASS_SHADER := preload("res://game/fx/grass_blade.gdshader")
## 噪声场的世界尺寸与分辨率（米 / 像素）。
const FIELD_TILE := 64.0
const FIELD_RES := 128
## 车推草的作用范围（相对相机）与影响半径（米）。
const PUSH_RANGE := 45.0
const PUSH_RADIUS := 1.9
## 两层撒点预算：近景（NEAR_RADIUS 内）拿大头，远景铺满 build radius。
## 全均匀撒点时大半预算摊在 40 m 外、玩家脚下反而秃。
const NEAR_SHARE := 0.62

var enabled := true
var density := 1.0
var quality := "medium"
var grass_materials: Array[String] = []
var color_factor := 1.0

var _world: WorldBody
var _camera: Camera3D
var _cars: Array = []
var _last_build := Vector3(1e9, 0.0, 0.0)
var _timer := 0.0
var _rng := RandomNumberGenerator.new()
var _max_instances := 4200
var _variants: Array[MultiMeshInstance3D] = []
var _variant_meshes: Array[MultiMesh] = []
var _material: ShaderMaterial
var _atlas: Texture2D
var _field: Texture2D
var _wind_dir := Vector2(0.85, 0.53)
var _grid_cols := 2
var _grid_rows := 2
var _track_root := ""
var _logged := false
var _variant_weights: Array[float] = []
var _variant_weight_total := 1.0
var _density_clamped := 1.0
var _group_count := 0
var _mask_main_threshold := 0.0
# CSP [GRASS_FX] 形态：SHAPE_SIZE / SHAPE_CUT / SHAPE_TIDY（支持 "0.5, 1" 区间写法取均值）。
var _shape_size := 1.0
var _shape_cut := 0.0
var _shape_tidy := 0.0
var _full_track := false
var _full_built := false
var _is_mobile := false
var _build_radius := BUILD_RADIUS
var _wetness := 0.0
var _weather_timer := 0.0
## 地面色（草贴图平均色），喂给 grass_blade 的 `ground_tint`，让草叶和草皮同色相。
var _ground_tint := Color(1.0, 1.0, 1.0, 1.0)
var _ground_tint_ready := false

## Vector2i(chunk_x, chunk_z) -> Array[PackedVector3Array]（每个三角形 3 点）。
var _chunks: Dictionary = {}
## Vector2i(chunk_x, chunk_z) -> Array[Vector3]：地面候选点缓存（见
## `_chunk_ground_points`），跟相机无关，可以跨重建复用。
var _point_chunks: Dictionary = {}
var _triangle_count := 0
var _used_geometry := false


func setup(world: WorldBody, records: Array, quality_name: String, cars: Array = []) -> void:
	_world = world
	_cars = cars
	quality = quality_name
	_rng.seed = 0x5EED
	_is_mobile = OS.get_name() == "Android" or OS.get_name() == "iOS" \
		or RenderingServer.get_current_rendering_method() == "mobile"
	_build_radius = 58.0 if _is_mobile else BUILD_RADIUS
	_track_root = String(world.track_root())
	_apply_records(records)
	_max_instances = _quality_count()
	_full_track = quality == "ultra"
	_atlas = _load_or_make_atlas()
	_field = _make_field_texture()
	_create_multimeshes()
	_collect_geometry()
	if _chunks.is_empty():
		Log.load_warn("[grass-fx] 没有匹配到 GRASS_MATERIALS 的三角形，回退到 SurfaceMap 采样")
	else:
		print("[grass-fx] chunks=%d triangles=%d" % [_chunks.size(), _triangle_count])


func _process(delta: float) -> void:
	if not enabled or _world == null:
		return
	if _camera == null or not is_instance_valid(_camera):
		_camera = get_viewport().get_camera_3d()
	if _camera == null:
		return
	# 车是每帧动的，推草不能挂在重建节流上。
	_update_car_push()
	if _full_track and not _full_built:
		_full_built = true
		_build_full_track()
		return
	if _full_track:
		return
	_timer -= delta
	var moved := _camera.global_position.distance_to(_last_build)
	if _timer <= 0.0 and moved > REBUILD_MOVE:
		_timer = 0.9
		_rebuild()


## 天气风向 → 草场倒向/风强。FxRuntime 按 5 Hz 转发 WorldBody 的 wind。
func set_wind(wind: Vector3) -> void:
	var flat := Vector2(wind.x, wind.z)
	var speed := flat.length()
	if speed < 0.05:
		return
	_wind_dir = flat / speed
	if _material != null:
		_material.set_shader_parameter("wind_dir", _wind_dir)
		_material.set_shader_parameter("wind_gain", clampf(0.6 + speed * 0.12, 0.6, 1.8))


## 把最近两辆车的位置/半径/推倒强度喂给着色器。4 个 uniform + 一次线性扫描，
## 比每帧重建便宜几个数量级；相机范围外的车直接不参与。
func _update_car_push() -> void:
	if _material == null:
		return
	var pos_a := Vector3.ZERO
	var pos_b := Vector3.ZERO
	var power_a := 0.0
	var power_b := 0.0
	var best_a := PUSH_RANGE * PUSH_RANGE
	var best_b := PUSH_RANGE * PUSH_RANGE
	for car in _cars:
		if not (car is VehicleBody) or not is_instance_valid(car):
			continue
		var vehicle := car as VehicleBody
		var pos: Vector3 = vehicle.global_position
		var d := pos.distance_squared_to(_camera.global_position)
		if d > best_b:
			continue
		# 停着的车也压草（0.45），跑起来才掀得开。
		var power := 0.45 + 0.65 * clampf(vehicle.speed_kmh() / 80.0, 0.0, 1.0)
		if d < best_a:
			best_b = best_a
			pos_b = pos_a
			power_b = power_a
			best_a = d
			pos_a = pos
			power_a = power
		else:
			best_b = d
			pos_b = pos
			power_b = power
	_material.set_shader_parameter("car_push_a", Vector4(
		pos_a.x, pos_a.y, pos_a.z, PUSH_RADIUS if power_a > 0.0 else 0.0))
	_material.set_shader_parameter("car_push_b", Vector4(
		pos_b.x, pos_b.y, pos_b.z, PUSH_RADIUS if power_b > 0.0 else 0.0))
	_material.set_shader_parameter("car_push_strength", Vector2(power_a, power_b))




func _apply_records(records: Array) -> void:
	for record in records:
		if not (record is Dictionary):
			continue
		if String(record.get("module", "")) != "vettura.fx.grass":
			continue
		var values: Dictionary = record.get("values", {})
		if values.has("density"):
			density = clampf(_float(values["density"], 1.0), 0.05, 4.0)
		if values.has("color_factor"):
			color_factor = clampf(_float(values["color_factor"], 1.0), 0.2, 2.0)
		if values.has("grass_materials"):
			for part in _parts(values["grass_materials"]):
				var text := str(part).strip_edges()
				if not text.is_empty() and not grass_materials.has(text):
					grass_materials.append(text)
		if values.has("texture"):
			var path := str(values["texture"]).strip_edges()
			if not path.is_empty():
				var loaded := _try_load_track_texture(path)
				if loaded != null:
					_atlas = loaded
		if values.has("texture_grid"):
			var grid := _parts(values["texture_grid"])
			if grid.size() >= 2:
				_grid_cols = maxi(1, int(str(grid[0]).to_float()))
				_grid_rows = maxi(1, int(str(grid[1]).to_float()))
		if values.has("mask_main_threshold"):
			_mask_main_threshold = _float(values["mask_main_threshold"], _mask_main_threshold)
		if values.has("shape_size"):
			_shape_size = clampf(_range_average(values["shape_size"], _shape_size), 0.25, 3.0)
		if values.has("shape_cut"):
			_shape_cut = clampf(_range_average(values["shape_cut"], _shape_cut), 0.0, 1.0)
		if values.has("shape_tidy"):
			_shape_tidy = clampf(_range_average(values["shape_tidy"], _shape_tidy), 0.0, 1.0)
		if String(record.get("name", "")).begins_with("GRASS_FX_TEXTURE_GROUP"):
			_group_count += 1
		# CONFIGURATION 里的 texture_group_N_chance；按变体权重使用。
		for key in values.keys():
			var key_text := String(key)
			if key_text.begins_with("texture_group_") and key_text.ends_with("_chance"):
				var weight := _float(values[key], 1.0)
				_variant_weights.append(maxf(0.01, weight))


func _quality_count() -> int:
	# 移动端数量约桌面 45%（build radius 缩到 58 m），近景仍由 NEAR_SHARE 撑住，不会一眼看出秃。
	if _is_mobile:
		match quality:
			"off":
				return 0
			"low":
				return 1000
			"medium":
				return 3800
			"high":
				return 7600
			_:
				return 10000
	match quality:
		"off":
			return 0
		"low":
			return 2500
		"medium":
			return 9000
		"high":
			return 16000
		_:
			return 22000


func _create_multimeshes() -> void:
	_material = ShaderMaterial.new()
	_material.shader = GRASS_SHADER
	_material.set_shader_parameter("grass_atlas", _atlas)
	_material.set_shader_parameter("field_tex", _field)
	_material.set_shader_parameter("field_tile", FIELD_TILE)
	_material.set_shader_parameter("wind_dir", _wind_dir)
	# COLOR_FACTOR 是亮度倍率（CSP 语义）。`Color.darkened(n)` 是「变暗 n 的比例」，
	# 旧代码 darkened(0.8) 只剩 20% 亮度、草成黑剪影，这里直接当倍率用。
	_material.set_shader_parameter("tint", Color(color_factor, color_factor, color_factor, 1.0))
	# 边缘 alpha 淡出避免「草突然消失」的硬边；淡出终点必须等于撒点半径
	# （`_build_radius`），否则实例在 78 m 处直接被截断，最后 4 m 根本没有
	# alpha 过渡——远处就是一刀切的直线。移动端同理缩到 57 m。
	_material.set_shader_parameter("fade_start", 32.0 if _is_mobile else 42.0)
	_material.set_shader_parameter("fade_end", 57.0 if _is_mobile else 78.0)
	# 远处不缩小、靠加宽补偿密度：起点比淡出更早，两个区间重叠才不会中景秃。
	_material.set_shader_parameter("far_start", 22.0 if _is_mobile else 28.0)
	_material.set_shader_parameter("far_end", 48.0 if _is_mobile else 66.0)
	_material.set_shader_parameter("shape_size", _shape_size)
	_material.set_shader_parameter("shape_cut", _shape_cut)
	_material.set_shader_parameter("shape_tidy", _shape_tidy)

	var cells := mini(_grid_cols * _grid_rows, 8)
	if _group_count > cells:
		cells = mini(_group_count, 8)
	if _variant_weights.size() < cells:
		_variant_weights.resize(cells)
		_variant_weights.fill(1.0)
	_variant_weight_total = 0.0
	for weight in _variant_weights:
		_variant_weight_total += maxf(0.0, weight)
	_density_clamped = clampf(density, 0.2, 2.0)
	for index in cells:
		var cell := Vector2(index % _grid_cols, index / _grid_cols)
		var mesh := _make_blade_mesh(cell)
		var multimesh := MultiMesh.new()
		multimesh.transform_format = MultiMesh.TRANSFORM_3D
		multimesh.use_colors = true
		multimesh.mesh = mesh
		multimesh.instance_count = 0
		var instance := MultiMeshInstance3D.new()
		instance.name = "GrassVariant%d" % index
		instance.multimesh = multimesh
		instance.material_override = _material
		instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
		add_child(instance)
		_variants.append(instance)
		_variant_meshes.append(multimesh)


func _make_blade_mesh(cell: Vector2) -> ArrayMesh:
	var u0 := cell.x / float(_grid_cols)
	var v0 := cell.y / float(_grid_rows)
	var u1 := (cell.x + 1.0) / float(_grid_cols)
	var v1 := (cell.y + 1.0) / float(_grid_rows)
	var half := BLADE_WIDTH * 0.5
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var indices := PackedInt32Array()
	# 纵向分段：着色器按 height² 弯曲，只有上下两排顶点时叶片会被“斜切”，
	# 分段后才是弧形倒伏；UV 的 v 在段间线性插值（v1 在下、v0 在上）。
	for row in BLADE_SEGMENTS + 1:
		var t := float(row) / BLADE_SEGMENTS
		var y := BLADE_HEIGHT * t
		var v := lerpf(v1, v0, t)
		vertices.append(Vector3(-half, y, 0.0))
		vertices.append(Vector3(half, y, 0.0))
		normals.append(Vector3(0.0, 0.0, 1.0))
		normals.append(Vector3(0.0, 0.0, 1.0))
		uvs.append(Vector2(u0, v))
		uvs.append(Vector2(u1, v))
	for row in BLADE_SEGMENTS:
		var base := row * 2
		indices.append(base)
		indices.append(base + 1)
		indices.append(base + 3)
		indices.append(base)
		indices.append(base + 3)
		indices.append(base + 2)
	var arrays := []
	arrays.resize(Mesh.ARRAY_MAX)
	arrays[Mesh.ARRAY_VERTEX] = vertices
	arrays[Mesh.ARRAY_NORMAL] = normals
	arrays[Mesh.ARRAY_TEX_UV] = uvs
	arrays[Mesh.ARRAY_INDEX] = indices
	var mesh := ArrayMesh.new()
	mesh.add_surface_from_arrays(Mesh.PRIMITIVE_TRIANGLES, arrays)
	return mesh


func _collect_geometry() -> void:
	if _world == null:
		return
	for node in _world.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance == null or mesh_instance.mesh == null or _under_vehicle(mesh_instance):
			continue
		var mesh := mesh_instance.mesh
		for surface in mesh.get_surface_count():
			var material := mesh_instance.get_surface_override_material(surface)
			if material == null:
				material = mesh.surface_get_material(surface)
			var material_name := ""
			if material != null:
				material_name = String(material.resource_name)
			var node_name := String(mesh_instance.name)
			if not _is_grass_material(material_name, node_name):
				continue
			_add_surface_triangles(mesh_instance, mesh, surface, material)
			_tint_material(mesh_instance, surface, material)
			if _triangle_count >= MAX_GRASS_TRIANGLES:
				return


func _is_grass_material(material_name: String, node_name: String) -> bool:
	var haystack := (material_name + " " + node_name).to_lower()
	if grass_materials.is_empty():
		return haystack.contains("grass") or haystack.contains("top2") or haystack.contains("dirt") or haystack.contains("sand")
	for selector in grass_materials:
		var needle := selector.to_lower().trim_prefix("*").trim_suffix("*")
		if not needle.is_empty() and haystack.contains(needle):
			return true
	return false


func _add_surface_triangles(mesh_instance: MeshInstance3D, mesh: Mesh, surface: int, _material: Material) -> void:
	var arrays := mesh.surface_get_arrays(surface)
	if arrays.size() <= Mesh.ARRAY_VERTEX:
		return
	var vertices = arrays[Mesh.ARRAY_VERTEX]
	if not (vertices is PackedVector3Array) or vertices.is_empty():
		return
	var index_array = arrays[Mesh.ARRAY_INDEX] if arrays.size() > Mesh.ARRAY_INDEX else PackedInt32Array()
	var indices: PackedInt32Array
	if index_array is PackedInt32Array and not index_array.is_empty():
		indices = index_array
	else:
		indices = PackedInt32Array()
		for i in vertices.size():
			indices.append(i)

	var transform := mesh_instance.global_transform
	var limit := mini(indices.size(), MAX_GRASS_TRIANGLES - _triangle_count)
	var i := 0
	while i + 2 < limit:
		var a: Vector3 = transform * vertices[indices[i]]
		var b: Vector3 = transform * vertices[indices[i + 1]]
		var c: Vector3 = transform * vertices[indices[i + 2]]
		i += 3
		var normal: Vector3 = (b - a).cross(c - a)
		if normal.length_squared() < 1e-8:
			continue
		if absf(normal.normalized().y) < 0.25:
			continue
		var centroid: Vector3 = (a + b + c) / 3.0
		var key := Vector2i(
			int(floor(centroid.x / CHUNK_SIZE)),
			int(floor(centroid.z / CHUNK_SIZE))
		)
		if not _chunks.has(key):
			_chunks[key] = []
		_chunks[key].append(PackedVector3Array([a, b, c]))
		_triangle_count += 1
		if _triangle_count >= MAX_GRASS_TRIANGLES:
			return


func _tint_material(mesh_instance: MeshInstance3D, surface: int, material: Material) -> void:
	if not (material is StandardMaterial3D):
		return
	# 只在真正草材质上压暗，不碰车漆/路面。
	if not _is_grass_material(String(material.resource_name), String(mesh_instance.name)):
		return
	var source := material as StandardMaterial3D
	# 地面色：草叶要和脚下的草皮同一个色相，否则远看是“深色补丁贴亮地面”。
	# 优先取草贴图的平均色（赛道各处的草色差得很大），取不到才退回 albedo_color。
	if not _ground_tint_ready:
		_ground_tint_ready = true
		_ground_tint = _sample_ground_tint(source)
		if _material != null:
			_material.set_shader_parameter("ground_tint", _ground_tint)
	var dup := source.duplicate() as StandardMaterial3D
	# 只压 8%：草卡片现在和图集同亮度，压太多会让草皮比草叶亮、边界更明显。
	dup.albedo_color = dup.albedo_color.darkened(0.08)
	dup.roughness = minf(dup.roughness, 0.95)
	mesh_instance.set_surface_override_material(surface, dup)


## 草贴图的平均色（当作地面色）。`get_image()` 是 GPU 回读，只做一次，且
## 限制尺寸——超大贴图直接放弃，不为了配色把加载时间拖长。
func _sample_ground_tint(material: StandardMaterial3D) -> Color:
	var tex := material.albedo_texture
	if tex != null:
		var image := tex.get_image()
		if image != null and not image.is_empty() and image.get_width() <= 2048 \
			and image.get_height() <= 2048:
			var copy := Image.new()
			copy.copy_from(image)
			# KN5 贴图多为 BC 压缩格式，get_pixel/resize 都要先解压；
			# 解压失败就当没有贴图，退回 albedo_color（不能中断重建）。
			if copy.is_compressed() and copy.decompress() != OK:
				copy = Image.new()
			if not copy.is_empty():
				copy.resize(1, 1, Image.INTERPOLATE_BILINEAR)
				var average := copy.get_pixel(0, 0)
				# 贴图平均色可能被暗部带偏，抬亮度后再夹住，避免整片草变黑。
				return Color(
					clampf(average.r * 2.2, 0.25, 1.4),
					clampf(average.g * 2.2, 0.25, 1.4),
					clampf(average.b * 2.2, 0.25, 1.4),
					1.0
				)
	var color := material.albedo_color
	if color.r > 0.92 and color.g > 0.92 and color.b > 0.92:
		return Color(1.0, 1.0, 1.0, 1.0)
	return Color(color.r, color.g, color.b, 1.0)


func _rebuild() -> void:
	if _world == null or _camera == null or _variants.is_empty():
		return
	var started := Time.get_ticks_usec()
	_last_build = _camera.global_position
	var buckets: Array[Array] = []
	for _i in _variants.size():
		buckets.append([])

	var candidates := _candidate_triangles()
	if not candidates.is_empty():
		_used_geometry = true
		_place_from_triangles(candidates, buckets)
	else:
		_used_geometry = false
		_place_from_surface_map(buckets)
	var placed_at := Time.get_ticks_usec()

	var total := 0
	for items: Array in buckets:
		total += items.size() / 2
	_apply_buckets(buckets)
	if not _logged:
		_logged = true
		print("[grass] instances=%d variants=%d atlas=%s geometry=%s" % [
			total, _variants.size(), _atlas != null, _used_geometry])
	if OS.get_environment("VETTURA_GRASS_TIMING") == "1":
		var now := Time.get_ticks_usec()
		print("[grass] rebuild %.1f ms (place %.1f / upload %.1f) instances=%d geometry=%s" % [
			(now - started) / 1000.0,
			(placed_at - started) / 1000.0,
			(now - placed_at) / 1000.0,
			total, _used_geometry])


func _candidate_triangles() -> Array:
	var result: Array = []
	if _chunks.is_empty():
		return result
	var cx := int(floor(_last_build.x / CHUNK_SIZE))
	var cz := int(floor(_last_build.z / CHUNK_SIZE))
	var reach := int(ceil(_build_radius / CHUNK_SIZE))
	for dx in range(-reach, reach + 1):
		for dz in range(-reach, reach + 1):
			var key := Vector2i(cx + dx, cz + dz)
			if _chunks.has(key):
				result.append_array(_chunks[key])
	return result


## 近景层的半径（米）：这一圈内才是“看得清草叶”的范围。
func _near_radius() -> float:
	return 20.0 if _is_mobile else 26.0


func _place_from_triangles(candidates: Array, buckets: Array[Array]) -> void:
	var near := int(_max_instances * NEAR_SHARE)
	# 远景层：均匀铺满，负责“一直有草”的连续性；
	# 近景层：只填相机周围，负责密度。两层叠起来，近处才像草地而不是斑点。
	# 近景先按三角形重心筛一遍，省掉“随机取三角形再被距离拒绝”的无效循环
	# （26 m 只占 78 m 圆盘面积的 11%，纯拒绝要 14 次尝试才中一次）。
	var near_triangles := _filter_near_triangles(candidates, _near_radius())
	_scatter_triangles(candidates, _max_instances - near, _build_radius, 3, buckets)
	if not near_triangles.is_empty():
		_scatter_triangles(near_triangles, near, _near_radius(), 3, buckets)


## 筛出重心（含三角形半径余量）落在 max_dist 内的三角形。
func _filter_near_triangles(candidates: Array, max_dist: float) -> Array:
	var near: Array = []
	for triangle: PackedVector3Array in candidates:
		var centroid := (triangle[0] + triangle[1] + triangle[2]) / 3.0
		var reach := maxf(
			centroid.distance_to(triangle[0]),
			maxf(centroid.distance_to(triangle[1]), centroid.distance_to(triangle[2])))
		if centroid.distance_to(_last_build) - reach <= max_dist:
			near.append(triangle)
	return near


func _scatter_triangles(
	candidates: Array, count: int, max_dist: float, attempts_per: int, buckets: Array[Array]
) -> void:
	if count <= 0 or candidates.is_empty():
		return
	var attempts := count * attempts_per
	var placed := 0
	while attempts > 0 and placed < count:
		attempts -= 1
		var triangle: PackedVector3Array = candidates[_rng.randi_range(0, candidates.size() - 1)]
		var r1 := _rng.randf()
		var r2 := _rng.randf()
		if r1 + r2 > 1.0:
			r1 = 1.0 - r1
			r2 = 1.0 - r2
		var point := triangle[0] + (triangle[1] - triangle[0]) * r1 + (triangle[2] - triangle[0]) * r2
		if point.distance_to(_last_build) > max_dist:
			continue
		_add_instance(point, buckets)
		placed += 1


## 回退撒点的网格步长（米）。旧实现用“随机点 + 拒绝采样”，每次重建要
## 向 Rust 查询十几万次表面（Daytona 实测 12 次尝试/株 × 14000 株）；
## 改成先按 1.25 m 网格筛出真正长草的位置，再从候选点里抽样，查询量降一个
## 数据级，草的宏观分布仍是“草地区域内均匀”，肉眼看不出差别。
const GRASS_SAMPLE_STEP := 1.6

func _place_from_surface_map(buckets: Array[Array]) -> void:
	var points := _grass_candidate_points()
	if points.is_empty():
		return
	# 按距离切两批，省掉撒点时的拒绝循环（候选点已经筛过草种类和高度）。
	# 近景层再按视野方向收一下：相机后方 8 m 以外的点玩家看不见，留给远景层，
	# 同一份预算把可见方向的密度再抬一倍（追车相机永远朝前看）。
	var near_radius := _near_radius()
	var forward := -_camera.global_transform.basis.z
	var flat_forward := Vector2(forward.x, forward.z)
	if flat_forward.length_squared() < 1e-4:
		flat_forward = Vector2(0.0, -1.0)
	flat_forward = flat_forward.normalized()
	var near: Array[Vector3] = []
	var far: Array[Vector3] = []
	for base in points:
		var offset := base - _last_build
		var dist := offset.length()
		if dist > near_radius:
			far.append(base)
		elif dist <= 8.0 or Vector2(offset.x, offset.z).dot(flat_forward) > 0.0:
			near.append(base)
		else:
			far.append(base)
	var near_count := int(_max_instances * NEAR_SHARE)
	if near.is_empty():
		near_count = 0
	elif far.is_empty():
		near_count = _max_instances
	_scatter_points(far, _max_instances - near_count, buckets)
	_scatter_points(near, near_count, buckets)


func _scatter_points(points: Array[Vector3], count: int, buckets: Array[Array]) -> void:
	if points.is_empty() or count <= 0:
		return
	# 格心高度代表整格：抖动只在本格内（±0.35 格 ≈ 0.44 m），普通赛道边坡的
	# 高差在厘米级，草叶 0.9 m 高，看不出台阶；这样每株不用再跨语言查一次
	# 高度（Daytona 实测能省 14 ms/次重建）。
	var half := GRASS_SAMPLE_STEP * 0.35
	for _i in count:
		var base: Vector3 = points[_rng.randi_range(0, points.size() - 1)]
		var point := base + Vector3(
			_rng.randf_range(-half, half), 0.0, _rng.randf_range(-half, half))
		_add_instance(point, buckets)


## 按网格筛出当前相机附近真正长草（Grass/Gravel/Sand/Dirt）的地面点。
func _grass_candidate_points() -> Array[Vector3]:
	var points: Array[Vector3] = []
	var cx := int(floor(_last_build.x / CHUNK_SIZE))
	var cz := int(floor(_last_build.z / CHUNK_SIZE))
	var reach := int(ceil(_build_radius / CHUNK_SIZE))
	var radius_sq := _build_radius * _build_radius
	for dz in range(-reach, reach + 1):
		for dx in range(-reach, reach + 1):
			for base: Vector3 in _chunk_ground_points(Vector2i(cx + dx, cz + dz)):
				var ox := base.x - _last_build.x
				var oz := base.z - _last_build.z
				if ox * ox + oz * oz > radius_sq:
					continue
				points.append(base)
	return points


## 每个 24 m 块的地面候选点缓存：采样结果只跟地面有关，跟相机无关。缓存后
## 一次重建只需补采样新驶入的边缘块（约 13 块 ≈ 5k 次），不必每次对 78 m
## 范围重跑 ~15k 次跨语言 surface 查询（实测单次重建 35~70 ms 的主因）。
func _chunk_ground_points(key: Vector2i) -> Array[Vector3]:
	if _point_chunks.has(key):
		var cached: Array[Vector3] = _point_chunks[key]
		return cached
	var step := GRASS_SAMPLE_STEP
	var origin_x := key.x * CHUNK_SIZE
	var origin_z := key.y * CHUNK_SIZE
	var count := int(ceil(CHUNK_SIZE / step))
	var points: Array[Vector3] = []
	for iz in count:
		for ix in count:
			var x := origin_x + (ix + 0.5) * step
			var z := origin_z + (iz + 0.5) * step
			var sample: Vector2 = _world.surface_sample_at(x, z)
			if _is_grass_kind_id(int(sample.x)):
				points.append(Vector3(x, sample.y, z))
	_point_chunks[key] = points
	return points


func _add_instance(point: Vector3, buckets: Array[Array]) -> void:
	var variant := _choose_variant()
	var scale := _rng.randf_range(0.55, 1.6) * _density_clamped
	var basis := Basis(Vector3.UP, _rng.randf_range(0.0, TAU))
	basis = basis.scaled(Vector3(scale, scale, scale))
	var color := Color(
		_rng.randf_range(0.72, 1.0),
		_rng.randf_range(0.82, 1.0),
		_rng.randf_range(0.62, 0.92),
		# alpha 不是透明度，是着色器里的“每株相位”：风摆不会整片同频。
		_rng.randf()
	)
	# 每个 bucket 存「Transform3D, Color」交替的扁平数组：2 万株如果每株建一个
	# Dictionary，光分配 + 回读就要 40 ms（重建卡顿的主因）。
	var bucket: Array = buckets[variant]
	bucket.append(Transform3D(basis, point))
	bucket.append(color)


func _choose_variant() -> int:
	if _variants.is_empty():
		return 0
	if _variant_weights.is_empty() or _variant_weight_total <= 0.0:
		return _rng.randi_range(0, _variants.size() - 1)
	var roll := _rng.randf() * _variant_weight_total
	for index in mini(_variants.size(), _variant_weights.size()):
		roll -= _variant_weights[index]
		if roll <= 0.0:
			return index
	return _variants.size() - 1


func _build_full_track() -> void:
	if _world == null or _camera == null:
		return
	_last_build = _camera.global_position
	var buckets: Array[Array] = []
	for _i in _variants.size():
		buckets.append([])
	var candidates := _all_triangles()
	if candidates.is_empty():
		return
	var target := mini(_max_instances * 2, 30000)
	var attempts := target * 3
	var placements := 0
	for _i in attempts:
		if placements >= target:
			break
		var triangle: PackedVector3Array = candidates[_rng.randi_range(0, candidates.size() - 1)]
		var r1 := _rng.randf()
		var r2 := _rng.randf()
		if r1 + r2 > 1.0:
			r1 = 1.0 - r1
			r2 = 1.0 - r2
		var point := triangle[0] + (triangle[1] - triangle[0]) * r1 + (triangle[2] - triangle[0]) * r2
		_add_instance(point, buckets)
		placements += 1
	# 全赛道只做“底色覆盖”；再叠一层相机附近的高密度草（和局部模式同样按
	# 近/远两层分配预算），避免整体太稀。
	var local_candidates := _candidate_triangles()
	var before := _count_placed(buckets)
	if not local_candidates.is_empty():
		_place_from_triangles(local_candidates, buckets)
	else:
		# 附近没有草材质三角形（Daytona 这类靠 surface 表标记草地），ultra 也
		# 必须能回退采样，否则只有全赛道底色层有草、相机附近反而秃。
		_place_from_surface_map(buckets)
	placements += _count_placed(buckets) - before
	_apply_buckets(buckets)
	if not _logged:
		_logged = true
		print("[grass] full_track instances=%d variants=%d atlas=%s" % [
			placements, _variants.size(), _atlas != null])


func _all_triangles() -> Array:
	var result: Array = []
	for value in _chunks.values():
		result.append_array(value)
	return result


func _count_placed(buckets: Array[Array]) -> int:
	var total := 0
	# bucket 是「Transform3D, Color」交替的扁平数组，一株两项 = size/2。
	# 旧代码多除了一次 2，ultra 的实例数日志和 `placements` 统计都只有真值的一半。
	for items: Array in buckets:
		total += items.size() / 2
	return total


func _apply_buckets(buckets: Array[Array]) -> void:
	for index in _variants.size():
		var multimesh := _variant_meshes[index]
		var items: Array = buckets[index]
		var count := items.size() / 2
		multimesh.instance_count = 0
		multimesh.instance_count = count
		for item_index in count:
			multimesh.set_instance_transform(item_index, items[item_index * 2])
			multimesh.set_instance_color(item_index, items[item_index * 2 + 1])


func _is_grass_kind_id(kind_id: int) -> bool:
	# 对应 `vettura_track::SurfaceKind::ALL` 的下标：Grass / Gravel / Sand / Dirt。
	return kind_id == 3 or kind_id == 4 or kind_id == 5 or kind_id == 6


func _under_vehicle(node: Node) -> bool:
	var current := node
	while current != null:
		if current is VehicleBody:
			return true
		current = current.get_parent()
	return false


func _load_or_make_atlas() -> Texture2D:
	if _atlas != null:
		return _atlas
	return _make_procedural_atlas()


func _try_load_track_texture(path: String) -> Texture2D:
	var normalized := path.replace("\\", "/")
	var candidates: Array[String] = []
	var cursor := _track_root
	for _i in 4:
		candidates.append(cursor.path_join("extension/textures").path_join(normalized))
		candidates.append(cursor.path_join("extension").path_join(normalized))
		candidates.append(cursor.path_join(normalized))
		var parent := cursor.get_base_dir()
		if parent == cursor or parent.is_empty():
			break
		cursor = parent
	for candidate in candidates:
		if FileAccess.file_exists(candidate):
			var image := Image.load_from_file(candidate)
			if image != null and not image.is_empty():
				return ImageTexture.create_from_image(image)
	return null


## 可平铺噪声场（R 风-宏观 / G 风-细节 / B 成簇密度 / A 枯草斑）。
##
## 旧版把风场、成簇、枯草全放在着色器里逐顶点/逐像素算 hash（每株约 28 次、
## 每像素约 12 次）。参考文章的做法改成「一张世界空间噪声贴图 + 两次
## textureLod」：GDScript 只在 setup 时生成一次，顶点/片元只剩纹理采样，
## 移动端省下来的 ALU 相当可观，而且噪声连续、没有 hash 的台阶感。
##
## 生成方式：小整数晶格铺随机值 → 末行/末列复制首行/首列 → Image.resize
## 三次插值放大。晶格首尾相接，放大后就是可平铺的，不必手写无缝噪声。
func _make_field_texture() -> ImageTexture:
	var rng := RandomNumberGenerator.new()
	rng.seed = 0x9A55
	var channels: Array[Image] = []
	for _channel in 4:
		var coarse := _lattice_image(4, rng)
		var fine := _lattice_image(13, rng)
		channels.append(_mix_lattice(coarse, fine))
	var image := Image.create(FIELD_RES, FIELD_RES, false, Image.FORMAT_RGBA8)
	for y in FIELD_RES:
		for x in FIELD_RES:
			image.set_pixel(x, y, Color(
				channels[0].get_pixel(x, y).r,
				channels[1].get_pixel(x, y).r,
				channels[2].get_pixel(x, y).r,
				channels[3].get_pixel(x, y).r
			))
	image.generate_mipmaps()
	return ImageTexture.create_from_image(image)


func _lattice_image(cells: int, rng: RandomNumberGenerator) -> Image:
	var size := cells + 1
	var image := Image.create(size, size, false, Image.FORMAT_RGBA8)
	for y in size:
		for x in size:
			var value := rng.randf()
			image.set_pixel(x, y, Color(value, value, value, 1.0))
	for i in size:
		image.set_pixel(cells, i, image.get_pixel(0, i))
	for i in size:
		image.set_pixel(i, cells, image.get_pixel(i, 0))
	image.resize(FIELD_RES, FIELD_RES, Image.INTERPOLATE_CUBIC)
	return image


func _mix_lattice(coarse: Image, fine: Image) -> Image:
	var image := Image.create(FIELD_RES, FIELD_RES, false, Image.FORMAT_RGBA8)
	for y in FIELD_RES:
		for x in FIELD_RES:
			var value := clampf(
				coarse.get_pixel(x, y).r * 0.62 + fine.get_pixel(x, y).r * 0.38, 0.0, 1.0)
			image.set_pixel(x, y, Color(value, value, value, 1.0))
	return image


## 程序化草叶图集。
##
## 参考 OverTake `Grass Textures Pack for default tracks (2D Meshes)`（medievalcpu）：
## - 「More Dense / high resolution」：同样 2×2 图集，格子从 128 提到 256 px，每格
##   草叶从 7 片提到 20 片（移动端按作者的 light 版思路降到 128 px / 12 片）；
## - 每片草叶有独立的高度、弯曲、宽度、色相与明度，避免整格像复制粘贴；
## - 比原版略增饱和度（“slight bit saturation … not too much”）；
## - 贴图带 mipmap：远处 minification 不再闪烁，配合远处色对齐收口。
func _make_procedural_atlas() -> Texture2D:
	_grid_cols = 2
	_grid_rows = 2
	var cell := 128 if _is_mobile else 256
	var blades_per_card := 12 if _is_mobile else 20
	var image := Image.create(cell * 2, cell * 2, false, Image.FORMAT_RGBA8)
	image.fill(Color(0, 0, 0, 0))
	var rng := RandomNumberGenerator.new()
	rng.seed = 0x91A55
	for variant in 4:
		var cx := (variant % 2) * cell
		var cy := (variant / 2) * cell
		for blade in blades_per_card:
			# 根部沿卡片底部均匀铺开再加抖动：保证每张卡片两侧都长满，不会出现
			# 半边空白的“秃卡片”，同时不排成等距栅栏。
			var spread := clampf(
				(float(blade) + 0.5) / float(blades_per_card) + rng.randf_range(-0.035, 0.035),
				0.05, 0.95)
			var base_x := cx + float(cell) * spread
			var bend := rng.randf_range(-0.16, 0.16) * float(cell)
			var height := rng.randf_range(0.42, 0.99) * float(cell)
			var width_base := rng.randf_range(0.014, 0.032) * float(cell)
			var width_tip := maxf(0.7, width_base * rng.randf_range(0.10, 0.22))
			# 比原版略高的饱和度（R/G 略抬、B 略低），单叶之间再有轻微色相/明度差。
			var srgb := Color(
				rng.randf_range(0.28, 0.41),
				rng.randf_range(0.45, 0.62),
				rng.randf_range(0.16, 0.25),
				1.0
			).srgb_to_linear()
			var gain := rng.randf_range(0.80, 1.12)
			var root_col := Color(
				clampf(srgb.r * 2.4 * gain * 0.82, 0.0, 1.0),
				clampf(srgb.g * 2.4 * gain * 0.88, 0.0, 1.0),
				clampf(srgb.b * 2.4 * gain * 0.78, 0.0, 1.0),
				1.0
			)
			var tip_col := Color(
				clampf(srgb.r * 2.4 * gain * 1.08, 0.0, 1.0),
				clampf(srgb.g * 2.4 * gain * 1.04, 0.0, 1.0),
				clampf(srgb.b * 2.4 * gain * 0.92, 0.0, 1.0),
				1.0
			)
			for y in int(height):
				var t := float(y) / height
				var x := base_x + bend * t * t
				var half_w := lerpf(width_base, width_tip, pow(t, 0.8)) * 0.5
				# 叶尖 12% 做 alpha 收尖，避免硬切平头。
				var tip_fade := clampf((1.0 - t) / 0.12, 0.0, 1.0)
				var color := root_col.lerp(tip_col, t)
				var px0 := int(floor(x - half_w - 1.0))
				var px1 := int(ceil(x + half_w + 1.0))
				for px in range(px0, px1 + 1):
					var py := cy + cell - 1 - y
					if px < cx or px >= cx + cell or py < cy or py >= cy + cell:
						continue
					# 1 px 抗锯齿软边：越靠叶缘覆盖越低。
					var d := absf(float(px) + 0.5 - x)
					var cov := clampf(half_w + 0.75 - d, 0.0, 1.0)
					var a := clampf(cov * tip_fade, 0.0, 1.0)
					if a <= 0.002:
						continue
					var old := image.get_pixel(px, py)
					var out_a := a + old.a * (1.0 - a)
					if out_a <= 0.002:
						continue
					var w := a / out_a
					image.set_pixel(px, py, Color(
						color.r * w + old.r * (1.0 - w),
						color.g * w + old.g * (1.0 - w),
						color.b * w + old.b * (1.0 - w),
						out_a
					))
	# 远处缩小到几像素时靠 mipmap 稳住枝叶覆盖率，不然整片草会闪。
	image.generate_mipmaps()
	return ImageTexture.create_from_image(image)


func _parts(value: Variant) -> Array:
	if value is Array:
		return value
	return str(value).split(",", false)


## CSP 的 SHAPE_* 允许写单个值或 "min, max" 区间；这里取区间均值。
func _range_average(value: Variant, fallback: float) -> float:
	var parts := _parts(value)
	var total := 0.0
	var count := 0
	for part in parts:
		var text := str(part).strip_edges()
		if text.is_valid_float():
			total += text.to_float()
			count += 1
	return total / float(count) if count > 0 else fallback


func _float(value: Variant, fallback: float) -> float:
	if value is Array:
		if value.is_empty():
			return fallback
		value = value[0]
	var text := str(value).strip_edges()
	return text.to_float() if text.is_valid_float() else fallback
