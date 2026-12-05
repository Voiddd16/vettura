extends Control
## 遥测风格 HUD 根节点。
##
## 版式参考浏览器模拟器的数据密集 HUD（LibreCorsa 的 telemetry / broadcast 系）：
## 左侧计时塔与实时 delta，右上轮胎/刹车，右中车辆状态，右下近距离雷达，
## 底部中央挡位/速度/转速，左下踏板轨迹。所有模块只读共用状态层，
## 每个模块自己决定显示时机（例如圈速卡只在新圈后 5 秒出现）。
##
## 坐标单位是 1080p 设计像素，模块按屏幕高度整体缩放；超宽屏只拉开左右两栏，
## 中心模块保持在画面中点。窄于 1280 设计像素时进入紧凑模式，隐藏左右次要栏。
##
## 手机（触屏小屏）另走 `_layout_phone()`：只留一块紧凑信息板与事件条，
## 桌面版的计时塔/轮胎墙/状态 MFD/轨迹全部收起——它们在 6 寸屏上是 2 mm 的字，
## 且右下雷达、左下轨迹会被触屏踏板压住。

const Look := preload("res://game/hud/styles/telemetry/tm_theme.gd")
const State := preload("res://game/hud/shared/race_state.gd")
const Screen := preload("res://game/hud/shared/screen_profile.gd")

const SessionHeader := preload("res://game/hud/styles/telemetry/tm_session.gd")
const DeltaBar := preload("res://game/hud/styles/telemetry/tm_delta.gd")
const TimingTower := preload("res://game/hud/styles/telemetry/tm_tower.gd")
const Splits := preload("res://game/hud/styles/telemetry/tm_splits.gd")
const TyreWidget := preload("res://game/hud/styles/telemetry/tm_tyres.gd")
const StatusMfd := preload("res://game/hud/styles/telemetry/tm_status.gd")
const Radar := preload("res://game/hud/styles/telemetry/tm_radar.gd")
const SpeedCluster := preload("res://game/hud/styles/telemetry/tm_speed.gd")
const PedalTrace := preload("res://game/hud/styles/telemetry/tm_pedals.gd")
const Banner := preload("res://game/hud/styles/telemetry/tm_banner.gd")
const StartLights := preload("res://game/hud/styles/telemetry/tm_lights.gd")
const LapCard := preload("res://game/hud/styles/telemetry/tm_lapcard.gd")
const Toast := preload("res://game/hud/styles/telemetry/tm_toast.gd")
const Flags := preload("res://game/hud/styles/telemetry/tm_flags.gd")
const Feed := preload("res://game/hud/styles/telemetry/tm_feed.gd")
const Results := preload("res://game/hud/styles/telemetry/tm_results.gd")
const PhoneCluster := preload("res://game/hud/styles/telemetry/tm_phone.gd")

## 手机布局的设计基准高度：比桌面的 1080 小，等于把整块 HUD 统一放大一档，
## 让 8–11 px 的标签在 6 寸屏上不至于糊成一片。
const PHONE_REF_HEIGHT := 900.0
## 手机底部留给触屏滑杆/踏板的实际像素高度（滑杆 96 + 边距 24）。
const TOUCH_BOTTOM_RESERVE := 120.0
## 紧凑信息板的设计尺寸；窄窗口按宽度反推缩放，避免横向溢出。
const PHONE_CLUSTER_WIDTH := 720.0
const PHONE_CLUSTER_HEIGHT := 172.0

var state
var s := 1.0
var ref_width := 1920.0
var ref_height := 1080.0
var compact := false
## 当前是否走手机布局（由 `_layout()` 每帧尺寸变化时重算）。
var phone := false

var _header
var _delta
var _tower
var _splits
var _tyres
var _status
var _radar
var _speed
var _pedals
var _banner
var _lights
var _lapcard
var _toast
var _flags
var _feed
var _results
var _phone_cluster

