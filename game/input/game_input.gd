extends Node
## 全局输入层：键鼠 / 手柄 / 触屏 / 陀螺仪 + 可重绑按键 + 返回栈。
## 场景只读 `Input` 动作，不硬编码键位；各设备共用同一套动作，手柄热插拔自动识别。
## “返回”统一走 `push_nav_handler()`：模态面板先消费，没有面板时场景兜底
## （Esc / Start = 菜单，B / 右键 / Android 返回键 = 返回）。
## 动作在运行时注册（`project.godot` 不写死键位），绑定存 `user://controls.cfg`；
## `GameSettings` 负责音量/画面/体感开关等持久化。

signal nav_requested(kind: String)
signal device_changed(device: String)
signal gyro_changed(available: bool, enabled: bool)

const BINDINGS_PATH := "user://controls.cfg"
## 存档格式版本：只有「进档的字段」变了才升。v3 起按动作记「玩家改过没有」：没改过的动作
## 不写进档、加载直接用 `_defaults()`。修 v2 整档快照覆盖的毛病——某版默认键位少了手柄
## A/十字键/LB 时，那些按钮永远回不到老用户手上；新增动作/调整默认键位也无需升版本。
const BINDINGS_VERSION := 3
## 认得的旧版本：按内容逐动作判断"玩家改的"还是"旧版默认快照"，然后升到 v3。
const LEGACY_BINDINGS_VERSION := 2

## 可显示、可重绑的动作。`category` 只用于分组显示。
const ACTIONS := {
	"game_throttle": {"label": "油门", "category": "驾驶"},
	"game_brake": {"label": "刹车", "category": "驾驶"},
	"game_steer_left": {"label": "左转", "category": "驾驶"},
	"game_steer_right": {"label": "右转", "category": "驾驶"},
	"game_camera_next": {"label": "切换视角", "category": "驾驶"},
	"game_hud_next": {"label": "切换 HUD 风格", "category": "驾驶"},
	"game_reset_car": {"label": "重置车辆", "category": "驾驶"},
	"game_horn": {"label": "喇叭", "category": "驾驶"},
	"game_garage": {"label": "车辆库", "category": "驾驶"},
	"game_menu": {"label": "打开设置 / 菜单", "category": "系统"},
	"game_back": {"label": "返回 / 取消", "category": "系统"},
	"game_fullscreen": {"label": "切换全屏", "category": "系统"},
}
const ACTION_ORDER := [
	"game_throttle", "game_brake", "game_steer_left", "game_steer_right",
	"game_camera_next", "game_hud_next", "game_reset_car", "game_horn", "game_garage",
	"game_menu", "game_back", "game_fullscreen",
]

const JOY_BUTTON_LABELS := {
	JOY_BUTTON_A: "A", JOY_BUTTON_B: "B", JOY_BUTTON_X: "X", JOY_BUTTON_Y: "Y",
	JOY_BUTTON_BACK: "Back", JOY_BUTTON_GUIDE: "Guide", JOY_BUTTON_START: "Start",
	JOY_BUTTON_LEFT_STICK: "L3", JOY_BUTTON_RIGHT_STICK: "R3",
	JOY_BUTTON_LEFT_SHOULDER: "LB", JOY_BUTTON_RIGHT_SHOULDER: "RB",
	JOY_BUTTON_DPAD_UP: "↑", JOY_BUTTON_DPAD_DOWN: "↓",
	JOY_BUTTON_DPAD_LEFT: "←", JOY_BUTTON_DPAD_RIGHT: "→",
}

const JOY_AXIS_LABELS := {
	JOY_AXIS_LEFT_X: "左摇杆↔", JOY_AXIS_LEFT_Y: "左摇杆↕",
	JOY_AXIS_RIGHT_X: "右摇杆↔", JOY_AXIS_RIGHT_Y: "右摇杆↕",
	JOY_AXIS_TRIGGER_LEFT: "左扳机", JOY_AXIS_TRIGGER_RIGHT: "右扳机",
}

## 每个动作的输入死区。驾驶动作必须小：`0.18`（菜单默认值）套摇杆上等于前 18% 行程不响应，
## 玩家会觉得转向不线性、有延迟。引擎在死区外重新铺满行程，死区越大中位越“空”、满舵区越陡。
const ACTION_DEADZONES := {
	"game_throttle": 0.02,
	"game_brake": 0.02,
	"game_steer_left": 0.03,
	"game_steer_right": 0.03,
}
const DEFAULT_ACTION_DEADZONE := 0.18

const MOUSE_LABELS := {
	MOUSE_BUTTON_LEFT: "鼠标左键", MOUSE_BUTTON_RIGHT: "鼠标右键",
	MOUSE_BUTTON_MIDDLE: "鼠标中键", MOUSE_BUTTON_WHEEL_UP: "滚轮上",
	MOUSE_BUTTON_WHEEL_DOWN: "滚轮下",
}

var _bindings: Dictionary = {}
## 被玩家改过的动作（action → true）。没进这个集合的动作**不读档里的值**，
## 始终跟随当前 `_defaults()`——这样新增/修正默认键位能自动生效。
var _custom: Dictionary = {}
## 返回处理器：后进先出，签名 `func(kind: String) -> bool`；返回 true 表示已消费。
var _nav_handlers: Array[Callable] = []
## 重绑按键时临时屏蔽返回/全屏快捷键，避免“点一下鼠标左键就绑成返回”。
var _capture_input := false

var _device := "keyboard"
var _touch_device := false

## 体感状态：`gyro_look_delta` = 本帧相机角度增量（角速度积分）；`tilt` = 重力换算的倾斜舵量
## （-1..1，已过速度/死区/饱和）；`tilt_raw` / `tilt_angle_deg` = 同帧未平滑值，设置页预览用。
var gyro_available := false
var gyro_enabled := false

## 体感模式四选一（互斥/叠加都是枚举值，不靠两个 bool 自由组合）。`gyro_steer_enabled` /
## `gyro_look_enabled` 是只读派生，唯一写入口 `set_gyro_mode()`：「关」时传感器不被读、
## 「转向」时视角增量为零。
const GYRO_MODE_OFF := "off"
const GYRO_MODE_STEER := "steer"
const GYRO_MODE_LOOK := "look"
const GYRO_MODE_BOTH := "both"
const GYRO_MODES := [GYRO_MODE_OFF, GYRO_MODE_STEER, GYRO_MODE_LOOK, GYRO_MODE_BOTH]

