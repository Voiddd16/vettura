extends Node3D
## 单人比赛页：加载大厅选中的赛道 + 车辆，生成 AI 对手，WorldBody/Jolt 负责物理。
## 与 `main.tscn` 的浮空演示不同，这里真把车放到 AC 赛道上，接上三种视角、
## 键鼠/手柄/触屏/体感输入、GT7 HUD、暂停设置、天气/FX。赛道/车辆由 `GameSettings["race"]` 与 `ModLibrary` 决定。

const DEFAULT_CAR_DIR := "res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari"

const CAMERA_TEXTS := ["视角：车后", "视角：驾驶位", "视角：前机盖"]
const TouchPedals := preload("res://game/controls/touch_pedals.gd")

const CAMERA_CHASE := 0
const CAMERA_COCKPIT := 1
const CAMERA_HOOD := 2

## 自由视角的安全角度：车后公转半径 ~3.0 m，±0.35 rad（约 ±20°）偏航时横向偏移
## ≤ ~1.0 m、机位仍在车后；上方 +0.30 rad 最高约 2.3 m（不碰龙门架/看台），
## 下方最低见 `CHASE_MIN_PITCH`。放宽会直接把机位甩进赛道护栏/其他车（穿模）。
const LOOK_YAW_LIMIT := 0.35
const LOOK_PITCH_LIMIT := 0.30
## 车后自由视角的绕车公转轴心（车局部空间）：车身高约 0.75 m 处，即镜头注视的车中心。
## 鼠标/右摇杆/陀螺仪的 `_look_offset` 会改变机位绕这个轴的角度，而不是让相机在
## 车后 2.95 m 的机位原地自转（那样轴心是"车后"，车会甩出画面）。
const CHASE_PIVOT_LOCAL := Vector3(0.0, 0.75, 0.0)
## 默认车后机位（车局部空间）：公转半径/基准高度都由它推出；无自由视角时与此完全一致。
## 车后取景以「车尾占画面一半左右」为准：机位收到距车中心 ~3 m、略微抬高，
## 配合窄一点的 FOV（CHASE_FOV），车宽约占画面 45%~50%、车高约一半。
const CHASE_CAMERA_LOCAL := Vector3(0.0, 1.45, 2.95)
## 车后 FOV：比自由视角的旧 70° 收窄，避免广角把车拉小、也让车尾/尾翼更有存在感。
const CHASE_FOV := 46.0
## 车后构图抬角：默认视线从「机位→车中心」再绕相机右轴向上抬 3°，
## 让车中心略偏画面下方、前方仍留出路面。
## 注视方向始终由「当前机位 → 车中心」算，机位滞后或绕车转动时车不会跑出画面。
const CHASE_LOOK_LIFT := 0.05236
## 向下俯瞰的最低有效俯仰（弧度）：再低机位会压到车身下方甚至钻进赛道；
## -0.12 rad 时机位离车原点地面约 1.09 m（默认机位高 1.45 m、轴心 0.75 m）。
const CHASE_MIN_PITCH := -0.12
## 转向联动视角（Phase 14 的"看弯心"）：满舵时相机额外偏这么多弧度（约 22°），
## 只对座舱生效；强度可调，0 = 关。开启后座舱内由它接管视角，与手动/体感自由视角
## 互斥（配置层由 `GameSettings._enforce_look_exclusivity` 保证，这里运行时再兜底）。
## 防抖：转向输入的 10% 中心死区内不跟踪、外圈 smoothstep 柔化，再经一阶低通；
## 慢建立、慢回中，避免手机重力传感器的微抖把镜头晃成高频小摆。
const STEER_VIEW_MAX_YAW := 0.38
const STEER_VIEW_DEADZONE := 0.10
const STEER_VIEW_BUILD_RATE := 2.0
const STEER_VIEW_RETURN_RATE := 3.0
## 数字输入（键盘、十字键）转向斜坡速率（1/s）。模拟量（摇杆/滑杆/体感）不走此路——
## 本身连续，再低通就是玩家说的「转向有延迟」。22 ≈ 45 ms 时间常数，抹平 0/1 跳变又不钝。
const STEER_DIGITAL_RATE := 22.0
## 设置弹窗独占的画布层。必须高于踏板层（3）与 HUD 层（2），否则设置页开着
## 时踏板仍可点——原先两者都是 3，同号层的顺序由树序决定，行为不确定。
const SETTINGS_LAYER := 10
const PEDAL_LAYER := 3

## 玩家发车位（0 = 杆位），AI 占其余格位，保证排行榜两头都有人。
const PLAYER_GRID_SLOT := 4
const MAX_OPPONENTS := 5

## 开始游戏菜单里的天气预设（与 WeatherRig 的 dry/drizzle/storm 对齐）。
## 写进 WorldBody 后由 WeatherFX / RainSystem / WeatherRig 同步物理与画面。
const WEATHER_PRESETS := {
	"dry": {"wetness": 0.0, "rain": 0.0, "fog": 0.0, "sun": 1.0},
	"drizzle": {"wetness": 0.45, "rain": 0.35, "fog": 0.12, "sun": 0.55},
	"storm": {"wetness": 1.0, "rain": 0.95, "fog": 0.4, "sun": 0.25},
}

const SafeArea := preload("res://game/safe_area.gd")
const DashInstruments := preload("res://game/cockpit/dash_instruments.gd")

## 驾驶位相机在车体坐标系的位置。仪表数码屏靠它定朝向（dummy 锚点只有变换无法线），
## 故相机与仪表共用一个值。高度 0.93：992 GT3 R 真实眼位约 1.23 m，但配 62° 广角时
## 车顶/防滚架占画面上半部、仪表挤角落；降视点 + 收窄 FOV（见 `COCKPIT_FOV`）才像正常坐车里。
const COCKPIT_EYE := Vector3(0.0, 0.93, 0.05)
## 驾驶位视角的近裁剪面（米）。仪表台上沿与方向盘离眼睛很近，默认的 0.05
## 会把它们切掉；再小会吃掉深度精度（远平面是赛道级的几千米）。
const COCKPIT_NEAR := 0.03
## 驾驶位视角的 FOV。比车外视角窄：广角会把仪表拉变形，读数反而更难认，
## 也会把车顶/防滚架一起框进画面。58° 接近真车驾驶视野。
const COCKPIT_FOV := 58.0

## 分帧加载赛道的每帧时间预算（毫秒）：每帧最多推进这么久视觉模型构建，其余时间
## 留给输入/绘制/进度条，加载页的「返回大厅」才能立刻响应（移动端进入性能）。
const TRACK_LOAD_FRAME_BUDGET_MSEC := 8.0
## 每次调用 Rust `step_track_visual` / `step_vehicle_visuals` 处理多少个 KN5 节点或
## 合批工作项。取 1：内层循环按 `TRACK_LOAD_FRAME_BUDGET_MSEC` 反复调用直到到预算，
## 这样超支最多是一个节点，而不是固定 4 个节点一起做（实测 4 节点步进可到 ~37 ms）。
const TRACK_LOAD_STEP_TASKS := 1
## 移动端每帧加载预算（毫秒）：手机上 8 ms 只占 ~48% 占空——Baku（4.6M 顶点）真机
## 实测视觉阶段墙钟 40.8 s，而纯忙时约 19.5 s。放宽到 14 ms 仍每帧让出并推进进度条
## /响应返回，但把墙钟压到接近纯忙时；桌面保持 8 ms（见 `_load_frame_budget_usec`）。
const TRACK_LOAD_FRAME_BUDGET_MSEC_MOBILE := 14.0

@onready var _camera: Camera3D = $Camera3D
@onready var _touch_layer: CanvasLayer = $TouchLayer
@onready var _touch_root: Control = %TouchRoot
@onready var _brake_button: Button = %BrakeButton
@onready var _throttle_button: Button = %ThrottleButton

@onready var _safe: MarginContainer = %Safe
@onready var _hud_host: Control = %HudHost
@onready var _hint_label: Label = %Hint
@onready var _menu_button: Button = %MenuButton
@onready var _actions: PanelContainer = %Actions
@onready var _resume_button: Button = %ResumeButton
@onready var _camera_button: Button = %CameraButton
@onready var _reset_button: Button = %ResetButton
@onready var _settings_button: Button = %SettingsButton
@onready var _lobby_button: Button = %LobbyButton

@onready var _loading: Control = %Loading
@onready var _loading_label: Label = %LoadingLabel
@onready var _loading_bar: ProgressBar = %LoadingBar
@onready var _loading_back_button: Button = %LoadingBackButton

