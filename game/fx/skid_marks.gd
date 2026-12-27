extends Node3D
## 滑痕：轮胎在路面上留下的黑带。
##
## 参考 AC 的 `SkidMarkBuffer`（`docs/references/rustyac-code-snippets.md` 第 6 条）：
## - 每轮一条环形缓冲，每段两个三角形；
## - 离地 **0.02 m**，贴图 UV 每段步进 0.2（1 m 一循环）；
## - 只有滑移超过阈值才落段，alpha 随滑移强度上升。
##
## 我们的实现用 `MultiMesh`：一段一个实例（单位四边形 + 实例 transform 缩放
## 到段的长度），环形覆盖最老的段。比每次重建 `ArrayMesh` 便宜，也不需要
## 顶点着色器里做环形索引。
##
## 数据来源：`VehicleBody.wheel_contact(i)` / `wheel_world_position(i)` /
## `max_wheel_slip_ratio()` / `max_wheel_slip_angle()`。地面高度用
## `WorldBody.surface_sample_at(x, z)`。

## 总段数（所有车所有轮共享）。2200 段 × 0.25 m ≈ 550 m 的痕迹，够一圈回头弯。
const MAX_SEGMENTS := 2200
## 两条 segment 之间的最小距离（米）。AC 是 0.2 m，我们用 0.25 m 省实例。
const SEGMENT_STEP := 0.25
## 落段的滑移阈值：`slip_ratio` 是原始比值（1.0 = 100% 滑移），0.35 约等于
## 正常跑山时的轻微滑动，不会画蛇。
const SLIP_THRESHOLD := 0.35
## 轮胎印宽（米）。
const MARK_WIDTH := 0.24
## 离地高度（米）。太低会 z-fighting，太高会浮。
const GROUND_OFFSET := 0.02

var enabled := true
var quality := "medium"

var _world: WorldBody
var _cars: Array = []
var _multimesh: MultiMesh
var _instance: MultiMeshInstance3D
var _next := 0
var _emitted := 0
var _last_points: Dictionary = {}
var _material: StandardMaterial3D


func setup(world: WorldBody, cars: Array) -> void:
	_world = world
	_cars = cars
	if quality == "low":
		return
	_build()
	set_process(true)


func _build() -> void:
	_material = StandardMaterial3D.new()
	_material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	_material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	_material.vertex_color_use_as_albedo = true
	_material.albedo_color = Color(0.02, 0.02, 0.022, 1.0)
	_material.cull_mode = BaseMaterial3D.CULL_DISABLED
	_material.disable_receive_shadows = true

	var quad := PlaneMesh.new()
	quad.size = Vector2(MARK_WIDTH, 1.0)
	quad.material = _material

	_multimesh = MultiMesh.new()
	_multimesh.transform_format = MultiMesh.TRANSFORM_3D
	_multimesh.use_colors = true
	_multimesh.mesh = quad
	_multimesh.instance_count = MAX_SEGMENTS
	# 未使用的实例塞到地下，避免默认变换在原点堆成一坨黑块。
	for index in MAX_SEGMENTS:
		_multimesh.set_instance_transform(index, Transform3D(Basis.IDENTITY, Vector3(0.0, -500.0, 0.0)))
		_multimesh.set_instance_color(index, Color(0, 0, 0, 0))

	_instance = MultiMeshInstance3D.new()
	_instance.name = "SkidMarks"
	_instance.multimesh = _multimesh
	_instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	_instance.gi_mode = GeometryInstance3D.GI_MODE_DISABLED
	add_child(_instance)


func _process(_delta: float) -> void:
	if not enabled or _multimesh == null or _world == null:
		return
	for car in _cars:
		if car is VehicleBody and is_instance_valid(car):
			_emit_for_car(car)


func _emit_for_car(car: VehicleBody) -> void:
	var slip := maxf(absf(car.max_wheel_slip_ratio()), absf(car.max_wheel_slip_angle()) * 2.0)
	if slip < SLIP_THRESHOLD or car.speed_kmh() < 4.0:
		return
	# 滑移越大越黑；上限 0.55 避免全黑一块。
	var alpha := clampf(0.22 + slip * 0.35, 0.0, 0.55)
	var strength := clampf(slip, 0.0, 2.0) / 2.0
	for index in 4:
		if not car.wheel_contact(index):
			continue
		var hub: Vector3 = car.wheel_world_position(index)
		if hub == Vector3.ZERO:
			continue
		var key := "%d:%d" % [car.get_instance_id(), index]
		var ground: Vector2 = _world.surface_sample_at(hub.x, hub.z)
		var point := Vector3(hub.x, ground.y + GROUND_OFFSET, hub.z)
		var last: Variant = _last_points.get(key)
		if last == null:
			_last_points[key] = point
			continue
		var previous: Vector3 = last
		var delta := point - previous
		var distance := delta.length()
		if distance < SEGMENT_STEP:
			continue
		# 一次跨得太多（掉帧/瞬移）就只记最后一段，别拉出一条长条。
		if distance > 4.0:
			_last_points[key] = point
			continue
		var direction := delta / distance
		var basis := Basis(Vector3.UP.cross(direction).normalized(), Vector3.UP, direction)
		var scale_length := distance + 0.03
		var transform := Transform3D(
			basis.scaled(Vector3(1.0, 1.0, scale_length)),
			(previous + point) * 0.5)
		_multimesh.set_instance_transform(_next, transform)
		# 用顶点色的 alpha 传强度：MultiMesh 的 color 会进 COLOR。
		_multimesh.set_instance_color(_next, Color(1, 1, 1, alpha * (0.5 + 0.5 * strength)))
		_next = (_next + 1) % MAX_SEGMENTS
		_emitted += 1
		_last_points[key] = point
	if OS.get_environment("VETTURA_SKID_DEBUG") == "1" and _emitted > 0 and _emitted % 25 == 0:
		print("[skid] segments=%d" % _emitted)


## 换赛道/换车：清空痕迹。
func clear() -> void:
	if _multimesh == null:
		return
	for index in MAX_SEGMENTS:
		_multimesh.set_instance_transform(index, Transform3D(Basis.IDENTITY, Vector3(0.0, -500.0, 0.0)))
		_multimesh.set_instance_color(index, Color(0, 0, 0, 0))
	_next = 0
	_last_points.clear()
