extends Node3D
## 后视镜：一张 4:1 的离屏纹理 + 车模镜面网格材质替换。
##
## 参考 AC 的 `MirrorTextureRenderer`（`docs/references/rustyac-code-snippets.md` 第 2 条）：
## - 宽 = `[MIRROR] SIZE`（兜底 384），**高 = 宽 / 4**；
## - 在画主画面之前渲、隐藏本车、不带阴影；
## - `hq` 打开时用 MSAA + 更远 far plane（AC 是 800 m）；
## - 一张纹理喂所有镜面，镜面只按 UV 采样。
##
## 与 AC 的差别：AC 的镜子还会画透明 pass（烟/玻璃/火焰），我们只画不透明 +
## 少量透明（Godot 的 SubViewport 会照常走完整管线，所以其实也包含了）。
##
## 用法：`CarMirror.setup(world, cars)`，之后每帧 `update_mirror(camera)`。

const MIRROR_SHADER := preload("res://game/render/mirror_glass.gdshader")
## AC 的默认镜面纹理宽度；`[MIRROR] SIZE` 在车的 data 里（ACD），拿不到就用这个。
const DEFAULT_SIZE := 384
## 低画质档的纹理宽度（移动端）。
const LOW_SIZE := 192
const HQ_FAR := 800.0
const NORMAL_FAR := 300.0
## 镜面网格所在层：镜子相机不画这一层，否则从镜子里能看到自己。
const CAR_LAYER_BIT := 19

var enabled := true
var quality := "medium"

var _car: VehicleBody
var _viewport: SubViewport
var _camera: Camera3D
var _meshes: Array[MeshInstance3D] = []
## 每块镜面原来的材质，退出/关闭时还原。
var _original: Dictionary = {}
var _mirror_material: ShaderMaterial
## 每块镜面一份材质：各自有不同的屏幕矩形。
var _materials: Dictionary = {}
var _main_camera: Camera3D
var _hq := false
var _logged := false


func setup(world: WorldBody, cars: Array) -> void:
	_car = _pick_car(cars)
	if _car == null:
		return
	_hq = quality == "high" or quality == "ultra"
	var size := DEFAULT_SIZE
	if quality == "low":
		size = LOW_SIZE
	_build_viewport(size)
	# 整台车都要挪到独立层：只挪镜面的话，镜子里会看到自己的车漆和尾翼。
	_move_car_to_layer()
	_collect_mirror_meshes()
	if _meshes.is_empty():
		# 这辆车没有镜面网格（部分老车模把镜子画在车身贴图里）：整块关掉，
		# 省下一个 SubViewport 的渲染。
		enabled = false
		_viewport.queue_free()
		_viewport = null
		return
	_apply_material()
	set_process(true)


func _pick_car(cars: Array) -> VehicleBody:
	for car in cars:
		if car is VehicleBody and is_instance_valid(car):
			return car
	return null


func _build_viewport(size: int) -> void:
	_viewport = SubViewport.new()
	_viewport.name = "MirrorViewport"
	_viewport.size = Vector2i(size, maxi(32, size / 4))
	# 与主视口共享 World3D（不设 own_world_3d），否则镜子里是空的。
	_viewport.render_target_update_mode = SubViewport.UPDATE_ALWAYS
	_viewport.msaa_3d = Viewport.MSAA_2X if _hq else Viewport.MSAA_DISABLED
	_viewport.positional_shadow_atlas_size = 1024
	add_child(_viewport)

	_camera = Camera3D.new()
	_camera.name = "MirrorCamera"
	# 4:1 的纹理如果按高度算 FOV，横向会开到 120°（鱼眼）；按宽度算才是镜子的视角。
	_camera.keep_aspect = Camera3D.KEEP_WIDTH
	_camera.fov = 62.0
	_camera.near = 0.05
	_camera.far = HQ_FAR if _hq else NORMAL_FAR
	# 不画本车：镜子在车上，画进去就是一面糊住的车漆。
	_camera.cull_mask = 0xFFFFF & ~(1 << CAR_LAYER_BIT)
	_viewport.add_child(_camera)
	_camera.current = true