var _world: WorldBody
var _car: VehicleBody
var _opponents: Array[VehicleBody] = []
## 当前 HUD 实例（由 `HudManager` 按风格创建，可在运行期替换）。
var _hud: Control
## 倒计时结束后要不要拉起本地赛会（有 AI 对手时才起）。
var _race_pending := false
## 周末换节：倒计时结束后只 arm，不重建赛会。
var _weekend_arm_pending := false
## 周末一节跑完后的间场倒计时（秒），到点自动进下一节。
## 负数 = 还没进间场（刚结算），非负 = 正在等。用它区分「刚结算」和「等完了」。
var _weekend_cooldown := -1.0
## 提示条被临时占用时的序号，避免过期计时器把新提示擦掉。
var _hint_serial := 0

## 一节结束后停留多久再进下一节，留给 HUD 显示成绩/格旗。
const WEEKEND_INTERMISSION_S := 5.0
var _cars_meta: Array = []
var _car_name := ""
var _track_name := ""
var _track_layout := ""
var _track_path := ""

var _throttle := 0.0
var _brake := 0.0
var _steer := 0.0
var _steer_target := 0.0
var _look_offset := Vector2.ZERO
## 转向联动视角的当前偏航（弧度），与 `_look_offset` 分开累计：前者跟随转向，
## 后者是陀螺仪/鼠标的自由视角，两者相加后再作用到相机。
var _steer_view_yaw := 0.0
## 自由视角无输入多久（秒）后开始自动回中——陀螺仪是角速度，积分必然漂，
## 不回中就会"晃完回不去"。切视角/重置由 `_camera_snap` 立即清零，这里管平时。
var _look_idle := 0.0
const LOOK_RECENTER_IDLE := 0.4
const LOOK_RECENTER_RATE := 3.5

var _camera_mode := CAMERA_CHASE
var _camera_snap := true

var _settings_layer: CanvasLayer
var _touch_slider: HSlider
## 触屏踏板布局的产物（空字典 = 当前用半屏风格）。
var _touch_pedals: Dictionary = {}
## 踏板专用画布：必须高于 HUD（HUD 是 layer 2），否则左下刹车会被遥测面板盖住、
## 右下油门会压在小地图下面，点得到的区域和看到的圆对不上。
var _pedal_layer: CanvasLayer
var _pedal_root: Control
var _started := false
## 加载页点了「返回大厅」/场景退出：分帧加载循环与后续车辆生成在下一个检查点退出。
var _load_cancelled := false

var _audio: FmodAudio
var _audio_ready := false

## 设置页的音量键 → FMOD 总线组。
const AUDIO_GROUPS := {
	"master_volume": "master",
	"engine_volume": "engine",
	"tyres_volume": "tyres",
	"effects_volume": "effects",
}

## 座舱仪表（Phase 12）。挂在车身节点下跟着车一起动；识别不到可动件时
## `enabled = false`，`update()` 直接返回——没有仪表的车模安静退回 HUD。
var _dash: Node3D


func _ready() -> void:
	Log.set_phase("drive")
	# 远平面 = 引擎的“距离 + 视锥”剔除边界；碰撞在 Jolt，不受影响。
	DisplayPipeline.apply_view_distance(_camera)
	_apply_safe_area()
	get_viewport().size_changed.connect(_apply_safe_area)
	GameInput.push_nav_handler(_handle_nav)
	GameInput.device_changed.connect(_on_device_changed)
	GameInput.gyro_changed.connect(_on_gyro_changed)
	GameSettings.changed.connect(_on_setting_changed)
	I18n.language_changed.connect(_on_language_changed)
	_camera_button.pressed.connect(_on_camera_pressed)
	_reset_button.pressed.connect(_on_reset_pressed)
	_settings_button.pressed.connect(_on_settings_pressed)
	_lobby_button.pressed.connect(_return_to_lobby)
	_menu_button.pressed.connect(_on_menu_pressed)
	_resume_button.pressed.connect(_on_resume_pressed)
	_loading_back_button.pressed.connect(_return_to_lobby)
	_brake_button.button_down.connect(func() -> void: InputHub.set_touch_brake(1.0))
	_brake_button.button_up.connect(func() -> void: InputHub.set_touch_brake(0.0))
	_throttle_button.button_down.connect(func() -> void: InputHub.set_touch_throttle(1.0))
	_throttle_button.button_up.connect(func() -> void: InputHub.set_touch_throttle(0.0))
	for button in [_resume_button, _camera_button, _reset_button, _settings_button, _lobby_button,
			_menu_button, _brake_button, _throttle_button]:
		button.focus_mode = Control.FOCUS_NONE
	# 加载期间隐藏触屏控件：踏板层比 HUD/加载遮罩更高（layer 3），不隐藏就能在
	# 加载画面里误触油门/刹车。`_started` 为真后再打开（见 `_start_session` 末尾）。
	_set_touch_visible(false)
	_build_touch_pedals()
	_build_touch_steering()
	_camera_mode = clampi(int(GameSettings.get_value("race", "camera", CAMERA_CHASE)),
			CAMERA_CHASE, CAMERA_HOOD)
	_camera_button.text = I18n.t(CAMERA_TEXTS[_camera_mode])
	_apply_shadows()
	_update_hint()
	_auto_hide_hint()
	_show_loading(I18n.t("正在准备赛道…"), 0.0)
	# 加载期间只画加载遮罩：把 3D 渲染关掉，否则每帧都在渲染越建越多的赛道模型
	# （Baku 4.6M 顶点真机实测：帧时间被 3D 提交占满，14 ms 的加载预算只占 ~30%
	# 占空，视觉阶段墙钟反而从 ~41 s 涨到 ~43 s）。恢复在末段预热帧（见
	# `_start_session` 末尾），遮罩撤掉前已渲染过完整一帧。
	get_viewport().disable_3d = true
	await _start_session()


## 切到后台（焦点丢失）暂停总线：窗口不在前台还轰油门很难受。
func _notification(what: int) -> void:
	if not _audio_ready or _settings_layer != null or (_actions != null and _actions.visible):
		return
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		_audio.set_paused(true)
	elif what == NOTIFICATION_APPLICATION_FOCUS_IN:
		_audio.set_paused(false)


func _exit_tree() -> void:
	_cancel_pending_load()
	if _audio_ready:
		_audio.stop_event("horn")
	GameInput.pop_nav_handler(_handle_nav)
	if get_tree() != null:
		get_tree().paused = false


func _apply_safe_area() -> void:
	SafeArea.apply(_safe)
	_place_control_menu()
	# 转屏后按钮直径要按新的短边重算（锚点会跟着走，尺寸不会）；
	# 滑杆的 inset 也跟着安全区一起同步，别只重建踏板。
	_build_touch_pedals()
	_build_touch_steering()


## 当前画布的安全区边距（画布像素），供踏板避让系统手势条。
func _touch_insets() -> Dictionary:
	return SafeArea.insets(_safe)


## 触屏控件（半屏踏板/滑杆 + 圆按钮）统一门控。加载中、设置页打开、非触屏设备
## 三者任一成立就全部隐藏，避免"设置页开着还能踩油门"和加载中误触。
func _set_touch_visible(visible: bool) -> void:
	var enabled := visible and GameInput.is_touch_device()
	_touch_layer.visible = enabled
	if _pedal_layer != null:
		_pedal_layer.visible = enabled
	if not enabled:
		InputHub.clear_touch()


## 每帧加载预算（微秒）：移动端用更大的预算换更短墙钟（仍每帧 `await process_frame`）。
static func _load_frame_budget_usec() -> int:
	var msec := TRACK_LOAD_FRAME_BUDGET_MSEC_MOBILE if RenderTier.is_mobile() \
			else TRACK_LOAD_FRAME_BUDGET_MSEC
	return int(msec * 1000.0)


# ---------------------------------------------------------------- 会话加载

