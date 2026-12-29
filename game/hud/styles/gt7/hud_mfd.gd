extends "res://game/hud/styles/gt7/hud_module.gd"
## 右下角 MFD：TCS / ABS / 燃油 / 分段 / 赛道地图 / 雷达 多页显示。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const PAGES := ["TCS", "ABS", "FUEL", "SB", "TMAP", "RADAR"]
const PAGE_NAMES := {
	"TCS": "Traction Control",
	"ABS": "ABS",
	"FUEL": "Fuel/Power Info",
	"SB": "Session Best",
	"TMAP": "Track Map",
	"RADAR": "Radar",
}

var page := 0

var _bg: Texture2D
var _arrow: Texture2D
var _hit_left := Rect2()
var _hit_right := Rect2()
var _hit_up := Rect2()
var _hit_down := Rect2()
var _pressed := 0.0

var _fuel_per_lap := 0.0
var _fuel_at_lap_start := -1.0
var _last_lap_seen := 0


func _ready() -> void:
	super()
	mouse_filter = Control.MOUSE_FILTER_STOP
	_bg = Gt7Theme.tex("mfd_background.png")
	_arrow = Gt7Theme.tex("arrow-left.png")


func _input(event: InputEvent) -> void:
	if state == null or not is_visible_in_tree():
		return
	if event is InputEventKey and event.pressed and not event.echo:
		match event.keycode:
			KEY_LEFT:
				_turn(-1)
			KEY_RIGHT:
				_turn(1)
			KEY_UP:
				_adjust(1)
			KEY_DOWN:
				_adjust(-1)


func _gui_input(event: InputEvent) -> void:
	if event is InputEventMouseButton and event.pressed \
			and event.button_index == MOUSE_BUTTON_LEFT:
		if _hit_left.has_point(event.position):
			_turn(-1)
		elif _hit_right.has_point(event.position):
			_turn(1)
		elif _hit_up.has_point(event.position):
			_adjust(1)
		elif _hit_down.has_point(event.position):
			_adjust(-1)


func _turn(direction: int) -> void:
	page = wrapi(page + direction, 0, PAGES.size())
	queue_redraw()


func _adjust(direction: int) -> void:
	var id: String = PAGES[page]
	match id:
		"TCS":
			GameSettings.set_value("race", "tc", direction > 0)
			GameSettings.save()
		"ABS":
			GameSettings.set_value("race", "abs", direction > 0)
			GameSettings.save()
	queue_redraw()


func _draw() -> void:
	if state == null:
		return
	Gt7Theme.image(self, _bg, Rect2(Vector2.ZERO, size), Color(1, 1, 1, 1))
	var id: String = PAGES[page]
	match id:
		"TCS", "ABS":
			_draw_toggle(id)
		"FUEL":
			_draw_fuel()
		"SB":
			_draw_session_best()
		"TMAP":
			_draw_map(false)
		"RADAR":
			_draw_map(true)
	_draw_nav(id)


# ---------------------------------------------------------------- 控件页

func _draw_toggle(id: String) -> void:
	var on := bool(GameSettings.get_value("race", "tc" if id == "TCS" else "abs", true))
	var colour := Color(0.1, 0.82, 0.9, 1) if id == "TCS" else Color(1, 0.95, 0.3, 1)
	_draw_dial(0, 1, 1 if on else 0, 1, colour, "OFF", "ON", true)
	_draw_value("ON" if on else "OFF")


func _draw_fuel() -> void:
	var car := state.player
	var fraction := clampf(float(car.telemetry.get("fuel_fraction", 0.0)), 0.0, 1.0)
	var fuel_kg := float(car.telemetry.get("fuel_kg", 0.0))
	_update_fuel_usage(fuel_kg)
	var steps := 10
	var level := int(round(fraction * steps))
	_draw_dial(0, steps, level, steps, Color(0.19, 0.82, 0.2, 1), "EMPTY", "FULL", true)
	_draw_value("%d%%" % int(round(fraction * 100.0)), 64.0)

	var laps_text := "..."
	if _fuel_per_lap > 0.01 and fuel_kg > 0.0:
		laps_text = "%.1f" % (fuel_kg / _fuel_per_lap)
	_draw_info_box(302.0 - 34.0 - 250.0, 302.0, 250.0, 96.0, "Laps Remaining", laps_text)
	_draw_info_box(302.0 + 34.0, 302.0, 250.0, 96.0, "Fuel", "%.1f kg" % fuel_kg)


