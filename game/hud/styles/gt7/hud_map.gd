extends "res://game/hud/styles/gt7/hud_module.gd"
## 右上角：独立小地图（赛道线 + 全部车辆箭头）。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const MAP_W := 800.0
const MAP_H := 500.0


func _draw() -> void:
	if state == null or state.ai_points.size() < 2:
		return
	var font := Gt7Theme.font(Gt7Theme.REGULAR)
	Gt7Theme.fill(self, rect(0, 30.0, MAP_W, MAP_H), Color(0, 0, 0, 0.28), 12.0 * s)

	var bounds := state.map_bounds
	if bounds.size.x <= 0.0 or bounds.size.y <= 0.0:
		return
	var padding := 40.0
	var inner := rect(padding, 30.0 + padding, MAP_W - padding * 2.0, MAP_H - padding * 2.0)
	var factor := minf(inner.size.x / bounds.size.x, inner.size.y / bounds.size.y)
	var offset := inner.position + (inner.size - bounds.size * factor) * 0.5
	var project := func(p: Vector2) -> Vector2:
		return offset + (p - bounds.position) * factor

	var points := PackedVector2Array()
	for p in state.ai_points_2d:
		points.append(project.call(p))
	if points.size() >= 2:
		draw_polyline(points, Color(1, 1, 1, 0.9), maxf(2.0, 3.0 * s), true)
		draw_line(points[points.size() - 1], points[0], Color(1, 1, 1, 0.9),
				maxf(2.0, 3.0 * s), true)
		# 起终点
		draw_circle(points[0], 6.0 * s, Color(1, 1, 1, 1))

	for car in state.cars:
		if car.node == null:
			continue
		var pos: Vector3 = car.node.global_position
		var p: Vector2 = project.call(Vector2(pos.x, pos.z))
		var yaw: float = car.node.global_transform.basis.get_euler().y
		_arrow(p, yaw, 14.0 * s, Color(1, 0.15, 0.15, 1) if car.is_player \
				else Color(0.25, 0.55, 1, 1))

	Gt7Theme.text_in(self, font, "MAP", rect(20.0, MAP_H + 40.0, 200.0, 40.0), 28 * s,
			Color(1, 1, 1, 0.6))


func _arrow(center: Vector2, rotation: float, size_px: float, colour: Color) -> void:
	var forward := Vector2(sin(rotation), -cos(rotation))
	var right := Vector2(-forward.y, forward.x)
	draw_colored_polygon(PackedVector2Array([
		center + forward * size_px,
		center - forward * size_px * 0.65 - right * size_px * 0.65,
		center - forward * size_px * 0.65 + right * size_px * 0.65,
	]), colour)