func _start_session() -> void:
	var trace := OS.get_environment("VETTURA_LOAD_TRACE") == "1"
	var session_started := Time.get_ticks_usec()
	await get_tree().process_frame
	if not ClassDB.class_exists("WorldBody") or not ClassDB.class_exists("AcCar"):
		_show_error(I18n.t("GDExtension 未注册，无法加载赛道。"))
		return

	var track := _preferred_track()
	if String(track.get("path", "")).is_empty():
		_show_error(I18n.t("没有可用赛道。请把赛道放进模组目录里的 mods/。"))
		return
	_track_path = String(track.get("path", ""))
	var car_path := _preferred_car()
	if car_path.is_empty() or not DirAccess.dir_exists_absolute(car_path):
		_show_error(I18n.t("没有可用车辆。请先在大厅车辆库选择一辆车。"))
		return

	_show_loading(I18n.t("加载赛道：%s…", [track.get("name", "")]), 0.02)
	await get_tree().process_frame
	if _load_cancelled:
		return
	_world = WorldBody.new()
	_world.name = "WorldBody"
	add_child(_world)
	var loaded: bool = await _load_track_staged(_track_path, String(track.get("layout", "")))
	if not loaded:
		if _load_cancelled:
			return
		_show_error(I18n.t("赛道加载失败：%s", [_track_path]))
		return
	if _load_cancelled:
		return
	_apply_selected_weather()
	_track_name = String(track.get("name", ""))
	_track_layout = String(track.get("layout", ""))
	_set_progress(0.45)

	_show_loading(I18n.t("生成车辆…"), 0.55)
	await get_tree().process_frame
	if _load_cancelled:
		return
	var player_car_started := Time.get_ticks_usec()
	var ac := AcCar.new()
	if not ac.open(car_path):
		_show_error(I18n.t("车辆数据打不开：%s", [car_path]))
		return
	if _load_cancelled:
		return
	var player_open_usec := Time.get_ticks_usec() - player_car_started
	# 大厅/展厅里选的涂装（按车目录记忆）；没有记录就是原厂外观。
	ac.set_livery(GameSettings.skin_for_car(car_path))
	var staged_vehicles := _world_supports_staged_vehicles()
	var player_spawn_started := Time.get_ticks_usec()
	var car = null
	if staged_vehicles:
		car = _world.spawn_vehicle_on_grid_staged(ac, PLAYER_GRID_SLOT)
		if car == null:
			car = _world.spawn_vehicle_staged(ac)
	else:
		car = _world.spawn_vehicle_on_grid(ac, PLAYER_GRID_SLOT)
		if car == null:
			car = _world.spawn_vehicle(ac)
	if car == null:
		_show_error(I18n.t("车辆生成失败：%s", [car_path]))
		return
	var player_spawn_usec := Time.get_ticks_usec() - player_spawn_started
	_car = car
	_car_name = ac.display_name()
	if _car_name.is_empty():
		_car_name = car_path.get_file()
	var player_warm_started := Time.get_ticks_usec()
	_world.warm_up_vehicle(0)
	if trace:
		print("[drive] load trace vehicle player: open=%.1fms spawn=%.1fms warm=%.1fms" % [
				float(player_open_usec) / 1000.0,
				float(player_spawn_usec) / 1000.0,
				float(Time.get_ticks_usec() - player_warm_started) / 1000.0])
	if _load_cancelled:
		return
	_set_progress(0.62)

	var metas: Array = [{
		"node": _car,
		"name": _car_name,
		"brand": _car_brand(car_path),
		"model": _car_model(car_path, _car_name),
		"car_path": car_path,
		"is_player": true,
	}]

	var opponent_count := clampi(int(GameSettings.get_value("race", "opponents", 3)),
			0, MAX_OPPONENTS)
	if opponent_count > 0 and ClassDB.class_exists("AcCar"):
		var pool := _opponent_cars(car_path, opponent_count)
		var slot := 0
		for i in opponent_count:
			var ai_path: String = pool[i]
			var opponent_started := Time.get_ticks_usec()
			var ai_car := AcCar.new()
			if not ai_car.open(ai_path):
				continue
			var opponent_open_usec := Time.get_ticks_usec() - opponent_started
			var opponent_spawn_started := Time.get_ticks_usec()
			var grid := slot if slot < PLAYER_GRID_SLOT else slot + 1
			var body = null
			if staged_vehicles:
				body = _world.spawn_vehicle_on_grid_staged(ai_car, grid)
				if body == null:
					body = _world.spawn_vehicle_staged(ai_car)
			else:
				body = _world.spawn_vehicle_on_grid(ai_car, grid)
				if body == null:
					body = _world.spawn_vehicle(ai_car)
			if body == null:
				continue
			var opponent_spawn_usec := Time.get_ticks_usec() - opponent_spawn_started
			_opponents.append(body)
			var opponent_warm_started := Time.get_ticks_usec()
			_world.warm_up_vehicle(i + 1)
			if trace:
				print("[drive] load trace opponent %d: open=%.1fms spawn=%.1fms warm=%.1fms" % [
						i,
						float(opponent_open_usec) / 1000.0,
						float(opponent_spawn_usec) / 1000.0,
						float(Time.get_ticks_usec() - opponent_warm_started) / 1000.0])
			var ai_name := ai_car.display_name()
			metas.append({
				"node": body,
				"name": ai_name,
				"brand": _car_brand(ai_path),
				"model": _car_model(ai_path, ai_name),
				"car_path": ai_path,
				"is_player": false,
			})
			slot += 1
			_set_progress(0.62 + 0.02 * float(i + 1))
			await get_tree().process_frame
			if _load_cancelled:
				return

	# 车辆视觉分帧补齐（每台车 ~1 s 的 KN5 实例化不再阻塞加载画面）；
	# 全部建完再 `_setup_dash()`，否则仪表扫描时车模节点还不存在。
	if staged_vehicles and not _load_cancelled:
		var pump_started := Time.get_ticks_usec()
		await _finish_vehicle_visuals()
		if trace:
			print("[drive] load trace vehicle visuals: %.1fms" % [
					float(Time.get_ticks_usec() - pump_started) / 1000.0])
		if _load_cancelled:
			return
	_setup_dash()

	_camera_mode = clampi(int(GameSettings.get_value("race", "camera", CAMERA_CHASE)),
			CAMERA_CHASE, CAMERA_HOOD)
	_camera_button.text = I18n.t(CAMERA_TEXTS[_camera_mode])
	_camera_snap = true
	# 加载末段拆成单独两帧：音频初始化（~0.3 s）与 HUD 创建（~0.1 s）不再和车辆
	# 收尾挤在同一帧里，进度条与提示文字各自推进（首帧不抖，§13）。
	_show_loading(I18n.t("正在准备音频…"), 0.97)
	await get_tree().process_frame
	if _load_cancelled:
		return
	var audio_started := Time.get_ticks_usec()
	_setup_audio(car_path, ac)
	if trace:
		print("[drive] load trace audio: %.1fms" % [
				float(Time.get_ticks_usec() - audio_started) / 1000.0])
	_show_loading(I18n.t("正在准备界面…"), 0.99)
	await get_tree().process_frame
	if _load_cancelled:
		return
	_cars_meta = metas
	var hud_started := Time.get_ticks_usec()
	_spawn_hud(true)
	if trace:
		print("[drive] load trace hud: %.1fms" % [
				float(Time.get_ticks_usec() - hud_started) / 1000.0])
	# 预热帧：_started 置真后先让 `_process` / 首帧渲染提交跑一帧（相机、音频、
	# HUD 第一次更新与着色器/资源提交），再撤掉加载遮罩，避免"进得去"之后第一帧
	# 才集中卡一下。`warm_up_vehicle` 已在生成车辆时完成，不占这一帧。
	_started = true
	_set_touch_visible(true)
	_set_progress(0.995)
	# 恢复 3D 并等一帧：这一帧在遮罩后面完成完整画面渲染（含首次资源/着色器提交），
	# 再撤遮罩，避免“进得去”后第一帧才卡一下。
	get_viewport().disable_3d = false
	await get_tree().process_frame
	if _load_cancelled or not is_inside_tree():
		return
	_set_progress(1.0)
	_loading.visible = false
	if trace:
		print("[drive] load trace end: since_session=%.1fms" % [
				float(Time.get_ticks_usec() - session_started) / 1000.0])
	_update_hint()
	print("[drive] ready car=%s track=%s layout=%s vehicles=%d opponents=%d"
			% [_car_name, _track_name, _track_layout, _world.vehicle_count(), _opponents.size()])


## 当前扩展是否提供分帧车辆视觉 API（旧扩展退回同步 `spawn_vehicle*`）。
func _world_supports_staged_vehicles() -> bool:
	return _world != null and _world.has_method("spawn_vehicle_on_grid_staged") \
			and _world.has_method("spawn_vehicle_staged") \
			and _world.has_method("step_vehicle_visuals") \
			and _world.has_method("vehicle_visuals_progress")


