extends Node
## 周末链路冒烟：真赛道 + 真车 + HUD，验证「起周末 → 跳过一节 → 换节 → 摆格 → arm」。
##
## ```bash
## godot --headless --path . res://probes/weekend_probe.tscn
## ```
##
## 这里不跑完任何一节（练习赛 10 分钟，headless 等不起），走的是
## `skip_weekend_session()`——它和正常结算共用 `Runner::finish_view`，
## 所以状态机、发车格、进度字段都在真代码上验证。

const Drive := preload("res://game/drive.tscn")
const LOAD_TIMEOUT_MS := 180000

var _ok := true


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	if ModLibrary.tracks().is_empty() or ModLibrary.cars().is_empty():
		print("[weekend] SKIP: 没有可用车辆/赛道")
		get_tree().quit(0)
		return

	# 清单 id 可由命令行覆盖：`godot ... res://probes/weekend_probe.tscn -- f1-standard`
	var args := OS.get_cmdline_user_args()
	var plan_id := String(args[0]) if args.size() > 0 else "kart-club"
	GameSettings.set_value("ui", "hud_style", "telemetry")
	GameSettings.set_value("race", "opponents", 3)
	GameSettings.set_value("race", "weekend", plan_id)
	print("[weekend] plan=%s" % plan_id)

	var drive: Node = Drive.instantiate()
	add_child(drive)
	var started := Time.get_ticks_msec()
	while drive._loading.visible and Time.get_ticks_msec() - started < LOAD_TIMEOUT_MS:
		await get_tree().process_frame
	await get_tree().process_frame

	if drive._world == null or not drive._world.is_track_loaded():
		_fail("WorldBody 没有加载赛道")
		_finish()
		return

	# 倒计时期间赛会不该已经开跑（车还停在发车格上）。
	var world = drive._world
	var waited := Time.get_ticks_msec()
	while drive._hud != null and drive._hud.countdown_active() \
			and Time.get_ticks_msec() - waited < 8000:
		await get_tree().process_frame
	await get_tree().create_timer(0.6, true).timeout

	if not world.weekend_active():
		_fail("周末没有起来（weekend=%s）" % GameSettings.get_value("race", "weekend", ""))
		_finish()
		return

	var feed: Dictionary = world.race_info()
	var info: Dictionary = feed.get("weekend", {})
	_expect(String(info.get("plan", "")) == plan_id, "清单 id：%s" % [info])
	_expect(int(info.get("index", 0)) == 1, "第 1 节，实际 %s" % info.get("index"))
	_expect(int(info.get("total", 0)) >= 3, "至少 3 节，实际 %s" % info.get("total"))
	_expect(bool(feed.get("armed", false)), "第一节应该已经放行")
	_expect(bool(feed.get("active", false)), "race_info 应该是 active")
	# 起步字段：练习赛不跑编队圈，但 HUD 必须读得到这两个字段。
	_expect(feed.has("formation_lap") and feed.has("formation_total"),
			"race_info 缺少起步字段：%s" % [feed.keys()])
	_expect(int(feed.get("formation_total", -1)) == 0, "练习赛不该有编队圈")
	# 调校接口：从车模 setup.ini 读可调项（没有该文件的车返回空数组，不算错）。
	var items: Array = world.setup_items(0)
	_expect(items.size() >= 0, "setup_items 应返回数组")
	var digest := String(world.setup_digest(0))
	_expect(digest.length() == 16, "调校摘要应是 16 位十六进制：%s" % digest)
	_expect(not world.setup_locked(0), "刚起步不该锁定调校")
	if not items.is_empty():
		var first: Dictionary = items[0]
		var key := String(first.get("key", ""))
		var min_v := float(first.get("min", 0.0))
		var max_v := float(first.get("max", 1.0))
		var mid_v: float = (min_v + max_v) * 0.5
		var step_v := float(first.get("step", 0.0))
		var expected: float = min_v + round((mid_v - min_v) / maxf(step_v, 0.001)) * step_v
		_expect(world.set_setup(0, key, mid_v), "set_setup 应接受声明过的 key：%s" % key)
		var after: Dictionary = world.setup_for(0)
		_expect(after.has(key) and absf(float(after[key]) - expected) < 0.01,
				"set_setup 没写进去：期望 %.2f，实际 %s" % [expected, after])
		_expect(String(world.setup_digest(0)) != digest, "改调校后摘要应变化")
		_expect(not world.set_setup(0, "NO_SUCH_KEY", 1.0), "未声明的 key 应被拒绝")
	# 第一节是计时会话：必须带得上时长，否则永远不结束。
	_expect(float(feed.get("duration_s", 0.0)) > 0.0, "计时会话没带时长：%s" % feed.get("duration_s"))

	# 跳过练习 → ready，下一节是排位。
	if not world.skip_weekend_session():
		_fail("skip_weekend_session 失败")
	if _ok:
		await _step_advance(world, drive)
	else:
		_finish()


