extends Node3D
## GrassFX v5：运行时草地的确定性分块 + 流式加载 + 手写草叶 LOD。
##
## 与旧版（v4）的区别：
## 1. 不再在相机每移动 9 m 时清空并重传全部实例。每个 24 m 块按固定种子生成一次，
##    相机只负责加载/释放块；实例数据一次写入 MultiMesh.buffer（20 float/株）。
## 2. 每块分远景层（铺到 fade_end）和近景高密度层（在 near_radius 内淡出）。两层密度
##    由全景预算按面积换算，实际数量随块内草地面积和成簇噪声自动变化。
## 3. 疏密和高度在撒点阶段就按风场贴图 B 通道拒绝采样，不再在片元里把草缩没；
##    这样“稀疏区”真的少实例、少顶点。
## 4. 草叶 LOD 是手写网格（4/2/1 段），按块内最近草叶到相机的距离保守降级：块里
##    只要还有一株没到阈值，整块就不降，避免近处草被提前减段；这里不使用自动
##    Mesh LOD（见 docs/rendering/rendering-pipeline-overview.md 的 Mesh LOD 章节）。
## 5. 视觉上保留圆柱 billboard、图集、ground_tint、湿草和双车推草，同时加入
##    根→尖渐变、根部假 AO、草尖随机褪色、有符号风浪（亮区顺风/暗区逆风）和
##    玩家/鼠标推草。风全部在 vertex() 里算，脚本不逐帧写时间。
##
## 外部接口保持不变：setup(world, records, quality_name, cars)、set_wind(wind)；
## 新增 set_player_push(pos, strength, radius) 和 debug_stats()。
## 调节手感看 game/fx/README.md 的“参数手感对照表”。

const CHUNK_SIZE := 24.0
const MAX_GRASS_TRIANGLES := 120_000
## 归一化草叶网格：X ∈ [-0.5, 0.5]，Y ∈ [0, 1]（根 0、尖 1）；实例 X/Y 缩放分别给宽度和高度。
const BLADE_WIDTH := 0.68
const BLADE_HEIGHT_MIN := 0.12
const BLADE_HEIGHT_MAX := 0.35
const GRASS_SHADER := preload("res://game/fx/grass_blade.gdshader")
const GRASS_SHADER_SCISSOR := preload("res://game/fx/grass_blade_scissor.gdshader")
## 风场贴图的世界尺寸/分辨率（与 shader 的 wind_noise_size 默认一致）。
const FIELD_TILE := 64.0
const FIELD_RES := 128
const FIELD_MASK := FIELD_RES - 1
## 车推草：最近两辆车进 uniform；玩家/鼠标位置单独一个槽，不用逐株实例数据。
const PUSH_RANGE := 45.0
const PUSH_RADIUS := 1.9
const NEAR_SHARE := 0.62
## 回退撒点的网格步长（米）——与旧版一致，按块缓存。
const GRASS_SAMPLE_STEP := 1.6
## 流式加载：相机移动超过 1.5 m 或间隔 0.18 s 重算需要的块；
## 已经加载的块多留 8 m 再卸载，避免在边界来回抖动。
const STREAM_INTERVAL := 0.18
const STREAM_MOVE := 1.5
const STREAM_HYSTERESIS := 8.0
const NEAR_HYSTERESIS := 5.0
## 几何撒点 / SurfaceMap 回退切换的滞回距离：进入用基础阈值，退出多留 16 m，
## 避免相机在最后一个几何草块边缘来回时连续 _clear_all_layers() 重建。
const MODE_HYSTERESIS := 16.0
const LOAD_MARGIN := 2.0
## 每帧分片预算：把一次 4~6 ms 的块生成摊到几帧；移动端预算更小。
const BUILD_BUDGET_USEC_DESKTOP := 2500
const BUILD_BUDGET_USEC_MOBILE := 1400
const MAX_ATTEMPTS_DESKTOP := 1200
const MAX_ATTEMPTS_MOBILE := 700
const PROBES_PER_FRAME_DESKTOP := 2
const PROBES_PER_FRAME_MOBILE := 1
## 单次 _advance_job 最多尝试数：它决定最小分片粒度，需小于每帧总尝试数。
const MAX_ATTEMPTS_PER_SLICE := 250
## 撒点接受率的均值（shader/field 生成后统计出来的经验中值，见 _sample_density）。
## attempts = density * area / mean，实际实例数≈density * area，稀疏区自动少。
const FIELD_ACCEPT_MEAN := 0.62
const FIELD_ACCEPT_MIN := 0.28
## MultiMesh.buffer 每实例：12 个变换 float + 4 个颜色 + 4 个自定义数据。
const BUFFER_STRIDE := 20

const LAYER_FAR := 0
const LAYER_NEAR := 1


class GrassLayer:
	var layer_key: Vector3i
	var layer: int
	var node: MultiMeshInstance3D
	var multimesh: MultiMesh
	var bounds: AABB
	var lod := 0
	var count := 0


class BuildJob:
	var layer_key: Vector3i
	var cell: Vector2i
	var layer: int
	var use_geometry := false
	var rng := RandomNumberGenerator.new()
	var attempts_left := 0
	var blocks: Array[PackedFloat32Array] = []
	var placed := 0
	var min_x := INF
	var max_x := -INF
	var min_z := INF
	var max_z := -INF
	var min_y := INF
	var max_y := -INF


var enabled := true
var density := 1.0
var quality := "medium"
var grass_materials: Array[String] = []
var color_factor := 1.0

var _world: WorldBody
var _camera: Camera3D
var _cars: Array = []
var _material: ShaderMaterial
var _atlas: Texture2D
var _field_tex: Texture2D
var _field_density := PackedFloat32Array()
var _accept_mean := FIELD_ACCEPT_MEAN
var _wind_dir := Vector2(0.85, 0.53)
var _grid_cols := 2
var _grid_rows := 2
var _atlas_cells := 4
var _variant_weights: Array[float] = []
var _variant_weight_total := 1.0
var _density_clamped := 1.0
var _max_instances := 9000
var _build_radius := 78.0
var _fade_start := 42.0
var _fade_end := 78.0
var _far_start := 28.0
var _far_end := 66.0
var _near_radius := 26.0
var _near_blend := 2.5
var _near_density := 0.0
var _far_density := 0.0
var _segments: Array[int] = [4, 2, 1]
var _lod_thresholds: Array[float] = [26.0, 52.0]
var _lod_meshes: Array[ArrayMesh] = []
var _is_mobile := false
var _is_compat := false
var _use_scissor := false
var _track_root := ""
var _logged := false
var _ground_tint := Color(1.0, 1.0, 1.0, 1.0)
var _ground_tint_ready := false

