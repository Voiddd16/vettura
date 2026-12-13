extends RefCounted
## 把显示屏安全区（刘海 / 挖孔 / 系统栏 / macOS 菜单栏）换算成画布坐标边距。
## 工程用 `canvas_items` + `expand`，画布坐标 = 物理像素 / 统一缩放，内缩除以缩放即可。
## 调用点通常是 `_ready` 与 `viewport.size_changed`（旋转/拖动/分屏都会变安全区）：
##
## ```gdscript
## const SafeArea := preload("res://game/safe_area.gd")
##
## func _apply_safe_area() -> void:
## 	SafeArea.apply(panel)                       # panel: MarginContainer
##
## func _ready() -> void:
## 	get_viewport().size_changed.connect(_apply_safe_area)
## ```

## 任何机器上都要留的基础边距，防止控件贴着物理屏幕边缘。
const MIN_MARGIN := 16.0


## 按 `target` 所在画布的缩放与安全区算四边内缩边距。这是换算的唯一来源：
## `apply()` 与不走 MarginContainer 的控件（触屏踏板、滑杆）都调它，避免两处结果对不上。
## 返回 `{left, top, right, bottom}`，单位画布像素，已夹到 `min_margin`。
static func insets(target: Control, min_margin: float = MIN_MARGIN) -> Dictionary:
	var zero := {"left": min_margin, "top": min_margin,
			"right": min_margin, "bottom": min_margin}
	var window_size := Vector2(DisplayServer.window_get_size())
	if window_size.x <= 0.0 or window_size.y <= 0.0:
		return zero
	var viewport := target.get_viewport()
	if viewport == null:
		return zero
	var canvas := viewport.get_visible_rect().size
	if canvas.x <= 0.0 or canvas.y <= 0.0:
		return zero

	var screen := DisplayServer.window_get_current_screen()
	var screen_origin := Vector2(DisplayServer.screen_get_position(screen))
	var safe := Rect2(DisplayServer.get_display_safe_area(screen))
	if safe.size == Vector2.ZERO:
		# 无头模式 / 普通桌面窗口拿不到有意义的安全区，只保留基础边距。
		return zero
	# 坐标系：4.8 起 `get_display_safe_area(screen)` 返回的是**屏幕局部**坐标（原点 0,0），
	# 而 `window_get_position()` 一直是桌面全局坐标；4.7 及更早的安全区走
	# `screen_get_usable_rect()`，那也是全局的。以前两者都是全局所以能直接相减，
	# 升级 4.8 后双屏机器上就变成「右/下边距 = 副屏的桌面偏移」（实测右 497 px、
	# 下 1280 px，HUD 被挤成 767×0 并整体偏移）。这里统一折算到屏幕局部再比较。
	if safe.position != Vector2.ZERO:
		safe.position -= screen_origin
	var window_pos := Vector2(DisplayServer.window_get_position()) - screen_origin

	# canvas_items 拉伸下缩放是统一的；两个比值取大者，吸收亚像素取整误差。
	var factor := maxf(window_size.x / canvas.x, window_size.y / canvas.y)
	# 安全区与窗口都换到「屏幕局部」后，越出安全区的部分就是窗口内部要留的边距：
	# 窗口完全落在安全区内时差值为 ≤0，钳到基础边距。
	#
	# 再兜一层上限：真实安全区（刘海/挖孔/系统栏）不会超过画布的四分之一，
	# 超过就说明坐标系又出岔子了——宁可只留基础边距，也不要把整个 HUD 挤成一条。
	return {
		"left": clampf(maxf(0.0, safe.position.x - window_pos.x) / factor,
				min_margin, canvas.x * 0.25),
		"top": clampf(maxf(0.0, safe.position.y - window_pos.y) / factor,
				min_margin, canvas.y * 0.25),
		"right": clampf(maxf(0.0, window_pos.x + window_size.x - safe.end.x) / factor,
				min_margin, canvas.x * 0.25),
		"bottom": clampf(maxf(0.0, window_pos.y + window_size.y - safe.end.y) / factor,
				min_margin, canvas.y * 0.25),
	}


## 按 `target` 所在画布当前的缩放与安全区，重写它的四边 margin。
## Godot 4 的 MarginContainer 边距不是名为 `margin_left` 的属性，而是主题
## 常量（`.tscn` 里写作 `theme_override_constants/margin_left`），所以这里
## 统一走 `add_theme_constant_override()`。
static func apply(target: MarginContainer, min_margin: float = MIN_MARGIN) -> void:
	var edges := insets(target, min_margin)
	# 主题常量是 int，向下取整不会侵入安全区（只会少缩，多留一像素余量）。
	_write_margins(target, int(edges.left), int(edges.top),
			int(edges.right), int(edges.bottom))


static func _write_margins(target: MarginContainer, left: int, top: int,
		right: int, bottom: int) -> void:
	target.add_theme_constant_override("margin_left", left)
	target.add_theme_constant_override("margin_top", top)
	target.add_theme_constant_override("margin_right", right)
	target.add_theme_constant_override("margin_bottom", bottom)