func _step_advance(world, drive) -> void:
	var info: Dictionary = world.weekend_info()
	_expect(bool(info.get("ready", false)), "跳过后应 ready")
	_expect(not String(info.get("next", "")).is_empty() or int(info.get("index", 0)) == int(info.get("total", 0)), "应给出下一节")
	_expect(not world.skip_weekend_session(), "重复结算应被拒绝")

	var before_index := int(info.get("index", 0))
	if not world.weekend_advance():
		_fail("weekend_advance 失败")
		_finish()
		return
	info = world.weekend_info()
	_expect(int(info.get("index", 0)) == before_index + 1, "节号应 +1，实际 %s" % info.get("index"))
	_expect(not String(info.get("session", "")).is_empty(), "下一节没有 id")

	# 新一节是未放行状态：倒计时没走完之前不该开始判罚。
	var feed: Dictionary = world.race_info()
	_expect(not bool(feed.get("armed", true)), "换节后应先待命")
	world.arm_race()
	_expect(bool(world.race_info().get("armed", false)), "arm 后应放行")

	# 摆格：倒序之后至少有一台车换了位置。
	var count: int = 1 + drive._opponents.size()
	var order := PackedInt32Array()
	for index in range(count - 1, -1, -1):
		order.append(index)
	var before := _positions(drive)
	if not world.arrange_grid(order):
		_fail("arrange_grid 失败")
	await get_tree().physics_frame
	await get_tree().process_frame
	var after := _positions(drive)
	var moved := false
	for index in mini(before.size(), after.size()):
		if before[index].distance_to(after[index]) > 1.0:
			moved = true
	_expect(moved, "倒序摆格没有把车挪走")

	# 重跑当前节：进度不变，赛会重开。
	if not world.restart_weekend_session():
		_fail("restart_weekend_session 失败")
	_expect(int(world.weekend_info().get("index", 0)) == 2, "重跑不该推进节号")

	# HUD 侧：weekend 字段能被读到，标题拼得出来。
	await get_tree().create_timer(0.3, true).timeout
	var state = drive._hud.state
	_expect(not state.weekend.is_empty(), "HUD 没读到 weekend 字段")
	var session_id := String(world.weekend_info().get("session", "")).to_upper()
	_expect(state.session_label().find(session_id) != -1, "HUD 标题：%s（期望 %s）" % [state.session_label(), session_id])

	# 一路跳完剩下的节：分段收窄、发车格、周末结束都要能走通。
	var steps := 0
	var segments_seen := 0
	while world.weekend_active() and steps < 20:
		var current: Dictionary = world.weekend_info()
		if int(current.get("segments", 1)) > 1:
			segments_seen = maxi(segments_seen, int(current.get("segment", 0)) + 1)
		if not world.skip_weekend_session():
			_fail("跳过失败：%s" % current)
			break
		steps += 1
		if not world.weekend_advance():
			break
		await get_tree().physics_frame
	_expect(not world.weekend_active(), "周末应该已经跑完")
	_expect(not world.race_active(), "跑完后赛会应该关掉")
	_expect(steps >= 1, "至少推进过一节")
	print("[weekend] steps=%d segments=%d" % [steps, segments_seen])

	_check_distribution(world)
	await _check_schedule(world)
	await _check_window(world)
	_finish()