func _update_fuel_usage(fuel_kg: float) -> void:
	if state.lap_history.is_empty():
		return
	var laps := int(state.lap_history[0].get("n", 0))
	if laps == _last_lap_seen:
		return
	if _fuel_at_lap_start > 0.0 and fuel_kg > 0.0 and laps > 0:
		var used := _fuel_at_lap_start - fuel_kg
		if used > 0.01:
			_fuel_per_lap = used if _fuel_per_lap <= 0.0 else lerpf(_fuel_per_lap, used, 0.4)
	_fuel_at_lap_start = fuel_kg
	_last_lap_seen = laps


func _draw_info_box(x: float, y: float, w: float, h: float, title: String, value: String) -> void:
	draw_rect(rect(x, y, w, h), Color(0, 0, 0, 0.2), true)
	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.REGULAR), title,
			rect(x + 14.0, y + 8.0, w - 28.0, 30.0), 26 * s, Color(1, 1, 1, 0.8),
			HORIZONTAL_ALIGNMENT_LEFT)
	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.REGULAR), value,
			rect(x + 14.0, y + 38.0, w - 28.0, 44.0), 34 * s, Gt7Theme.WHITE,
			HORIZONTAL_ALIGNMENT_RIGHT)


func _draw_dial(
	minimum: int,
	maximum: int,
	current: int,
	steps: int,
	colour: Color,
	min_text: String,
	max_text: String,
	fill_mode: bool
) -> void:
	var cx := 302.0
	var cy := 216.5 + 40.0
	var radius := 194.0
	var angle := deg_to_rad(123.0)
	var start := -angle * 0.5 - PI * 0.5
	var thickness := 10.0 * s

	draw_arc(Vector2(cx, cy) * s, radius * s, start, start + angle, 96, colour, thickness)

	var inner_radius := (radius - 19.0) * s
	var step_angle := angle / maxf(1.0, float(steps))
	for i in steps:
		var segment_start := start + step_angle * i + deg_to_rad(0.8)
		var segment_end := start + step_angle * (i + 1) - deg_to_rad(0.8)
		var lit := (i + 1 <= current) if fill_mode else (i == current)
		draw_arc(Vector2(cx, cy) * s, inner_radius, segment_start, segment_end, 24,
				Gt7Theme.WHITE if lit else Color(1, 1, 1, 0.1), 13.0 * s)

	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.LIGHT), min_text,
			rect(cx - 165.0 - 64.0, 198.0, 128.0, 40.0), 32 * s, Color(1, 1, 1, 0.8),
			HORIZONTAL_ALIGNMENT_CENTER)
	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.LIGHT), max_text,
			rect(cx + 165.0 - 64.0, 198.0, 128.0, 40.0), 32 * s, Color(1, 1, 1, 0.8),
			HORIZONTAL_ALIGNMENT_CENTER)

	# 上下箭头
	var arrow_size := 21.0
	_hit_up = rect(cx - arrow_size - 10.0, 216.5 - 70.0 - arrow_size - 10.0,
			arrow_size * 2.0 + 20.0, arrow_size * 2.0 + 20.0)
	_hit_down = rect(cx - arrow_size - 10.0, 216.5 + 70.0 - arrow_size - 10.0,
			arrow_size * 2.0 + 20.0, arrow_size * 2.0 + 20.0)
	_draw_arrow(Vector2(cx, 216.5 - 70.0), -90.0)
	_draw_arrow(Vector2(cx, 216.5 + 70.0), 90.0)


func _draw_value(text: String, font_size: float = 84.0) -> void:
	var font := Gt7Theme.font(Gt7Theme.ARK)
	var box_h := maxf(84.0, font_size)
	Gt7Theme.text_in(self, font, text,
			rect(302.0 - 110.0, 216.5 + 40.0 - box_h * 0.5, 220.0, box_h), font_size * s,
			Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)


# ---------------------------------------------------------------- Session Best