## 草候选（按块缓存；几何撒点用 _chunks，回退撒点用 _point_chunks）。
var _chunks: Dictionary = {}
var _chunk_areas: Dictionary = {}
var _point_chunks: Dictionary = {}
var _triangle_count := 0
var _used_geometry := false
var _using_geometry_now := false
var _mode_ready := false

## 流式状态。_layers 的 key 是 Vector3i(cx, cz, layer)，layer 0=远景 1=近景。
var _layers: Dictionary = {}
var _jobs: Dictionary = {}
var _pending: Dictionary = {}
var _probe_queue: Array[Vector2i] = []
var _active_instances := 0
var _stat_slices := 0
var _stat_slice_usec := 0
var _stat_slice_max_usec := 0
var _stat_refreshes := 0
var _stat_refresh_max_usec := 0
var _stat_layers_built := 0
var _stat_probe_max_usec := 0
var _stat_advance_max_usec := 0
var _stat_finalize_max_usec := 0
var _stream_started := false
var _stream_timer := 0.0
var _last_stream_focus := Vector3(1e9, 0.0, 0.0)
var _build_budget_usec := BUILD_BUDGET_USEC_DESKTOP
var _max_attempts_per_frame := MAX_ATTEMPTS_DESKTOP
var _probes_per_frame := PROBES_PER_FRAME_DESKTOP


func setup(world: WorldBody, records: Array, quality_name: String, cars: Array = []) -> void:
	_world = world
	_cars = cars
	quality = quality_name
	_is_mobile = OS.get_name() == "Android" or OS.get_name() == "iOS" \
		or RenderingServer.get_current_rendering_method() == "mobile"
	_is_compat = RenderingServer.get_current_rendering_method() == "gl_compatibility"
	_use_scissor = _is_compat or (_is_mobile and quality == "low")
	_track_root = String(world.track_root())
	_apply_records(records)
	_apply_quality_profile()
	_atlas = _load_or_make_atlas()
	_prepare_atlas_cells()
	_make_field_texture()
	_create_meshes()
	_create_material()
	_collect_geometry()
	if _max_instances > 0:
		print("[grass] profile=%s mobile=%s budget=%d radius=%.0f near=%.0f segments=%s cells=%d scissor=%s near_density=%.3f far_density=%.3f" % [
			quality, str(_is_mobile), _max_instances, _fade_end, _near_radius,
			str(_segments), _atlas_cells, str(_use_scissor), _near_density, _far_density])
	if _chunks.is_empty():
		Log.load_warn("[grass-fx] 没有匹配到 GRASS_MATERIALS 的三角形，回退到 SurfaceMap 采样")
	else:
		print("[grass-fx] chunks=%d triangles=%d" % [_chunks.size(), _triangle_count])
		if OS.get_environment("VETTURA_GRASS_TIMING") == "1":
			var shown := 0
			for key: Vector2i in _chunks.keys():
				print("[grass-fx] geometry chunk %s center=(%.1f, %.1f) area=%.1f" % [
					str(key), (float(key.x) + 0.5) * CHUNK_SIZE, (float(key.y) + 0.5) * CHUNK_SIZE,
					float(_chunk_areas.get(key, 0.0))])
				shown += 1
				if shown >= 6:
					break


func _process(delta: float) -> void:
	if not enabled or _world == null or _max_instances <= 0:
		return
	if _camera == null or not is_instance_valid(_camera):
		_camera = get_viewport().get_camera_3d()
	if _camera == null:
		return
	# 车每帧在动，推草不能挂在重建节流上。
	_update_car_push()
	_stream_timer -= delta
	var cam := _camera.global_position
	var moved := cam.distance_to(_last_stream_focus)
	if not _stream_started or moved > 12.0 or (_stream_timer <= 0.0 and moved > STREAM_MOVE):
		_stream_timer = STREAM_INTERVAL
		_last_stream_focus = cam
		_stream_started = true
		var refresh_start := Time.get_ticks_usec()
		_refresh_streaming()
		var refresh_usec := Time.get_ticks_usec() - refresh_start
		_stat_refreshes += 1
		_stat_refresh_max_usec = maxi(_stat_refresh_max_usec, refresh_usec)
	if not (_probe_queue.is_empty() and _pending.is_empty() and _jobs.is_empty()):
		var slice_start := Time.get_ticks_usec()
		_drain_pending()
		var slice_usec := Time.get_ticks_usec() - slice_start
		_stat_slices += 1
		_stat_slice_usec += slice_usec
		_stat_slice_max_usec = maxi(_stat_slice_max_usec, slice_usec)


## 天气风向 → 草场倒向/风强。FxRuntime 按 5 Hz 转发 WorldBody 的 wind。
func set_wind(wind: Vector3) -> void:
	var flat := Vector2(wind.x, wind.z)
	var speed := flat.length()
	if speed < 0.05:
		return
	_wind_dir = flat / speed
	if _material != null:
		_material.set_shader_parameter("wind_direction", _wind_dir)
		_material.set_shader_parameter("wind_gain", clampf(0.6 + speed * 0.12, 0.6, 1.8))


## 玩家/鼠标推草：世界位置 + 强度 + 半径。写到共享材质 uniform，不逐株实例化。
## 不需要交互时把 strength 设 0 即可；鼠标场景可每帧用相机射线投影到地面后调用。
func set_player_push(world_pos: Vector3, strength := 1.0, radius := 2.2) -> void:
	if _material == null:
		return
	_material.set_shader_parameter("player_position", world_pos)
	_material.set_shader_parameter("player_push_strength", clampf(strength, 0.0, 2.0))
	_material.set_shader_parameter("player_push_radius", clampf(radius, 0.0, 20.0))