## 自定义清单的分发链路：安装 → 摘要复核 → 导出 → 开局 → 文件导入 → 删除。
##
## 这条链路对应「玩家把自己的赛程发给别人」和「服务端下发赛程」两种用法，
## 走的是和 UI 完全一样的 native 接口。
func _check_distribution(world) -> void:
	var toml := """
schema = 1
id = "probe-cup"
revision = 1
name = "探针杯"
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 30

[[session]]
id = "r"
kind = "race"
laps = 2
grid = "q"
"""
	if not world.install_weekend_toml(toml, ""):
		_fail("安装自定义清单失败")
		return
	_expect(world.weekend_plans().has("probe-cup"), "装完应出现在清单列表")

	var stamp: Dictionary = world.weekend_stamp("probe-cup")
	var digest := String(stamp.get("digest", ""))
	_expect(digest.length() == 16, "摘要应是 16 位十六进制：%s" % digest)
	_expect(int(stamp.get("revision", 0)) == 1, "摘要里应带 revision")

	# 内容被改过但摘要还是旧的：必须拒绝，否则两边判罚对不上。
	_expect(not world.install_weekend_toml(toml.replace("laps = 2", "laps = 3"), digest), "摘要不符应拒绝")
	# 内置 id 不能被覆盖。
	_expect(not world.install_weekend_toml(toml.replace("probe-cup", "f1-standard"), ""), "内置 id 应拒绝")

	var exported: String = world.weekend_toml("probe-cup")
	_expect(exported.find("probe-cup") != -1, "导出内容不对")
	_expect(exported.find("laps = 2") != -1, "导出丢了字段")

	# 用自定义清单开局：第一节应该是 q。
	if not world.set_weekend("probe-cup"):
		_fail("选自定义清单失败")
		return
	if not world.start_weekend():
		_fail("起自定义周末失败")
		world.stop_race()
		return
	_expect(String(world.weekend_info().get("session", "")) == "q", "自定义周末第一节：%s" % world.weekend_info())
	_expect(int(world.weekend_info().get("total", 0)) == 2, "两节")
	world.stop_race()

	# 从文件导入：UI 的文件选择器就是给这个接口一个绝对路径。
	var temp := "user://probe-import.toml"
	var file := FileAccess.open(temp, FileAccess.WRITE)
	file.store_string(toml.replace("probe-cup", "probe-import"))
	file.close()
	_expect(world.import_weekend(temp), "从文件导入失败")
	_expect(world.weekend_plans().has("probe-import"), "文件导入没注册")
	_expect(world.delete_weekend("probe-import"), "删除自定义清单失败")
	_expect(not world.weekend_plans().has("probe-import"), "删完还在列表里")
	_expect(world.delete_weekend("probe-cup"), "删除自定义清单失败")
	_expect(not world.delete_weekend("f1-standard"), "内置清单不能删")
	DirAccess.remove_absolute(ProjectSettings.globalize_path(temp))


## 开赛时机：固定间隔要真的挡，预约时刻/服务端覆盖要能改写它。
func _check_schedule(world) -> void:
	var toml := """
schema = 1
id = "probe-schedule"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 30

[[session]]
id = "r"
kind = "race"
laps = 2
grid = "q"

[session.start]
after_s = 4
"""
	if not world.install_weekend_toml(toml, ""):
		_fail("安装含开赛时机的清单失败")
		return
	if not world.set_weekend("probe-schedule"):
		_fail("选含开赛时机的清单失败")
		return
	if not world.start_weekend():
		_fail("起含开赛时机的周末失败")
		world.stop_race()
		return
	# 第一节没写时间约束：立刻可开。
	_expect(world.weekend_opens_in() <= 0.0, "第一节不该被时间拦住：%s" % world.weekend_opens_in())

	if not world.skip_weekend_session():
		_fail("跳过第一节失败")
		world.stop_race()
		return
	var info: Dictionary = world.weekend_info()
	_expect(info.has("opens_at") and info.has("opens_in"), "info 应带开赛时机：%s" % [info])
	var left := float(info.get("opens_in", -1.0))
	_expect(left > 0.0 and left <= 4.0, "正赛还要等约 4 秒，实际 %s" % left)
	_expect(int(info.get("opens_at", 0)) > 0, "opens_at 应是绝对时刻：%s" % [info])
	_expect(float(info.get("window_left", 0.0)) < 0.0, "没写窗口时 window_left 应为 -1：%s" % [info])

	# 没到点不许推进，而且要停在原节上。
	_expect(not world.weekend_advance(), "没到点不该推进")
	_expect(String(world.weekend_info().get("session", "")) == "q", "没到点应该还停在排位")

	# 服务端权威覆盖到「已经过去」→ 立刻放行（联机时服务端就是这么统一全场的）。
	world.set_weekend_opens_at(1)
	_expect(world.weekend_opens_in() <= 0.0, "覆盖到过去后应该立刻可开")
	# 撤销覆盖 → 回到清单里的规则，闸门重新关上。
	world.set_weekend_opens_at(0)
	_expect(world.weekend_opens_in() > 0.0, "撤销覆盖后应该回到还没到点的状态：%s" % world.weekend_opens_in())

	# 时间真的会走：等过去之后闸门自己打开，不靠服务端覆盖。
	await get_tree().create_timer(4.2, true).timeout
	_expect(world.weekend_opens_in() <= 0.0, "4 秒后应该到点：%s" % world.weekend_opens_in())
	_expect(world.weekend_advance(), "到点应该能推进")
	_expect(String(world.weekend_info().get("session", "")) == "r", "应该进了正赛")
	world.stop_race()
	_expect(world.delete_weekend("probe-schedule"), "删除探针清单失败")

	# 预约绝对时刻：`at` 解析要落到 native 侧，`opens_in` 是个正数。
	var at_toml := toml.replace(
			"[session.start]\nafter_s = 4",
			"[session.start]\nat = \"2035-01-01T00:00:00Z\""
	).replace("probe-schedule", "probe-clock")
	if not world.install_weekend_toml(at_toml, ""):
		_fail("安装预约时刻清单失败")
		return
	if not world.set_weekend("probe-clock"):
		_fail("选预约时刻清单失败")
		return
	if not world.start_weekend():
		_fail("起预约周末失败")
		world.stop_race()
		return
	if not world.skip_weekend_session():
		_fail("跳过第一节失败")
		world.stop_race()
		return
	var opens_at := int(world.weekend_info().get("opens_at", 0))
	# 用 Godot 自己的 UTC 换算核对，免得探针里再手算一遍历法。
	var expected := int(Time.get_unix_time_from_datetime_string("2035-01-01T00:00:00"))
	_expect(opens_at == expected, "预约时刻解析成了 %s，应为 %s" % [opens_at, expected])
	_expect(world.weekend_opens_in() > 0.0, "2035 年还没到，应该还在等")
	_expect(not world.weekend_advance(), "没到预约时刻不该推进")
	world.stop_race()
	world.delete_weekend("probe-clock")