var _modules: Array = []
var _countdown_left := 0.0
var _countdown_total := 3.0


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_preset(Control.PRESET_FULL_RECT)
	set_process(true)
	get_viewport().size_changed.connect(_layout)
	resized.connect(_layout)
	_build()
	_layout()


func _build() -> void:
	_header = _add(SessionHeader, "SessionHeader")
	_delta = _add(DeltaBar, "DeltaBar")
	_tower = _add(TimingTower, "TimingTower")
	_splits = _add(Splits, "Splits")
	_tyres = _add(TyreWidget, "TyreWidget")
	_status = _add(StatusMfd, "StatusMfd")
	_radar = _add(Radar, "ProximityRadar")
	_speed = _add(SpeedCluster, "SpeedCluster")
	_pedals = _add(PedalTrace, "InputTrace")
	_banner = _add(Banner, "RaceControlBanner")
	_lights = _add(StartLights, "StartLights")
	_lapcard = _add(LapCard, "LapSummary")
	_toast = _add(Toast, "PositionToast")
	_flags = _add(Flags, "FlagStrip")
	_feed = _add(Feed, "RaceFeed")
	_results = _add(Results, "Classification")
	_phone_cluster = _add(PhoneCluster, "PhoneCluster")


func _add(script_ref: Script, node_name: String) -> Control:
	var module: Control = script_ref.new()
	module.name = node_name
	add_child(module)
	_modules.append(module)
	return module


func setup(world: Object, cars_meta: Array) -> void:
	state = State.new()
	state.setup(world, cars_meta)
	for module in _modules:
		module.state = state
	_layout()


func set_drive_input(throttle: float, brake: float, steer: float) -> void:
	if state == null:
		return
	state.drive_input = Vector2(throttle, brake)
	state.drive_steer = steer


func start_countdown(seconds: float = 3.0) -> void:
	_countdown_total = maxf(0.0, seconds)
	_countdown_left = _countdown_total
	if _lights != null:
		_lights.begin(_countdown_total)


func countdown_active() -> bool:
	return _countdown_left > 0.0


## 遥测 HUD 没有 MFD 翻页，驾驶页的提示尾巴留空。
func hint_suffix() -> String:
	return ""


func _process(delta: float) -> void:
	if state == null:
		return
	if not get_tree().paused:
		state.refresh(delta)
		if _countdown_left > 0.0:
			_countdown_left = maxf(0.0, _countdown_left - delta)
			if _lights != null:
				_lights.set_remaining(_countdown_left)


func _canvas_size() -> Vector2:
	if size.x > 0.0 and size.y > 0.0:
		return size
	return get_viewport_rect().size


func _layout() -> void:
	var canvas := _canvas_size()
	if canvas.y <= 0.0:
		return
	phone = Screen.is_phone(canvas.y)
	s = canvas.y / (PHONE_REF_HEIGHT if phone else Look.REF_HEIGHT)
	if phone:
		# 信息板按 720 设计像素宽画，竖屏/极窄窗口放不下时按宽度反推缩放，
		# 否则会横向溢出（桌面端的布局都是"按高度缩放"，没有这个问题）。
		s = minf(s, canvas.x / (PHONE_CLUSTER_WIDTH + 48.0))
	ref_width = canvas.x / s
	ref_height = canvas.y / s
	compact = ref_width < 1280.0
	_layout_desktop()
	if phone:
		_layout_phone()


