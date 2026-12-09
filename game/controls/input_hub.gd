extends Node
## 统一输入 / 反馈入口（autoload `InputHub`）。
##
## **场景只读这里，不直接读 `Input`。** 语义在 Rust（`vettura-controls`）：
## 轴整形、多设备合并、换挡边沿去重、扭矩预算都在那边，GDScript 只做两件事——
## 把设备原始值塞进 `ControlHub`，把算好的反馈交给硬件。
##
## 设备划分（按"一只手能同时操作的一组控制器"切，不是按物理设备切）：
##
## - `actions`：键盘 + 手柄，统一走 InputMap 动作（引擎已经帮我们合并了）；
## - `phone`：触屏踏板 + 转向滑杆 + 体感倾斜。**必须合成一个设备**：
##   手机玩家是一手油门、一手转向同时操作的，拆成两个设备会被
##   "主控制器独占"规则互相打架（按住油门再动滑杆，油门就被判成 0 了）。
##
## 倾斜与滑杆的相加发生在**设备适配层**（这里），不是合并层：这是同一只手、
## 同一台设备内部的叠加，与"两个控制器抢转向"是两回事。
##
## 扩展没编译时（`ControlHub` 类不存在）`available` 为 false，所有轴保持 0，
## 场景照常启动——与 `drive.gd` 对 `WorldBody` 的处理一致。

## 内置 profile 目录（随包分发的设备映射）。
const PROFILE_DIR := "res://game/controls/profiles"
const ORIGIN_BUILTIN := 1
const ORIGIN_USER := 2

## 虚拟设备的语义 id。真实手柄暂不作为独立设备接入（内置 profile 还没到设备级），
## 它的轴已经通过 InputMap 进了 `actions`。
const DEVICE_ACTIONS := 0
const DEVICE_PHONE := 1

## 内置 profile 一个都没读到时用的兜底（见 `FALLBACK_PROFILES`）。
## 轴布局必须与 `_read_actions()` / `_read_phone()` 的写入顺序严格一致，
## 所以它和 `profiles/*.toml` 是同一份契约的两处表达——**改一处必须同步另一处**，
## `game/controls_smoke.gd` 会核对两边都还在。
const FALLBACK_PROFILES := """
[[profile]]
id = "virtual-actions"

[profile.device]
name_contains = "actions"

[profile.axes.steering]
axis = 0

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.axes.brake]
axis = 2
min = 0.0
center = 0.0
max = 1.0

[profile.axes.clutch]
axis = 3
min = 0.0
center = 0.0
max = 1.0

[profile.axes.look_x]
axis = 4

[profile.axes.look_y]
axis = 5

[[profile]]
id = "virtual-phone"

[profile.device]
name_contains = "phone"

[profile.axes.steering]
axis = 0

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.axes.brake]
axis = 2
min = 0.0
center = 0.0
max = 1.0
"""

## `ControlHub.step()` 返回的换挡编码（与 `ext/controls/src/hub.rs` 一致）。
const SHIFT_NONE := 0
const SHIFT_UP := 1
const SHIFT_DOWN := 2
const SHIFT_GEAR := 3

signal frame_ready(frame: Dictionary)
## 主控制器变了（`-1` = 没有）。设置页/调试可以据此更新"正在使用的设备"。
signal primary_changed(device: int)

## 扩展是否可用。
var available := false
## 本帧的完整语义帧（调试/HUD 用）。
var frame: Dictionary = {}
## 从 `res://game/controls/profiles/` 载入的 profile 份数（正常应为 2：actions + phone）。
var builtin_profile_count := 0
## 是否退到了 `FALLBACK_PROFILES`。为 true 说明 profile 文件没读到——包缺了
## `.toml`（最常见的成因），或者目录/文件被改坏。`controls_smoke` 会因此报红。
var fallback_active := false

var throttle := 0.0
var brake := 0.0
var clutch := 0.0
## 转向，`-1..=1`，**正值 = 左**。
var steer := 0.0
## 自由视角（摇杆），`-1..=1`。体感视角的增量在 `look_delta`。
var look := Vector2.ZERO
## 体感视角本帧的角度增量（沿用 `GameInput` 的实现，统一从这里读）。
var look_delta := Vector2.ZERO
## 换挡意图：0 无 / 1 升 / 2 降 / 3 指定挡位（见 `gear`）。
var shift := SHIFT_NONE
## `shift == SHIFT_GEAR` 时的目标挡位。
var gear := 0

