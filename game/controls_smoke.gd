extends Node
## 控制接口冒烟：`ControlHub`（GDScript ↔ `vettura-controls` 的桥）的契约。
##
## ```bash
## godot --headless --path . res://game/controls_smoke.tscn
## ```
##
## 为什么不只测 Rust：这一层真正的风险在**字典键名**。`step()` 返回的键名与
## `apply_frame()` 读取的键名一旦对不上，Rust 侧单测全绿、游戏里却"车不动"，
## 而且没有任何报错。所以这里用真实的 `ControlHub` 走一遍：
## 建 → 装 profile → 塞采样 → 取帧 → 合成反馈。

const PROFILE := """
[[profile]]
id = "smoke-wheel"
steering_lock_deg = 540.0

[profile.device]
name_contains = "smoke"

[profile.axes.steering]
axis = 0

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.upper]
"""

## 合法 profile（上面那份故意留个尾巴，见第二个用例）。
const VALID_PROFILE := """
[[profile]]
id = "smoke-wheel"

[profile.device]
name_contains = "smoke"

[profile.axes.steering]
axis = 0

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.buttons]
shift_up = 0
"""

var _ok := true


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	if not ClassDB.class_exists("ControlHub"):
		push_error("[controls-smoke] 没有 ControlHub：ext/controls 未编译")
		get_tree().quit(1)
		return

	_check_input_hub_profiles()
	_check_profile_errors()
	_check_frame_contract()
	_check_shift_edge()
	_check_feedback_budget()

	if _ok:
		print("[controls-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[controls-smoke] FAIL")
		get_tree().quit(1)


## `InputHub` 的内置 profile 是否真的随包到了。
##
## 这一条专门盯「编辑器里一切正常、发行包里车完全不动」：`.toml` 不是 Godot 资源，
## `export_filter="all_resources"` 不带走它，preset 的 `include_filter` 漏写时
## 目录在 PCK 里根本不存在。后果不是报错，而是两台虚拟设备拿到空 profile、
## 所有轴恒为 0 —— 菜单里手柄还能导航（引擎自带 ui_* 映射），进比赛却毫无反应。
## 所以导出的 `.app` 也值得跑一遍这个场景：
##   Vettura.app/Contents/MacOS/Vettura --headless res://game/controls_smoke.tscn
func _check_input_hub_profiles() -> void:
	_expect(int(InputHub.builtin_profile_count) >= 2,
			"InputHub 内置 profile 应有 2 份（actions + phone），实际 %d" % int(InputHub.builtin_profile_count))
	_expect(not bool(InputHub.fallback_active),
			"InputHub 退到了兜底 profile：res://game/controls/profiles/*.toml 没读到"
			+ "（发行包里通常是 export_presets 的 include_filter 漏了 *.toml）")


func _check_profile_errors() -> void:
	var hub := ControlHub.new()
	# 语法坏掉的 TOML：必须返回 0 且给出可读原因，而不是静默吞掉。
	var loaded := int(hub.load_profiles(PROFILE, ControlHub.ORIGIN_BUILTIN))
	_expect(loaded == 0, "坏 profile 不应被接受")
	_expect(not String(hub.last_error()).is_empty(), "坏 profile 必须给出原因")


