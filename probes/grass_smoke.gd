extends Node3D
## GrassFX 纯逻辑冒烟：不加载赛道/车辆，只验证画质档位、ext_config 读取、
## 风场/图集生成、草叶网格 LOD 和确定性撒点。运行：
##   /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/grass_smoke.tscn

const GRASS_SCRIPT := preload("res://game/fx/grass_fx.gd")

var _failures: Array[String] = []


func _ready() -> void:
	_test_profiles()
	_test_records_and_cells()
	_test_seeded_scatter()
	_test_field_and_meshes()
	if _failures.is_empty():
		print("[grass-smoke] PASS")
		get_tree().quit(0)
	else:
		for failure in _failures:
			push_error("[grass-smoke] " + failure)
		get_tree().quit(1)


func _check(condition: bool, message: String) -> void:
	if not condition:
		_failures.append(message)


func _new_grass() -> Node3D:
	var grass: Node3D = GRASS_SCRIPT.new()
	grass.set("density", 1.0)
	return grass


func _test_profiles() -> void:
	# 桌面：数量档位不变，统一 4/2/1 段 LOD（不再有全赛道常驻层）。
	var desktop_expected := {
		"low": [2500, 78.0, 26.0, [4, 2, 1], [26.0, 52.0]],
		"medium": [9000, 78.0, 26.0, [4, 2, 1], [26.0, 52.0]],
		"high": [16000, 78.0, 26.0, [4, 2, 1], [26.0, 52.0]],
		"ultra": [22000, 78.0, 26.0, [4, 2, 1], [26.0, 52.0]],
		"off": [0, 78.0, 26.0, [4, 2, 1], [26.0, 52.0]],
	}
	for quality in desktop_expected.keys():
		var expected: Array = desktop_expected[quality]
		var got := _profile_for(false, String(quality))
		_check(int(got["budget"]) == int(expected[0]), "desktop %s budget=%s" % [quality, str(got["budget"])])
		_check(is_equal_approx(float(got["radius"]), float(expected[1])), "desktop %s radius" % quality)
		_check(is_equal_approx(float(got["near"]), float(expected[2])), "desktop %s near" % quality)
		_check(str(got["segments"]) == str(expected[3]), "desktop %s segments=%s" % [quality, str(got["segments"])])
		_check(str(got["thresholds"]) == str(expected[4]), "desktop %s thresholds=%s" % [quality, str(got["thresholds"])])

	# 移动端：low 只留 1 段；medium/high 近景 2 段、远景 1 段；ultra 回退 high。
	var mobile_expected := {
		"low": [800, 42.0, 14.0, [1], []],
		"medium": [3000, 50.0, 18.0, [2, 1], [22.0]],
		"high": [6000, 58.0, 20.0, [2, 1], [26.0]],
		"ultra": [6000, 58.0, 20.0, [2, 1], [26.0]],
		"off": [0, 42.0, 14.0, [1], []],
	}
	for quality in mobile_expected.keys():
		var expected: Array = mobile_expected[quality]
		var got := _profile_for(true, String(quality))
		_check(int(got["budget"]) == int(expected[0]), "mobile %s budget=%s" % [quality, str(got["budget"])])
		_check(is_equal_approx(float(got["radius"]), float(expected[1])), "mobile %s radius" % quality)
		_check(is_equal_approx(float(got["near"]), float(expected[2])), "mobile %s near" % quality)
		_check(str(got["segments"]) == str(expected[3]), "mobile %s segments=%s" % [quality, str(got["segments"])])
		_check(str(got["thresholds"]) == str(expected[4]), "mobile %s thresholds=%s" % [quality, str(got["thresholds"])])


func _profile_for(mobile: bool, quality: String) -> Dictionary:
	var grass := _new_grass()
	grass.set("_is_mobile", mobile)
	grass.set("quality", quality)
	grass.call("_apply_quality_profile")
	var segments: Array = grass.get("_segments")
	var thresholds: Array = grass.get("_lod_thresholds")
	_check(segments.size() == thresholds.size() + 1, "%s/%s LOD 段数和阈值数量必须匹配" % [str(mobile), quality])
	var result := {
		"budget": int(grass.get("_max_instances")),
		"radius": float(grass.get("_fade_end")),
		"near": float(grass.get("_near_radius")),
		"segments": segments.duplicate(),
		"thresholds": thresholds.duplicate(),
	}
	grass.free()
	return result