var _hub: RefCounted
var _tick := 0
var _primary := -1
var _warned := false

## 触屏原始值（由驾驶页的控件写入；`x` 转向 / `y` 油门 / `z` 刹车）。
var _touch := Vector3.ZERO

## 连续反馈请求（驾驶页每帧写，见 `set_feedback()`）。
var _fb_torque := 0.0
var _fb_lanes: PackedFloat32Array = PackedFloat32Array()
var _fb_deadman := false

## 一次性震动脉冲（落地/碰撞这种事件）。
var _pulse_s := 0.0
var _pulse_total := 0.0
var _pulse_low := 0.0
var _pulse_high := 0.0

## 上一次下发的马达强度，避免每帧重复调引擎 API。
var _applied := Vector2(-1.0, -1.0)

var _actions_axes := PackedFloat32Array([0.0, 0.0, 0.0, 0.0, 0.0, 0.0])
var _phone_axes := PackedFloat32Array([0.0, 0.0, 0.0])


func _ready() -> void:
	# 场景暂停（设置弹窗）时仍要产帧：否则关闭弹窗后第一帧拿到的是旧值。
	process_mode = Node.PROCESS_MODE_ALWAYS
	if not ClassDB.class_exists("ControlHub"):
		_warn_once("未找到 ControlHub（ext/controls 未编译）：输入将不可用。"
				+ " 先跑 python3 scripts/build/build.py host")
		return
	_hub = ClassDB.instantiate("ControlHub")
	if _hub == null:
		_warn_once("ControlHub 实例化失败：输入将不可用。")
		return
	_load_builtin_profiles()
	_hub.attach_device(DEVICE_ACTIONS, "", "actions", -1, -1)
	_hub.attach_device(DEVICE_PHONE, "", "phone", -1, -1)
	available = true


func _physics_process(delta: float) -> void:
	look_delta = GameInput.gyro_look_delta
	if not available:
		return

	_read_actions()
	_read_phone()
	_hub.push_sample(DEVICE_ACTIONS, _actions_axes, 0, _tick)
	_hub.push_sample(DEVICE_PHONE, _phone_axes, 0, _tick)
	_tick += 1

	frame = _hub.step(delta)
	throttle = float(frame.get("throttle", 0.0))
	brake = float(frame.get("brake", 0.0))
	clutch = float(frame.get("clutch", 0.0))
	steer = float(frame.get("steering", 0.0))
	look = Vector2(float(frame.get("look_x", 0.0)), float(frame.get("look_y", 0.0)))
	shift = int(frame.get("shift", SHIFT_NONE))
	gear = int(frame.get("gear", 0))

	var primary := int(_hub.primary_device())
	if primary != _primary:
		_primary = primary
		primary_changed.emit(primary)

	frame_ready.emit(frame)
	_apply_feedback(delta)


## 当前主控制器的语义 id（`-1` = 没有）。
func primary_device() -> int:
	return _primary


## 直接交给车辆的一整帧（`VehicleBody.apply_frame` 的入参）。
##
## 驾驶辅助（ABS/TC）是**玩家偏好**而不是设备输入，所以在这里覆盖一帧副本，
## 不污染 `frame` 本身（HUD 与"设备医生"看到的是同一份原始语义）。
func vehicle_frame(abs_on: bool, tc_on: bool) -> Dictionary:
	var out := frame.duplicate()
	out["abs"] = abs_on
	out["tc"] = tc_on
	return out


## 全中性的一帧（暂停/弹窗/倒计时期间用），同样带上驾驶辅助偏好。
func neutral_frame(abs_on: bool, tc_on: bool) -> Dictionary:
	return {
		"throttle": 0.0,
		"brake": 0.0,
		"clutch": 0.0,
		"steering": 0.0,
		"handbrake": false,
		"drs": false,
		"abs": abs_on,
		"tc": tc_on,
		"shift": SHIFT_NONE,
		"gear": 0,
	}


