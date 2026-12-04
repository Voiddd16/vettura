extends RefCounted
## HUD 共用数据层：把 WorldBody / VehicleBody 的遥测整理成各风格模块要的东西。
##
## 名次不读引擎内部状态，而是把每辆车投影到 `fast_lane.ai` 上得到 `0..1` 的
## 进度，`圈数 + 进度` 就是排序键——单机 AI 对手和玩家用同一套规则。

const CarState := preload("res://game/hud/shared/car_state.gd")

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

## 本地赛会快照（`WorldBody.race_info()`），每 0.1 s 刷新一次。
var race: Dictionary = {}
## 周末进度（`race.weekend`）。空字典 = 单节模式。
var weekend: Dictionary = {}
## 本节距开赛还有多少秒；-1 = 没有时间约束（预约开赛/固定间隔都没写）。
var weekend_opens_in := -1.0
## 会话字段：赛制 id、阶段、时钟、限时剩余、是否已放行。
var session_kind := ""
var session_phase := ""
var session_elapsed := 0.0
var session_time_left := -1.0
var session_armed := false
## 起步阶段：0=待命，1..N=编队圈第几圈，-1=灯光等待，-2=已绿旗。
var formation_lap := 0
var formation_total := 0
var start_mode := ""
var _race_clock := 0.0
var prev_best_before_event := -1.0

var overtake: Dictionary = {}
var overtake_queue: Array = []

var ai_points := PackedVector3Array()
var ai_points_2d := PackedVector2Array()
var map_bounds := Rect2()

var _last_world_laps := 0
var _prev_sector := 0

# ---------------------------------------------------------------- 遥测 HUD 附加数据
#
# GT7 风格只用到圈速/名次/超车；数据密集的遥测风格还要实时 delta、分段差、
# 燃油每圈消耗、油门刹车历史与天气。全部在这里算一次，模块只读。

## 玩家当前输入（x = 油门, y = 刹车）与转向，由风格根节点每帧写入。
var drive_input := Vector2.ZERO
var drive_steer := 0.0

## 最近几秒的输入采样，`{t, throttle, brake, steer}`；t 是 `session_time`。
var input_history: Array = []
const INPUT_WINDOW_S := 6.0

## 本圈「进度 → 圈内时间」采样，以及最佳圈的同名表。实时 delta 靠两张表插值。
var lap_trace: Array = []
var best_trace: Array = []
## 与最佳圈同一点的差（秒，负 = 更快）；还没有参考圈时为 NAN。
var delta := NAN

## 完成一圈时的燃油消耗，kg；还没有完整一圈时为 -1。
var fuel_per_lap := -1.0
## 世界天气快照（WorldBody.get_weather()），低频刷新。
var weather: Dictionary = {}

## 当前要显示的一条比赛消息（低油量、胎耗、刹车温度…），空串表示不显示。
var message := ""
var message_tone := "info"
var message_until := 0.0

var _last_trace_progress := -1.0
var _last_trace_lap := -1
var _fuel_at_lap_start := -1.0
var _weather_clock := 0.0
var _message_priority := 0


func setup(world_node: Object, cars_meta: Array) -> void:
	world = world_node
	cars.clear()
	var code_counts: Dictionary = {}
	for meta in cars_meta:
		var car := CarState.new()
		car.index = cars.size()
		car.node = meta.get("node")
		car.name = String(meta.get("name", ""))
		car.brand = String(meta.get("brand", ""))
		car.model = String(meta.get("model", ""))
		car.car_path = String(meta.get("car_path", ""))
		car.is_player = bool(meta.get("is_player", false))
		car.preview = _load_preview(car.car_path)
		car.code = _driver_code(car, code_counts)
		cars.append(car)
		if car.is_player:
			player = car
	if player == null and not cars.is_empty():
		player = cars[0]
		player.is_player = true
	track_length = _float_call("ai_line_length", 0.0)
	ai_points = world.call("ai_line_points", 6) if world != null else PackedVector3Array()
	_build_map_bounds()