## 窗口上界：到点由赛会提前挥格旗，按当时名次结算。
func _check_window(world) -> void:
	var close_at := int(Time.get_unix_time_from_system()) + 10
	var toml := """
schema = 1
id = "probe-window"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 20

[[session]]
id = "r"
kind = "race"
laps = 99
grid = "q"
"""
	toml += "\n[session.window]\nclose = %d\n" % close_at
	if not world.install_weekend_toml(toml, ""):
		_fail("安装带窗口的清单失败")
		return
	if not world.set_weekend("probe-window"):
		_fail("选带窗口的清单失败")
		return
	if not world.start_weekend():
		_fail("起带窗口的周末失败")
		world.stop_race()
		return
	if not world.skip_weekend_session():
		_fail("跳过第一节失败")
		world.stop_race()
		return
	if not world.weekend_advance():
		_fail("推进到正赛失败")
		world.stop_race()
		return
	# 换节后的赛会默认「未放行」——不 arm 的话时钟不走，窗口永远等不到。
	world.arm_race()

	var info: Dictionary = world.weekend_info()
	_expect(int(info.get("closes_at", 0)) == close_at, "closes_at 应为 %d：%s" % [close_at, info])
	var left := float(info.get("window_left", -1.0))
	print("[weekend] window_left=%.1f closes_at=%d" % [left, close_at])
	_expect(left > 0.0 and left <= 10.0, "窗口还应剩几秒，实际 %s" % left)

	# 正赛 99 圈，5 秒内跑不完；如果没到点就结束，说明窗口没生效。
	await get_tree().create_timer(11.0, true).timeout
	var feed: Dictionary = world.race_info()
	_expect(bool(feed.get("checkered", false)), "窗口到点应挥格旗：%s" % feed)
	_expect(bool(feed.get("active", false)), "格旗后赛会还在（等结算）")

	# 格旗 → 5 秒结算 → 间场 5 秒 → 自动跑完（最后一节，推进后周末完成）。
	await get_tree().create_timer(12.0, true).timeout
	_expect(not world.weekend_active(), "窗口结束后周末应自动跑完")
	_expect(not world.race_active(), "跑完后赛会应该关掉")

	world.stop_race()
	_expect(world.delete_weekend("probe-window"), "删除窗口探针清单失败")


func _positions(drive) -> Array:
	var result: Array = [drive._car.global_position]
	for body in drive._opponents:
		result.append(body.global_position)
	return result


func _expect(condition: bool, message: String) -> void:
	if not condition:
		_fail(message)


func _finish() -> void:
	GameSettings.set_value("race", "weekend", "")
	print("[weekend] %s" % ("PASS" if _ok else "FAIL"))
	get_tree().quit(0 if _ok else 1)


func _fail(message: String) -> void:
	_ok = false
	push_error("[weekend] " + message)