## 某个设备整形后的通道值（顺序：steering/throttle/brake/clutch/look_x/look_y）。
## "设备医生"页用：与 `raw` 并排就能看出死区/曲线把值吃在哪一步。
func shaped(device: int) -> PackedFloat32Array:
	if not available:
		return PackedFloat32Array()
	return _hub.shaped(device)


# ---------------------------------------------------------------- 触屏

## 驾驶页的转向滑杆写入（`-1..1`）。
func set_touch_steer(value: float) -> void:
	_touch.x = clampf(value, -1.0, 1.0)


## 触屏油门按钮写入（`0..1`）。
func set_touch_throttle(value: float) -> void:
	_touch.y = clampf(value, 0.0, 1.0)


## 触屏刹车按钮写入（`0..1`）。
func set_touch_brake(value: float) -> void:
	_touch.z = clampf(value, 0.0, 1.0)


## 清空触屏输入（松手、打开设置、重开一局）。
func clear_touch() -> void:
	_touch = Vector3.ZERO


# ---------------------------------------------------------------- 反馈（输出）

## 驾驶页每帧写入连续反馈请求。`lanes` 是七轨触觉（顺序见
## `vettura_controls::TactileChannels::NAMES`：slip/gear/impact/limiter/kerb/
## engine/texture）；传空数组表示只有扭矩。
func set_feedback(rack_torque: float, lanes: PackedFloat32Array, deadman := false) -> void:
	_fb_torque = rack_torque
	if lanes != _fb_lanes:
		_fb_lanes = lanes
	_fb_deadman = deadman


## 一次性震动脉冲（落地、碰撞、换挡冲击这类离散事件）。
##
## 它和连续反馈走同一条出口，所以"玩家调小了震动"能一次性生效，不会出现
## 「连续反馈跟着设置走、事件脉冲却不听」的分裂。
func vibrate(duration_s := 0.18, weak := 0.35, strong := 0.55) -> void:
	if not bool(GameSettings.get_value("input", "vibration", true)):
		return
	_pulse_s = maxf(duration_s, 0.0)
	_pulse_total = maxf(duration_s, 0.001)
	_pulse_low = clampf(strong, 0.0, 1.0)
	_pulse_high = clampf(weak, 0.0, 1.0)


# ---------------------------------------------------------------- 内部

func _read_actions() -> void:
	# 语义层约定 `steering` **正值 = 左**（controls/README、`physics::Controls`、
	# Jolt 那边 `right: -input.steering`，三处一致）。而 `get_axis(负, 正)` 算的是
	# "正动作强度 − 负动作强度"，所以**负动作必须传「右」**：按下左键才得到 +1。
	# 反过来写（left, right）就是玩家看到的"左右反了"。
	_actions_axes[0] = Input.get_axis("game_steer_right", "game_steer_left")
	_actions_axes[1] = Input.get_action_strength("game_throttle")
	_actions_axes[2] = Input.get_action_strength("game_brake")
	_actions_axes[3] = 0.0
	# 右摇杆看车：单独一个动作还没建，先取第一台手柄的右侧轴。
	_actions_axes[4] = 0.0
	_actions_axes[5] = 0.0
	# 先归零再采样：手柄热拔时这里是最后一帧的值，留着会让镜头自己一直转。
	_actions_axes[4] = 0.0
	_actions_axes[5] = 0.0
	var pads := Input.get_connected_joypads()
	if not pads.is_empty():
		_actions_axes[4] = Input.get_joy_axis(pads[0], JOY_AXIS_RIGHT_X)
		_actions_axes[5] = Input.get_joy_axis(pads[0], JOY_AXIS_RIGHT_Y)


func _read_phone() -> void:
	# 触屏滑杆（HSlider 右端 = +1）与体感倾斜（`GameInput.tilt` 正值 = 右倾）
	# 都是"右为正"，进语义层前统一取反，和 `actions` 一样保持**正值 = 左**。
	# 三个来源符号不一致，是"键盘反了、触屏却对"这类 bug 的来源。
	_phone_axes[0] = clampf(-(_touch.x + GameInput.tilt), -1.0, 1.0)
	_phone_axes[1] = _touch.y
	_phone_axes[2] = _touch.z


