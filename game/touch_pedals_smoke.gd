extends Node
## 触屏踏板布局冒烟：`touch_pedals.gd` 造的按钮是否真的点得对、位置对不对。
##
## ```bash
## godot --headless --path . res://game/touch_pedals_smoke.tscn
## ```
##
## 为什么值得单独测：手机上的踏板是**唯一**能让车动起来的控件。布局错了
## （左右反了、跑到屏幕外、被别的控件盖住）在桌面上永远测不出来，而真机上手
## 就是"点了没反应"。这里在固定视口里断言几何与接线。

const TouchPedals := preload("res://game/controls/touch_pedals.gd")

var _ok := true


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	await _check_styles()
	await _check_geometry()
	await _check_safe_area_geometry()
	await _check_wiring()
	_check_idempotent()

	if _ok:
		print("[touch-pedals-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[touch-pedals-smoke] FAIL")
		get_tree().quit(1)


func _root() -> Control:
	var root := Control.new()
	root.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	add_child(root)
	return root


func _check_styles() -> void:
	var root := _root()
	await get_tree().process_frame

	# 半屏风格：不造按钮。
	var none := TouchPedals.build(root, TouchPedals.STYLE_SCREENS)
	_expect(none.is_empty(), "半屏风格不该返回按钮")
	_expect(root.get_node_or_null(TouchPedals.NODE_NAME) == null, "半屏风格不该留容器")
	_expect(TouchPedals.uses_screen_halves(TouchPedals.STYLE_SCREENS), "半屏判定")
	_expect(not TouchPedals.uses_screen_halves(TouchPedals.STYLE_BUTTONS), "按钮判定")

	# 从半屏切到按钮，再切回去：不能残留。
	var made := TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	_expect(made.has("brake") and made.has("throttle"), "按钮风格应造出两个踏板")
	TouchPedals.build(root, TouchPedals.STYLE_SCREENS)
	_expect(root.get_node_or_null(TouchPedals.NODE_NAME) == null, "切回半屏要把按钮清掉")
	root.queue_free()
	await get_tree().process_frame


func _check_geometry() -> void:
	var root := _root()
	await get_tree().process_frame
	var pedals := TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	await get_tree().process_frame

	var brake: Button = pedals["brake"]
	var throttle: Button = pedals["throttle"]
	var view := root.get_viewport_rect().size
	var half := view.x * 0.5

	# 左右不能反：刹车在左半屏、油门在右半屏的中心。
	_expect(brake.get_global_rect().get_center().x < half, "刹车应在左半屏")
	_expect(throttle.get_global_rect().get_center().x > half, "油门应在右半屏")

	# 两个按钮同尺寸、近似正方形（圆），并且在屏幕内、贴着下边缘。
	var b := brake.get_global_rect()
	var t := throttle.get_global_rect()
	_expect(absf(b.size.x - b.size.y) < 2.0, "刹车应是正方形（实际 %s）" % b.size)
	_expect(absf(b.size.x - t.size.x) < 2.0, "两个踏板要一样大")
	_expect(b.size.x >= TouchPedals.DIAMETER_MIN - 1.0, "踏板太小：%f" % b.size.x)
	_expect(b.size.x <= TouchPedals.DIAMETER_MAX + 1.0, "踏板太大：%f" % b.size.x)
	_expect(b.position.x >= 0.0 and b.end.x <= view.x, "刹车跑到屏幕外：%s" % b)
	_expect(t.position.x >= 0.0 and t.end.x <= view.x, "油门跑到屏幕外：%s" % t)
	_expect(absf(b.end.y - t.end.y) < 1.0, "两个踏板底边要齐平")
	_expect(view.y - b.end.y >= TouchPedals.MARGIN - 1.0, "踏板要离开底边，给手势条留位置")
	root.queue_free()
	await get_tree().process_frame