## 供探针/冒烟读取当前流式状态；不参与渲染逻辑。
func debug_stats() -> Dictionary:
	var loaded_layers := 0
	var visible_nodes := 0
	for layer: GrassLayer in _layers.values():
		if layer.node != null:
			loaded_layers += 1
			if is_instance_valid(layer.node) and layer.node.visible:
				visible_nodes += 1
	return {
		"quality": quality,
		"mobile": _is_mobile,
		"scissor": _use_scissor,
		"mode": "geometry" if _using_geometry_now else "surface",
		"budget": _max_instances,
		"radius": _fade_end,
		"near_radius": _near_radius,
		"segments": _segments.duplicate(),
		"layers": loaded_layers,
		"visible_nodes": visible_nodes,
		"instances": _active_instances,
		"pending": _pending.size(),
		"jobs": _jobs.size(),
		"probes": _probe_queue.size(),
		"lod_meshes": _lod_meshes.size(),
		"layers_built": _stat_layers_built,
		"slice_max_ms": snappedf(float(_stat_slice_max_usec) / 1000.0, 0.01),
		"slice_avg_ms": snappedf(float(_stat_slice_usec) / maxf(float(_stat_slices), 1.0) / 1000.0, 0.01),
		"refresh_max_ms": snappedf(float(_stat_refresh_max_usec) / 1000.0, 0.01),
		"probe_max_ms": snappedf(float(_stat_probe_max_usec) / 1000.0, 0.01),
		"advance_max_ms": snappedf(float(_stat_advance_max_usec) / 1000.0, 0.01),
		"finalize_max_ms": snappedf(float(_stat_finalize_max_usec) / 1000.0, 0.01),
		"refreshes": _stat_refreshes,
	}


# ---------------------------------------------------------------------------
# 配置读取与画质档位
# ---------------------------------------------------------------------------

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
		# CONFIGURATION 里的 texture_group_N_chance；按变体权重使用。
		for key in values.keys():
			var key_text := String(key)
			if key_text.begins_with("texture_group_") and key_text.ends_with("_chance"):
				var weight := _float(values[key], 1.0)
				_variant_weights.append(maxf(0.01, weight))


func _apply_quality_profile() -> void:
	# 与旧版的实例预算对齐：桌面 low/medium/high/ultra 不变；移动端把 ultra 合并进
	# high，并整体下调约 20%，再把 low 单独降到 1 段草叶。改这里就是改平台上限。
	var profile: Dictionary
	if _is_mobile:
		match quality:
			"off":
				profile = _profile(0, 42.0, 14.0, 2.0, 28.0, 42.0, 16.0, 34.0, [1], [])
			"low":
				profile = _profile(800, 42.0, 14.0, 2.0, 28.0, 42.0, 16.0, 34.0, [1], [])
			"medium":
				profile = _profile(3000, 50.0, 18.0, 2.0, 34.0, 50.0, 20.0, 40.0, [2, 1], [22.0])
			_:
				# high / ultra / 未知档位：移动端最高只到 high，不跑 4 段草叶。
				profile = _profile(6000, 58.0, 20.0, 2.0, 38.0, 58.0, 22.0, 48.0, [2, 1], [26.0])
	else:
		var count := 16000
		match quality:
			"off":
				count = 0
			"low":
				count = 2500
			"medium":
				count = 9000
			"high":
				count = 16000
			"ultra":
				count = 22000
			_:
				count = 16000
		profile = _profile(count, 78.0, 26.0, 2.5, 42.0, 78.0, 28.0, 66.0, [4, 2, 1], [26.0, 52.0])
	_max_instances = int(profile["count"])
	_fade_end = float(profile["fade_end"])
	_build_radius = _fade_end
	_near_radius = float(profile["near_radius"])
	_near_blend = float(profile["near_blend"])
	_fade_start = float(profile["fade_start"])
	_far_start = float(profile["far_start"])
	_far_end = float(profile["far_end"])
	_segments = profile["segments"] as Array[int]
	_lod_thresholds = profile["lod_thresholds"] as Array[float]
	_density_clamped = clampf(density, 0.2, 2.0)
	_build_budget_usec = BUILD_BUDGET_USEC_MOBILE if _is_mobile else BUILD_BUDGET_USEC_DESKTOP
	_max_attempts_per_frame = MAX_ATTEMPTS_MOBILE if _is_mobile else MAX_ATTEMPTS_DESKTOP
	_probes_per_frame = PROBES_PER_FRAME_MOBILE if _is_mobile else PROBES_PER_FRAME_DESKTOP
	var budget := float(_max_instances) * _density_clamped
	var near_area := PI * _near_radius * _near_radius
	var outer_area := PI * _build_radius * _build_radius
	_near_density = budget * NEAR_SHARE / maxf(near_area, 1.0)
	_far_density = budget * (1.0 - NEAR_SHARE) / maxf(outer_area - near_area, 1.0)


func _profile(count: int, radius: float, near_radius: float, near_blend: float,
		fade_start: float, fade_end: float, far_start: float, far_end: float,
		segments: Array, thresholds: Array) -> Dictionary:
	var typed_segments: Array[int] = []
	for seg in segments:
		typed_segments.append(int(seg))
	var typed_thresholds: Array[float] = []
	for threshold in thresholds:
		typed_thresholds.append(float(threshold))
	return {
		"count": count,
		"radius": radius,
		"near_radius": near_radius,
		"near_blend": near_blend,
		"fade_start": fade_start,
		"fade_end": fade_end,
		"far_start": far_start,
		"far_end": far_end,
		"segments": typed_segments,
		"lod_thresholds": typed_thresholds,
	}


# ---------------------------------------------------------------------------
# 资源：网格、材质、图集、噪声场
# ---------------------------------------------------------------------------

func _create_meshes() -> void:
	_lod_meshes.clear()
	for seg in _segments:
		_lod_meshes.append(_make_blade_mesh(seg))


