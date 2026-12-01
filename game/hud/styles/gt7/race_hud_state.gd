extends RefCounted
## GT7 HUD 的数据层：把 WorldBody / VehicleBody 的遥测整理成各模块要的东西。
##
## 名次不读引擎内部状态，而是把每辆车投影到 `fast_lane.ai` 上得到 `0..1` 的
## 进度，`圈数 + 进度` 就是排序键——单机 AI 对手和玩家用同一套规则。

const CarState := preload("res://game/hud/styles/gt7/car_state.gd")

var world: Object
var player: CarState
var cars: Array = []
var session_time := 0.0
var dt := 0.0

var lap_time := 0.0
var last_lap := -1.0
var best_lap := -1.0
var lap_count := 0
var total_laps := 0
var track_length := 0.0
var session_started := false

var sector_count := 0
var current_sector := 0
var sector_times: Array = []
var last_sector_times: Array = []
var best_sectors: Array = []
var lap_history: Array = []

var timing_event: Dictionary = {}
var timing_event_until := 0.0
var prev_best_before_event := -1.0

var overtake: Dictionary = {}
var overtake_queue: Array = []

var ai_points := PackedVector3Array()
var ai_points_2d := PackedVector2Array()
var map_bounds := Rect2()

var _last_world_laps := 0
var _prev_sector := 0


func setup(world_node: Object, cars_meta: Array) -> void:
	world = world_node
	cars.clear()
	for meta in cars_meta:
		var car := CarState.new()
		car.node = meta.get("node")
		car.name = String(meta.get("name", ""))
		car.brand = String(meta.get("brand", ""))
		car.model = String(meta.get("model", ""))
		car.car_path = String(meta.get("car_path", ""))
		car.is_player = bool(meta.get("is_player", false))
		car.preview = _load_preview(car.car_path)
		cars.append(car)
		if car.is_player:
			player = car
	if player == null and not cars.is_empty():
		player = cars[0]
		player.is_player = true
	track_length = _float_call("ai_line_length", 0.0)
	ai_points = world.call("ai_line_points", 6) if world != null else PackedVector3Array()
	_build_map_bounds()


func _build_map_bounds() -> void:
	ai_points_2d = PackedVector2Array()
	if ai_points.is_empty():
		map_bounds = Rect2()
		return
	var min_p := Vector2(INF, INF)
	var max_p := Vector2(-INF, -INF)
	for p in ai_points:
		var q := Vector2(p.x, p.z)
		ai_points_2d.append(q)
		min_p = min_p.min(q)
		max_p = max_p.max(q)
	map_bounds = Rect2(min_p, max_p - min_p)


func refresh(delta: float) -> void:
	if world == null or not is_instance_valid(world):
		return
	dt = delta
	session_time += delta
	_pull_world_timing()
	_pull_cars()
	_rank_cars()
	_detect_lap_and_events()
	_update_overtake(delta)


# ---------------------------------------------------------------- 世界计时

func _pull_world_timing() -> void:
	lap_time = _float_call("lap_time_s", 0.0)
	last_lap = _float_call("last_lap_s", -1.0)
	best_lap = _float_call("best_lap_s", -1.0)
	lap_count = int(_float_call("laps", 0.0))
	sector_count = int(_float_call("sector_count", 0.0))
	current_sector = int(_float_call("current_sector", 0.0))
	sector_times = Array(world.call("sector_times_s"))
	last_sector_times = Array(world.call("last_sector_times_s"))
	session_started = lap_count > 0 or lap_time > 0.5


# ---------------------------------------------------------------- 车辆

func _pull_cars() -> void:
	for car in cars:
		if car.node == null or not is_instance_valid(car.node):
			continue
		if car.node.has_method("telemetry"):
			car.telemetry = car.node.call("telemetry")
		var progress: float = -1.0
		if world != null and world.has_method("track_progress"):
			progress = float(world.call("track_progress", car.node.global_position))
		if progress < 0.0:
			continue
		car.prev_progress = car.progress
		car.progress = progress
		# 起跑线附近 0.99 → 0.01 视为完成一圈；反向则减一。
		if car.prev_progress > 0.75 and progress < 0.25:
			car.laps += 1
			if car.lap_started_at >= 0.0:
				car.last_lap = session_time - car.lap_started_at
				if car.best_lap <= 0.0 or car.last_lap < car.best_lap:
					car.best_lap = car.last_lap
			car.lap_started_at = session_time
		elif car.prev_progress < 0.25 and progress > 0.75:
			car.laps = maxi(0, car.laps - 1)
		elif car.lap_started_at < 0.0:
			car.lap_started_at = session_time
		car.total = float(car.laps) + progress
		if player != null and car == player:
			# 玩家的圈数与圈速以引擎 LapTimer 为准（它有切线/逆行判定）。
			car.laps = lap_count
			car.total = float(lap_count) + progress
			if last_lap > 0.0:
				car.last_lap = last_lap
			if best_lap > 0.0:
				car.best_lap = best_lap


func _rank_cars() -> void:
	var running: Array = cars.filter(func(c): return c.node != null and is_instance_valid(c.node))
	running.sort_custom(func(a, b): return a.total > b.total)
	for i in running.size():
		running[i].position = i + 1
	cars = running
	if player == null:
		return
	var speed := maxf(float(player.telemetry.get("speed_mps", 0.0)), 15.0)
	for i in cars.size():
		var car = cars[i]
		car.gap_ahead = NAN
		car.gap_behind = NAN
		car.gap_leader = NAN
		if i > 0:
			car.gap_ahead = (cars[i - 1].total - car.total) * track_length / speed
		if i + 1 < cars.size():
			car.gap_behind = (car.total - cars[i + 1].total) * track_length / speed
		if i > 0:
			car.gap_leader = (cars[0].total - car.total) * track_length / speed
		if car == player:
			car.gap_leader = 0.0 if i == 0 else car.gap_leader