## 默认「只转向」：转向联动视角默认开着（0.5），与体感自由视角互斥。
var gyro_mode := GYRO_MODE_STEER
var gyro_steer_enabled := true
var gyro_look_enabled := true
var gyro_look_delta := Vector2.ZERO
var tilt := 0.0
## 平滑前的目标舵量（-1..1）与相对中位的横向倾角（度）。
var tilt_raw := 0.0
var tilt_angle_deg := 0.0

## 倾斜转向几何：100% 灵敏度时，相对中位倾到这么多度就是满舵。
const GYRO_STEER_FULL_LOCK_DEG := 30.0
## 舵量平滑基准（1/s）；乘以 `gyro_steer_speed` 得到实际时间常数。
const GYRO_STEER_RESPONSE := 14.0

const GYRO_STEER_SPEED_RANGE := Vector2(0.3, 3.0)
## 视角灵敏度与倾斜灵敏度取值范围相同（20%~300%），但语义独立。
const GYRO_LOOK_SENSITIVITY_RANGE := Vector2(0.2, 3.0)
const GYRO_STEER_SENSITIVITY_RANGE := Vector2(0.2, 3.0)
const GYRO_STEER_DEADZONE_RANGE := Vector2(0.0, 0.4)
const GYRO_STEER_SATURATION_RANGE := Vector2(0.3, 1.0)

var _gyro_device := -1
var _gyro_bias := Vector3.ZERO
## 校准时刻的重力单位向量（设备/屏幕坐标系），作为倾斜转向的中位。
var _gyro_gravity_zero := Vector3.ZERO
var _gyro_last := Vector3.ZERO
## 视角灵敏度（`gyro_look_delta` 的增益），与倾斜转向参数相互独立。
var _gyro_sensitivity := 1.0
var _gyro_invert := false
var _gyro_calibrated := false

## 移动端传感器在 Godot 4.4 起默认关闭：不显式打开项目设置时
## `Input.get_gravity()/get_gyroscope()` 恒为零向量，功能会「静默失效」。
## 这两项就是 `project.godot` 的 `[input_devices]`（见 `sensors_configured()`）。
const SENSOR_GRAVITY_SETTING := "input_devices/sensors/enable_gravity"
const SENSOR_GYROSCOPE_SETTING := "input_devices/sensors/enable_gyroscope"
## 传感器「开了却一直没数据」多久之后值得报一次警（启动时 iOS/Android 都会先给 0）。
const GYRO_NO_DATA_WARN_SECONDS := 2.0
var _gyro_no_data_time := 0.0
var _gyro_no_data_warned := false

## 倾斜转向的四项手感参数（设置 → 输入 → 陀螺仪）。
var _gyro_steer_speed := 1.0
var _gyro_steer_sensitivity := 1.0
var _gyro_steer_deadzone := 0.08
var _gyro_steer_saturation := 1.0


func _ready() -> void:
	# 暂停（设置弹窗）时 Esc / Start / B / Android 返回仍要工作。
	process_mode = Node.PROCESS_MODE_ALWAYS
	# Android 系统返回键默认让引擎直接退出（`quit_on_go_back = true`），
	# 导航栈（`push_nav_handler` / `NOTIFICATION_WM_GO_BACK_REQUEST`）根本收不到。
	# 真机实测：弹窗里按返回整个 Activity 被结束，而不是关弹窗。必须显式关掉。
	if OS.has_feature("mobile"):
		get_tree().quit_on_go_back = false
	# `VETTURA_FORCE_TOUCH=1` 让桌面也能看到移动端控件（否则只能真机调），只改「是否按触摸设备处理」。
	_touch_device = OS.has_feature("mobile") \
			or DisplayServer.is_touchscreen_available() \
			or OS.get_environment("VETTURA_FORCE_TOUCH") == "1"
	_device = "touch" if _touch_device else "keyboard"
	_bindings = _defaults()
	_load_bindings()
	_apply_bindings()
	_ensure_ui_gamepad()
	Input.joy_connection_changed.connect(_on_joy_connection_changed)
	GameSettings.changed.connect(_on_settings_changed)
	_init_gyro()
	set_process(true)


func _process(delta: float) -> void:
	gyro_look_delta = Vector2.ZERO
	# 模式 OFF 时连传感器都不读（省电、避免后台权限提示）。
	if not gyro_enabled or not gyro_available or gyro_mode == GYRO_MODE_OFF:
		_reset_tilt()
		return
	if not _gyro_calibrated:
		# 传感器刚打开时可能先返回 0；等重力向量有数据后再以自然握持姿态
		# 作为中位，避免一进游戏就被“倾斜”到满舵。
		if _current_gravity().length_squared() > 0.5:
			calibrate_gyro()
		else:
			_track_missing_sensor(delta)
		_reset_tilt()
		return

	if gyro_look_enabled:
		var raw_gyro := _current_gyro()
		# 低通，避免手机传感器噪声把镜头抖成帕金森。
		_gyro_last = _gyro_last.lerp(raw_gyro, clampf(delta * 18.0, 0.0, 1.0))
		var gyro := _gyro_last - _gyro_bias
		# 角速度积分成“本帧视角增量”：设备左右转 → 相机左右转。
		# 反转只作用于转向：镜头跟着反向转只会让人晕。
		gyro_look_delta = Vector2(
			gyro.y * _gyro_sensitivity * 0.55 * delta,
			gyro.x * _gyro_sensitivity * 0.40 * delta,
		)

	if gyro_steer_enabled:
		_update_tilt(delta)
	else:
		# 模式不含转向：舵量必须清零，不能留着上一次的残留继续打方向。
		_reset_tilt()