## 归一化草叶卡片：2 列 × (segments+1) 行，UV.y 从根 0 到尖 1。
## 草尖收窄由程序化图集的剪影完成，不再对整张图集卡片做 X 压缩（否则会压坏叶片）。
func _make_blade_mesh(segments: int) -> ArrayMesh:
	var vertices := PackedVector3Array()
	var normals := PackedVector3Array()
	var uvs := PackedVector2Array()
	var indices := PackedInt32Array()
	for row in segments + 1:
		var t := float(row) / float(segments)
		vertices.append(Vector3(-0.5, t, 0.0))
		vertices.append(Vector3(0.5, t, 0.0))
		normals.append(Vector3(0.0, 0.0, 1.0))
		normals.append(Vector3(0.0, 0.0, 1.0))
		uvs.append(Vector2(0.0, t))
		uvs.append(Vector2(1.0, t))
	for row in segments:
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


func _create_material() -> void:
	_material = ShaderMaterial.new()
	_material.shader = GRASS_SHADER_SCISSOR if _use_scissor else GRASS_SHADER
	_material.set_shader_parameter("grass_atlas", _atlas)
	_material.set_shader_parameter("atlas_grid", Vector2(_grid_cols, _grid_rows))
	_material.set_shader_parameter("field_tex", _field_tex)
	_material.set_shader_parameter("wind_noise_size", FIELD_TILE)
	_material.set_shader_parameter("wind_direction", _wind_dir)
	_material.set_shader_parameter("wind_strength", 0.055)
	_material.set_shader_parameter("wind_speed", 1.4)
	_material.set_shader_parameter("wind_noise_speed", 1.0)
	_material.set_shader_parameter("wind_gain", 1.0)
	_material.set_shader_parameter("blade_height", 1.0)
	_material.set_shader_parameter("tint", Color(color_factor, color_factor, color_factor, 1.0))
	_material.set_shader_parameter("ground_tint", _ground_tint)
	_material.set_shader_parameter("fade_start", _fade_start)
	_material.set_shader_parameter("fade_end", _fade_end)
	_material.set_shader_parameter("far_start", _far_start)
	_material.set_shader_parameter("far_end", _far_end)
	_material.set_shader_parameter("near_radius", _near_radius)
	_material.set_shader_parameter("near_blend", _near_blend)
	_material.set_shader_parameter("player_position", Vector3(0.0, -1000.0, 0.0))
	_material.set_shader_parameter("player_push_strength", 0.0)
	_material.set_shader_parameter("player_push_radius", 2.2)


func _prepare_atlas_cells() -> void:
	_grid_cols = maxi(1, _grid_cols)
	_grid_rows = maxi(1, _grid_rows)
	_atlas_cells = mini(_grid_cols * _grid_rows, 8)
	if _variant_weights.size() < _atlas_cells:
		_variant_weights.resize(_atlas_cells)
		_variant_weights.fill(1.0)
	elif _variant_weights.size() > _atlas_cells:
		_variant_weights.resize(_atlas_cells)
	_variant_weight_total = 0.0
	for weight in _variant_weights:
		_variant_weight_total += maxf(0.0, weight)
	if _variant_weight_total <= 0.0:
		_variant_weights.fill(1.0)
		_variant_weight_total = float(_atlas_cells)


func _choose_cell(rng: RandomNumberGenerator) -> int:
	if _variant_weights.is_empty() or _variant_weight_total <= 0.0:
		return rng.randi_range(0, maxi(_atlas_cells - 1, 0))
	var roll := rng.randf() * _variant_weight_total
	for index in _variant_weights.size():
		roll -= _variant_weights[index]
		if roll <= 0.0:
			return index
	return _variant_weights.size() - 1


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
## 生成方式与旧版一致：小整数晶格铺随机值 → 末行/末列复制首行/首列 → Image.resize
## 三次插值放大，所以天然可平铺。B 通道同时抄进 CPU 数组，供撒点阶段做拒绝采样。
func _make_field_texture() -> void:
	var rng := RandomNumberGenerator.new()
	rng.seed = 0x9A55
	var channels: Array[Image] = []
	for _channel in 4:
		var coarse := _lattice_image(4, rng)
		var fine := _lattice_image(13, rng)
		channels.append(_mix_lattice(coarse, fine))
	var image := Image.create(FIELD_RES, FIELD_RES, false, Image.FORMAT_RGBA8)
	_field_density.resize(FIELD_RES * FIELD_RES)
	for y in FIELD_RES:
		for x in FIELD_RES:
			var color := Color(
				channels[0].get_pixel(x, y).r,
				channels[1].get_pixel(x, y).r,
				channels[2].get_pixel(x, y).r,
				channels[3].get_pixel(x, y).r
			)
			image.set_pixel(x, y, color)
			_field_density[y * FIELD_RES + x] = color.b
	_field_tex = ImageTexture.create_from_image(image)
	# 用实际噪声分布算平均接受率，撒点预算才会真正贴近 density × area。
	var accept_sum := 0.0
	for value in _field_density:
		accept_sum += lerpf(FIELD_ACCEPT_MIN, 1.0, smoothstep(0.26, 0.70, value))
	_accept_mean = maxf(accept_sum / float(_field_density.size()), 0.05)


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


## 撒点阶段读风场图 B 通道（双线性 + 环绕），与 shader 的 field_tex 同一个周期。
func _sample_density(x: float, z: float) -> float:
	if _field_density.is_empty():
		return 0.5
	var u := fposmod(x / FIELD_TILE * FIELD_RES, float(FIELD_RES))
	var v := fposmod(z / FIELD_TILE * FIELD_RES, float(FIELD_RES))
	var x0 := int(floor(u)) & FIELD_MASK
	var z0 := int(floor(v)) & FIELD_MASK
	var x1 := (x0 + 1) & FIELD_MASK
	var z1 := (z0 + 1) & FIELD_MASK
	var tx := u - floorf(u)
	var tz := v - floorf(v)
	var a := lerpf(_field_density[z0 * FIELD_RES + x0], _field_density[z0 * FIELD_RES + x1], tx)
	var b := lerpf(_field_density[z1 * FIELD_RES + x0], _field_density[z1 * FIELD_RES + x1], tx)
	return lerpf(a, b, tz)