## 三字母代号：优先品牌，其次车型首词，最后编号；同款车追加序号。
func _driver_code(car, counts: Dictionary) -> String:
	var base: String = car.brand.strip_edges().to_upper()
	if base.length() < 2:
		base = car.model.strip_edges().to_upper()
	if base.length() < 2:
		base = "CAR"
	base = base.substr(0, 3)
	var seen := int(counts.get(base, 0)) + 1
	counts[base] = seen
	if seen > 1:
		return "%s%d" % [base.substr(0, 2), seen]
	return base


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
	_pull_race(delta)
	_pull_cars()
	_rank_cars()
	_detect_lap_and_events()
	_sample_input()
	_sample_lap_trace()
	_update_delta()
	_poll_weather(delta)
	_update_message()
	_update_overtake(delta)


# ---------------------------------------------------------------- 世界计时

func _pull_world_timing() -> void:
	lap_time = _float_call("lap_time_s", 0.0)
	last_lap = _float_call("last_lap_s", -1.0)
	best_lap = _float_call("best_lap_s", -1.0)
	# 发车格跨线得到的「3 秒圈」是计时器的起算点，不是真实圈速；HUD 不把它
	# 当最佳圈，也不让实时 delta 拿它当参考（LibreCorsa 的 lap 可信度检查）。
	var minimum := minimum_lap_time()
	if last_lap > 0.0 and last_lap < minimum:
		last_lap = -1.0
	if best_lap > 0.0 and best_lap < minimum:
		best_lap = -1.0
	lap_count = int(_float_call("laps", 0.0))
	sector_count = int(_float_call("sector_count", 0.0))
	current_sector = int(_float_call("current_sector", 0.0))
	sector_times = Array(world.call("sector_times_s"))
	last_sector_times = Array(world.call("last_sector_times_s"))
	session_started = lap_count > 0 or lap_time > 0.5


## 赛会信息低频刷新：旗帜/判罚/名次不需要每帧整份 Dictionary。
func _pull_race(delta: float) -> void:
	_race_clock -= delta
	if _race_clock > 0.0:
		return
	_race_clock = 0.1
	if world != null and world.has_method("race_info"):
		var snapshot: Variant = world.call("race_info")
		if snapshot is Dictionary:
			race = snapshot
	if not race.is_empty():
		var laps := int(race.get("total_laps", 0))
		if laps > 0:
			total_laps = laps
		session_kind = String(race.get("session", ""))
		session_phase = String(race.get("phase", ""))
		session_elapsed = float(race.get("elapsed_s", 0.0))
		session_time_left = float(race.get("time_left_s", -1.0))
		session_armed = bool(race.get("armed", true))
		formation_lap = int(race.get("formation_lap", 0))
		formation_total = int(race.get("formation_total", 0))
		start_mode = String(race.get("start_mode", ""))
		var progress: Variant = race.get("weekend", {})
		weekend = progress if progress is Dictionary else {}
		weekend_opens_in = float(weekend.get("opens_in", -1.0)) if not weekend.is_empty() else -1.0


## 顶部标题用的一句话：周末时是「WEEKEND 3/5 race」。
func session_label() -> String:
	if weekend.is_empty() or not bool(weekend.get("active", false)):
		return session_kind.to_upper()
	var name := String(weekend.get("session", "")).to_upper()
	var index := int(weekend.get("index", 1))
	var total := int(weekend.get("total", 1))
	var segment := int(weekend.get("segment", 0)) + 1
	var segments := int(weekend.get("segments", 1))
	var label := "%s %d/%d" % [name, index, total]
	if segments > 1:
		label = "%s %d/%d  S%d/%d" % [name, index, total, segment, segments]
	# 预约开赛/固定间隔还没到点：标题后面挂倒计时，省得玩家以为卡住了。
	if weekend_opens_in > 0.0:
		label += "  ·  " + format_clock(weekend_opens_in)
	return label


## 编队圈/灯光等待的提示文本；已经绿旗或未放行时返回空串。
func formation_text() -> String:
	if formation_total <= 0:
		return ""
	if formation_lap >= 1 and formation_lap <= formation_total:
		return I18n.t("编队圈 {n}/{total}", [formation_lap, formation_total])
	if formation_lap == -1:
		return I18n.t("等待绿灯")
	return ""