## 几何断言：传入安全区边距（模拟 iOS 底部手势条 / 横屏刘海）后，
## 按钮矩形必须整体落在安全区内——这是 Phase 16 漏测的那一条。
func _check_safe_area_geometry() -> void:
	var root := _root()
	await get_tree().process_frame
	var insets := {"left": 60.0, "right": 44.0, "top": 0.0, "bottom": 72.0}
	var pedals := TouchPedals.build(root, TouchPedals.STYLE_BUTTONS, insets)
	await get_tree().process_frame

	var brake: Button = pedals["brake"]
	var throttle: Button = pedals["throttle"]
	var b := brake.get_global_rect()
	var t := throttle.get_global_rect()
	var expected_bottom := maxf(TouchPedals.MARGIN,
			insets.bottom + TouchPedals.SAFE_GAP)
	var expected_left := maxf(TouchPedals.MARGIN, insets.left + TouchPedals.SAFE_GAP)
	var expected_right := maxf(TouchPedals.MARGIN, insets.right + TouchPedals.SAFE_GAP)

	_expect(b.position.x >= expected_left - 1.0,
			"刹车没让开左侧安全区：x=%f 应≥%f" % [b.position.x, expected_left])
	_expect(t.end.x <= root.get_viewport_rect().size.x - expected_right + 1.0,
			"油门没让开右侧安全区：end=%f" % t.end.x)
	# 底边距要在传入 inset 之上，而不是写死的 28px。
	var view := root.get_viewport_rect().size
	_expect(view.y - b.end.y >= expected_bottom - 1.0,
			"刹车没让开底部手势条：留白=%f 应≥%f"
			% [view.y - b.end.y, expected_bottom])
	_expect(view.y - t.end.y >= expected_bottom - 1.0, "油门没让开底部手势条")
	# 两个按钮仍在屏内、不重叠。
	_expect(b.end.x < t.position.x, "踏板左右重叠了")
	root.queue_free()
	await get_tree().process_frame


func _check_wiring() -> void:
	if not InputHub.available:
		# 扩展没编译时按钮仍然要造出来（只是写进 InputHub 的值到不了车），
		# 所以这里只跳过"值是否到达"，不算失败。
		print("[touch-pedals-smoke] 跳过接线断言：ControlHub 不可用")
		return

	var root := _root()
	await get_tree().process_frame
	var pedals := TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	await get_tree().process_frame

	var brake: Button = pedals["brake"]
	var throttle: Button = pedals["throttle"]

	throttle.button_down.emit()
	await get_tree().physics_frame
	await get_tree().physics_frame
	_expect(InputHub.throttle > 0.9, "按住油门后油门应拉满（实际 %.3f）" % InputHub.throttle)
	_expect(InputHub.brake < 0.01, "油门不该带出刹车（实际 %.3f）" % InputHub.brake)

	throttle.button_up.emit()
	await get_tree().physics_frame
	await get_tree().physics_frame
	_expect(InputHub.throttle < 0.01, "松开油门后应为 0（实际 %.3f）" % InputHub.throttle)

	brake.button_down.emit()
	await get_tree().physics_frame
	await get_tree().physics_frame
	_expect(InputHub.brake > 0.9, "按住刹车后刹车应拉满（实际 %.3f）" % InputHub.brake)
	brake.button_up.emit()
	await get_tree().physics_frame
	await get_tree().physics_frame
	_expect(InputHub.brake < 0.01, "松开刹车后应为 0")

	# 按钮被销毁（切风格/退出驾驶页）时必须自动松踏板，否则车会一直踩着油门走。
	throttle.button_down.emit()
	await get_tree().physics_frame
	TouchPedals.clear(root)
	await get_tree().process_frame
	_expect(InputHub.throttle < 0.01, "移除按钮时应自动松油门（实际 %.3f）" % InputHub.throttle)
	root.queue_free()
	await get_tree().process_frame


func _check_idempotent() -> void:
	var root := _root()
	TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	TouchPedals.build(root, TouchPedals.STYLE_BUTTONS)
	var layer := root.get_node_or_null(TouchPedals.NODE_NAME)
	_expect(layer != null and layer.get_child_count() == 2,
			"重复构建不能叠出多套按钮（实际 %d 个子节点）"
			% (layer.get_child_count() if layer != null else -1))
	root.queue_free()


func _expect(condition: bool, label: String) -> void:
	if not condition:
		_fail(label)


func _fail(message: String) -> void:
	push_error("[touch-pedals-smoke] " + message)
	_ok = false