## 找出镜面网格：KN5 里叫 `MIRROR_L` / `MIRROR_R` / `MIRROR`，材质名 `Mirror`。
func _collect_mirror_meshes() -> void:
	for node in _car.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance == null or mesh_instance.mesh == null:
			continue
		if not _is_mirror_node(mesh_instance):
			continue
		_meshes.append(mesh_instance)
	if not _logged:
		_logged = true
		var names: Array[String] = []
		for mesh_instance in _meshes:
			names.append("%s@%s" % [mesh_instance.name, str(mesh_instance.global_position)])
		print("[mirror] car=%s meshes=%d size=%s hq=%s %s" % [
			_car.name, _meshes.size(), str(_viewport.size), str(_hq),
			str(names) if OS.get_environment("VETTURA_MIRROR_DEBUG") == "1" else ""])


func _is_mirror_node(mesh_instance: MeshInstance3D) -> bool:
	var node_name := String(mesh_instance.name).to_upper()
	if node_name.contains("MIRROR"):
		return true
	var mesh := mesh_instance.mesh
	for surface in mesh.get_surface_count():
		var material := mesh_instance.get_surface_override_material(surface)
		if material == null:
			material = mesh.surface_get_material(surface)
		if material != null and String(material.resource_name).to_lower().contains("mirror"):
			return true
	return false


## 整车（含内饰、驾驶员、轮子）挪到 `CAR_LAYER_BIT`，镜子相机排除这一层。
func _move_car_to_layer() -> void:
	for node in _car.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance != null:
			# 必须**替换**而不是 OR：默认在 layer 1 上，OR 完仍然留在 layer 1，
			# 镜子相机照样能画到（第一版就是这么看到自己的内饰的）。
			mesh_instance.layers = 1 << CAR_LAYER_BIT


## 关掉镜子时把车放回默认层，否则场景的其它相机（车库/回放）会看不到车。
func _restore_car_layer() -> void:
	if _car == null or not is_instance_valid(_car):
		return
	for node in _car.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance != null and mesh_instance.layers == (1 << CAR_LAYER_BIT):
			mesh_instance.layers = 1


func _apply_material() -> void:
	_mirror_material = ShaderMaterial.new()
	_mirror_material.shader = MIRROR_SHADER
	_mirror_material.set_shader_parameter("mirror_tex", _viewport.get_texture())
	# 镜面朝向：AC 的镜面 UV 是左右翻转的（车外镜看到的左右和直接看相反），
	# 这里默认左右不翻、上下翻，实测不对再按车调（见 docs）。
	# 车模的镜面 UV 朝向不统一：默认按 90° 旋转对齐（实测 ACC 车的镜面 U 轴
	# 沿车身竖直方向，直接采样会把后方道路拍成竖的）。可用环境变量 A/B。
	var quarter := int(OS.get_environment("VETTURA_MIRROR_TURNS")) if OS.has_environment("VETTURA_MIRROR_TURNS") else 1
	_mirror_material.set_shader_parameter("quarter_turns", quarter)
	_mirror_material.set_shader_parameter("flip_y", false)
	# 镜面玻璃是扁的（~2:1），后视纹理是 4:1 的宽画幅：只取中间那条带
	# （地平线 + 后方道路），不要整个塞进去，否则上下全是天和地。
	_mirror_material.set_shader_parameter("uv_scale", Vector2(1.0, 0.42))
	_mirror_material.set_shader_parameter("uv_offset", Vector2(0.0, 0.30))
	for mesh_instance in _meshes:
		# 每块玻璃一份材质：屏幕矩形不一样，共用一份会互相覆盖。
		var mat := ShaderMaterial.new()
		mat.shader = MIRROR_SHADER
		mat.set_shader_parameter("mirror_tex", _viewport.get_texture())
		mat.set_shader_parameter("flip_y", true)
		mat.set_shader_parameter("uv_scale", Vector2(1.0, 1.0))
		mat.set_shader_parameter("uv_offset", Vector2.ZERO)
		_materials[mesh_instance.get_instance_id()] = mat
		var mesh := mesh_instance.mesh
		for surface in mesh.get_surface_count():
			var key := "%d:%d" % [mesh_instance.get_instance_id(), surface]
			if not _original.has(key):
				_original[key] = mesh_instance.get_surface_override_material(surface)
			mesh_instance.set_surface_override_material(surface, mat)