## 计时会话的倒计时文本（`-12:30`）；圈赛返回空串。
func session_countdown() -> String:
	if session_time_left < 0.0:
		return ""
	return "-" + format_clock(session_time_left)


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
			# 发车格在线后：第一次跨线只是「进入计时圈」，不是完成一圈。
			var elapsed: float = session_time - float(car.lap_started_at)
			var minimum := maxf(10.0, float(car.best_lap) * 0.5)
			if car.lap_started_at >= 0.0 and elapsed > minimum:
				car.laps += 1
				car.last_lap = elapsed
				if car.best_lap <= 0.0 or car.last_lap < car.best_lap:
					car.best_lap = car.last_lap
			car.lap_started_at = session_time
		elif car.prev_progress < 0.25 and progress > 0.75:
			car.laps = maxi(0, car.laps - 1)
		elif car.lap_started_at < 0.0:
			car.lap_started_at = session_time
		car.total = float(car.laps) + progress
		if player != null and car == player:
			# 名次用和 AI 同一套「进度回绕」圈数：引擎的 lap_count 在发车格跨线
			# 时就 +1，直接拿来排序会让玩家凭空多一圈。圈速仍以引擎为准。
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
		# 发车格跨线 / 重置后的第一次「圈」只有几秒：不当最佳圈，也不污染分段。
		var plausible := last_lap >= minimum_lap_time()
		# 结束圈的分段先把最佳分段刷新，再判是否最佳圈。
		if plausible and last_sector_times.size() > 0:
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
		var valid := bool(world.call("last_lap_valid")) if world.has_method("last_lap_valid") else true
		timing_event = {
			"kind": "lap",
			"time": last_lap,
			"gap": (last_lap - previous_best) if previous_best > 0.0 else NAN,
			"best": plausible and (previous_best <= 0.0 or last_lap <= previous_best),
			"valid": valid and plausible,
			"sectors": last_sector_times.duplicate() if plausible else [],
		}
		prev_best_before_event = previous_best
		timing_event_until = session_time + 5.0
		_track_fuel()
		# 最佳圈换了参考：这张表就是下一圈的实时 delta 基准。
		if timing_event["best"] and lap_trace.size() > 8:
			best_trace = lap_trace.duplicate()
	_last_world_laps = lap_count
	_ensure_sector_arrays(sector_count)
	if current_sector != _prev_sector:
		_prev_sector = current_sector


# ---------------------------------------------------------------- 实时 delta / 分段

## 记录玩家的「进度 → 圈内时间」轨迹。跨线时由 `_detect_lap_and_events` 先
## 决定是否替换参考，再由这里清空本圈。
func _sample_lap_trace() -> void:
	if player == null or lap_time <= 0.0:
		return
	var progress := clampf(player.progress, 0.0, 1.0)
	if lap_count != _last_trace_lap:
		_last_trace_lap = lap_count
		lap_trace.clear()
		_last_trace_progress = -1.0
	if progress < 0.0:
		return
	# 起点附近的回绕或倒车：本圈轨迹不再单调，重新开始。
	if _last_trace_progress >= 0.0 and progress < _last_trace_progress - 0.5:
		lap_trace.clear()
		_last_trace_progress = -1.0
	if lap_trace.is_empty() or progress - _last_trace_progress >= 0.0004:
		lap_trace.append({"p": progress, "t": lap_time})
		_last_trace_progress = progress


## 与最佳圈同一点的差；参考圈在 0.5 s 内插值。
func _update_delta() -> void:
	delta = NAN
	if best_trace.size() < 2 or player == null or lap_time <= 1.0:
		return
	var progress := clampf(player.progress, 0.0, 1.0)
	var reference := trace_time_at(best_trace, progress)
	if not is_finite(reference):
		return
	delta = lap_time - reference


## 一张轨迹表在进度 `p` 处的圈内时间；超出两端时夹到端点。
static func trace_time_at(trace: Array, p: float) -> float:
	if trace.is_empty():
		return NAN
	var low := 0
	var high := trace.size() - 1
	if p <= float(trace[low]["p"]):
		return float(trace[low]["t"])
	if p >= float(trace[high]["p"]):
		return float(trace[high]["t"])
	while low + 1 < high:
		var mid := (low + high) / 2
		if float(trace[mid]["p"]) <= p:
			low = mid
		else:
			high = mid
	var a: Dictionary = trace[low]
	var b: Dictionary = trace[high]
	var span := float(b["p"]) - float(a["p"])
	if span <= 1.0e-9:
		return float(a["t"])
	var t := (p - float(a["p"])) / span
	return lerpf(float(a["t"]), float(b["t"]), clampf(t, 0.0, 1.0))