## 重力方向 → 倾斜舵量。Godot 的 Android 输入层已按 `Surface.ROTATION_*` 把传感器
## 重排到当前屏幕坐标系（横屏 `gravity.x` = 左右倾斜，`gravity.y` = 俯仰），不用自己换轴。
## 用单位向量 + `asin` 而非原始 m/s²：设备量程不同也得到同样角度。
func _update_tilt(delta: float) -> void:
	var raw_gravity := _current_gravity()
	if raw_gravity.length_squared() < 0.5:
		# 传感器暂时没有数据：保持上一帧舵量，别突然回中。
		return
	tilt_angle_deg = lean_from_gravity(raw_gravity, _gyro_gravity_zero)
	tilt_raw = steer_from_lean(tilt_angle_deg, _gyro_steer_sensitivity,
			_gyro_steer_deadzone, _gyro_steer_saturation, _gyro_invert)
	# 速度参数控制舵量跟进的快慢（越大越跟手，越小越稳）。
	var rate := GYRO_STEER_RESPONSE * _gyro_steer_speed
	tilt = lerpf(tilt, tilt_raw, 1.0 - exp(-rate * delta))
	if absf(tilt) < 0.0005:
		tilt = 0.0


## 重力向量 → 相对中位的横向倾角（度）。纯函数，便于回归测试。
## 只看 `x`（横屏左右倾斜在 x、俯仰在 y，Godot 已换算到屏幕坐标系），俯仰不会误判成转向；
## 单位向量归一化让设备报 1g 还是 9.8 m/s² 都得同样角度。
static func lean_from_gravity(gravity: Vector3, zero_dir: Vector3) -> float:
	if gravity.length_squared() < 0.5:
		return 0.0
	var direction := gravity.normalized()
	return rad_to_deg(asin(clampf(direction.x, -1.0, 1.0))
			- asin(clampf(zero_dir.x, -1.0, 1.0)))


## 倾斜转向映射：倾角（度）→ 舵量（-1..1）。纯函数，便于回归测试。
## 灵敏度 = 多少度打满舵（100% = 30°）；死区 = 中位附近不响应比例（按满舵行程算，防手抖）；
## 饱和度 = 满舵输出上限（<100% 永远打不满、转向更柔和）；反转 = 左右互换。
static func steer_from_lean(lean_deg: float, sensitivity: float, deadzone: float,
		saturation: float, inverted: bool = false) -> float:
	var full_lock := GYRO_STEER_FULL_LOCK_DEG / maxf(sensitivity, 0.01)
	var value := clampf(lean_deg / full_lock, -1.0, 1.0)
	if inverted:
		value = -value
	var dead := clampf(deadzone, 0.0, 0.8)
	var magnitude := absf(value)
	if magnitude <= dead:
		return 0.0
	# 死区之外重新铺满行程，避免“过了死区突然跳一大截”。
	magnitude = (magnitude - dead) / maxf(1.0 - dead, 0.001)
	return signf(value) * magnitude * clampf(saturation, 0.0, 1.0)


# ---------------------------------------------------------------- 输入动作

func _input(event: InputEvent) -> void:
	_update_device(event)
	if _capture_input:
		return
	if event.is_action_pressed("game_fullscreen"):
		GameSettings.toggle_fullscreen()
		get_viewport().set_input_as_handled()
		return
	if event.is_action_pressed("game_back"):
		dispatch_nav("back")
		get_viewport().set_input_as_handled()
		return
	if event.is_action_pressed("game_menu"):
		dispatch_nav("menu")
		get_viewport().set_input_as_handled()
		return


func _notification(what: int) -> void:
	# Android 系统返回键 / 手势返回。
	if what == NOTIFICATION_WM_GO_BACK_REQUEST:
		dispatch_nav("back")


func dispatch_nav(kind: String) -> void:
	for index in range(_nav_handlers.size() - 1, -1, -1):
		var handler: Callable = _nav_handlers[index]
		if not handler.is_valid():
			_nav_handlers.remove_at(index)
			continue
		if bool(handler.call(kind)):
			return
	nav_requested.emit(kind)


func push_nav_handler(handler: Callable) -> void:
	_nav_handlers.append(handler)


func pop_nav_handler(handler: Callable) -> void:
	for index in range(_nav_handlers.size() - 1, -1, -1):
		if _nav_handlers[index] == handler:
			_nav_handlers.remove_at(index)
			return


func set_capture_input(enabled: bool) -> void:
	_capture_input = enabled


func is_capturing_input() -> bool:
	return _capture_input


func is_bindable_event(event: InputEvent) -> bool:
	return not _event_to_data(event).is_empty()


# ---------------------------------------------------------------- 设备状态

func active_device() -> String:
	return _device


func is_touch_device() -> bool:
	return _touch_device


func has_gamepad() -> bool:
	return not Input.get_connected_joypads().is_empty()


func gamepad_name() -> String:
	var pads := Input.get_connected_joypads()
	if pads.is_empty():
		return ""
	return Input.get_joy_name(pads[0])


func device_label() -> String:
	match _device:
		"gamepad":
			var name := gamepad_name()
			return I18n.t("手柄：%s",
					[name if not name.is_empty() else I18n.t("已连接")])
		"touch":
			return I18n.t("触屏")
		"mouse":
			return I18n.t("鼠标 / 键盘")
		_:
			return I18n.t("键盘 / 鼠标")


func hint_text() -> String:
	match _device:
		"gamepad":
			return I18n.t("手柄：RT/LT 油门/刹车 · 左摇杆 转向 · Y 视角 · RB 重置车辆 · LB 车辆库 · Start 设置 · B 返回 · F11 全屏")
		"touch":
			return I18n.t("触屏：左半屏刹车 · 右半屏油门 · 底部滑杆/倾斜转向 · 右上角设置")
		_:
			return I18n.t("键盘：W/S 油门/刹车 · A/D 转向 · C 视角 · R 重置车辆 · G 车辆库 · Esc 设置 · F11 全屏")


## 一次性震动脉冲。**出口统一在 `InputHub`**：它把事件脉冲与连续反馈合成一帧
## 再交给硬件，所以"玩家关掉震动"对两者同时生效，不会出现一半听设置的情况。
func vibrate(duration_s: float = 0.18, weak: float = 0.35, strong: float = 0.55) -> void:
	InputHub.vibrate(duration_s, weak, strong)