func _test_records_and_cells() -> void:
	var grass := _new_grass()
	var record := {
		"module": "vettura.fx.grass",
		"values": {
			"density": "0.5",
			"color_factor": "1.2",
			"grass_materials": "grass, top2",
			"texture_grid": "2, 2",
			"texture_group_0_chance": "0.7",
		},
	}
	grass.call("_apply_records", [record, {"module": "vettura.fx.other", "values": {"density": "9.0"}}])
	_check(is_equal_approx(float(grass.get("density")), 0.5), "density 应读取为 0.5")
	_check(is_equal_approx(float(grass.get("color_factor")), 1.2), "color_factor 应读取为 1.2")
	var materials: Array = grass.get("grass_materials")
	_check(materials.size() == 2 and materials.has("grass") and materials.has("top2"), "GRASS_MATERIALS 解析错误")
	var weights: Array = grass.get("_variant_weights")
	_check(weights.size() == 1 and is_equal_approx(float(weights[0]), 0.7), "texture_group chance 解析错误")

	# 图集格数封顶 8；权重不足时补 1，超出时裁掉。
	grass.set("_grid_cols", 3)
	grass.set("_grid_rows", 3)
	grass.call("_prepare_atlas_cells")
	_check(int(grass.get("_atlas_cells")) == 8, "图集格数应封顶 8")
	weights = grass.get("_variant_weights")
	_check(weights.size() == 8, "变体权重应按格数补齐到 8")
	grass.free()

	# 权重关闭时按均分处理，不出现除零。
	var grass_b := _new_grass()
	grass_b.set("_grid_cols", 2)
	grass_b.set("_grid_rows", 2)
	var empty_weights: Array[float] = []
	grass_b.set("_variant_weights", empty_weights)
	grass_b.call("_prepare_atlas_cells")
	_check(is_equal_approx(float(grass_b.get("_variant_weight_total")), 4.0), "空权重应回落到等概率")
	var rng := RandomNumberGenerator.new()
	rng.seed = 7
	var cell := int(grass_b.call("_choose_cell", rng))
	_check(cell >= 0 and cell < 4, "均分时图集格编号越界")
	grass_b.free()


func _test_seeded_scatter() -> void:
	var grass := _new_grass()
	grass.set("_is_mobile", false)
	grass.set("quality", "low")
	grass.call("_apply_quality_profile")
	grass.call("_make_field_texture")
	grass.call("_prepare_atlas_cells")
	var points: Array[Vector3] = [
		Vector3(2.0, 0.2, 2.0), Vector3(5.0, 0.4, 3.0), Vector3(9.0, 0.6, 4.0),
		Vector3(12.0, 0.8, 7.0), Vector3(15.0, 1.0, 9.0), Vector3(18.0, 1.2, 11.0),
		Vector3(20.0, 1.4, 14.0), Vector3(22.0, 1.6, 18.0), Vector3(8.0, 0.6, 20.0),
	]
	var point_chunks: Dictionary = grass.get("_point_chunks")
	var cell := Vector2i(0, 0)
	point_chunks[cell] = points
	grass.set("_using_geometry_now", false)

	var key := Vector3i(0, 0, 1)
	var first: PackedFloat32Array = _run_scatter_job(grass, key)
	var second: PackedFloat32Array = _run_scatter_job(grass, key)
	_check(first.size() > 0, "确定性撒点不应生成 0 株（当前测试格）")
	_check(first == second, "同一块同一层重复撒点的 buffer 必须完全一致")
	_check(first.size() % 20 == 0, "buffer 长度必须是 20 的整数倍")

	# 抽查第一株：3×4 行主序的原点、X/Y 缩放、custom.w=1（近景层）。
	if first.size() >= 20:
		var origin_x := first[3]
		var origin_y := first[7]
		var origin_z := first[11]
		_check(origin_x >= 0.0 and origin_x <= 24.0, "草根原点 X 不在块内")
		_check(origin_z >= 0.0 and origin_z <= 24.0, "草根原点 Z 不在块内")
		_check(origin_y >= 0.19 and origin_y <= 1.61, "草根高度不在 SurfaceMap 采样范围")
		_check(first[0] >= 0.55 and first[0] <= 0.80, "实例 X 宽度缩放越界")
		_check(first[5] >= 0.12 and first[5] <= 0.35, "实例 Y 草高缩放越界")
		_check(first[15] == 1.0, "实例颜色 alpha 应为 1")
		_check(first[16] >= 0.0 and first[16] <= 3.0 and is_equal_approx(first[16], floorf(first[16])), "图集格编号非法")
		_check(is_equal_approx(first[19], 1.0), "近景层 custom.w 应为 1")

	_check(int(grass.call("_chunk_seed", cell, 1)) == int(grass.call("_chunk_seed", cell, 1)), "块种子必须可复现")
	_check(int(grass.call("_chunk_seed", cell, 1)) != int(grass.call("_chunk_seed", cell, 0)), "近/远景层种子应不同")
	_check(int(grass.call("_chunk_seed", cell, 1)) != int(grass.call("_chunk_seed", Vector2i(1, 0), 1)), "相邻块种子应不同")
	grass.free()