## 逐帧完成所有车辆（玩家 + 对手）的视觉构建：每帧最多 8 ms 预算、每次 4 个 KN5
## 节点；进度条从 0.62 推进到 0.97。取消时直接返回（场景即将销毁）。
func _finish_vehicle_visuals() -> void:
	var frame_budget_usec := _load_frame_budget_usec()
	var base := 0.62 + 0.02 * float(_opponents.size())
	var trace := OS.get_environment("VETTURA_LOAD_TRACE") == "1"
	var calls := 0
	var max_step_usec := 0
	while true:
		if _load_cancelled or not is_inside_tree():
			_load_cancelled = true
			return
		var frame_start := Time.get_ticks_usec()
		var done := false
		while not done:
			var step_started := Time.get_ticks_usec()
			done = _world.step_vehicle_visuals(TRACK_LOAD_STEP_TASKS)
			var step_usec := Time.get_ticks_usec() - step_started
			calls += 1
			if step_usec > max_step_usec:
				max_step_usec = step_usec
			if _load_cancelled:
				break
			if Time.get_ticks_usec() - frame_start >= frame_budget_usec:
				break
		_set_progress(base + (0.97 - base) * float(_world.vehicle_visuals_progress()))
		if _load_cancelled:
			return
		if done:
			break
		await get_tree().process_frame
	if trace:
		print("[drive] load trace vehicle steps: calls=%d max_step=%.1fms" % [
				calls, float(max_step_usec) / 1000.0])


## 加载赛道：物理与 AI 线先就绪，赛道视觉模型用 Rust 的分帧构建器逐帧补齐。
## 旧版扩展没有分帧 API 时退回一次性 `load_track`（行为不变）。
## 返回 `false` 只表示赛道确实加载失败；被取消时同时置 `_load_cancelled`。
func _load_track_staged(path: String, layout: String) -> bool:
	var trace := OS.get_environment("VETTURA_LOAD_TRACE") == "1"
	if not _world.has_method("load_track_physics") \
			or not _world.has_method("start_track_visual") \
			or not _world.has_method("step_track_visual"):
		return _world.load_track(path, layout)
	# 第一步：解析 / Jolt 世界 / AI 线（仍然同步，但已是"可进入"的最小集）。
	var physics_start := Time.get_ticks_usec()
	if not _world.load_track_physics(path, layout):
		return false
	var physics_usec := Time.get_ticks_usec() - physics_start
	if _load_cancelled:
		return false
	if not _world.start_track_visual():
		return true
	var visual_start := Time.get_ticks_usec()
	var visual_calls := 0
	var max_step_usec := 0
	var frame_budget_usec := _load_frame_budget_usec()
	while true:
		if _load_cancelled or not is_inside_tree():
			_world.cancel_track_visual()
			_load_cancelled = true
			return false
		var frame_start := Time.get_ticks_usec()
		var done := false
		# 每帧最多花 TRACK_LOAD_FRAME_BUDGET_MSEC 推进视觉构建，然后让出主线程。
		while not done:
			var step_start := Time.get_ticks_usec()
			done = _world.step_track_visual(TRACK_LOAD_STEP_TASKS)
			var step_usec := Time.get_ticks_usec() - step_start
			visual_calls += 1
			if step_usec > max_step_usec:
				max_step_usec = step_usec
			if _load_cancelled:
				break
			if Time.get_ticks_usec() - frame_start >= frame_budget_usec:
				break
		_set_progress(0.06 + 0.39 * float(_world.track_visual_progress()))
		if _load_cancelled:
			_world.cancel_track_visual()
			return false
		if done:
			break
		await get_tree().process_frame
	if trace:
		print("[drive] load trace: physics=%.1fms visual=%.1fms steps=%d max_step=%.1fms" % [
				float(physics_usec) / 1000.0,
				float(Time.get_ticks_usec() - visual_start) / 1000.0,
				visual_calls,
				float(max_step_usec) / 1000.0])
	return true


## 取消进行中的分帧加载（加载页返回 / 场景退出时）：视觉容器的半成品立即撤掉。
func _cancel_pending_load() -> void:
	_load_cancelled = true
	if _world != null and is_instance_valid(_world) \
			and _world.has_method("cancel_track_visual"):
		_world.cancel_track_visual()


## 创建/替换 HUD。`restart_countdown = false` 用于切换风格：不重置比赛节奏。
func _spawn_hud(restart_countdown: bool) -> void:
	if _hud != null and is_instance_valid(_hud):
		_hud.queue_free()
	_hud = HudManager.create_hud()
	if _hud == null:
		Log.race_error("[drive] 没有可用的 HUD 风格")
		return
	_hud_host.add_child(_hud)
	_hud.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	if _world != null and not _cars_meta.is_empty():
		_hud.setup(_world, _cars_meta)
	if restart_countdown:
		_start_countdown(3.0)
		_race_pending = true
	print("[drive] HUD style=%s" % HudManager.current_id())


## 座舱仪表：按节点名约定识别可动件（指针 / LED 排 / 数码屏锚点）挂到车身下；
## 车模里没有就什么都不做——不报错、不黑屏。
func _setup_dash() -> void:
	if _car == null or not is_instance_valid(_car):
		return
	_dash = DashInstruments.new()
	_dash.name = "DashInstruments"
	_car.add_child(_dash)
	_dash.setup(_car, _car)
	Log.info("[drive] dash needles=%d leds=%d screens=%d"
			% [_dash.needle_count, _dash.led_count, _dash.screen_count], "race")


## 绿灯那一刻拉起本地赛会：倒计时期间车是停的，提前起会立刻判「停在赛道上」。
func _sync_local_race() -> void:
	if _world == null:
		return
	# 周末换节：赛会已经建好但没 arm，倒计时一结束就放行。
	if _weekend_arm_pending:
		# 倒计时没走完、或者预约的开赛时刻还没到，都继续等。
		if _countdown_active() or _world.weekend_opens_in() > 0.0:
			return
		_weekend_arm_pending = false
		_world.arm_race()
		return
	if not _race_pending:
		return
	if _countdown_active():
		return
	_race_pending = false
	if _opponents.is_empty() or _world.race_active():
		return
	var weekend := String(GameSettings.get_value("race", "weekend", ""))
	if not weekend.is_empty():
		_world.set_weekend(weekend)
		if _world.start_weekend():
			var opens_in := _world.weekend_opens_in()
			if opens_in > 0.0:
				# 第一节预约开赛：车已摆在格上，到点由 `_sync_local_race` 放行。
				_weekend_arm_pending = true
				_flash_hint(I18n.t("周末：%s · 距第 1 节 %d 分钟", [
						_world.weekend_info().get("name", weekend), int(opens_in / 60.0)]), 6.0)
				return
			# 第一节没有单独的倒计时，直接放行。
			_world.arm_race()
			_flash_hint(I18n.t("周末：%s · 第 1 节", [_world.weekend_info().get("name", weekend)]), 5.0)
			return
		Log.race_warn("[drive] 周末清单没起来，退回单节比赛")
		# 清单被删/改坏时清掉设置，别每次开局都撞一次同样的错。
		GameSettings.set_value("race", "weekend", "")
	var ruleset := String(GameSettings.get_value("race", "ruleset", "gt3"))
	var session := String(GameSettings.get_value("race", "session", "race"))
	var laps := maxi(1, int(GameSettings.get_value("race", "laps", 3)))
	var minutes := maxi(0, int(GameSettings.get_value("race", "minutes", 0)))
	_world.set_race_ruleset(ruleset)
	_world.set_race_session(session)
	if not _world.start_race_ex(laps, minutes * 60.0):
		Log.race_warn("[drive] 本地赛会没有启动（缺 AI 线？）")


## 周末推进：一节跑完 → 停一会儿 → 换节 → 倒计时 → arm。
##
## 状态全在 native 侧（`weekend_ready` / `weekend_advance`），这里只管节奏和提示。
func _tick_weekend(delta: float) -> void:
	if _world == null or not _world.weekend_active():
		return
	if not _world.weekend_ready():
		return
	if _weekend_cooldown < 0.0:
		# 刚结算：进间场，提示一次。之后每帧只递减冷却，不再刷提示条。
		_weekend_cooldown = WEEKEND_INTERMISSION_S
		var info: Dictionary = _world.weekend_info()
		# 预约开赛比间场久：直接把冷却拉到开赛时刻，别让「下一节」白闪一下就没了。
		var opens_in := _world.weekend_opens_in()
		if opens_in > _weekend_cooldown:
			_weekend_cooldown = opens_in
		var next := String(info.get("next", ""))
		if next.is_empty():
			_flash_hint(I18n.t("周末结束：%s", [info.get("name", "")]), WEEKEND_INTERMISSION_S)
		elif opens_in > 0.0:
			_flash_hint(I18n.t("下一节 %s · 距开赛 %d 分钟", [next, int(opens_in / 60.0)]), 6.0)
		else:
			_flash_hint(I18n.t("本节结束 · 下一节 %s", [next]), WEEKEND_INTERMISSION_S)
		return
	_weekend_cooldown = maxf(0.0, _weekend_cooldown - delta)
	# 预约开赛还没到点（服务端也可以中途改）：停在间场，HUD 标题带倒计时。
	if _world.weekend_opens_in() > 0.0:
		return
	if _weekend_cooldown <= 0.0:
		_advance_weekend()


