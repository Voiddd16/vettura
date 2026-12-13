extends Node3D
## `main.tscn` 的无头交互冒烟：把页面实例化出来，直接驱动它的回调，
## 验证“触摸输入 → HUD / 车轮 / 相机模式”这条链路没有运行时报错。
##
## 用法：
##
## ```bash
## godot --headless --path . res://game/smoke.tscn --quit-after 240
## ```
##
## 期望输出 `[visual-smoke] PASS`，退出码 `0`。

const MAIN_SCENE := preload("res://game/main.tscn")

var _main: Node3D
var _ok := true

func _ready() -> void:
	# 冒烟断言中文 UI 文案；固定到 zh_CN，避免开发者系统语言是英文时误报。
	TranslationServer.set_locale("zh_CN")
	_main = MAIN_SCENE.instantiate()
	add_child(_main)

	# `test/` 真车资产不在库里：没有车可加载时只验证视角循环这一段。
	if not _main.has_car():
		push_warning("[visual-smoke] SKIP: 没有可用车模（test/ 资源缺失），只测相机循环")
		await _check_camera_modes()
		print("[visual-smoke] PASS（部分）")
		get_tree().quit(0)
		return

	# 给 `_process` 一次机会把相机/HUD 刷到最新状态。
	await get_tree().process_frame
	await get_tree().process_frame

	_check_wheels()
	await _check_touch()
	await _check_camera_modes()

	if _ok:
		print("[visual-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[visual-smoke] FAIL")
		get_tree().quit(1)

func _fail(message: String) -> void:
	push_error("[visual-smoke] " + message)
	_ok = false

func _check_wheels() -> void:
	if _main._wheels.size() != 4:
		_fail("expected 4 bound wheel dummies, got %s" % _main._wheels.size())

## 帧率无关地等一个条件成立（最多 `seconds` 秒）。
##
## 以前这里用固定 `create_timer(0.15)` / 两帧就断言。冒烟跑在无头模式，但车模是
## **分帧加载**的：4.8 上实测这段只有 ~35 ms/帧（0.15 s 才走过 4 帧），`_process`
## 里「InputHub 合成 → HUD 每 0.1 s 刷新」还没轮到就断言了，于是误报
## 「HUD 没反映触摸状态 / 松手没回落」——同样的时间在快机器上又是绿的。
## 现在改成轮询：条件成立立刻过，等不到才失败，断言内容一点没放松。
func _wait_until(check: Callable, seconds: float = 2.0) -> bool:
	var deadline := Time.get_ticks_msec() + int(seconds * 1000.0)
	while Time.get_ticks_msec() < deadline:
		if bool(check.call()):
			return true
		await get_tree().process_frame
	return bool(check.call())

func _check_touch() -> void:
	# 直接走按钮信号，而不是绕过控件调用脚本回调——这样场景里的连线也被验证了。
	var throttle_button := _main.get_node("CanvasLayer/TouchOverlay/ThrottleArea/ThrottleButton") as Button
	var brake_button := _main.get_node("CanvasLayer/TouchOverlay/BrakeArea/BrakeButton") as Button
	throttle_button.emit_signal("button_down")
	brake_button.emit_signal("button_down")

	if not await _wait_until(func() -> bool: return _main._throttle > 0.5):
		_fail("throttle button did not drive _throttle (%.2f)" % _main._throttle)
	if not await _wait_until(func() -> bool: return _main._brake > 0.5):
		_fail("brake button did not drive _brake (%.2f)" % _main._brake)

	# 左侧刹车/右侧油门是同一个 HUD 文本域里的两个状态位，直接看文本最省事。
	var info := _main.get_node("HUD/Panel/Columns/Column/InfoLabel") as Label
	var hud_ok := await _wait_until(func() -> bool:
		return info.text.find("油门：100%") != -1 and info.text.find("刹车：100%") != -1)
	if not hud_ok:
		_fail("HUD did not reflect touch state: %s" % info.text)

	# 松手后状态必须能回落，否则真机上手指离开后车会永远算在加油。
	throttle_button.emit_signal("button_up")
	brake_button.emit_signal("button_up")
	var cleared := await _wait_until(func() -> bool:
		return _main._throttle <= 0.01 and _main._brake <= 0.01)
	if not cleared:
		_fail("touch state did not clear on release: throttle=%.2f brake=%.2f" % [
			_main._throttle, _main._brake])

func _check_camera_modes() -> void:
	var mode_button := _main.get_node("HUD/Panel/Columns/ModeButton") as Button
	var camera := _main.get_node("Camera3D") as Camera3D

	# 页面默认从“车后”开始，按钮再点一次应该循环到“驾驶位”。
	var expected_texts := ["视角：驾驶位", "视角：绕车", "视角：前机盖", "视角：车后"]
	for expected in expected_texts:
		mode_button.emit_signal("pressed")
		await get_tree().process_frame

		if mode_button.text != expected:
			_fail("camera mode text mismatch: expected %s, got %s" % [expected, mode_button.text])

		var position := camera.global_position
		if not (is_finite(position.x) and is_finite(position.y) and is_finite(position.z)):
			_fail("camera position is not finite in mode %s" % expected)

		print("[visual-smoke] mode=%s camera=%s" % [expected, position])