func _update_device(event: InputEvent) -> void:
	var next := _device
	if event is InputEventKey or event is InputEventMouseButton or event is InputEventMouseMotion:
		next = "keyboard"
	elif event is InputEventScreenTouch or event is InputEventScreenDrag:
		next = "touch"
	elif event is InputEventJoypadButton:
		next = "gamepad"
	elif event is InputEventJoypadMotion:
		if absf((event as InputEventJoypadMotion).axis_value) > 0.2:
			next = "gamepad"
	if next != _device:
		_device = next
		device_changed.emit(_device)


# ---------------------------------------------------------------- 绑定

func action_label(action: String) -> String:
	var label := String(ACTIONS.get(action, {}).get("label", action))
	return I18n.t(label)


func binding_text(action: String) -> String:
	var labels: Array[String] = []
	for data in _bindings.get(action, []):
		labels.append(data_label(data))
	return " / ".join(labels) if not labels.is_empty() else "（未绑定）"


func data_label(data: Dictionary) -> String:
	match String(data.get("type", "")):
		"key":
			var text := ""
			if bool(data.get("ctrl", false)):
				text += "Ctrl+"
			if bool(data.get("alt", false)):
				text += "Alt+"
			if bool(data.get("shift", false)):
				text += "Shift+"
			if bool(data.get("meta", false)):
				text += "Cmd+"
			return text + OS.get_keycode_string(int(data.get("key", KEY_NONE)))
		"mouse":
			return I18n.t(String(MOUSE_LABELS.get(int(data.get("button", 0)), "鼠标")))
		"joy_button":
			return I18n.t(String(JOY_BUTTON_LABELS.get(int(data.get("button", 0)), "手柄键")))
		"joy_axis":
			var label := I18n.t(String(JOY_AXIS_LABELS.get(int(data.get("axis", 0)), "手柄轴")))
			return label + (" +" if float(data.get("value", 1.0)) > 0.0 else " -")
	return ""


## 把下一个按下的键/按钮绑定到动作。返回被顶掉的冲突动作名（无冲突为空）。
func rebind(action: String, event: InputEvent) -> String:
	var data := _event_to_data(event)
	if data.is_empty():
		return ""
	var conflict := ""
	for other in ACTIONS:
		if other == action:
			continue
		var kept: Array = []
		for existing in _bindings.get(other, []):
			if _same_binding(existing, data):
				conflict = other
				continue
			kept.append(existing)
		_bindings[other] = kept

	# 同一设备类别只保留一个：键鼠一组、手柄一组。这样用户重绑键盘时
	# 不会把默认手柄绑定也清掉，反之亦然。
	var target: Array = []
	for existing in _bindings.get(action, []):
		if _device_class(existing) != _device_class(data):
			target.append(existing)
	target.append(data)
	_bindings[action] = target
	# 从这一刻起这个动作归玩家：以后调默认键位不再覆盖它。
	_custom[action] = true
	_apply_bindings()
	_save_bindings()
	return conflict


func reset_action(action: String) -> void:
	var defaults := _defaults()
	_bindings[action] = defaults.get(action, [])
	# 回到默认 = 不再是自定义，后续默认键位调整会重新跟随。
	_custom.erase(action)
	_apply_bindings()
	_save_bindings()


func reset_all_bindings() -> void:
	_bindings = _defaults()
	_custom.clear()
	_apply_bindings()
	_save_bindings()


func actions_in_order() -> Array[String]:
	var result: Array[String] = []
	for action in ACTION_ORDER:
		if ACTIONS.has(action):
			result.append(action)
	return result


func _defaults() -> Dictionary:
	return {
		"game_throttle": [
			_key_data(KEY_W), _key_data(KEY_UP),
			_joy_button_data(JOY_BUTTON_A), _joy_axis_data(JOY_AXIS_TRIGGER_RIGHT, 1.0),
			_joy_button_data(JOY_BUTTON_DPAD_UP),
		],
		"game_brake": [
			_key_data(KEY_S), _key_data(KEY_DOWN),
			_joy_axis_data(JOY_AXIS_TRIGGER_LEFT, 1.0),
			_joy_button_data(JOY_BUTTON_DPAD_DOWN),
		],
		"game_steer_left": [
			_key_data(KEY_A), _key_data(KEY_LEFT),
			_joy_axis_data(JOY_AXIS_LEFT_X, -1.0), _joy_button_data(JOY_BUTTON_DPAD_LEFT),
		],
		"game_steer_right": [
			_key_data(KEY_D), _key_data(KEY_RIGHT),
			_joy_axis_data(JOY_AXIS_LEFT_X, 1.0), _joy_button_data(JOY_BUTTON_DPAD_RIGHT),
		],
		"game_camera_next": [_key_data(KEY_C), _joy_button_data(JOY_BUTTON_Y)],
		"game_hud_next": [_key_data(KEY_F1)],
		"game_reset_car": [_key_data(KEY_R), _joy_button_data(JOY_BUTTON_RIGHT_SHOULDER)],
		"game_horn": [_key_data(KEY_H), _joy_button_data(JOY_BUTTON_RIGHT_STICK)],
		"game_garage": [_key_data(KEY_G), _joy_button_data(JOY_BUTTON_LEFT_SHOULDER)],
		"game_menu": [_key_data(KEY_ESCAPE), _joy_button_data(JOY_BUTTON_START)],
		"game_back": [_joy_button_data(JOY_BUTTON_B), _mouse_data(MOUSE_BUTTON_RIGHT)],
		"game_fullscreen": [
			_key_data(KEY_F11), _key_data(KEY_ENTER, false, true),
			_key_data(KEY_F, false, false, true, true),
		],
	}


func _key_data(keycode: Key, shift: bool = false, alt: bool = false,
		ctrl: bool = false, meta: bool = false) -> Dictionary:
	return {
		"type": "key", "key": int(keycode),
		"shift": shift, "alt": alt, "ctrl": ctrl, "meta": meta,
	}


func _mouse_data(button: MouseButton) -> Dictionary:
	return {"type": "mouse", "button": int(button)}


func _joy_button_data(button: JoyButton) -> Dictionary:
	return {"type": "joy_button", "button": int(button)}