func _draw_session_best() -> void:
	var font := Gt7Theme.font(Gt7Theme.REGULAR)
	var sector_count := maxi(state.sector_count, 1)
	var rows: Array = []
	for i in mini(sector_count, 3):
		var done := i < state.sector_times.size()
		var time := float(state.sector_times[i]) if done else -1.0
		var best := float(state.best_sectors[i]) if i < state.best_sectors.size() else -1.0
		rows.append({"label": str(i + 1), "time": time, "gap": time - best if best > 0.0 and done else NAN})
	rows.append({"label": "LAST", "time": state.last_lap,
			"gap": state.last_lap - state.best_lap if state.best_lap > 0.0 else NAN})
	rows.append({"label": "BEST", "time": state.best_lap, "gap": NAN})
	rows.append({"label": "OPT", "time": state.optimal_lap(), "gap": NAN})

	var y := 30.0
	for i in rows.size():
		var row: Dictionary = rows[i]
		var label_text := String(row["label"])
		var is_best_row := label_text == "BEST"
		var label_w := 80.0 if label_text.length() <= 1 else 132.0
		var time_x := 85.0 + label_w + 2.0
		draw_rect(rect(85.0, y, label_w, 54.0),
				Color(0.2, 0.78, 0.17, 1) if is_best_row else Color(1, 1, 1, 0.7), true)
		Gt7Theme.text_in(self, font, label_text, rect(85.0, y, label_w, 54.0),
				32 * s, Gt7Theme.INK, HORIZONTAL_ALIGNMENT_CENTER)
		draw_rect(rect(time_x, y, 414.0 - time_x, 54.0), Color(0, 0, 0, 0.34), true)
		Gt7Theme.text_in(self, font, RaceHudState.format_sector(float(row["time"])),
				rect(time_x + 10.0, y, 414.0 - time_x - 20.0, 54.0), 35 * s, Gt7Theme.WHITE,
				HORIZONTAL_ALIGNMENT_RIGHT)
		var gap := float(row["gap"])
		var gap_color := Color(0, 0, 0, 0.34)
		if is_finite(gap) and absf(gap) > 0.0005:
			gap_color = Gt7Theme.RED if gap > 0.0 else Gt7Theme.BLUE
		draw_rect(rect(414.0, y, 175.0, 54.0), gap_color, true)
		Gt7Theme.text_in(self, font, Gt7Theme.gap_text(gap) if is_finite(gap) else "-.---",
				rect(424.0, y, 155.0, 54.0), 35 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_RIGHT)
		y += 59.0


# ---------------------------------------------------------------- 地图 / 雷达

func _draw_map(radar: bool) -> void:
	var view := rect(31.0, 70.0, 542.0, 321.0)
	if radar:
		Gt7Theme.image(self, Gt7Theme.tex("radar-background.png"),
				rect(31.0, 70.0, 542.0, 321.0), Color(1, 1, 1, 0.9))
	else:
		Gt7Theme.image(self, Gt7Theme.tex("track-map-background.png"),
				rect(31.0, 70.0, 542.0, 321.0), Color(1, 1, 1, 0.9))

	if state.ai_points.size() < 2 or state.player == null:
		return

	var player_node: Node3D = state.player.node
	if player_node == null:
		return
	var origin := player_node.global_position
	var yaw := player_node.global_transform.basis.get_euler().y

	if radar:
		_draw_radar(view, origin, yaw)
	else:
		_draw_track_map(view)


func _draw_track_map(view: Rect2) -> void:
	var bounds := state.map_bounds
	if bounds.size.x <= 0.0 or bounds.size.y <= 0.0:
		return
	var padding := 24.0 * s
	var inner := Rect2(view.position + Vector2(padding, padding),
			view.size - Vector2(padding, padding) * 2.0)
	var scale_factor := minf(inner.size.x / bounds.size.x, inner.size.y / bounds.size.y)
	var offset := inner.position + (inner.size - bounds.size * scale_factor) * 0.5
	var transform := func(p: Vector2) -> Vector2:
		return offset + (p - bounds.position) * scale_factor

	var points := PackedVector2Array()
	for p in state.ai_points_2d:
		points.append(transform.call(p))
	if points.size() >= 2:
		draw_polyline(points, Color(1, 1, 1, 0.85), maxf(1.5, 2.0 * s), true)
		draw_line(points[points.size() - 1], points[0], Color(1, 1, 1, 0.85),
				maxf(1.5, 2.0 * s), true)

	for car in state.cars:
		if car.node == null:
			continue
		var p: Vector2 = transform.call(Vector2(car.node.global_position.x,
				car.node.global_position.z))
		_draw_car_arrow(p, car.node.global_transform.basis.get_euler().y, 12.0 * s,
				Color(1, 0.15, 0.15, 1) if car.is_player else Color(0.25, 0.55, 1, 1))