## 内置风格化图集：每个格子 128 px，11 片底宽尖细的草叶；颜色按 sRGB 选后自己转
## 一次线性（外部采样器 `source_color` 不再二次转）。图集色相交给 ground_tint 统一。
func _make_procedural_atlas() -> Texture2D:
	_grid_cols = 2
	_grid_rows = 2
	var cell := 128
	var image := Image.create(cell * 2, cell * 2, false, Image.FORMAT_RGBA8)
	image.fill(Color(0, 0, 0, 0))
	var rng := RandomNumberGenerator.new()
	rng.seed = 0x91A55
	for variant in 4:
		var cx := (variant % 2) * cell
		var cy := (variant / 2) * cell
		for blade in 11:
			var base_x := cx + rng.randf_range(10.0, float(cell) - 10.0)
			var bend := rng.randf_range(-18.0, 18.0)
			var height := rng.randf_range(float(cell) * 0.48, float(cell) * 0.97)
			var blade_color := Color(
				rng.randf_range(0.30, 0.42),
				rng.randf_range(0.40, 0.56),
				rng.randf_range(0.19, 0.28),
				1.0
			).srgb_to_linear()
			var green := Color(
				clampf(blade_color.r * 2.4, 0.0, 1.0),
				clampf(blade_color.g * 2.4, 0.0, 1.0),
				clampf(blade_color.b * 2.4, 0.0, 1.0),
				1.0
			)
			for y in int(height):
				var t := float(y) / height
				var x := base_x + bend * t * t
				# 底部最宽、草尖收成一点；比旧版更利落，目的就是让草尖看起来是“叶尖”。
				var width := lerpf(5.4, 0.9, t)
				for w in range(-int(width), int(width) + 1):
					var px := int(round(x)) + w
					var py := cy + cell - 1 - y
					if px >= cx and px < cx + cell and py >= cy and py < cy + cell:
						image.set_pixel(px, py, green)
	return ImageTexture.create_from_image(image)


# ---------------------------------------------------------------------------
# 赛道草候选采集
# ---------------------------------------------------------------------------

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
	# indices 按三角形 3 个索引计，必须把剩余三角形数换算成索引数再与索引总数取小；
	# 直接把 indices.size() 和三角形数相减会把大块草皮提前截断到 1/3。
	var limit := mini(indices.size(), maxi(MAX_GRASS_TRIANGLES - _triangle_count, 0) * 3)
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
		_chunk_areas[key] = float(_chunk_areas.get(key, 0.0)) + normal.length() * 0.5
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
	if not _ground_tint_ready:
		_ground_tint_ready = true
		_ground_tint = _sample_ground_tint(source)
		if _material != null:
			_material.set_shader_parameter("ground_tint", _ground_tint)
	var dup := source.duplicate() as StandardMaterial3D
	# 只压 8%：草卡片和草皮同亮度，压太多会让草皮比草叶亮、边界更明显。
	dup.albedo_color = dup.albedo_color.darkened(0.08)
	dup.roughness = minf(dup.roughness, 0.95)
	mesh_instance.set_surface_override_material(surface, dup)


## 草贴图的平均色（当作地面色）。get_image() 是 GPU 回读，只做一次，并限制尺寸。
func _sample_ground_tint(material: StandardMaterial3D) -> Color:
	var tex := material.albedo_texture
	if tex != null:
		var image := tex.get_image()
		if image != null and not image.is_empty() and image.get_width() <= 2048 \
			and image.get_height() <= 2048:
			var copy := Image.new()
			copy.copy_from(image)
			if copy.is_compressed() and copy.decompress() != OK:
				copy = Image.new()
			if not copy.is_empty():
				copy.resize(1, 1, Image.INTERPOLATE_BILINEAR)
				var average := copy.get_pixel(0, 0)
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


# ---------------------------------------------------------------------------
# 流式调度
# ---------------------------------------------------------------------------

func _refresh_streaming() -> void:
	if _world == null or _camera == null:
		return
	var cam := _camera.global_position
	var geometry_now := _geometry_grass_near(cam)
	if _mode_ready and geometry_now != _using_geometry_now:
		_clear_all_layers()
	_using_geometry_now = geometry_now
	_mode_ready = true
	_used_geometry = geometry_now

	var cx := int(floor(cam.x / CHUNK_SIZE))
	var cz := int(floor(cam.z / CHUNK_SIZE))
	var reach := int(ceil((_build_radius + STREAM_HYSTERESIS + LOAD_MARGIN + CHUNK_SIZE) / CHUNK_SIZE))
	var desired: Dictionary = {}
	for dx in range(-reach, reach + 1):
		for dz in range(-reach, reach + 1):
			var cell := Vector2i(cx + dx, cz + dz)
			var dist := _cell_distance(cell, cam)
			if geometry_now:
				if not _chunks.has(cell) or float(_chunk_areas.get(cell, 0.0)) <= 0.001:
					continue
			else:
				if not _point_chunks.has(cell):
					continue
				var pts: Array = _point_chunks[cell]
				if pts.is_empty():
					continue
			if dist <= _build_radius + LOAD_MARGIN:
				desired[Vector3i(cell.x, cell.y, LAYER_FAR)] = true
			if dist <= _near_radius + _near_blend + LOAD_MARGIN:
				desired[Vector3i(cell.x, cell.y, LAYER_NEAR)] = true

	# 释放超出滞后带的层；带内的层即便暂时不在 desired 里也留着，避免边界抖动。
	for layer_key in _layers.keys():
		if desired.has(layer_key):
			continue
		var layer_int := Vector3i(layer_key).z
		var cell := Vector2i(Vector3i(layer_key).x, Vector3i(layer_key).y)
		var dist := _cell_distance(cell, cam)
		var keep_limit := _near_radius + _near_blend + NEAR_HYSTERESIS if layer_int == LAYER_NEAR \
			else _build_radius + STREAM_HYSTERESIS + LOAD_MARGIN
		if dist > keep_limit:
			_remove_layer(layer_key)

	# 正在构建但已经不在目标内的任务直接丢弃；游标只保留目标内尚未构建的层。
	for job_key in _jobs.keys():
		if not desired.has(job_key):
			_jobs.erase(job_key)
	_pending.clear()
	for layer_key in desired.keys():
		if not _layers.has(layer_key) and not _jobs.has(layer_key):
			_pending[layer_key] = true

	# SurfaceMap 回退：新进入范围的块先排队等待分片探测；探测出草后再生成层。
	_probe_queue.clear()
	if not geometry_now:
		var probe_reach := int(ceil((_build_radius + STREAM_HYSTERESIS + CHUNK_SIZE) / CHUNK_SIZE))
		var probe_limit := _build_radius + STREAM_HYSTERESIS + CHUNK_SIZE
		for dx in range(-probe_reach, probe_reach + 1):
			for dz in range(-probe_reach, probe_reach + 1):
				var cell := Vector2i(cx + dx, cz + dz)
				if _point_chunks.has(cell):
					continue
				if _cell_distance(cell, cam) <= probe_limit:
					_probe_queue.append(cell)
	_update_lods()