## 转向此刻是不是**模拟量**来源（摇杆 / 滑杆 / 体感）。
##
## `drive.gd` 只给数字输入（键盘、十字键）加斜坡：模拟量本身已经是连续的，
## 再套一层低通就成了玩家嘴里的"转向有延迟"。
func steer_is_analog() -> bool:
	if _primary == DEVICE_PHONE:
		return true
	var device := GameInput.active_device()
	return device == "gamepad" or device == "touch"


func _apply_feedback(delta: float) -> void:
	var low := 0.0
	var high := 0.0
	if _pulse_s > 0.0:
		_pulse_s = maxf(_pulse_s - delta, 0.0)
		# 脉冲按剩余比例衰减，避免"啪"一下之后突然断电的割裂感。
		var envelope := _pulse_s / _pulse_total
		low = _pulse_low * envelope
		high = _pulse_high * envelope

	var command: Dictionary = _hub.compose_feedback(
			_fb_torque, _fb_lanes, low, high, _fb_deadman)
	_push_rumble(
			float(command.get("rumble_low", 0.0)),
			float(command.get("rumble_high", 0.0)))


func _push_rumble(low: float, high: float) -> void:
	var next := Vector2(clampf(low, 0.0, 1.0), clampf(high, 0.0, 1.0))
	# 小于 2% 的变化不值得再调一次引擎 API（每物理帧都调会跟驱动打架）。
	if (_applied - next).length() < 0.02:
		return
	_applied = next
	for device in Input.get_connected_joypads():
		Input.start_joy_vibration(device, next.x, next.y, 0.1)
	if OS.has_feature("mobile"):
		Input.vibrate_handheld(120, clampf(maxf(next.x, next.y), 0.0, 1.0))


## 载入内置 profile；一个都没读到就退到 `FALLBACK_PROFILES` 并**报错**。
##
## 这条路径以前是"目录打不开就 return"：不崩、不报错、也不说车为什么不动。
## 而缺文件的典型成因是导出（`.toml` 不是资源，preset 的 `include_filter` 漏写），
## 只在发行包里复现，编辑器里永远看不出来——正是最难查的那一类。
## 现在改成：硬错误进日志 + 兜底保证可玩，`controls_smoke` 再把人叫醒。
func _load_builtin_profiles() -> void:
	builtin_profile_count = 0
	fallback_active = false

	var dir := DirAccess.open(PROFILE_DIR)
	if dir == null:
		Log.ui_error("[controls] 内置 profile 目录打不开：%s" % PROFILE_DIR)
	else:
		for name in dir.get_files():
			if not name.ends_with(".toml"):
				continue
			var text := FileAccess.get_file_as_string(PROFILE_DIR.path_join(name))
			if text.is_empty():
				Log.ui_error("[controls] profile 读取失败：%s" % name)
				continue
			var loaded := int(_hub.load_profiles(text, ORIGIN_BUILTIN))
			if loaded == 0:
				Log.ui_error("[controls] profile 无效 %s：%s" % [name, String(_hub.last_error())])
				continue
			builtin_profile_count += loaded

	if builtin_profile_count > 0:
		# 一条正向证据：这类失效此前只能靠"应该有的警告没出现"来判断，
		# 排查时太弱。载入成功也说一句，出问题时一眼能对比。
		Log.info("[controls] 内置 profile 载入 %d 份（%s）" % [builtin_profile_count, PROFILE_DIR])
		return

	# 一份都没有 = 两台虚拟设备都会拿到空 profile = 所有轴恒为 0。
	# 菜单里手柄还能用（引擎自带的 ui_* 映射），一进比赛却完全不动，
	# 玩家只会以为"这个游戏不支持我的手柄"。
	Log.ui_error("[controls] 没读到任何内置 profile（%s）。改用兜底：导出包里可能缺 .toml，检查 export_presets 的 include_filter" % PROFILE_DIR)
	fallback_active = true
	builtin_profile_count = int(_hub.load_profiles(FALLBACK_PROFILES, ORIGIN_BUILTIN))
	if builtin_profile_count == 0:
		Log.ui_error("[controls] 兜底 profile 也载入失败（%s）：输入将完全不可用" % String(_hub.last_error()))


func _warn_once(message: String) -> void:
	if _warned:
		return
	_warned = true
	Log.ui_warn("[controls] " + message)
