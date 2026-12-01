extends Control
## GT7 风格 HUD 根节点：持有 `RaceHudState`，按 2160 参考高度排布各模块。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const State := preload("res://game/hud/styles/gt7/race_hud_state.gd")
const Positions := preload("res://game/hud/styles/gt7/hud_positions.gd")
const Leaderboard := preload("res://game/hud/styles/gt7/hud_leaderboard.gd")
const TimerModule := preload("res://game/hud/styles/gt7/hud_timer.gd")
const Laps := preload("res://game/hud/styles/gt7/hud_laps.gd")
const Tach := preload("res://game/hud/styles/gt7/hud_tach.gd")
const Mfd := preload("res://game/hud/styles/gt7/hud_mfd.gd")
const Map := preload("res://game/hud/styles/gt7/hud_map.gd")
const Session := preload("res://game/hud/styles/gt7/hud_session.gd")
const Overtake := preload("res://game/hud/styles/gt7/hud_overtake.gd")
const Countdown := preload("res://game/hud/styles/gt7/hud_countdown.gd")

var state
var _modules: Array = []
var _positions
var _leaderboard
var _timer
var _laps
var _tach
var _mfd
var _map
var _session
var _overtake
var _countdown

var _ref_width := 3840.0
var _beep: AudioStreamPlayer
var _countdown_left := 0.0
var _countdown_total := 3.0
var _countdown_played := -1


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_anchors_preset(Control.PRESET_FULL_RECT)
	set_process(true)
	get_viewport().size_changed.connect(_layout)
	resized.connect(_layout)
	_build()
	_layout()


func _build() -> void:
	_map = _add(Map)
	_positions = _add(Positions)
	_leaderboard = _add(Leaderboard)
	_timer = _add(TimerModule)
	_laps = _add(Laps)
	_tach = _add(Tach)
	_mfd = _add(Mfd)
	_session = _add(Session)
	_overtake = _add(Overtake)
	_countdown = _add(Countdown)


func _add(script_ref: Script) -> Control:
	var module: Control = script_ref.new()
	module.name = script_ref.resource_path.get_file().get_basename().to_pascal_case()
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
	if _tach != null:
		_tach.drive_input = Vector3(throttle, brake, steer)


func start_countdown(seconds: float = 3.0) -> void:
	_countdown_total = seconds
	_countdown_left = seconds
	_countdown_played = -1
	_countdown.begin(seconds)


func countdown_active() -> bool:
	return _countdown_left > 0.0


func _process(delta: float) -> void:
	if state == null:
		return
	if not get_tree().paused:
		state.refresh(delta)
		if _countdown_left > 0.0:
			_countdown_left = maxf(0.0, _countdown_left - delta)
			_countdown.set_remaining(_countdown_left)
			_play_countdown_tick()
	_layout_height_only()


func _layout_height_only() -> void:
	var height := _canvas_size().y
	if height <= 0.0:
		return
	var scale_factor := height / Gt7Theme.REF_HEIGHT
	if absf(scale_factor - _tach.s) > 0.0001:
		_layout()


func _canvas_size() -> Vector2:
	# HUD 挂在 MarginContainer 里（安全区），布局要按自己的矩形算，不能用
	# 视口尺寸——否则刘海屏上右边/下边会顶出安全区。
	if size.x > 0.0 and size.y > 0.0:
		return size
	return get_viewport_rect().size


func _layout() -> void:
	var viewport := _canvas_size()
	if viewport.y <= 0.0:
		return
	var scale_factor := viewport.y / Gt7Theme.REF_HEIGHT
	_ref_width = viewport.x / scale_factor
	var ref_h := Gt7Theme.REF_HEIGHT

	_place(_positions, 80, 80, 1150, 250, scale_factor)
	_place(_leaderboard, 60, 348, 1000, 1040, scale_factor)
	_place(_timer, (_ref_width - 775.0) * 0.5, 42, 775, 130, scale_factor)
	_place(_map, _ref_width - 920, 10, 800, 800, scale_factor)
	_place(_laps, _ref_width - 386, 834, 386, 680, scale_factor)
	_place(_session, 0, ref_h - 124, 500, 80, scale_factor)
	_place(_tach, (_ref_width - 2760.0) * 0.5, ref_h - 362, 2760, 362, scale_factor)
	_place(_mfd, _ref_width - 664, ref_h - 533, 604, 533, scale_factor)
	_place(_overtake, _ref_width - 638, ref_h - 378 - ref_h * 0.324, 638, 378, scale_factor)
	_place(_countdown, 0, 0, _ref_width, ref_h, scale_factor)


func _place(module: Control, x: float, y: float, w: float, h: float, scale_factor: float) -> void:
	module.position = Vector2(x * scale_factor, y * scale_factor)
	module.size = Vector2(w * scale_factor, h * scale_factor)
	module.call("apply_scale", scale_factor)


# ---------------------------------------------------------------- 倒计时音效

func _play_countdown_tick() -> void:
	var tick := clampi(int(ceil(_countdown_left)), 1, 3)
	if tick == _countdown_played:
		return
	_countdown_played = tick
	if _beep == null:
		var stream := Gt7Theme.sound("beep.mp3")
		if stream == null:
			return
		_beep = AudioStreamPlayer.new()
		_beep.stream = stream
		_beep.volume_db = -8.0
		add_child(_beep)
	_beep.play()