func _advance_weekend() -> void:
	# 回到「还没进间场」：下一节结算时重新开始等。
	_weekend_cooldown = -1.0
	if not _world.weekend_advance():
		if not _world.weekend_active():
			print("[drive] 周末跑完了")
		return
	_camera_snap = true
	_start_countdown(3.0)
	_weekend_arm_pending = true


## 临时占用底部提示条；`seconds` 到点自动收起。
func _flash_hint(text: String, seconds: float) -> void:
	if _hint_label == null:
		return
	_hint_serial += 1
	var serial := _hint_serial
	_hint_label.text = text
	_hint_label.visible = true
	await get_tree().create_timer(seconds, true).timeout
	if serial == _hint_serial and _hint_label != null:
		_hint_label.visible = false


func _hud_blocked() -> bool:
	if _settings_layer != null:
		return true
	return _countdown_active()


## 倒计时是 HUD 风格的可选能力：没有实现的风格直接跳过，不打断比赛流程。
func _countdown_active() -> bool:
	if _hud == null or not _hud.has_method("countdown_active"):
		return false
	return bool(_hud.call("countdown_active"))


func _start_countdown(seconds: float) -> void:
	if _hud != null and _hud.has_method("start_countdown"):
		_hud.call("start_countdown", seconds)


func _opponent_cars(player_path: String, count: int) -> Array[String]:
	var result: Array[String] = []
	var cars := ModLibrary.cars()
	for entry in cars:
		if result.size() >= count:
			break
		var path := String(entry.path)
		if path == player_path:
			continue
		result.append(path)
	while result.size() < count:
		result.append(player_path)
	return result


func _car_json(car_path: String) -> Dictionary:
	var path := car_path.path_join("ui").path_join("ui_car.json")
	if not FileAccess.file_exists(path):
		return {}
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	return parsed if parsed is Dictionary else {}


func _car_brand(car_path: String) -> String:
	var data := _car_json(car_path)
	var brand := String(data.get("brand", "")).strip_edges()
	if brand.is_empty():
		brand = String(data.get("manufacturer", "")).strip_edges()
	return brand


func _car_model(car_path: String, display_name: String) -> String:
	var data := _car_json(car_path)
	var brand := _car_brand(car_path)
	var model := String(data.get("name", "")).strip_edges()
	if model.is_empty():
		model = display_name
	# 去掉重复的品牌前缀（"Ferrari 488" → "488"）。
	if not brand.is_empty() and model.to_lower().begins_with(brand.to_lower()):
		model = model.substr(brand.length()).strip_edges()
	var year := int(data.get("year", 0))
	if year > 1900 and not model.contains(str(year)):
		model = "%s '%02d" % [model, year % 100]
	return model


func _preferred_car() -> String:
	var path := String(GameSettings.get_value("garage", "car_path", ""))
	if not path.is_empty() and DirAccess.dir_exists_absolute(path):
		return path
	if DirAccess.dir_exists_absolute(DEFAULT_CAR_DIR):
		return DEFAULT_CAR_DIR
	var cars := ModLibrary.cars()
	return cars[0].path if not cars.is_empty() else ""


func _preferred_track() -> Dictionary:
	var path := String(GameSettings.get_value("race", "track_path", ""))
	var layout := String(GameSettings.get_value("race", "track_layout", ""))
	var entry = ModLibrary.find(path)
	if entry == null or entry.kind != "track":
		entry = _default_track_entry()
		path = entry.path if entry != null else ""
		layout = String(entry.default_layout) if entry != null else ""
	elif entry.layouts.is_empty():
		layout = ""
	elif not entry.layouts.has(layout):
		layout = String(entry.default_layout)
	return {
		"path": path,
		"layout": layout,
		"name": String(entry.display_name) if entry != null else "",
	}


func _default_track_entry():
	var tracks := ModLibrary.tracks()
	if tracks.is_empty():
		return null
	for entry in tracks:
		if FileAccess.file_exists(entry.path.path_join("ai/fast_lane.ai")):
			return entry
	return tracks[0]


func _show_loading(text: String, progress: float) -> void:
	_loading.visible = true
	_loading_label.text = text
	_loading_bar.value = clampf(progress, 0.0, 1.0) * 100.0
	# 加载中也能点「返回大厅」取消：分帧后主线程每帧都会让出，按钮能收到输入。
	_loading_back_button.visible = true


func _set_progress(value: float) -> void:
	_loading_bar.value = clampf(value, 0.0, 1.0) * 100.0


func _show_error(message: String) -> void:
	Log.race_error("[drive] " + message)
	_loading.visible = true
	_loading_label.text = message
	_loading_bar.value = 0.0
	_loading_back_button.visible = true
	_loading_back_button.grab_focus()


# ---------------------------------------------------------------- 每帧

func _process(delta: float) -> void:
	if not _started or _car == null:
		return
	_update_audio()
	_update_camera(delta)
	_sync_horn()
	if _dash != null and is_instance_valid(_dash):
		_dash.update(delta)
	if _hud != null:
		_hud.set_drive_input(_throttle, _brake, _steer)


func _physics_process(delta: float) -> void:
	if not _started or _car == null:
		return
	_update_input(delta)
	_sync_local_race()
	_tick_weekend(delta)
	_update_opponents()


func _steer_view_strength() -> float:
	return clampf(float(GameSettings.get_value("input", "steer_view_strength", 0.5)),
			0.0, 1.0)


## 座舱内转向联动视角开启时由它独占相机；车后/前机盖不生效（仍可自由环视）。
func _auto_apex_active() -> bool:
	return _camera_mode == CAMERA_COCKPIT and _steer_view_strength() > 0.0


## 转向联动视角的目标偏航（弧度）。纯函数，便于冒烟验证防抖曲线：
## - 舵量中心 10% 死区完全不跟踪（抹掉体感倾斜/手部微抖）；
## - 死区外用 smoothstep 柔化，小舵量只给很小的偏航，满舵才到最大角度；
## - 朝弯心的方向沿用驾驶语义（`_steer` 正值 = 左）。
static func steer_view_target(drive_signal: float, strength: float) -> float:
	var gain := clampf(strength, 0.0, 1.0)
	var magnitude := absf(drive_signal)
	if gain <= 0.0 or magnitude <= STEER_VIEW_DEADZONE:
		return 0.0
	var normalized := clampf((magnitude - STEER_VIEW_DEADZONE) / (1.0 - STEER_VIEW_DEADZONE),
			0.0, 1.0)
	var shaped := normalized * normalized * (3.0 - 2.0 * normalized)
	return signf(drive_signal) * shaped * STEER_VIEW_MAX_YAW * gain


## 转向联动视角的一阶低通（建立 2/s、回中 3/s；带极小值归零，避免尾数长期漂）。
static func steer_view_next(current: float, target: float, delta: float) -> float:
	var rate := STEER_VIEW_BUILD_RATE if absf(target) > absf(current) else STEER_VIEW_RETURN_RATE
	var next := lerpf(current, target, 1.0 - exp(-rate * maxf(delta, 0.0)))
	if absf(next) < 0.001:
		return 0.0
	return next