func _joy_axis_data(axis: JoyAxis, value: float) -> Dictionary:
	return {
		"type": "joy_axis", "axis": int(axis),
		"value": 1.0 if value > 0.0 else -1.0,
	}


func _joy_button(button: JoyButton) -> InputEventJoypadButton:
	var event := InputEventJoypadButton.new()
	event.button_index = button
	event.device = -1
	return event


func _event_to_data(event: InputEvent) -> Dictionary:
	if event is InputEventKey:
		var key := event as InputEventKey
		if not key.pressed or key.echo:
			return {}
		return _event_signature(event)
	if event is InputEventMouseButton:
		var mouse := event as InputEventMouseButton
		if not mouse.pressed:
			return {}
		return _event_signature(event)
	if event is InputEventJoypadButton:
		var button := event as InputEventJoypadButton
		if not button.pressed:
			return {}
		return _event_signature(event)
	if event is InputEventJoypadMotion:
		var axis := event as InputEventJoypadMotion
		if absf(axis.axis_value) < 0.5:
			return {}
		return _event_signature(event)
	return {}


## 不检查 pressed 的签名：用于比较 InputMap 里已有的默认事件。
func _event_signature(event: InputEvent) -> Dictionary:
	if event is InputEventKey:
		var key := event as InputEventKey
		return {
			"type": "key",
			"key": int(key.physical_keycode if key.physical_keycode != KEY_NONE else key.keycode),
			"shift": key.shift_pressed, "alt": key.alt_pressed,
			"ctrl": key.ctrl_pressed, "meta": key.meta_pressed,
		}
	if event is InputEventMouseButton:
		return {"type": "mouse", "button": int((event as InputEventMouseButton).button_index)}
	if event is InputEventJoypadButton:
		return {"type": "joy_button", "button": int((event as InputEventJoypadButton).button_index)}
	if event is InputEventJoypadMotion:
		var axis := event as InputEventJoypadMotion
		return {
			"type": "joy_axis", "axis": int(axis.axis),
			"value": 1.0 if axis.axis_value > 0.0 else -1.0,
		}
	return {}


func _data_to_event(data: Dictionary) -> InputEvent:
	match String(data.get("type", "")):
		"key":
			var key := InputEventKey.new()
			key.physical_keycode = int(data.get("key", KEY_NONE))
			key.shift_pressed = bool(data.get("shift", false))
			key.alt_pressed = bool(data.get("alt", false))
			key.ctrl_pressed = bool(data.get("ctrl", false))
			key.meta_pressed = bool(data.get("meta", false))
			return key
		"mouse":
			var mouse := InputEventMouseButton.new()
			mouse.button_index = int(data.get("button", MOUSE_BUTTON_LEFT))
			return mouse
		"joy_button":
			var button := InputEventJoypadButton.new()
			button.button_index = int(data.get("button", JOY_BUTTON_A))
			button.device = -1
			return button
		"joy_axis":
			var axis := InputEventJoypadMotion.new()
			axis.axis = int(data.get("axis", JOY_AXIS_LEFT_X))
			axis.axis_value = 1.0 if float(data.get("value", 1.0)) > 0.0 else -1.0
			axis.device = -1
			return axis
	return null


func _device_class(data: Dictionary) -> String:
	var type := String(data.get("type", ""))
	return "joy" if type.begins_with("joy") else "kb"


func _same_binding(a: Dictionary, b: Dictionary) -> bool:
	if String(a.get("type", "")) != String(b.get("type", "")):
		return false
	match String(a.get("type", "")):
		"key":
			return int(a.get("key", 0)) == int(b.get("key", 0)) \
				and bool(a.get("shift", false)) == bool(b.get("shift", false)) \
				and bool(a.get("alt", false)) == bool(b.get("alt", false)) \
				and bool(a.get("ctrl", false)) == bool(b.get("ctrl", false)) \
				and bool(a.get("meta", false)) == bool(b.get("meta", false))
		"mouse", "joy_button":
			return int(a.get("button", -1)) == int(b.get("button", -1))
		"joy_axis":
			return int(a.get("axis", -1)) == int(b.get("axis", -1)) \
				and signf(float(a.get("value", 1.0))) == signf(float(b.get("value", 1.0)))
	return false


func _apply_bindings() -> void:
	for action in ACTIONS:
		if not InputMap.has_action(action):
			InputMap.add_action(action)
		InputMap.action_erase_events(action)
		InputMap.action_set_deadzone(action,
				float(ACTION_DEADZONES.get(action, DEFAULT_ACTION_DEADZONE)))
		for data in _bindings.get(action, []):
			var event := _data_to_event(data)
			if event != null:
				InputMap.action_add_event(action, event)


func _load_bindings() -> void:
	var config := ConfigFile.new()
	if config.load(BINDINGS_PATH) != OK:
		return
	match int(config.get_value("meta", "version", 0)):
		BINDINGS_VERSION:
			_load_current(config)
		LEGACY_BINDINGS_VERSION:
			# 旧档没有"改过没有"的标记，只能按内容推断；迁完立刻按 v3 落盘，
			# 下一轮就不用再猜了（见 `_looks_like_legacy_default`）。
			_load_legacy(config)
			_save_bindings()
		_:
			# 更老的版本 schema 不同，不猜：整份回到默认键位（首次运行同路径）。
			pass


## v3：只认 `custom` 为真的动作，其余保持 `_defaults()`。
func _load_current(config: ConfigFile) -> void:
	for action in ACTIONS:
		if not bool(config.get_value("custom", action, false)):
			continue
		var saved := _saved_bindings(config, action)
		if saved.is_empty():
			continue
		_bindings[action] = saved
		_custom[action] = true


## v2 → v3：一个动作都没被改过的旧档，等价于"用当前的默认键位"。
func _load_legacy(config: ConfigFile) -> void:
	var defaults := _defaults()
	for action in ACTIONS:
		var saved := _saved_bindings(config, action)
		if saved.is_empty():
			continue
		if _looks_like_legacy_default(saved, defaults.get(action, [])):
			# 旧版的默认快照：丢掉，让当前 `_defaults()` 生效——这就是把
			# 「某一版少的那个手柄按钮」补回来的地方。
			continue
		_bindings[action] = saved
		_custom[action] = true
	# 旧默认被挪给别的动作的情况要单独收尾（见函数注释），否则会出现
	# "一个按钮干两件事"。
	_drop_moved_defaults(defaults)