func _draw_radar(view: Rect2, origin: Vector3, yaw: float) -> void:
	var center := view.get_center()
	var metres_to_px := (view.size.y * 0.5) / 70.0
	var points := PackedVector2Array()
	for p in state.ai_points:
		var delta := Vector2(p.x - origin.x, p.z - origin.z)
		if delta.length() > 90.0:
			continue
		points.append(center + _rotate(delta, -yaw) * metres_to_px)
	if points.size() >= 2:
		draw_polyline(points, Color(1, 1, 1, 0.55), maxf(1.0, 1.6 * s), true)

	for car in state.cars:
		if car.node == null:
			continue
		var pos: Vector3 = car.node.global_position
		var delta := Vector2(pos.x - origin.x, pos.z - origin.z)
		if delta.length() > 70.0:
			continue
		var p := center + _rotate(delta, -yaw) * metres_to_px
		_draw_car_arrow(p, car.node.global_transform.basis.get_euler().y - yaw, 9.0 * s,
				Color(1, 0.15, 0.15, 1) if car.is_player else Color(0.25, 0.55, 1, 1))


func _draw_car_arrow(center: Vector2, rotation: float, size_px: float, colour: Color) -> void:
	var forward := _rotate(Vector2(0, -1), rotation)
	var right := Vector2(-forward.y, forward.x)
	var tip := center + forward * size_px
	var left := center - forward * size_px * 0.7 - right * size_px * 0.7
	var right_p := center - forward * size_px * 0.7 + right * size_px * 0.7
	draw_colored_polygon(PackedVector2Array([tip, left, right_p]), colour)


func _rotate(value: Vector2, angle: float) -> Vector2:
	return Vector2(value.x * cos(angle) - value.y * sin(angle),
			value.x * sin(angle) + value.y * cos(angle))


# ---------------------------------------------------------------- 导航条

func _draw_nav(page_id: String) -> void:
	var font := Gt7Theme.font(Gt7Theme.REGULAR)
	var y := 434.0
	_hit_left = rect(26.0 - 21.0, y - 21.0, 62.0, 62.0)
	_hit_right = rect(604.0 - 26.0 - 21.0, y - 21.0, 62.0, 62.0)
	_draw_arrow(Vector2(26.0, y), 0.0)
	_draw_arrow(Vector2(604.0 - 26.0, y), 180.0)
	Gt7Theme.text_in(self, font, PAGE_NAMES.get(page_id, page_id),
			rect(0, y - 22.0, 604.0, 44.0), 32 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	# 页码点
	var count := PAGES.size()
	var spacing := 600.0 / maxf(1.0, float(count))
	for i in count:
		var x := 302.0 - 300.0 + spacing * (i + 0.5)
		var dot := 9.5 if i == page else 7.5
		draw_circle(Vector2(x, 482.0) * s, dot * s,
				Gt7Theme.WHITE if i == page else Color(1, 1, 1, 0.25))


func _draw_arrow(center: Vector2, rotation_deg: float) -> void:
	if _arrow == null:
		return
	var icon := 20.0 * s
	var pos := center * s
	draw_circle(pos, 21.0 * s, Color(0, 0, 0, 0.2))
	draw_set_transform(pos, deg_to_rad(rotation_deg), Vector2.ONE)
	draw_texture_rect(_arrow, Rect2(Vector2(-icon, -icon) * 0.5, Vector2(icon, icon)), false,
			Color(1, 1, 1, 0.95))
	draw_set_transform(Vector2.ZERO, 0.0, Vector2.ONE)