# ---------------------------------------------------------------- 圈速 / 事件

func _detect_lap_and_events() -> void:
	if lap_count > _last_world_laps and last_lap > 0.0:
		var previous_best := best_lap
		# 结束圈的分段先把最佳分段刷新，再判是否最佳圈。
		if last_sector_times.size() > 0:
			_ensure_sector_arrays(last_sector_times.size())
			for i in last_sector_times.size():
				var t := float(last_sector_times[i])
				if t <= 0.0:
					continue
				if best_sectors[i] <= 0.0 or t < best_sectors[i]:
					best_sectors[i] = t
		lap_history.push_front({
			"n": lap_count,
			"time": last_lap,
			"valid": bool(world.call("last_lap_valid")) if world.has_method("last_lap_valid") else true,
		})
		if lap_history.size() > 10:
			lap_history.resize(10)
		timing_event = {
			"kind": "lap",
			"time": last_lap,
			"gap": (last_lap - previous_best) if previous_best > 0.0 else NAN,
			"best": previous_best <= 0.0 or last_lap <= previous_best,
		}
		prev_best_before_event = previous_best
		timing_event_until = session_time + 3.0
	_last_world_laps = lap_count
	_ensure_sector_arrays(sector_count)
	if current_sector != _prev_sector:
		_prev_sector = current_sector


func _ensure_sector_arrays(count: int) -> void:
	while best_sectors.size() < count:
		best_sectors.append(-1.0)


func optimal_lap() -> float:
	if sector_count <= 0 or best_sectors.size() < sector_count:
		return -1.0
	var total := 0.0
	for i in sector_count:
		if best_sectors[i] <= 0.0:
			return -1.0
		total += best_sectors[i]
	return total


func current_lap_number() -> int:
	if total_laps > 0:
		return mini(lap_count + 1, total_laps)
	return lap_count + 1


func is_final_lap() -> bool:
	return total_laps > 0 and current_lap_number() >= total_laps


# ---------------------------------------------------------------- 超车弹窗

func _update_overtake(delta: float) -> void:
	if not overtake.is_empty():
		overtake["timer"] = float(overtake["timer"]) - delta
		if float(overtake["timer"]) <= 0.0:
			overtake = {}
	if overtake.is_empty() and not overtake_queue.is_empty():
		overtake = overtake_queue.pop_front()
		overtake["timer"] = 4.0
		overtake["total"] = 4.0
	if player == null:
		return
	for car in cars:
		if car == player:
			continue
		var ahead: bool = car.total > player.total
		if car.was_ahead and not ahead and car.total < player.total:
			if session_time - car.last_overtake_time > 1.0:
				car.last_overtake_time = session_time
				overtake_queue.append({
					"brand": car.brand.to_upper(),
					"model": car.model,
					"texture": car.preview,
				})
		car.was_ahead = ahead


# ---------------------------------------------------------------- 工具

func _float_call(method: String, fallback: float) -> float:
	if world == null or not is_instance_valid(world) or not world.has_method(method):
		return fallback
	var value = world.call(method)
	return float(value) if value != null else fallback


func _load_preview(car_path: String) -> Texture2D:
	if car_path.is_empty():
		return null
	# 优先用这台车当前选的涂装（大厅/展厅里选的），没有就退回第一套有预览图的。
	var preferred := GameSettings.skin_for_car(car_path)
	if not preferred.is_empty():
		var texture := _load_skin_preview(car_path, preferred)
		if texture != null:
			return texture
	var skins := car_path.path_join("skins")
	var dir := DirAccess.open(skins)
	if dir == null:
		return null
	dir.list_dir_begin()
	var entry := dir.get_next()
	var found := ""
	while entry != "":
		if dir.current_is_dir() and not entry.begins_with("."):
			var candidate := skins.path_join(entry).path_join("preview.jpg")
			if FileAccess.file_exists(candidate):
				found = candidate
				break
		entry = dir.get_next()
	dir.list_dir_end()
	if found.is_empty():
		return null
	var image := Image.load_from_file(found)
	if image == null or image.is_empty():
		return null
	return ImageTexture.create_from_image(image)


## 某套涂装的预览图（`preview.jpg` / `preview.png` / `livery.png`）；没有返回 null。
func _load_skin_preview(car_path: String, skin_id: String) -> Texture2D:
	var skin_dir := car_path.path_join("skins").path_join(skin_id)
	for file in ["preview.jpg", "preview.jpeg", "preview.png", "livery.png"]:
		var path := skin_dir.path_join(file)
		if not FileAccess.file_exists(path):
			continue
		var image := Image.load_from_file(path)
		if image != null and not image.is_empty():
			return ImageTexture.create_from_image(image)
	return null


static func format_lap(seconds: float) -> String:
	if seconds <= 0.0 or not is_finite(seconds):
		return "-:--.---"
	var minutes := int(seconds / 60.0)
	var rest := seconds - minutes * 60.0
	return "%d:%06.3f" % [minutes, rest]


static func format_sector(seconds: float) -> String:
	if seconds <= 0.0 or not is_finite(seconds):
		return "-:--.---"
	var minutes := int(seconds / 60.0)
	var rest := seconds - minutes * 60.0
	return "%d:%06.3f" % [minutes, rest]


static func format_clock(seconds: float) -> String:
	var total := maxi(0, int(seconds))
	return "%02d:%02d:%02d" % [total / 3600, (total % 3600) / 60, total % 60]