func _geometry_grass_near(cam: Vector3) -> bool:
	if _chunks.is_empty():
		return false
	var cx := int(floor(cam.x / CHUNK_SIZE))
	var cz := int(floor(cam.z / CHUNK_SIZE))
	var reach := int(ceil((_build_radius + STREAM_HYSTERESIS + LOAD_MARGIN) / CHUNK_SIZE))
	var limit := _build_radius + STREAM_HYSTERESIS + LOAD_MARGIN
	if _mode_ready and _using_geometry_now:
		limit += MODE_HYSTERESIS
		reach = int(ceil(limit / CHUNK_SIZE))
	for dx in range(-reach, reach + 1):
		for dz in range(-reach, reach + 1):
			var cell := Vector2i(cx + dx, cz + dz)
			if not _chunks.has(cell):
				continue
			if float(_chunk_areas.get(cell, 0.0)) <= 0.001:
				continue
			if _cell_distance(cell, cam) <= limit:
				return true
	return false


func _cell_distance(cell: Vector2i, cam: Vector3) -> float:
	var x0 := float(cell.x) * CHUNK_SIZE
	var z0 := float(cell.y) * CHUNK_SIZE
	var px := clampf(cam.x, x0, x0 + CHUNK_SIZE)
	var pz := clampf(cam.z, z0, z0 + CHUNK_SIZE)
	return Vector2(cam.x - px, cam.z - pz).length()


func _aabb_min_distance_xz(aabb: AABB, cam: Vector3) -> float:
	var px := clampf(cam.x, aabb.position.x, aabb.position.x + aabb.size.x)
	var pz := clampf(cam.z, aabb.position.z, aabb.position.z + aabb.size.z)
	return Vector2(cam.x - px, cam.z - pz).length()


func _update_lods() -> void:
	if _camera == null or _lod_thresholds.is_empty():
		return
	var cam := _camera.global_position
	for layer: GrassLayer in _layers.values():
		if layer.node == null:
			continue
		var min_dist := _aabb_min_distance_xz(layer.bounds, cam)
		var lod := 0
		for threshold in _lod_thresholds:
			if min_dist >= threshold:
				lod += 1
			else:
				break
		lod = mini(lod, _lod_meshes.size() - 1)
		if lod != layer.lod:
			layer.lod = lod
			layer.multimesh.mesh = _lod_meshes[lod]


## SurfaceMap 回退的块探测：每格 1.6 m 采样一次，结果缓存；只探测相机附近的块。
func _chunk_ground_points(key: Vector2i) -> Array[Vector3]:
	if _point_chunks.has(key):
		var cached: Array[Vector3] = _point_chunks[key]
		return cached
	var step := GRASS_SAMPLE_STEP
	var origin_x := float(key.x) * CHUNK_SIZE
	var origin_z := float(key.y) * CHUNK_SIZE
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


func _probe_cell(cell: Vector2i) -> void:
	if _using_geometry_now:
		return
	var points := _chunk_ground_points(cell)
	if points.is_empty() or _camera == null:
		return
	var cam := _camera.global_position
	var dist := _cell_distance(cell, cam)
	var far_key := Vector3i(cell.x, cell.y, LAYER_FAR)
	if dist <= _build_radius + LOAD_MARGIN and not _layers.has(far_key) and not _jobs.has(far_key):
		_pending[far_key] = true
	var near_key := Vector3i(cell.x, cell.y, LAYER_NEAR)
	if dist <= _near_radius + _near_blend + LOAD_MARGIN and not _layers.has(near_key) and not _jobs.has(near_key):
		_pending[near_key] = true


func _chunk_area(cell: Vector2i) -> float:
	if _using_geometry_now:
		return float(_chunk_areas.get(cell, 0.0))
	var points: Array = _point_chunks.get(cell, [])
	return float(points.size()) * GRASS_SAMPLE_STEP * GRASS_SAMPLE_STEP


func _chunk_seed(cell: Vector2i, layer: int) -> int:
	var h: int = (cell.x * 73856093) ^ (cell.y * 19349663) ^ ((layer + 1) * 83492791) ^ 0x5EED
	if h < 0:
		h = -h
	if h == 0:
		h = 1
	return h & 0x7FFFFFFF


func _layer_priority(layer_key: Vector3i) -> float:
	if _camera == null:
		return 0.0
	var cell := Vector2i(layer_key.x, layer_key.y)
	var dist := _cell_distance(cell, _camera.global_position)
	# 近景层更稀缺：让它先于同距离的远景层构建；但远景也不会被无限饿死。
	return dist if layer_key.z == LAYER_FAR else dist * 0.55


func _cell_priority(cell: Vector2i) -> float:
	if _camera == null:
		return 0.0
	return _cell_distance(cell, _camera.global_position)


func _pick_next_job_key() -> Vector3i:
	var best_key := Vector3i.ZERO
	var best_score := INF
	var found := false
	for layer_key in _jobs.keys():
		var score := _layer_priority(layer_key)
		if score < best_score:
			best_score = score
			best_key = layer_key
			found = true
	for layer_key in _pending.keys():
		var score := _layer_priority(layer_key)
		if score < best_score:
			best_score = score
			best_key = layer_key
			found = true
	return best_key if found else Vector3i(0, 0, -1)


# ---------------------------------------------------------------------------
# 分片构建
# ---------------------------------------------------------------------------

