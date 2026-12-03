extends "res://game/hud/styles/telemetry/tm_module.gd"
## 右下：近距离雷达。以玩家为原点、车头朝上，画出 30 m 内的对手与赛道走向；
## 并排时在左/右边缘画一段琥珀/红色弧，重叠越深弧越粗、越红。
##
## 数据来自 WorldBody 的真位置与真朝向，不做「估算距离」——所以并排时的
## 侧向重叠是真的几何重叠，不是圈速差换算出来的。

const T := preload("res://game/hud/styles/telemetry/tm_theme.gd")

const RANGE_M := 30.0
const SIZE := 336.0
const CENTRE := Vector2(168, 168)
const RADIUS := 152.0
## 车身尺寸，米；只用于雷达上的方块比例。
const CAR_LENGTH_M := 4.6
const CAR_WIDTH_M := 1.95


func _paint() -> void:
	if state.player == null or state.player.node == null:
		return
	var player: Node3D = state.player.node
	var inverse := player.global_transform.affine_inverse()
	var scale := RADIUS / RANGE_M
	var nearest := 1.0e9

	self.draw_circle(CENTRE, RADIUS, Color(0.02, 0.03, 0.04, 0.55))
	for metres in [10.0, 20.0, 30.0]:
		self.draw_arc(CENTRE, metres * scale, 0.0, TAU, 64, Color(1, 1, 1, 0.06), 1.0, true)
	self.draw_line(Vector2(CENTRE.x, CENTRE.y - RADIUS), Vector2(CENTRE.x, CENTRE.y + RADIUS),
			Color(1, 1, 1, 0.05), 1.0)
	self.draw_line(Vector2(CENTRE.x - RADIUS, CENTRE.y), Vector2(CENTRE.x + RADIUS, CENTRE.y),
			Color(1, 1, 1, 0.05), 1.0)
	self.draw_arc(CENTRE, RADIUS, 0.0, TAU, 72, T.LINE_BRIGHT, 1.0, true)

	_draw_line_hint(inverse, scale)

	for car in state.cars:
		if car == state.player or car.node == null or not is_instance_valid(car.node):
			continue
		var local: Vector3 = inverse * car.node.global_position
		var distance := Vector2(local.x, local.z).length()
		if distance > RANGE_M:
			continue
		nearest = minf(nearest, distance)
		var opacity := clampf(1.0 - distance / (RANGE_M * 1.8), 0.35, 0.95)
		var side := 0
		if absf(local.x) < 1.25 and local.z > -5.2 and local.z < 1.0:
			side = 1 if local.x > 0.2 else (-1 if local.x < -0.2 else 0)
			var overlap := 2 if absf(local.x) < 0.45 else 1
			_draw_overlap_arc(side, local.z * scale, overlap)
		var colour := T.LOSS if side >= 1 else T.TEXT
		if side == 0:
			colour = Color(0.65, 0.75, 0.82, 1.0)
		var centre := CENTRE + Vector2(local.x, local.z) * scale
		var forward_local: Vector3 = inverse.basis * (-car.node.global_transform.basis.z)
		var forward := Vector2(forward_local.x, forward_local.z)
		if forward.length_squared() < 1.0e-6:
			forward = Vector2(0, -1)
		forward = forward.normalized()
		var right := Vector2(-forward.y, forward.x)
		var half_length := CAR_LENGTH_M * 0.5 * scale
		var half_width := CAR_WIDTH_M * 0.5 * scale
		var corners := PackedVector2Array([
			centre - forward * half_length - right * half_width,
			centre - forward * half_length + right * half_width,
			centre + forward * half_length + right * half_width,
			centre + forward * half_length - right * half_width,
		])
		var fill := colour
		fill.a = opacity
		self.draw_colored_polygon(corners, fill)
		self.draw_polyline(PackedVector2Array([
			corners[0], corners[1], corners[2], corners[3], corners[0],
		]), Color(0.02, 0.03, 0.04, opacity), 1.2, true)

	# 玩家：青色，永远在中心、朝上。
	var half_l := CAR_LENGTH_M * 0.5 * scale
	var half_w := CAR_WIDTH_M * 0.5 * scale
	self.draw_colored_polygon(PackedVector2Array([
		CENTRE + Vector2(-half_w, -half_l), CENTRE + Vector2(half_w, -half_l),
		CENTRE + Vector2(half_w, half_l), CENTRE + Vector2(-half_w, half_l),
	]), T.CYAN)

	var label := "30 M" if nearest > RANGE_M else "%d M" % int(round(nearest))
	T.text_in(self, T.mono(), label, Rect2(0, SIZE - 18, SIZE - 12, 12), 8.0, T.FAINT,
			HORIZONTAL_ALIGNMENT_RIGHT)


## 附近赛道的走向：让雷达有「这条弯往哪拐」的上下文。
func _draw_line_hint(inverse: Transform3D, scale: float) -> void:
	if state.ai_points.size() < 2:
		return
	var points := PackedVector2Array()
	for point in state.ai_points:
		var local: Vector3 = inverse * point
		if absf(local.x) > RANGE_M or absf(local.z) > RANGE_M:
			if points.size() >= 2:
				break
			points.clear()
			continue
		points.append(CENTRE + Vector2(local.x, local.z) * scale)
		if points.size() > 400:
			break
	if points.size() >= 2:
		self.draw_polyline(points, Color(1, 1, 1, 0.16), 2.0, true)


## 并排弧：在雷达左右边缘、对手所在纵向位置画一段弧；level 2 更红更粗。
func _draw_overlap_arc(side: int, offset_y: float, level: int) -> void:
	var colour := T.LOSS if level == 2 else T.CAUTION
	var width := 3.4 if level == 2 else 2.2
	# 弧段跟着对手的纵向位置：以 -90°（正前）为 0 的偏移量。
	var centre_angle := -PI * 0.5 + clampf(offset_y / RADIUS, -0.6, 0.6)
	var span := 0.22
	self.draw_arc(CENTRE, RADIUS + 4.0, centre_angle - span, centre_angle + span, 12,
			colour, width, true)