## 第 `index` 段已完成分段的差值（秒）；没有参考或还没跑完时为 NAN。
func sector_delta(index: int) -> float:
	if index < 0 or index >= sector_times.size() or index >= best_sectors.size():
		return NAN
	var current := float(sector_times[index])
	var best := float(best_sectors[index])
	if current <= 0.0 or best <= 0.0:
		return NAN
	return current - best


## 按实时 delta 预测的圈速；没有最佳圈或 delta 时返回 -1。
func predicted_lap() -> float:
	if best_lap <= 0.0 or not is_finite(delta):
		return -1.0
	return maxf(0.0, best_lap + delta)


# ---------------------------------------------------------------- 输入 / 燃油 / 天气

func _sample_input() -> void:
	input_history.append({
		"t": session_time,
		"throttle": clampf(drive_input.x, 0.0, 1.0),
		"brake": clampf(drive_input.y, 0.0, 1.0),
		"steer": clampf(drive_steer, -1.0, 1.0),
	})
	while input_history.size() > 2 \
			and session_time - float(input_history[0]["t"]) > INPUT_WINDOW_S:
		input_history.pop_front()


func _track_fuel() -> void:
	if player == null:
		return
	var fuel := float(player.telemetry.get("fuel_kg", 0.0))
	if _fuel_at_lap_start >= 0.0 and fuel > 0.0 and fuel < _fuel_at_lap_start:
		fuel_per_lap = _fuel_at_lap_start - fuel
	_fuel_at_lap_start = fuel


func _poll_weather(delta: float) -> void:
	_weather_clock -= delta
	if _weather_clock > 0.0:
		return
	_weather_clock = 0.5
	if world != null and world.has_method("get_weather"):
		var snapshot: Variant = world.call("get_weather")
		if snapshot is Dictionary:
			weather = snapshot


## 低油量 / 胎耗 / 刹车温度：优先级高的一直显示到条件消失。
func _update_message() -> void:
	if player == null:
		return
	var text := ""
	var tone := "info"
	var priority := 0
	var fuel_kg := float(player.telemetry.get("fuel_kg", 0.0))
	if fuel_per_lap > 0.01 and fuel_kg > 0.0:
		var laps_left := fuel_kg / fuel_per_lap
		if laps_left < 2.5:
			text = "LOW FUEL  %.1f LAPS" % laps_left
			tone = "warn"
			priority = 3
	var wear: Array = player.telemetry.get("tyre_wear", [])
	var worst_wear := 0.0
	for value in wear:
		worst_wear = maxf(worst_wear, float(value))
	if worst_wear > 0.75:
		text = "TYRE WEAR  %d%%" % int(round(worst_wear * 100.0))
		tone = "warn"
		priority = maxi(priority, 2)
	var brakes: Array = player.telemetry.get("brake_temp", [])
	var hottest := 0.0
	for value in brakes:
		hottest = maxf(hottest, float(value))
	if hottest > 950.0:
		text = "BRAKE TEMP  %d C" % int(round(hottest))
		tone = "warn"
		priority = maxi(priority, 1)
	if priority == 0:
		# 条件消失后不要立刻抹掉正在播放的提示：留到到期。
		if session_time >= message_until:
			message = ""
			_message_priority = 0
		return
	if priority >= _message_priority or session_time >= message_until:
		message = text
		message_tone = tone
		_message_priority = priority
		message_until = session_time + 1.5


## 一圈至少要多长：按赛道长度估 120 m/s 的均速，夹在 10..60 s。
## 发车格在线后立刻跨线得到的 3 秒「圈」会被它挡掉。
func minimum_lap_time() -> float:
	if track_length > 100.0:
		return clampf(track_length / 120.0, 10.0, 60.0)
	return 10.0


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
	if session_time < 2.5:
		# 发车格上的名次会因生成顺序抖一下，那不是超车。
		return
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
		if ahead and not car.was_ahead:
			car.ahead_since = session_time
		if car.was_ahead and not ahead and car.total < player.total:
			# 只认「稳定领先过 1.5 秒」的车：发车格上的生成顺序抖动不算超车。
			if session_time - car.ahead_since > 1.5 \
					and session_time - car.last_overtake_time > 1.0:
				car.last_overtake_time = session_time
				overtake_queue.append({
					"brand": car.brand.to_upper(),
					"model": car.model,
					"texture": car.preview,
					"position": player.position,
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
