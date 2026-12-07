extends RefCounted
## 触屏踏板布局（驾驶页与冒烟共用）。
##
## 两种风格：
##
## - `buttons`：左右下角各一个圆形按钮，按住油门/刹车。屏幕其余区域留给转向滑杆
##   与视角——这是本文件负责造的；
## - `screens`：左右半屏整块可点。目标大、误触容错高，但会吃掉整块屏幕的触摸，
##   而且看不出边界。半屏节点在 `drive.tscn` 里（`BrakeArea` / `ThrottleArea`），
##   这里只负责把按钮清掉，由 `drive.gd` 按风格显隐。
##
## 两种风格的手感必须一致：都只是把值写进 `InputHub`，整形与合并仍在
## `vettura-controls` 里，所以换布局不会换手感。

const STYLE_BUTTONS := "buttons"
const STYLE_SCREENS := "screens"

## 运行时生成的容器名。重建时按这个名字清理，避免叠出好几套按钮。
const NODE_NAME := "TouchPedals"

## 直径 = 屏幕短边 × 这个比例，再夹进 [MIN, MAX]：
## 太小手指出不准，太大在横屏里会挡住车头两侧的视野。
const DIAMETER_RATIO := 0.22
const DIAMETER_MIN := 96.0
const DIAMETER_MAX := 160.0
## 距屏幕边缘的基础距离（px）：给圆角留位置。真正用的是它与安全区边距取大，
## 见 `build()` 的 `safe_insets`——iOS 底部手势条 / Android 手势导航条的 inset
## 比这大，贴底 28px 会被系统吞掉触摸（Phase 16 的头号问题）。
const MARGIN := 28.0
## 安全区边距之上再留的余量，别把按钮贴到手势条临界线上。
const SAFE_GAP := 8.0

const BRAKE_FILL := Color(0.95, 0.25, 0.25, 0.22)
const THROTTLE_FILL := Color(0.25, 0.85, 0.4, 0.22)
const BRAKE_PRESSED := Color(0.95, 0.3, 0.3, 0.55)
const THROTTLE_PRESSED := Color(0.3, 0.9, 0.45, 0.55)


## 当前设置里的风格；非法值按按钮风格处理（新装/老配置都落到这里）。
static func current_style() -> String:
	var raw := String(GameSettings.get_value("input", "touch_pedals", STYLE_BUTTONS))
	return STYLE_SCREENS if raw == STYLE_SCREENS else STYLE_BUTTONS


## 这个风格是否用屏幕左右半区（不用按钮）。
static func uses_screen_halves(style: String = "") -> bool:
	var resolved := style if not style.is_empty() else current_style()
	return resolved == STYLE_SCREENS


## 造（或清理）按钮。返回 `{brake: Button, throttle: Button}`；
## `screens` 风格返回空字典（并且保证按钮已被清掉）。
##
## `safe_insets` 是 `SafeArea.insets()` 的结果（四边安全区边距，画布像素）。
## 没传时退回基础 `MARGIN`——冒烟/CI 的无头视口拿不到安全区，这样也稳定。
static func build(root: Control, style: String = "",
		safe_insets: Dictionary = {}) -> Dictionary:
	clear(root)
	var resolved := style if not style.is_empty() else current_style()
	if resolved == STYLE_SCREENS:
		return {}

	var viewport := root.get_viewport_rect().size
	var diameter := clampf(minf(viewport.x, viewport.y) * DIAMETER_RATIO,
			DIAMETER_MIN, DIAMETER_MAX)
	# 安全区 + 余量，再和基础边距取大：手势条压底时按钮整体上移，
	# 横向也让开刘海/圆角（横屏时左右也会吃安全区）。
	var left := maxf(MARGIN, float(safe_insets.get("left", 0.0)) + SAFE_GAP)
	var right := maxf(MARGIN, float(safe_insets.get("right", 0.0)) + SAFE_GAP)
	var bottom := maxf(MARGIN, float(safe_insets.get("bottom", 0.0)) + SAFE_GAP)

	var layer := Control.new()
	layer.name = NODE_NAME
	layer.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	# 容器自己不接受触摸：空白处的点击要继续落到滑杆/视角/HUD 上。
	layer.mouse_filter = Control.MOUSE_FILTER_IGNORE
	root.add_child(layer)

	var brake := _pedal("BrakePedal", "刹车", true, diameter, left, bottom,
			BRAKE_FILL, BRAKE_PRESSED,
			func() -> void: InputHub.set_touch_brake(1.0),
			func() -> void: InputHub.set_touch_brake(0.0))
	var throttle := _pedal("ThrottlePedal", "油门", false, diameter, right, bottom,
			THROTTLE_FILL, THROTTLE_PRESSED,
			func() -> void: InputHub.set_touch_throttle(1.0),
			func() -> void: InputHub.set_touch_throttle(0.0))
	layer.add_child(brake)
	layer.add_child(throttle)

	return {"brake": brake, "throttle": throttle}


## 清掉之前生成的按钮（切风格、转屏、换语言都会调）。
static func clear(root: Control) -> void:
	var existing := root.get_node_or_null(NODE_NAME)
	if existing == null:
		return
	root.remove_child(existing)
	existing.queue_free()


static func _pedal(node_name: String, label: String, left_side: bool, diameter: float,
		side_margin: float, bottom_margin: float,
		fill: Color, pressed: Color, on_down: Callable, on_up: Callable) -> Button:
	var button := Button.new()
	button.name = node_name
	button.focus_mode = Control.FOCUS_NONE
	button.mouse_filter = Control.MOUSE_FILTER_STOP
	# 贴住下边缘，左右各归一边。锚点在角上，转屏后位置自动跟随，不需要重算。
	button.anchor_top = 1.0
	button.anchor_bottom = 1.0
	button.anchor_left = 0.0 if left_side else 1.0
	button.anchor_right = button.anchor_left
	if left_side:
		button.offset_left = side_margin
		button.offset_right = side_margin + diameter
	else:
		button.offset_left = -(side_margin + diameter)
		button.offset_right = -side_margin
	button.offset_top = -(bottom_margin + diameter)
	button.offset_bottom = -bottom_margin

	button.text = I18n.t(label)
	button.add_theme_font_size_override("font_size", maxi(int(diameter * 0.2), 16))
	button.add_theme_color_override("font_color", Color(1, 1, 1, 0.85))
	button.add_theme_color_override("font_pressed_color", Color(1, 1, 1, 1))
	button.add_theme_stylebox_override("normal",
			_round_style(fill, diameter, Color(1, 1, 1, 0.35)))
	button.add_theme_stylebox_override("pressed",
			_round_style(pressed, diameter, Color(1, 1, 1, 0.75)))
	button.add_theme_stylebox_override("hover",
			_round_style(fill, diameter, Color(1, 1, 1, 0.5)))
	# 键盘/手柄聚焦到它时不要画出焦点框：这是触摸按钮。
	button.add_theme_stylebox_override("focus",
			_round_style(Color(0, 0, 0, 0), diameter, Color(0, 0, 0, 0)))

	button.button_down.connect(on_down)
	button.button_up.connect(on_up)
	# 被移出场景（切风格/关页面）时也要松踏板，否则车会一直踩着油门。
	button.tree_exiting.connect(on_up)
	return button


static func _round_style(fill: Color, diameter: float, border: Color) -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = fill
	style.border_color = border
	style.set_border_width_all(2)
	style.set_corner_radius_all(int(diameter * 0.5))
	return style