## 旧档里「某按钮当时是 A 的默认、现在是 B 的默认」——当前默认赢。
## 例：`LB` 从「切换视角」挪到「车辆库」，迁移后两边都拿着它，一按同时触发。
## 规则：只保留在本动作当前默认里的那份，被挪走的丢掉、动作退回当前默认（视角键补回 Y）。
## 运行期不会重复——`rebind()` 会主动摘掉对方冲突。
func _drop_moved_defaults(defaults: Dictionary) -> void:
	for action in ACTIONS:
		var own: Array = defaults.get(action, [])
		var kept: Array = []
		for item in _bindings.get(action, []):
			if _is_default_of(item, own):
				kept.append(item)
				continue
			var moved_to := ""
			for other in ACTIONS:
				if other != action and _is_default_of(item, defaults.get(other, [])):
					moved_to = other
					break
			if moved_to.is_empty():
				kept.append(item)
			else:
				Log.ui_warn("[game-input] 旧键位里「%s」的 %s 现在属于「%s」，按当前默认处理"
						% [action_label(action), data_label(item), action_label(moved_to)])
		if kept.size() == _bindings.get(action, []).size():
			continue
		_bindings[action] = kept
		# 丢掉之后如果只剩当前默认里的东西，就不再算"玩家自定义"。
		if _looks_like_legacy_default(kept, own):
			_bindings[action] = own
			_custom.erase(action)


func _is_default_of(item: Dictionary, defaults: Array) -> bool:
	for candidate in defaults:
		if _same_binding(item, candidate):
			return true
	return false


func _saved_bindings(config: ConfigFile, action: String) -> Array:
	var raw: Variant = config.get_value("bindings", action, null)
	if not (raw is Array):
		return []
	var cleaned: Array = []
	for item in raw:
		if item is Dictionary:
			cleaned.append(item)
	return cleaned


## 每条都能在当前默认里找到 → 判为「旧版默认快照」，非玩家自定义。
## 反方向不成立（少几条不算自定义）：v2 快照比当前默认少时，少的按钮必须补回；
## 玩家真改成默认里没有的键时返回 false、原样保留。
func _looks_like_legacy_default(saved: Array, defaults: Array) -> bool:
	for item in saved:
		if not _is_default_of(item, defaults):
			return false
	return true


func _save_bindings() -> void:
	var config := ConfigFile.new()
	config.set_value("meta", "version", BINDINGS_VERSION)
	for action in ACTIONS:
		# 绑定整份存下来便于排查，但**只有 `custom` 为真的动作会被读回**：
		# 没改过的动作下次启动照样用当时的 `_defaults()`。
		config.set_value("bindings", action, _bindings.get(action, []))
		config.set_value("custom", action, _custom.has(action))
	var error := config.save(BINDINGS_PATH)
	if error != OK:
		Log.ui_warn("[game-input] 无法写入 %s（错误码 %d）" % [BINDINGS_PATH, error])


func _ensure_ui_gamepad() -> void:
	# 默认的 ui_* 动作在多数平台已经带手柄映射；这里只补缺失的 A/B，
	# 保证菜单、列表、弹窗都能用手柄操作。
	_add_ui_event_once("ui_accept", _joy_button(JOY_BUTTON_A))
	_add_ui_event_once("ui_cancel", _joy_button(JOY_BUTTON_B))


func _add_ui_event_once(action: String, candidate: InputEvent) -> void:
	if not InputMap.has_action(action):
		return
	var data := _event_signature(candidate)
	for event in InputMap.action_get_events(action):
		if _same_binding(_event_signature(event), data):
			return
	InputMap.action_add_event(action, candidate)


# ---------------------------------------------------------------- 陀螺仪

## 传感器是否在项目设置里启用。Godot 4.4 起 `enable_gravity` / `enable_gyroscope` 默认 false，
## 关闭时读数恒为零向量（仅 Debug 打 `WARN_PRINT`），故先自查，别让 UI 谎报「可用」。
## 这两个开关只在 Android 有意义，桌面恒为「没有传感器」。
static func sensors_configured() -> bool:
	return bool(ProjectSettings.get_setting(SENSOR_GRAVITY_SETTING, false)) \
			and bool(ProjectSettings.get_setting(SENSOR_GYROSCOPE_SETTING, false))


## 本机是否有可用的移动端传感器（有开关、且确实开着）。
static func mobile_sensors_available() -> bool:
	return OS.has_feature("mobile") and sensors_configured()


## 传感器「开了却没数据」（漏配或机型无重力传感器）最隐蔽：玩家看到「已启用」却毫无反应。
## 只在移动端计时，且只报一次。
func _track_missing_sensor(delta: float) -> void:
	if not OS.has_feature("mobile"):
		return
	_gyro_no_data_time += delta
	if _gyro_no_data_warned or _gyro_no_data_time < GYRO_NO_DATA_WARN_SECONDS:
		return
	_gyro_no_data_warned = true
	Log.ui_warn("[game-input] 陀螺仪已启用，但 %.1f s 内没读到重力数据：确认 project.godot 的 %s / %s 为 true（本次构建的这两个开关是 %s / %s），或该机型没有重力传感器" % [
			GYRO_NO_DATA_WARN_SECONDS,
			SENSOR_GRAVITY_SETTING, SENSOR_GYROSCOPE_SETTING,
			str(ProjectSettings.get_setting(SENSOR_GRAVITY_SETTING, false)),
			str(ProjectSettings.get_setting(SENSOR_GYROSCOPE_SETTING, false))])