func _update_input(delta: float) -> void:
	# 唯一输入出口：这里没有 `Input.*`。轴整形、多设备合并、换挡边沿都在
	# `InputHub` → `vettura-controls`，场景只消费语义。
	var blocked: bool = _hud_blocked()
	_throttle = 0.0 if blocked else InputHub.throttle
	_brake = 0.0 if blocked else InputHub.brake
	var steer := 0.0 if blocked else InputHub.steer
	_steer_target = clampf(steer, -1.0, 1.0)
	# 模拟量直接跟手；只有数字输入才走斜坡（见 `STEER_DIGITAL_RATE`）。
	_steer = _steer_target if InputHub.steer_is_analog() \
			else lerpf(_steer, _steer_target, 1.0 - exp(-STEER_DIGITAL_RATE * delta))

	var steer_view := clampf(float(GameSettings.get_value("input", "steer_view_strength", 0.5)),
			0.0, 1.0)
	# 座舱 + 转向联动开启：由自动看弯心独占视角，手动/右摇杆/陀螺仪自由视角
	# 一律不接收、旧偏移清空——绝不把两套偏航叠在一起。
	var auto_apex := not blocked and _camera_mode == CAMERA_COCKPIT and steer_view > 0.0
	var look_input := false
	if not blocked and not auto_apex:
		var look: Vector2 = InputHub.look
		if look.length() > 0.18:
			_look_offset += look * delta * 1.8
			look_input = true
	if not auto_apex and InputHub.look_delta.length_squared() > 1.0e-8:
		_look_offset += InputHub.look_delta
		look_input = true

	# 自动回中：陀螺仪停了/鼠标松了之后，视角平滑回到正前方。
	if auto_apex:
		_look_offset = Vector2.ZERO
		_look_idle = 0.0
	elif look_input:
		_look_idle = 0.0
	else:
		_look_idle += delta
		if _look_idle >= LOOK_RECENTER_IDLE:
			_look_offset = _look_offset.lerp(Vector2.ZERO,
					1.0 - exp(-LOOK_RECENTER_RATE * delta))

	# 转向联动视角：满舵时看向弯心，只对座舱生效。车后机位绕车画圆，镜头不该自转，
	# 再叠偏航就成了「一打方向镜头跟着甩」；前机盖/绕车也不加。强度 0 = 关。
	var link_active := not blocked and steer_view > 0.0 \
			and _camera_mode == CAMERA_COCKPIT
	var target_yaw := 0.0
	if link_active:
		# 只用最终生效的 `_steer`（InputHub 已合并触屏/手柄/键盘/体感倾角，并过
		# 了陀螺仪死区、灵敏度与响应速度平滑）。旧实现拿原始 `GameInput.tilt`
		# 跟 `_steer` 比大小，体感时几乎总是切到未滤波的原始倾角 → 镜头高频抖。
		target_yaw = steer_view_target(_steer, steer_view)
	_steer_view_yaw = steer_view_next(_steer_view_yaw, target_yaw, delta)
	_look_offset.x = clampf(_look_offset.x, -LOOK_YAW_LIMIT, LOOK_YAW_LIMIT)
	_look_offset.y = clampf(_look_offset.y, -LOOK_PITCH_LIMIT, LOOK_PITCH_LIMIT)

	var abs_on := bool(GameSettings.get_value("race", "abs", true))
	var tc_on := bool(GameSettings.get_value("race", "tc", true))
	# 送**整帧**而不是挑几个标量：离合、换挡边沿、手刹、DRS 都不会在边界上被丢掉。
	if blocked:
		_car.apply_frame(InputHub.neutral_frame(abs_on, tc_on))
	else:
		_car.apply_frame(InputHub.vehicle_frame(abs_on, tc_on))


func _update_opponents() -> void:
	var blocked: bool = _hud_blocked()
	var abs_on := bool(GameSettings.get_value("race", "abs", true))
	var tc_on := bool(GameSettings.get_value("race", "tc", true))
	for i in _opponents.size():
		var body: VehicleBody = _opponents[i]
		if body == null or not is_instance_valid(body):
			continue
		if blocked:
			body.set_controls(0.0, 0.0, 0.0, false, false, abs_on, tc_on)
			continue
		var input: PackedFloat32Array = _world.ai_controls(i + 1)
		if input.size() < 3:
			continue
		body.set_controls(input[0], input[1], input[2], false, false, abs_on, tc_on)


## 引擎声是可选的：插件没加载、车模没有 bank 时只警告，驾驶照常。
func _setup_audio(car_path: String, ac_car = null) -> void:
	if not ClassDB.class_exists("FmodServer"):
		return
	_audio = FmodAudio.new()
	add_child(_audio)
	if not _audio.start(96):
		Log.race_warn("[drive] FMOD 未启动：%s" % _audio.last_error())
		return
	# 总线/master bank：内置资源在 user://mods/bundled/audio/，开发机上可能没有。
	if not _audio.use_bundled_master_bank():
		Log.race_warn("[drive] 没找到内置 common.bank，音频会退回默认落点")
	if not _audio.load_car_path(car_path, ac_car):
		Log.race_warn("[drive] 车模声效加载失败：%s" % _audio.last_error())
		return
	# 限转触发要用断油转速（车辆 spec 里的值，不是拍的红线）。
	if _car != null:
		_audio.set_redline_rpm(_car.redline_rpm())
	if not _audio.set_view(_camera_mode == CAMERA_COCKPIT):
		Log.race_warn("[drive] 视角切换失败：%s" % _audio.last_error())
		return
	_audio_ready = true
	_apply_audio_volumes()
	Log.info("audio on: %s" % _audio.summary(), "audio")


## 喇叭：按住响、松开停。暂停/开设置时树会停，所以那时也要主动松开，否则一直响。
func _sync_horn() -> void:
	if not _audio_ready:
		return
	if Input.is_action_just_pressed("game_horn"):
		_audio.start_event("horn")
	elif Input.is_action_just_released("game_horn"):
		_audio.stop_event("horn")


## 把设置页的四档音量铺到 FMOD 总线组（主音量也作用于车声）。
func _apply_audio_volumes() -> void:
	if not _audio_ready:
		return
	for key: String in AUDIO_GROUPS:
		_audio.set_volume(String(AUDIO_GROUPS[key]),
				float(GameSettings.get_value("audio", key, 1.0)))


func _update_audio() -> void:
	if not _audio_ready:
		return
	var rpm := _car.engine_rpm()
	var load := clampf(_throttle * (0.4 + 0.6 * (1.0 - clampf(rpm / 9000.0, 0.0, 1.0))),
			0.0, 1.0)
	_audio.set_vehicle_state({
		"rpm": rpm,
		"throttle": _throttle,
		"load": load,
		"speed": _car.speed_kmh(),
		"gear": _car.gear(),
		"slip": _car.max_wheel_slip_angle(),
		"brake": _brake,
		"tyre_load": _car.tyre_load_norm(),
		"turbo_bar": _car.turbo_bar(),
	})
	# `distance_scale` 落到 FMOD 的 rolloff scale：座舱贴着车用 1.0，外部机位离车
	# ~6 m，放大到 2.0 保持近场响度。TV / 自由相机用官方 `DISTANCE_SCALE=7`。
	var near_scale := 1.0 if _camera_mode == CAMERA_COCKPIT else 2.0
	# 位姿一起给：`Event Cone Angle` / `Distance` 是 FMOD 用朝向算出来的内置参数。
	_audio.set_spatial(_car.global_transform, _camera.global_transform, near_scale)
	_audio.set_occlusion(_audio_occlusion())


## 相机与车之间被赛道/护栏挡住时压低直达声。
##
## AC 用 FMOD 几何算遮挡，我们用 Jolt 射线查（`WorldBody.occlusion`）：座舱里听者
## 就在车里，不查；车外机位命中任何静态几何就按 0.7 处理（约 −10 dB）。
func _audio_occlusion() -> float:
	if _camera_mode == CAMERA_COCKPIT or _world == null or _car == null:
		return 0.0
	if _world.occlusion(_camera.global_position, _car.global_position, _car) > 0.5:
		return 0.7
	return 0.0


## 座舱用 `_int` 采样、车外用 `_ext` 采样；切换只影响选样，不重建混音。
func _sync_audio_view() -> void:
	if not _audio_ready:
		return
	_audio.set_view(_camera_mode == CAMERA_COCKPIT)


## 车后视角的绕车公转机位（车局部→世界）：自由视角只改变机位绕车身的仰角/方位。
## 先绕车局部右轴俯仰，再绕车局部竖轴偏航；机位到 `CHASE_PIVOT_LOCAL` 的距离恒定。
static func _chase_orbit_position(t: Transform3D, look: Vector2) -> Vector3:
	var yaw := -clampf(look.x, -LOOK_YAW_LIMIT, LOOK_YAW_LIMIT)
	var pitch := -clampf(look.y, CHASE_MIN_PITCH, LOOK_PITCH_LIMIT)
	var rotate := Basis(Vector3.UP, yaw) * Basis(Vector3.RIGHT, pitch)
	return t * (CHASE_PIVOT_LOCAL + rotate * (CHASE_CAMERA_LOCAL - CHASE_PIVOT_LOCAL))


## 车后视角注视点：从**当前机位**指向车中心，再绕视线右轴抬起固定构图角。
## 不用车头朝向，也不用固定世界点：机位滞后/绕车转时车中心始终落在画面同一位置，
## 只有观察方向在变——这是「以车本身为轴」而不是「以车后机位为轴」的关键。
func _chase_look_target(t: Transform3D) -> Vector3:
	var aim := t * CHASE_PIVOT_LOCAL
	var to_car := aim - _camera.global_position
	if to_car.length() < 0.5:
		# 第一帧 / 切视角瞬间机位还没站好：直接看车，别用退化方向算注视点。
		return aim
	to_car = to_car.normalized()
	var right := to_car.cross(Vector3.UP)
	if right.length_squared() < 1.0e-6:
		right = _camera.global_transform.basis.x
	else:
		right = right.normalized()
	return _camera.global_position + to_car.rotated(right, CHASE_LOOK_LIFT) * 20.0


