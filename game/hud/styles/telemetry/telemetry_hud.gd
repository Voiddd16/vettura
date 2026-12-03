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

const Look := preload("res://game/hud/styles/telemetry/tm_theme.gd")
const State := preload("res://game/hud/shared/race_state.gd")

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

var state
var s := 1.0
var ref_width := 1920.0
var compact := false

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
	s = canvas.y / Look.REF_HEIGHT
	ref_width = canvas.x / s
	compact = ref_width < 1280.0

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


func _place(module: Control, x: float, y: float, w: float, h: float) -> void:
	module.position = Vector2(x * s, y * s)
	module.size = Vector2(w * s, h * s)
	module.call("apply_scale", s)