## 桌面 / 平板布局。子风格重写的是**这个**函数（不是 `_layout`）：`_layout()` 在
## 它之后统一按平台收口可见性，重写 `_layout` 会让手机布局被整段跳过。
func _layout_desktop() -> void:
	# 可见性是状态：手机布局会把大部分模块收起来，切回桌面（转屏、投屏、DPI 变化）
	# 必须显式放回来，否则会留下"轮胎面板再也不出现"这种只有跨平台切换才复现的 bug。
	for module in [_header, _delta, _tower, _splits, _tyres, _status, _radar, _speed,
			_pedals, _banner, _lights, _lapcard, _toast, _flags, _feed, _results]:
		module.visible = true
	var left := 28.0
	var left_w := 336.0
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	var bottom := Look.REF_HEIGHT

	var rows := 6
	if state != null:
		rows = clampi(state.cars.size(), 1, 6)
	var tower_height := 26.0 + float(rows) * 38.0
	_place(_header, left, 24.0, left_w, 76.0)
	_place(_delta, left, 108.0, left_w, 42.0)
	_place(_tower, left, 158.0, left_w, tower_height)
	_place(_splits, left, 168.0 + tower_height, left_w, 52.0)

	# 右栏从 54 开始：驾驶页右上角有视角/设置两个按钮，顶到 24 会压住它们。
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_status, right, 258.0, 336.0, 268.0)
	_place(_radar, right, 534.0, 336.0, 336.0)
	_place(_lapcard, right, 876.0, 336.0, 202.0)

	_place(_speed, centre - 320.0, bottom - 248.0, 640.0, 224.0)
	_place(_pedals, left, bottom - 188.0, 420.0, 164.0)

	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_toast, centre - 190.0, 176.0, 380.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_feed, left, 492.0, 336.0, 210.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)

	# 紧凑模式：左右次要栏隐藏，只留计时、轮胎、速度与雷达。
	_tower.visible = not compact
	_splits.visible = not compact
	_pedals.visible = not compact
	_status.visible = not compact
	_lapcard.visible = not compact
	_feed.visible = not compact
	if compact:
		# 模块按 1080p 设计像素画，不能把它们的矩形缩小（会裁掉内容）；只在
		# 窄屏上收掉左右次要栏，把轮胎/雷达贴右边、表头贴左边。
		_place(_tyres, ref_width - 356.0, 20.0, 336.0, 196.0)
		_place(_radar, ref_width - 356.0, 228.0, 336.0, 336.0)
		_place(_header, 20.0, 20.0, 336.0, 76.0)
		_place(_delta, 20.0, 104.0, 336.0, 42.0)
	_phone_cluster.visible = false


## 手机布局：只留一块紧凑信息板 + 事件条。
##
## 取舍依据（见 `tm_phone.gd` 顶部注释）：桌面版的计时塔/轮胎墙/状态 MFD/踏板
## 轨迹在 6 寸屏上是 2 mm 的字；右下雷达、左下轨迹又正好压在触屏踏板下面。
## 事件类模块（旗语/赛会/倒计时/完赛成绩）保留——它们不常驻，出现时必须看得见。
func _layout_phone() -> void:
	var keep := [_phone_cluster, _flags, _banner, _toast, _lights, _results]
	for module in _modules:
		module.visible = keep.has(module)

	var centre := ref_width * 0.5
	# 底部滑杆占 120 px（实际像素），换算成设计像素后把信息板抬到它上面。
	# 用 `ref_height` 而不是 `PHONE_REF_HEIGHT`：竖屏时画布比设计高度更高。
	var reserve := TOUCH_BOTTOM_RESERVE / maxf(s, 0.001) + 12.0
	var cluster_y := ref_height - reserve - PHONE_CLUSTER_HEIGHT
	_place(_phone_cluster, centre - 360.0, cluster_y, PHONE_CLUSTER_WIDTH, PHONE_CLUSTER_HEIGHT)

	# 顶部从 140 起：驾驶页的触屏提示条占着 62–110 实际像素。
	_place(_flags, centre - 360.0, 140.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 174.0, 720.0, 40.0)
	_place(_toast, centre - 190.0, 220.0, 380.0, 40.0)
	_place(_lights, centre - 180.0, 280.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 130.0, 640.0, 420.0)


func _place(module: Control, x: float, y: float, w: float, h: float) -> void:
	module.position = Vector2(x * s, y * s)
	module.size = Vector2(w * s, h * s)
	module.call("apply_scale", s)