func _update_camera(delta: float) -> void:
	if _car == null:
		return
	var t := _car.global_transform
	var auto_apex := _auto_apex_active()
	var target_position := _camera.global_position
	var look_target := t * Vector3(0.0, 0.8, -12.0)

	match _camera_mode:
		CAMERA_COCKPIT:
			target_position = t * COCKPIT_EYE
			look_target = t * Vector3(0.0, 0.95, -20.0)
			_camera_snap = true
		CAMERA_HOOD:
			target_position = t * Vector3(0.0, 0.72, -0.85)
			look_target = t * Vector3(0.0, 0.68, -22.0)
			_camera_snap = true
		_:
			# 车后视角：默认机位在车后 (0,1.45,2.95)，位置走一阶滞后；自由视角
			# 把机位绕车身轴公转（不是相机原地自转），车仍在同一构图位置。
			target_position = _chase_orbit_position(t, _look_offset)
			# 注视点依赖更新后的机位（见下方），否则 snap/滞后时仍按旧机位算，
			# 车会在画面里偏一下。
			look_target = target_position

	if _camera_snap:
		_camera.global_position = target_position
		_camera_snap = false
	else:
		_camera.global_position = _camera.global_position.lerp(
				target_position, 1.0 - exp(-9.0 * delta))
	if _camera_mode == CAMERA_CHASE:
		look_target = _chase_look_target(t)
	_camera.look_at(look_target, Vector3.UP)
	if _camera_mode != CAMERA_CHASE and not auto_apex \
			and _look_offset.length_squared() > 1.0e-6:
		# 座舱/前机盖：镜头本来就在车身里，自由视角是"头在原地转"，
		# 轴心就是眼位；只有车后视角改成绕车公转（见 `_chase_orbit_position`）。
		_camera.rotate_object_local(Vector3.UP, -_look_offset.x)
		_camera.rotate_object_local(Vector3.RIGHT, -_look_offset.y)
	# "看弯心"只给座舱视角：车后视角必须保持不自转（见 `_chase_look_target`），
	# 再叠一层偏航就成了玩家说的"一打方向镜头就跟着甩"。
	if auto_apex and absf(_steer_view_yaw) > 1.0e-6:
		_camera.rotate_object_local(Vector3.UP, -_steer_view_yaw)

	var fov := CHASE_FOV
	var near := 0.05
	if _camera_mode == CAMERA_COCKPIT:
		fov = COCKPIT_FOV
		near = COCKPIT_NEAR
	elif _camera_mode == CAMERA_HOOD:
		fov = 78.0
	_camera.fov = fov
	_camera.near = near


func _auto_hide_hint() -> void:
	await get_tree().create_timer(14.0, true).timeout
	if _hint_label != null:
		_hint_label.visible = false


func _update_hint() -> void:
	if _hint_label == null:
		return
	var text := GameInput.hint_text()
	if GameInput.is_touch_device() and GameSettings.get_value("input", "touch_steering", true):
		text += "\n" + I18n.t("底部滑杆转向")
	if GameInput.gyro_steering_active():
		text += "\n" + I18n.t("倾斜设备转向（灵敏度/死区/上限/速度在 设置 → 输入 里调）")
	var suffix := "\n" + I18n.t("MFD：← → 翻页，↑ ↓ 调整（或点击箭头）")
	if _hud != null and _hud.has_method("hint_suffix"):
		suffix = String(_hud.call("hint_suffix"))
	text += suffix
	_hint_label.text = text


# ---------------------------------------------------------------- 输入 / 相机

func _unhandled_input(event: InputEvent) -> void:
	if _settings_layer != null:
		return
	if event.is_action_pressed("game_camera_next"):
		_on_camera_pressed()
		get_viewport().set_input_as_handled()
		return
	if event.is_action_pressed("game_reset_car"):
		_on_reset_pressed()
		get_viewport().set_input_as_handled()
		return
	if event.is_action_pressed("game_hud_next"):
		HudManager.cycle()
		get_viewport().set_input_as_handled()
		return
	# 底盘调校页：T 键。控件由车模 setup.ini 动态生成，围场封闭后自动禁用。
	if event is InputEventKey and event.pressed and event.keycode == KEY_T:
		_open_setup_popup()
		get_viewport().set_input_as_handled()
		return
	var motion := event as InputEventMouseMotion
	if motion != null and (motion.button_mask & MOUSE_BUTTON_MASK_LEFT) != 0:
		# 座舱 + 转向联动视角开启：自动看弯心独占视角，拖动不再叠加。
		if _auto_apex_active():
			get_viewport().set_input_as_handled()
			return
		_look_offset += Vector2(-motion.relative.x, -motion.relative.y) * 0.003
		_look_offset.x = clampf(_look_offset.x, -LOOK_YAW_LIMIT, LOOK_YAW_LIMIT)
		_look_offset.y = clampf(_look_offset.y, -LOOK_PITCH_LIMIT, LOOK_PITCH_LIMIT)
		# 鼠标拖动也算自由视角输入：不重置空闲计时的话，按住超过 0.4 s 后
		# 自动回中会和拖动同时发力，表现为"越拖越回弹"。
		_look_idle = 0.0
		get_viewport().set_input_as_handled()


func _open_setup_popup() -> void:
	if _world == null or _settings_layer != null:
		return
	_throttle = 0.0
	_brake = 0.0
	InputHub.clear_touch()
	if _audio_ready:
		_audio.stop_event("horn")
	if _car != null:
		_car.set_controls(0.0, 0.0, 0.0, false, false,
				bool(GameSettings.get_value("race", "abs", true)),
				bool(GameSettings.get_value("race", "tc", true)))
	var popup := Control.new()
	popup.set_script(preload("res://game/setup_popup.gd"))
	popup.process_mode = Node.PROCESS_MODE_ALWAYS
	_settings_layer = CanvasLayer.new()
	_settings_layer.layer = SETTINGS_LAYER
	add_child(_settings_layer)
	_settings_layer.add_child(popup)
	popup.configure(_world, 0)
	popup.closed.connect(_close_settings)
	if get_tree() != null:
		get_tree().paused = true
	_set_touch_visible(false)


func _on_camera_pressed() -> void:
	if _actions.visible:
		_set_control_menu_open(false)
	_camera_mode = (_camera_mode + 1) % CAMERA_TEXTS.size()
	_camera_button.text = I18n.t(CAMERA_TEXTS[_camera_mode])
	_look_offset = Vector2.ZERO
	_steer_view_yaw = 0.0
	_look_idle = 0.0
	_camera_snap = true
	GameSettings.set_value("race", "camera", _camera_mode)
	GameSettings.save()
	_sync_audio_view()
	GameInput.vibrate(0.1, 0.15, 0.25)


func _on_reset_pressed() -> void:
	if _actions.visible:
		_set_control_menu_open(false)
	if _world == null or _car == null:
		return
	_world.reset_lap_timer()
	# 周末：重跑当前这一节（重新摆格 + 倒计时），进度不能因为一次失误清零。
	if _world.weekend_active():
		if _world.weekend_ready():
			return
		_weekend_cooldown = -1.0
		if _world.restart_weekend_session():
			_camera_snap = true
			_start_countdown(3.0)
			_weekend_arm_pending = true
			return
	_world.stop_race()
	_world.reset_vehicle(_car)
	for body in _opponents:
		if body != null and is_instance_valid(body):
			_world.reset_vehicle(body)
	_throttle = 0.0
	_brake = 0.0
	_steer = 0.0
	_steer_target = 0.0
	InputHub.clear_touch()
	_look_offset = Vector2.ZERO
	_steer_view_yaw = 0.0
	_look_idle = 0.0
	_camera_snap = true
	_start_countdown(3.0)
	_race_pending = true
	GameInput.vibrate(0.18, 0.3, 0.5)


# ---------------------------------------------------------------- 暂停 / 设置

func _handle_nav(kind: String) -> bool:
	if _settings_layer != null:
		_close_settings()
		return true
	if _actions.visible:
		_set_control_menu_open(false)
		return true
	if kind == "menu":
		_set_control_menu_open(true)
		return true
	_return_to_lobby()
	return true


## 右上角控制菜单（触屏大按钮）：展开时自动暂停整棵树与 FMOD。
func _on_menu_pressed() -> void:
	if not _started or _settings_layer != null:
		return
	_set_control_menu_open(not _actions.visible)


func _on_resume_pressed() -> void:
	_set_control_menu_open(false)


func _set_control_menu_open(open: bool) -> void:
	if _actions == null:
		return
	if open:
		if not _started or _settings_layer != null:
			return
		_neutralize_drive_inputs()
		_actions.visible = true
		_set_touch_visible(false)
		if _audio_ready:
			_audio.set_paused(true)
		if get_tree() != null:
			get_tree().paused = true
		return
	if not _actions.visible:
		return
	_actions.visible = false
	if get_tree() != null:
		get_tree().paused = false
	if _audio_ready and _settings_layer == null:
		_audio.set_paused(false)
	_set_touch_visible(_settings_layer == null and _started)
	_camera_snap = true