func _process(_delta: float) -> void:
	# 主相机必须包含车辆所在的层：我们自己把车挪到了 `CAR_LAYER_BIT`，万一某个
	# 相机（HUD/回放/其它探针）的 cull_mask 是窄的，车就会整体消失。每帧补一次。
	var main_camera := get_viewport().get_camera_3d()
	if main_camera != null and (main_camera.cull_mask & (1 << CAR_LAYER_BIT)) == 0:
		main_camera.cull_mask |= 1 << CAR_LAYER_BIT
	update_mirror()
	_update_screen_rects()


## 每块玻璃的屏幕矩形（0..1）：把 AABB 的 8 个角投影到屏幕取包围盒。
## 玻璃的 UV 不可用，只能靠这个把「整张后视纹理」贴到「这块玻璃」上。
func _update_screen_rects() -> void:
	if _main_camera == null or not is_instance_valid(_main_camera):
		_main_camera = get_viewport().get_camera_3d()
	if _main_camera == null:
		return
	var size := Vector2(get_viewport().get_visible_rect().size)
	if size.x < 1.0 or size.y < 1.0:
		return
	for mesh_instance in _meshes:
		if not is_instance_valid(mesh_instance) or mesh_instance.mesh == null:
			continue
		var mat: ShaderMaterial = _materials.get(mesh_instance.get_instance_id())
		if mat == null:
			continue
		var box: AABB = mesh_instance.global_transform * mesh_instance.mesh.get_aabb()
		var min_point := Vector2(INF, INF)
		var max_point := Vector2(-INF, -INF)
		for corner in 8:
			var point := box.position + Vector3(
				box.size.x * float(corner & 1),
				box.size.y * float((corner >> 1) & 1),
				box.size.z * float((corner >> 2) & 1))
			# 角点在相机后方时不参与（unproject 会给出镜像坐标）。
			if _main_camera.is_position_behind(point):
				continue
			var screen := _main_camera.unproject_position(point)
			min_point = min_point.min(screen)
			max_point = max_point.max(screen)
		if min_point.x > max_point.x:
			continue
		var rect := Rect2(min_point, max_point - min_point)
		mat.set_shader_parameter("screen_rect", Vector4(
			rect.position.x / size.x, rect.position.y / size.y,
			maxf(rect.size.x / size.x, 0.001), maxf(rect.size.y / size.y, 0.001)))


## 镜子相机跟着车：位置在车顶稍前，朝车尾看，只取车后方的画面。
func update_mirror() -> void:
	if not enabled or _car == null or not is_instance_valid(_car) or _camera == null:
		return
	var t := _car.global_transform
	# 机位放在车头稍前、驾驶者眼高处，朝车尾看：这就是镜子要显示的画面。
	var eye := t * Vector3(0.0, 1.05, -0.4)
	var back := t.basis.z
	_camera.global_transform = Transform3D(
		Basis.looking_at(back, Vector3.UP), eye)


## 换车/退出时还原材质、放掉离屏纹理。
func shutdown() -> void:
	for key in _original.keys():
		var parts := String(key).split(":")
		var mesh_instance := instance_from_id(int(parts[0])) as MeshInstance3D
		if mesh_instance != null and is_instance_valid(mesh_instance):
			mesh_instance.set_surface_override_material(int(parts[1]), _original[key])
	_original.clear()
	_meshes.clear()
	_restore_car_layer()
	if _viewport != null and is_instance_valid(_viewport):
		_viewport.queue_free()
	_viewport = null
	_camera = null
	_mirror_material = null


func _exit_tree() -> void:
	shutdown()