func _init_gyro() -> void:
	# 不能用 `OS.has_feature("mobile")` 当「有陀螺仪」：Android 传感器默认关，漏配项目设置就永远读不到。
	gyro_available = false
	_gyro_device = -1
	_gyro_no_data_time = 0.0
	_gyro_no_data_warned = false
	if mobile_sensors_available():
		gyro_available = true
	elif OS.has_feature("mobile"):
		Log.ui_warn("[game-input] 移动端传感器未启用（%s / %s），倾斜转向与体感视角会完全失效" % [
				SENSOR_GRAVITY_SETTING, SENSOR_GYROSCOPE_SETTING])
	for device in Input.get_connected_joypads():
		_enable_joy_motion(device)
	_gyro_sensitivity = clampf(float(GameSettings.get_value("input", "gyro_sensitivity", 1.0)),
			GYRO_LOOK_SENSITIVITY_RANGE.x, GYRO_LOOK_SENSITIVITY_RANGE.y)
	_gyro_invert = bool(GameSettings.get_value("input", "gyro_invert", false))
	_gyro_steer_speed = clampf(float(GameSettings.get_value("input", "gyro_steer_speed", 1.0)),
			GYRO_STEER_SPEED_RANGE.x, GYRO_STEER_SPEED_RANGE.y)
	_gyro_steer_sensitivity = clampf(
			float(GameSettings.get_value("input", "gyro_steer_sensitivity", 1.0)),
			GYRO_STEER_SENSITIVITY_RANGE.x, GYRO_STEER_SENSITIVITY_RANGE.y)
	_gyro_steer_deadzone = clampf(float(GameSettings.get_value("input", "gyro_steer_deadzone", 0.08)),
			GYRO_STEER_DEADZONE_RANGE.x, GYRO_STEER_DEADZONE_RANGE.y)
	_gyro_steer_saturation = clampf(
			float(GameSettings.get_value("input", "gyro_steer_saturation", 1.0)),
			GYRO_STEER_SATURATION_RANGE.x, GYRO_STEER_SATURATION_RANGE.y)
	gyro_enabled = bool(GameSettings.get_value("input", "gyro_enabled", true)) and gyro_available
	# 老配置两个 bool → 四选一的迁移在 `GameSettings._load()` 做（那里能区分「真没有 gyro_mode」与默认值回落）。
	# 这里只读取已合法的模式。
	var saved_mode := String(GameSettings.get_value("input", "gyro_mode", GYRO_MODE_STEER))
	gyro_mode = saved_mode if GYRO_MODES.has(saved_mode) else GYRO_MODE_STEER
	_apply_gyro_mode()
	calibrate_gyro()
	_gyro_calibrated = false
	gyro_changed.emit(gyro_available, gyro_enabled)


func _enable_joy_motion(device: int) -> void:
	if Input.has_joy_motion_sensors(device):
		# Godot 4.8 起手柄陀螺仪**默认自动校准**：引擎会持续把「看起来像漂移」的
		# 慢速转动重新归零。我们的体感视角是角速度积分（`gyro_look_delta`），倾斜转向
		# 用重力方向相对自己抓的中位（`calibrate_gyro()`）——自动零位会吃掉慢速平移，
		# 而且手动校准结束后自动校准会接着跑（4.8 迁移说明明确写了），等于两套零位打架。
		# 这里显式关掉，零位只认 `calibrate_gyro()` 这一份（4.7 的手感）。
		# 想试引擎那套：把下面这行删掉/改 true，真机 A/B 完再决定。
		Input.set_joy_motion_sensors_auto_calibration_enabled(device, false)
		Input.set_joy_motion_sensors_enabled(device, true)
		_gyro_device = device
		gyro_available = true


func _on_joy_connection_changed(device: int, connected: bool) -> void:
	if connected:
		_enable_joy_motion(device)
	else:
		gyro_available = mobile_sensors_available()
		for pad in Input.get_connected_joypads():
			_enable_joy_motion(pad)
	if not gyro_available:
		gyro_enabled = false
	gyro_changed.emit(gyro_available, gyro_enabled)


func _on_settings_changed(section: String, key: String, value: Variant) -> void:
	if section != "input":
		return
	match key:
		"gyro_enabled":
			gyro_enabled = bool(value) and gyro_available
			_gyro_calibrated = false
			_gyro_no_data_time = 0.0
			_gyro_no_data_warned = false
			_reset_tilt()
			gyro_changed.emit(gyro_available, gyro_enabled)
		"gyro_mode":
			# 设置页只有一个入口；外部直接改配置也走同一套派生逻辑。
			set_gyro_mode(String(value))
		"gyro_sensitivity":
			_gyro_sensitivity = clampf(float(value),
					GYRO_LOOK_SENSITIVITY_RANGE.x, GYRO_LOOK_SENSITIVITY_RANGE.y)
		"gyro_invert":
			_gyro_invert = bool(value)
		"gyro_steer_speed":
			_gyro_steer_speed = clampf(float(value),
					GYRO_STEER_SPEED_RANGE.x, GYRO_STEER_SPEED_RANGE.y)
		"gyro_steer_sensitivity":
			_gyro_steer_sensitivity = clampf(float(value),
					GYRO_STEER_SENSITIVITY_RANGE.x, GYRO_STEER_SENSITIVITY_RANGE.y)
		"gyro_steer_deadzone":
			_gyro_steer_deadzone = clampf(float(value),
					GYRO_STEER_DEADZONE_RANGE.x, GYRO_STEER_DEADZONE_RANGE.y)
		"gyro_steer_saturation":
			_gyro_steer_saturation = clampf(float(value),
					GYRO_STEER_SATURATION_RANGE.x, GYRO_STEER_SATURATION_RANGE.y)


func _reset_tilt() -> void:
	tilt = 0.0
	tilt_raw = 0.0
	tilt_angle_deg = 0.0
	gyro_look_delta = Vector2.ZERO


func _current_gyro() -> Vector3:
	if OS.has_feature("mobile"):
		return Input.get_gyroscope()
	if _gyro_device >= 0:
		return Input.get_joy_gyroscope(_gyro_device)
	return Vector3.ZERO


func _current_gravity() -> Vector3:
	if OS.has_feature("mobile"):
		return Input.get_gravity()
	if _gyro_device >= 0:
		return Input.get_joy_gravity(_gyro_device)
	return Vector3.ZERO