func _check_frame_contract() -> void:
	var hub := ControlHub.new()
	_expect(int(hub.load_profiles(VALID_PROFILE, ControlHub.ORIGIN_BUILTIN)) == 1, "profile 应载入 1 份")

	var origin := int(hub.attach_device(7, "", "smoke", -1, -1))
	_expect(origin == ControlHub.ORIGIN_BUILTIN, "设备应命中内置 profile（实际 %d）" % origin)

	_expect(hub.push_sample(7, PackedFloat32Array([0.5, 0.75]), 0, 0), "已知设备 push 应成功")
	_expect(not hub.push_sample(8, PackedFloat32Array([0.0]), 0, 0), "未知设备 push 应返回 false")

	var frame: Dictionary = hub.step(1.0 / 60.0)
	# 键名就是契约：这些键少了任何一个，`VehicleBody.apply_frame` 都会静默读成 0。
	for key in ["throttle", "brake", "clutch", "steering", "handbrake", "drs", "abs",
			"tc", "shift", "gear", "look_x", "look_y", "tick", "source"]:
		_expect(frame.has(key), "帧里缺字段 `%s`" % key)

	_near(float(frame.get("steering", 0.0)), 0.5, "转向直通")
	_near(float(frame.get("throttle", 0.0)), 0.75, "油门直通")
	_expect(int(hub.primary_device()) == 7, "主控制器应是 id 7")

	var shaped := hub.shaped(7)
	_expect(shaped.size() == 6, "shaped() 应返回 6 个通道（实际 %d）" % shaped.size())

	var info: Dictionary = hub.device_info(7)
	_expect(String(info.get("name", "")) == "smoke", "device_info 名称不符")


func _check_shift_edge() -> void:
	var hub := ControlHub.new()
	hub.load_profiles(VALID_PROFILE, ControlHub.ORIGIN_BUILTIN)
	hub.attach_device(1, "", "smoke", -1, -1)

	# 按住不放 → 第一帧是边沿，之后不该重复触发（否则会连升两挡）。
	hub.push_sample(1, PackedFloat32Array([0.0, 0.5]), 1, 0)
	var first := int(hub.step(0.016).get("shift", 0))
	_expect(first == 1, "首次按下应产生升挡边沿（实际 %d）" % first)
	var second := int(hub.step(0.016).get("shift", 0))
	_expect(second == 0, "按住不放不能连续升挡（实际 %d）" % second)

	# 松开再按 → 新的边沿。
	hub.push_sample(1, PackedFloat32Array([0.0, 0.5]), 0, 2)
	hub.step(0.016)
	hub.push_sample(1, PackedFloat32Array([0.0, 0.5]), 1, 3)
	_expect(int(hub.step(0.016).get("shift", 0)) == 1, "松开再按应有新边沿")


func _check_feedback_budget() -> void:
	var hub := ControlHub.new()
	hub.set_budget(0.5, 1.0)
	var lanes := PackedFloat32Array([1.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0])

	# FFB 已经吃满预算时，七轨触觉不能再往上加。
	var full: Dictionary = hub.compose_feedback(0.5, lanes, 0.0, 0.0, false)
	_expect(absf(float(full.get("torque", 0.0))) <= 0.5 + 1.0e-6,
			"扭矩越界：%f > 0.5" % float(full.get("torque", 0.0)))

	# deadman 必须归零（直驱轮不回中会伤人）。
	var dead: Dictionary = hub.compose_feedback(0.5, lanes, 0.5, 0.5, true)
	_near(float(dead.get("torque", 1.0)), 0.0, "deadman 扭矩归零")
	_near(float(dead.get("rumble_low", 1.0)), 0.0, "deadman 时不应有震动")

	# 正常帧：扭矩与双马达都在合法范围。
	var live: Dictionary = hub.compose_feedback(0.1, lanes, 0.3, 0.6, false)
	var torque := float(live.get("torque", 0.0))
	_expect(absf(torque) <= 0.5 + 1.0e-6, "正常帧扭矩越界：%f" % torque)
	var low := float(live.get("rumble_low", -1.0))
	var high := float(live.get("rumble_high", -1.0))
	_expect(low >= 0.0 and low <= 1.0, "低频马达越界：%f" % low)
	_expect(high >= 0.0 and high <= 1.0, "高频马达越界：%f" % high)


func _near(actual: float, expected: float, label: String) -> void:
	if absf(actual - expected) > 1.0e-4:
		_fail("%s：期望 %.4f，实际 %.4f" % [label, expected, actual])


func _expect(condition: bool, label: String) -> void:
	if not condition:
		_fail(label)


func _fail(message: String) -> void:
	push_error("[controls-smoke] " + message)
	_ok = false