func _run_scatter_job(grass: Node3D, key: Vector3i) -> PackedFloat32Array:
	var job: RefCounted = grass.call("_new_job", key) as RefCounted
	while int(job.get("attempts_left")) > 0:
		grass.call("_advance_job", job, 100000)
	var buffer := PackedFloat32Array()
	var blocks: Array = job.get("blocks")
	for block: PackedFloat32Array in blocks:
		buffer.append_array(block)
	var placed := int(job.get("placed"))
	_check(placed > 0 and buffer.size() == placed * 20, "撒点 buffer 长度与 placed 不一致")
	_check(buffer.size() % 20 == 0, "撒点 buffer 长度必须是 20 的整数倍")
	return buffer


func _test_field_and_meshes() -> void:
	var grass := _new_grass()
	grass.set("_is_mobile", false)
	grass.set("quality", "high")
	grass.call("_apply_quality_profile")
	grass.set("_atlas", grass.call("_load_or_make_atlas"))
	grass.call("_prepare_atlas_cells")
	grass.call("_make_field_texture")
	var density: PackedFloat32Array = grass.get("_field_density")
	_check(density.size() == 128 * 128, "风场 CPU 密度数组尺寸应为 128²")
	var a := float(grass.call("_sample_density", 12.3, 45.6))
	var b := float(grass.call("_sample_density", 12.3 + 64.0 * 3.0, 45.6 - 64.0 * 2.0))
	_check(is_equal_approx(a, b), "风场密度采样应 64 m 周期可平铺")
	_check(a >= 0.0 and a <= 1.0, "风场密度采样应在 0..1")

	grass.call("_create_meshes")
	var meshes: Array = grass.get("_lod_meshes")
	_check(meshes.size() == 3, "桌面 high 应生成 3 套草叶 LOD 网格")
	var expected_vertices := [10, 6, 4]
	var expected_indices := [24, 12, 6]
	for index in meshes.size():
		var mesh: ArrayMesh = meshes[index] as ArrayMesh
		var arrays := mesh.surface_get_arrays(0)
		var vertices: PackedVector3Array = arrays[Mesh.ARRAY_VERTEX]
		var indices: PackedInt32Array = arrays[Mesh.ARRAY_INDEX]
		_check(vertices.size() == int(expected_vertices[index]), "LOD%d 顶点数=%d" % [index, vertices.size()])
		_check(indices.size() == int(expected_indices[index]), "LOD%d 索引数=%d" % [index, indices.size()])
		# 草叶根在 y=0、尖在 y=1；UV.y 同方向，shader 的 h 才成立。
		var v_first: Vector3 = vertices[0]
		var v_last: Vector3 = vertices[vertices.size() - 1]
		_check(is_equal_approx(v_first.y, 0.0) and is_equal_approx(v_last.y, 1.0), "LOD%d 草叶根/尖高度不是 0/1" % index)

	# 共享材质上的交互参数：玩家推草与天气风只改 uniform，不重建。
	grass.call("_create_material")
	grass.call("set_player_push", Vector3(3.0, 0.5, 4.0), 0.8, 2.5)
	var material: ShaderMaterial = grass.get("_material")
	var player_position: Vector3 = material.get_shader_parameter("player_position")
	_check(player_position.is_equal_approx(Vector3(3.0, 0.5, 4.0)), "玩家推草位置未写入材质")
	_check(is_equal_approx(float(material.get_shader_parameter("player_push_strength")), 0.8), "玩家推草强度未写入材质")
	_check(is_equal_approx(float(material.get_shader_parameter("player_push_radius")), 2.5), "玩家推草半径未写入材质")
	grass.call("set_wind", Vector3(3.0, 0.0, 4.0))
	var wind_direction: Vector2 = material.get_shader_parameter("wind_direction")
	_check(wind_direction.is_equal_approx(Vector2(0.6, 0.8)), "set_wind 未归一化并写入风向")
	_check(is_equal_approx(float(material.get_shader_parameter("wind_gain")), 1.2), "set_wind 的风速倍率错误")
	grass.free()