func _drain_pending() -> void:
	if _camera == null or (_probe_queue.is_empty() and _pending.is_empty() and _jobs.is_empty()):
		return
	var started := Time.get_ticks_usec()
	# SurfaceMap 探测先吃一半预算；否则首帧没有候选点，草会一直不出现。
	var probe_deadline := started + _build_budget_usec / 2
	var probes_done := 0
	while not _probe_queue.is_empty() and probes_done < _probes_per_frame \
			and Time.get_ticks_usec() < probe_deadline:
		var cell := _take_nearest_cell(_probe_queue)
		_time_probe(cell)
		probes_done += 1

	var attempts_budget := _max_attempts_per_frame
	while attempts_budget > 0 and Time.get_ticks_usec() - started < _build_budget_usec:
		var layer_key := _pick_next_job_key()
		if layer_key.z < 0:
			break
		var job: BuildJob
		if _jobs.has(layer_key):
			job = _jobs[layer_key]
		else:
			_pending.erase(layer_key)
			job = _new_job(layer_key)
			_jobs[layer_key] = job
		if _layers.has(layer_key):
			_jobs.erase(layer_key)
			continue
		var advance_start := Time.get_ticks_usec()
		var used := _advance_job(job, mini(attempts_budget, MAX_ATTEMPTS_PER_SLICE))
		_stat_advance_max_usec = maxi(_stat_advance_max_usec, Time.get_ticks_usec() - advance_start)
		attempts_budget -= used
		if job.attempts_left <= 0:
			_jobs.erase(layer_key)
			var finalize_start := Time.get_ticks_usec()
			_finalize_job(job)
			_stat_finalize_max_usec = maxi(_stat_finalize_max_usec, Time.get_ticks_usec() - finalize_start)
		if used <= 0 and job.attempts_left > 0:
			break

	# 没有层任务时，可以把剩余预算继续用于探测（否则初始流式加载会故意闲一半时间）。
	if _jobs.is_empty() and _pending.is_empty():
		while not _probe_queue.is_empty() and probes_done < _probes_per_frame * 2 \
				and Time.get_ticks_usec() - started < _build_budget_usec:
			var cell := _take_nearest_cell(_probe_queue)
			_time_probe(cell)
			probes_done += 1


func _time_probe(cell: Vector2i) -> void:
	var started := Time.get_ticks_usec()
	_probe_cell(cell)
	_stat_probe_max_usec = maxi(_stat_probe_max_usec, Time.get_ticks_usec() - started)


func _take_nearest_cell(queue: Array[Vector2i]) -> Vector2i:
	var best_index := 0
	var best_score := INF
	for i in queue.size():
		var score := _cell_priority(queue[i])
		if score < best_score:
			best_score = score
			best_index = i
	return queue.pop_at(best_index)


func _new_job(layer_key: Vector3i) -> BuildJob:
	var job := BuildJob.new()
	job.layer_key = layer_key
	job.cell = Vector2i(layer_key.x, layer_key.y)
	job.layer = layer_key.z
	job.use_geometry = _using_geometry_now
	job.rng.seed = _chunk_seed(job.cell, job.layer)
	var density_per_m2 := _near_density if job.layer == LAYER_NEAR else _far_density
	var area := _chunk_area(job.cell)
	var attempts := int(ceil(density_per_m2 * area / _accept_mean))
	job.attempts_left = maxi(attempts, 1)
	return job


func _advance_job(job: BuildJob, quota: int) -> int:
	# 每次分片只新建一个块并填入本片接受的草；不要每次复制整块预分配 buffer。
	# 收尾时 _finalize_job 一次拼接并上传，避免写时复制把 3 ms 的峰值带回来。
	var slice_capacity := mini(quota, job.attempts_left)
	var block := PackedFloat32Array()
	if slice_capacity <= 0:
		return 0
	block.resize(slice_capacity * BUFFER_STRIDE)
	var block_placed := 0
	var rng := job.rng
	var used := 0
	var candidates: Array
	var points: Array
	if job.use_geometry:
		candidates = _chunks.get(job.cell, [])
		if candidates.is_empty():
			job.attempts_left = 0
			return 0
	else:
		points = _chunk_ground_points(job.cell)
		if points.is_empty():
			job.attempts_left = 0
			return 0

	while used < slice_capacity and job.attempts_left > 0:
		job.attempts_left -= 1
		used += 1
		var point: Vector3
		if job.use_geometry:
			var triangle: PackedVector3Array = candidates[rng.randi_range(0, candidates.size() - 1)]
			var r1 := rng.randf()
			var r2 := rng.randf()
			if r1 + r2 > 1.0:
				r1 = 1.0 - r1
				r2 = 1.0 - r2
			point = triangle[0] + (triangle[1] - triangle[0]) * r1 + (triangle[2] - triangle[0]) * r2
		else:
			var base: Vector3 = points[rng.randi_range(0, points.size() - 1)]
			var half := GRASS_SAMPLE_STEP * 0.35
			point = base + Vector3(rng.randf_range(-half, half), 0.0, rng.randf_range(-half, half))

		# 成簇噪声在撒点阶段生效：稀疏区真的少株、矮株，而不是在片元里把草缩没。
		var clump := _sample_density(point.x, point.z)
		var mask := smoothstep(0.26, 0.70, clump)
		var accept := lerpf(FIELD_ACCEPT_MIN, 1.0, mask)
		if rng.randf() > accept:
			continue

		var width := BLADE_WIDTH * rng.randf_range(0.85, 1.15)
		# 稀疏区的上限更矮，但整体仍落在 [BLADE_HEIGHT_MIN, BLADE_HEIGHT_MAX]。
		var height_t := rng.randf() * lerpf(0.72, 1.0, mask)
		var height := lerpf(BLADE_HEIGHT_MIN, BLADE_HEIGHT_MAX, height_t)
		var cell_index := _choose_cell(rng)
		var dry_random := rng.randf()
		var tint_r := rng.randf_range(0.72, 1.0)
		var tint_g := rng.randf_range(0.82, 1.0)
		var tint_b := rng.randf_range(0.62, 0.92)

		var offset := block_placed * BUFFER_STRIDE
		# 3×4 行主序：第 0 行 [scale_x,0,0,x]，第 1 行 [0,scale_y,0,y]，第 2 行 [0,0,1,z]。
		block[offset + 0] = width
		block[offset + 1] = 0.0
		block[offset + 2] = 0.0
		block[offset + 3] = point.x
		block[offset + 4] = 0.0
		block[offset + 5] = height
		block[offset + 6] = 0.0
		block[offset + 7] = point.y
		block[offset + 8] = 0.0
		block[offset + 9] = 0.0
		block[offset + 10] = 1.0
		block[offset + 11] = point.z
		# 颜色 rgb 做每株明暗/色相微差；alpha 不再是相位（相位由 INSTANCE_ID hash 生成）。
		block[offset + 12] = tint_r
		block[offset + 13] = tint_g
		block[offset + 14] = tint_b
		block[offset + 15] = 1.0
		# 自定义数据：x=图集格编号，y=草尖褪色随机，z=保留，w=1 表示近景高密度层。
		block[offset + 16] = float(cell_index)
		block[offset + 17] = dry_random
		block[offset + 18] = 0.0
		block[offset + 19] = float(job.layer)
		block_placed += 1
		job.placed += 1
		job.min_x = minf(job.min_x, point.x)
		job.max_x = maxf(job.max_x, point.x)
		job.min_z = minf(job.min_z, point.z)
		job.max_z = maxf(job.max_z, point.z)
		job.min_y = minf(job.min_y, point.y)
		job.max_y = maxf(job.max_y, point.y)

	if block_placed > 0:
		block.resize(block_placed * BUFFER_STRIDE)
		job.blocks.append(block)
	return used