## 以当前姿态为中位重新校准。返回 false 表示这一刻拿不到重力数据（稍后
## 会自动重试），调用方可以据此提示玩家“保持握持再点一次”。
func calibrate_gyro() -> bool:
	var gravity := _current_gravity()
	if gravity.length_squared() < 0.5:
		_gyro_calibrated = false
		return false
	_gyro_bias = _current_gyro()
	_gyro_gravity_zero = gravity.normalized()
	_gyro_last = _gyro_bias
	_gyro_no_data_time = 0.0
	_reset_tilt()
	_gyro_calibrated = true
	return true


func set_gyro_enabled(enabled: bool) -> void:
	gyro_enabled = enabled and gyro_available
	GameSettings.set_value("input", "gyro_enabled", enabled)
	gyro_changed.emit(gyro_available, gyro_enabled)
	if gyro_enabled:
		# 重新打开等于重新等数据：让「读不到传感器」的告警可以再报一次。
		_gyro_no_data_time = 0.0
		_gyro_no_data_warned = false
		calibrate_gyro()
	else:
		_reset_tilt()


func set_gyro_sensitivity(value: float) -> void:
	_gyro_sensitivity = clampf(value, GYRO_LOOK_SENSITIVITY_RANGE.x,
			GYRO_LOOK_SENSITIVITY_RANGE.y)
	GameSettings.set_value("input", "gyro_sensitivity", _gyro_sensitivity)


func set_gyro_invert(inverted: bool) -> void:
	_gyro_invert = inverted
	GameSettings.set_value("input", "gyro_invert", inverted)


func gyro_sensitivity() -> float:
	return _gyro_sensitivity


func gyro_inverted() -> bool:
	return _gyro_invert


## 倾斜转向此刻是否真的在起作用（总开关 + 模式含转向 + 传感器）。
func gyro_steering_active() -> bool:
	return gyro_enabled and gyro_steer_enabled and gyro_available


## 体感视角此刻是否生效（总开关 + 模式含视角 + 传感器）。
func gyro_look_active() -> bool:
	return gyro_enabled and gyro_look_enabled and gyro_available


## 老配置的两个 bool → 模式。纯函数，冒烟直接验四种组合。
static func mode_from_bools(steer: bool, look: bool) -> String:
	if not steer and not look:
		return GYRO_MODE_OFF
	if steer and not look:
		return GYRO_MODE_STEER
	if not steer and look:
		return GYRO_MODE_LOOK
	return GYRO_MODE_BOTH


## 由模式派生两个只读 bool——唯一写入口，别再各自 set。
func _apply_gyro_mode() -> void:
	gyro_steer_enabled = gyro_mode == GYRO_MODE_STEER or gyro_mode == GYRO_MODE_BOTH
	gyro_look_enabled = gyro_mode == GYRO_MODE_LOOK or gyro_mode == GYRO_MODE_BOTH
	if not gyro_look_enabled:
		gyro_look_delta = Vector2.ZERO
	if not gyro_steer_enabled:
		_reset_tilt()


## 体感模式的唯一入口。非法值退回"转向"（与默认开启的转向联动视角不冲突）。
func set_gyro_mode(mode: String) -> void:
	var resolved := mode if GYRO_MODES.has(mode) else GYRO_MODE_STEER
	gyro_mode = resolved
	_apply_gyro_mode()
	GameSettings.set_value("input", "gyro_mode", resolved)
	gyro_changed.emit(gyro_available, gyro_enabled)


func gyro_mode_value() -> String:
	return gyro_mode


## 兼容旧调用点；它们最终仍走 mode 单一入口，不会再出现两个 bool 自由组合。
func set_gyro_steer_enabled(enabled: bool) -> void:
	var look := gyro_look_enabled
	set_gyro_mode(mode_from_bools(enabled, look))


func set_gyro_look_enabled(enabled: bool) -> void:
	var steer := gyro_steer_enabled
	set_gyro_mode(mode_from_bools(steer, enabled))


# ------------------------------------------------- 倾斜转向手感参数（四项）

func set_gyro_steer_speed(value: float) -> void:
	_gyro_steer_speed = clampf(value, GYRO_STEER_SPEED_RANGE.x, GYRO_STEER_SPEED_RANGE.y)
	GameSettings.set_value("input", "gyro_steer_speed", _gyro_steer_speed)


func set_gyro_steer_sensitivity(value: float) -> void:
	_gyro_steer_sensitivity = clampf(value, GYRO_STEER_SENSITIVITY_RANGE.x,
			GYRO_STEER_SENSITIVITY_RANGE.y)
	GameSettings.set_value("input", "gyro_steer_sensitivity", _gyro_steer_sensitivity)


func set_gyro_steer_deadzone(value: float) -> void:
	_gyro_steer_deadzone = clampf(value, GYRO_STEER_DEADZONE_RANGE.x,
			GYRO_STEER_DEADZONE_RANGE.y)
	GameSettings.set_value("input", "gyro_steer_deadzone", _gyro_steer_deadzone)


func set_gyro_steer_saturation(value: float) -> void:
	_gyro_steer_saturation = clampf(value, GYRO_STEER_SATURATION_RANGE.x,
			GYRO_STEER_SATURATION_RANGE.y)
	GameSettings.set_value("input", "gyro_steer_saturation", _gyro_steer_saturation)


func gyro_steer_speed() -> float:
	return _gyro_steer_speed


func gyro_steer_sensitivity() -> float:
	return _gyro_steer_sensitivity


func gyro_steer_deadzone() -> float:
	return _gyro_steer_deadzone


func gyro_steer_saturation() -> float:
	return _gyro_steer_saturation


## 当前参数下“打满舵”所需倾角（度），设置页用来显示实际手感。
func gyro_steer_full_lock_deg() -> float:
	return GYRO_STEER_FULL_LOCK_DEG / maxf(_gyro_steer_sensitivity, 0.01)


## 恢复倾斜转向四项参数到默认值（不影响按键绑定与视角灵敏度）。
func reset_gyro_steer_params() -> void:
	set_gyro_steer_speed(1.0)
	set_gyro_steer_sensitivity(1.0)
	set_gyro_steer_deadzone(0.08)
	set_gyro_steer_saturation(1.0)