## 菜单/暂停前把车与触屏输入归零：恢复后不会带着残留油门或方向盘。
func _neutralize_drive_inputs() -> void:
	_throttle = 0.0
	_brake = 0.0
	_steer = 0.0
	_steer_target = 0.0
	InputHub.clear_touch()
	if _audio_ready:
		_audio.stop_event("horn")
	if _car != null:
		_car.set_controls(0.0, 0.0, 0.0, false, false,
				bool(GameSettings.get_value("race", "abs", true)),
				bool(GameSettings.get_value("race", "tc", true)))


## 把菜单按钮与下拉面板贴到安全区内：手机刘海/挖孔不会盖住入口。
func _place_control_menu() -> void:
	if _menu_button == null:
		return
	var edges := SafeArea.insets(_safe)
	var button_size := 60.0
	_menu_button.offset_left = -edges.right - button_size
	_menu_button.offset_right = -edges.right
	_menu_button.offset_top = edges.top
	_menu_button.offset_bottom = edges.top + button_size
	if _actions != null:
		var panel_width := 272.0
		_actions.offset_left = -edges.right - panel_width
		_actions.offset_right = -edges.right
		_actions.offset_top = edges.top + button_size + 8.0
		_actions.offset_bottom = _actions.offset_top + 368.0


## 应用开始游戏菜单选中的天气（无世界/旧扩展时静默跳过）。
func _apply_selected_weather() -> void:
	if _world == null or not _world.has_method("set_weather"):
		return
	var kind := String(GameSettings.get_value("race", "weather", "dry")).to_lower()
	if not WEATHER_PRESETS.has(kind):
		kind = "dry"
	_world.set_weather(WEATHER_PRESETS[kind])
	print("[drive] weather=%s" % kind)


func _on_settings_pressed() -> void:
	if _settings_layer != null:
		return
	if _actions.visible:
		# 保持暂停状态直接切到设置页；不先恢复再暂停，免得音频/物理闪一帧。
		_actions.visible = false
	_throttle = 0.0
	_brake = 0.0
	InputHub.clear_touch()
	if _audio_ready:
		_audio.stop_event("horn")
	if _car != null:
		_car.set_controls(0.0, 0.0, 0.0, false, false,
				bool(GameSettings.get_value("race", "abs", true)),
				bool(GameSettings.get_value("race", "tc", true)))
	var popup: Control = load("res://game/settings_popup.tscn").instantiate()
	popup.process_mode = Node.PROCESS_MODE_ALWAYS
	popup.closed.connect(_close_settings)
	var layer := CanvasLayer.new()
	layer.layer = SETTINGS_LAYER
	layer.add_child(popup)
	add_child(layer)
	_settings_layer = layer
	_set_touch_visible(false)
	# 暂停整棵树，FMOD 不会跟着停——显式暂停总线，否则设置页背后还在轰。
	if _audio_ready:
		_audio.set_paused(true)
	get_tree().paused = true


func _close_settings() -> void:
	if get_tree() != null:
		get_tree().paused = false
	if _audio_ready:
		_audio.set_paused(false)
	if _settings_layer != null:
		_settings_layer.queue_free()
		_settings_layer = null
	_set_touch_visible(_started)
	_camera_snap = true
	_update_hint()


func _return_to_lobby() -> void:
	_cancel_pending_load()
	if _actions != null:
		_actions.visible = false
	if get_tree() != null:
		get_tree().paused = false
	get_tree().change_scene_to_file("res://game/lobby.tscn")


# ---------------------------------------------------------------- 设置 / 设备

func _on_setting_changed(section: String, key: String, _value: Variant) -> void:
	if section == "video" and key == "shadows":
		_apply_shadows()
	elif section == "race" and key == "camera":
		_camera_mode = clampi(int(_value), CAMERA_CHASE, CAMERA_HOOD)
		_camera_button.text = I18n.t(CAMERA_TEXTS[_camera_mode])
		_camera_snap = true
		_sync_audio_view()
	elif section == "ui" and key == "hud_style":
		if _started:
			_spawn_hud(false)
	elif section == "input" and key == "touch_steering":
		_build_touch_steering()
		_update_hint()
	elif section == "audio" and AUDIO_GROUPS.has(key):
		if _audio_ready:
			_audio.set_volume(String(AUDIO_GROUPS[key]), float(_value))
	elif section == "input" and key == "touch_pedals":
		_build_touch_pedals()
		_build_touch_steering()
		_update_hint()


func _apply_shadows() -> void:
	var enabled := bool(GameSettings.get_value("video", "shadows", true))
	for node in get_tree().root.find_children("*", "DirectionalLight3D", true, false):
		(node as DirectionalLight3D).shadow_enabled = enabled


func _on_device_changed(_device: String) -> void:
	_set_touch_visible(_settings_layer == null and not _actions.visible and _started)
	_update_hint()


func _on_gyro_changed(_available: bool, _enabled: bool) -> void:
	_update_hint()


func _on_language_changed(_locale: String) -> void:
	_camera_button.text = I18n.t(CAMERA_TEXTS[_camera_mode])
	_update_hint()
	_build_touch_pedals()
	_build_touch_steering()


# ---------------------------------------------------------------- 触屏

## 触屏踏板：`screens` 风格用场景里的左右半屏，`buttons` 风格换成左右下角两个
## 圆按钮。两种风格都只往 `InputHub` 写值，手感由 `vettura-controls` 决定。
func _build_touch_pedals() -> void:
	if not GameInput.is_touch_device():
		return
	var style := TouchPedals.current_style()
	var halves := TouchPedals.uses_screen_halves(style)
	if _brake_button != null:
		var brake_area := _brake_button.get_parent() as CanvasItem
		if brake_area != null:
			brake_area.visible = halves
	if _throttle_button != null:
		var throttle_area := _throttle_button.get_parent() as CanvasItem
		if throttle_area != null:
			throttle_area.visible = halves
	if _pedal_layer == null:
		_pedal_layer = CanvasLayer.new()
		_pedal_layer.name = "TouchPedalsLayer"
		_pedal_layer.layer = PEDAL_LAYER
		add_child(_pedal_layer)
		_pedal_root = Control.new()
		_pedal_root.name = "PedalRoot"
		_pedal_root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_pedal_root.mouse_filter = Control.MOUSE_FILTER_IGNORE
		_pedal_layer.add_child(_pedal_root)
	_touch_pedals = TouchPedals.build(_pedal_root, style, _touch_insets())

func _build_touch_steering() -> void:
	for child in _touch_root.get_children():
		if child.name == "TouchSteering":
			_touch_root.remove_child(child)
			child.queue_free()
	_touch_slider = null
	if not GameInput.is_touch_device():
		return
	if not bool(GameSettings.get_value("input", "touch_steering", true)):
		return
	var panel := PanelContainer.new()
	panel.name = "TouchSteering"
	# 按钮风格下左右角落被踏板占着，滑杆收窄到中间，避免误触与视觉重叠。
	var inset := 0.34 if TouchPedals.uses_screen_halves() == false else 0.18
	panel.anchor_left = inset
	panel.anchor_right = 1.0 - inset
	panel.anchor_top = 1.0
	panel.anchor_bottom = 1.0
	panel.offset_left = 0.0
	panel.offset_right = 0.0
	panel.offset_top = -96.0
	panel.offset_bottom = -24.0
	panel.mouse_filter = Control.MOUSE_FILTER_STOP
	_touch_root.add_child(panel)
	var margin := MarginContainer.new()
	margin.add_theme_constant_override("margin_left", 16)
	margin.add_theme_constant_override("margin_top", 8)
	margin.add_theme_constant_override("margin_right", 16)
	margin.add_theme_constant_override("margin_bottom", 8)
	panel.add_child(margin)
	var box := VBoxContainer.new()
	box.add_theme_constant_override("separation", 2)
	margin.add_child(box)
	var label := Label.new()
	label.text = I18n.t("转向")
	label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	label.add_theme_font_size_override("font_size", 14)
	box.add_child(label)
	var slider := HSlider.new()
	slider.min_value = -1.0
	slider.max_value = 1.0
	slider.step = 0.01
	slider.value = 0.0
	slider.custom_minimum_size = Vector2(0, 32)
	slider.value_changed.connect(func(value: float) -> void: InputHub.set_touch_steer(value))
	slider.drag_ended.connect(func(changed: bool) -> void:
		if changed:
			slider.value = 0.0
			InputHub.set_touch_steer(0.0))
	box.add_child(slider)
	_touch_slider = slider