func _finalize_job(job: BuildJob) -> void:
	var layer_key := job.layer_key
	_stat_layers_built += 1
	if job.placed <= 0:
		# 缓存“这块没草”，避免每帧重新生成同一个空块。
		var empty := GrassLayer.new()
		empty.layer_key = layer_key
		empty.layer = job.layer
		_layers[layer_key] = empty
		return
	var buffer := PackedFloat32Array()
	for block in job.blocks:
		buffer.append_array(block)
	job.blocks.clear()

	var pad_w := BLADE_WIDTH * 0.5 * 1.15 + 1.0
	var x0 := job.min_x - pad_w
	var x1 := job.max_x + pad_w
	var z0 := job.min_z - pad_w
	var z1 := job.max_z + pad_w
	var y0 := job.min_y - 0.3
	var y1 := job.max_y + BLADE_HEIGHT_MAX * 2.0 + 0.6
	var aabb := AABB(Vector3(x0, y0, z0), Vector3(x1 - x0, y1 - y0, z1 - z0))

	var lod := 0
	if _camera != null and not _lod_thresholds.is_empty():
		var min_dist := _aabb_min_distance_xz(aabb, _camera.global_position)
		for threshold in _lod_thresholds:
			if min_dist >= threshold:
				lod += 1
			else:
				break
	lod = mini(lod, _lod_meshes.size() - 1)

	var mm := MultiMesh.new()
	mm.mesh = _lod_meshes[lod]
	mm.transform_format = MultiMesh.TRANSFORM_3D
	mm.use_colors = true
	mm.use_custom_data = true
	mm.instance_count = job.placed
	# 先给 custom_aabb，buffer setter 就不会再逐实例重算一遍 AABB。
	mm.custom_aabb = aabb
	mm.buffer = buffer

	var node := MultiMeshInstance3D.new()
	node.name = "Grass%s_%d_%d" % ["Near" if job.layer == LAYER_NEAR else "Far", job.cell.x, job.cell.y]
	node.multimesh = mm
	node.material_override = _material
	node.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# AABB 中心到边界的裕量：近/远层分别按各自淡出终点裁节点，真正逐株的可见度在 shader。
	var half_diag := Vector2(aabb.size.x, aabb.size.z).length() * 0.5 + 2.0
	node.visibility_range_begin = 0.0
	node.visibility_range_end = (_near_radius + _near_blend + half_diag) if job.layer == LAYER_NEAR \
		else (_fade_end + half_diag)
	node.visibility_range_end_margin = 0.0
	node.visibility_range_fade_mode = GeometryInstance3D.VISIBILITY_RANGE_FADE_DISABLED
	add_child(node)

	var layer := GrassLayer.new()
	layer.layer_key = layer_key
	layer.layer = job.layer
	layer.node = node
	layer.multimesh = mm
	layer.bounds = aabb
	layer.lod = lod
	layer.count = job.placed
	_layers[layer_key] = layer
	_active_instances += job.placed
	if not _logged:
		_logged = true
		print("[grass] first layer=%s instances=%d lod=%d bounds=%s" % [
			"near" if job.layer == LAYER_NEAR else "far", job.placed, lod, str(aabb)])
	if OS.get_environment("VETTURA_GRASS_TIMING") == "1":
		print("[grass] layer %s (%d,%d) instances=%d lod=%d" % [
			"near" if job.layer == LAYER_NEAR else "far",
			job.cell.x, job.cell.y, job.placed, lod])


func _remove_layer(layer_key: Vector3i) -> void:
	if not _layers.has(layer_key):
		return
	var layer: GrassLayer = _layers[layer_key]
	if layer.node != null and is_instance_valid(layer.node):
		layer.node.queue_free()
		_active_instances -= layer.count
	_layers.erase(layer_key)


func _clear_all_layers() -> void:
	for layer_key in _layers.keys():
		_remove_layer(layer_key)
	_jobs.clear()
	_pending.clear()
	_probe_queue.clear()
	_active_instances = 0


# ---------------------------------------------------------------------------
# 推草
# ---------------------------------------------------------------------------

## 把最近两辆车的位置/半径/推倒强度喂给着色器。4 个 uniform + 一次线性扫描，
## 比每帧重建便宜几个数量级；相机范围外的车直接不参与。
func _update_car_push() -> void:
	if _material == null or _camera == null:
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


# ---------------------------------------------------------------------------
# 杂项
# ---------------------------------------------------------------------------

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


func _parts(value: Variant) -> Array:
	if value is Array:
		return value
	return str(value).split(",", false)


func _float(value: Variant, fallback: float) -> float:
	if value is Array:
		if value.is_empty():
			return fallback
		value = value[0]
	var text := str(value).strip_edges()
	return text.to_float() if text.is_valid_float() else fallback
