extends Node
## 临时探针：验证 InputMap → InputHub 的手柄链路是否真的通。
## 用法：godot --headless --path . res://probes/input_map_probe.tscn

const ACTIONS := ["game_throttle", "game_brake", "game_steer_left", "game_steer_right"]


func _ready() -> void:
	print("[probe] ControlHub = ", ClassDB.class_exists("ControlHub"))
	print("[probe] InputHub.available = ", InputHub.available)

	for action in ACTIONS:
		print("[probe] %s deadzone=%.3f events=" % [action, InputMap.action_get_deadzone(action)])
		for e in InputMap.action_get_events(action):
			print("         ", _describe(e))

	await get_tree().physics_frame

	# 0) 纯 InputMap 匹配（不依赖 Input 状态机）：合成事件到底认不认这些绑定。
	for pair in [
			[KEY_W, "game_throttle"], [KEY_S, "game_brake"],
			[KEY_A, "game_steer_left"], [KEY_D, "game_steer_right"]]:
		var k := InputEventKey.new()
		k.physical_keycode = pair[0]
		k.keycode = pair[0]
		k.pressed = true
		print("[probe] event_is_action(%s, %s) = %s" % [
				OS.get_keycode_string(pair[0]), pair[1],
				InputMap.event_is_action(k, pair[1])])

	# 1) 键盘 W
	# 注意：headless 下 `Input.parse_input_event()` 的**键盘**事件不会推进
	# Input 的动作状态（返回 0/0 是正常的，不是绑定坏了）。键盘要看上面那行
	# `event_is_action(...)`——它直接问 InputMap，与真实按键走同一套匹配。
	var key := InputEventKey.new()
	key.physical_keycode = KEY_W
	key.keycode = KEY_W
	key.pressed = true
	Input.parse_input_event(key)
	await _settle()
	print("[probe] KEY_W   strength=%.3f pressed=%s hub.throttle=%.3f" % [
			Input.get_action_strength("game_throttle"),
			Input.is_action_pressed("game_throttle"), InputHub.throttle])
	key.pressed = false
	Input.parse_input_event(key)
	await _settle()

	# 2) 右扳机（Godot 标准：axis 5，静止 -1，踩到底 +1）
	for value in [-1.0, 0.0, 0.5, 1.0]:
		await _joy(JOY_AXIS_TRIGGER_RIGHT, value)
		print("[probe] RT=%.1f strength=%.3f hub.throttle=%.3f primary=%d" % [
				value, Input.get_action_strength("game_throttle"),
				InputHub.throttle, InputHub.primary_device()])
	await _joy(JOY_AXIS_TRIGGER_RIGHT, -1.0)
	await _settle()

	# 3) 左扳机（axis 4）
	await _joy(JOY_AXIS_TRIGGER_LEFT, 1.0)
	print("[probe] LT=1.0 strength=%.3f hub.brake=%.3f" % [
			Input.get_action_strength("game_brake"), InputHub.brake])
	await _joy(JOY_AXIS_TRIGGER_LEFT, -1.0)
	await _settle()

	# 4) 左摇杆 X
	await _joy(JOY_AXIS_LEFT_X, -1.0)
	print("[probe] LX=-1 hub.steer=%.3f" % InputHub.steer)
	await _joy(JOY_AXIS_LEFT_X, 1.0)
	print("[probe] LX=+1 hub.steer=%.3f" % InputHub.steer)
	await _joy(JOY_AXIS_LEFT_X, 0.0)
	await _settle()

	# 5) 帧里的整形值（设备医生视角）
	print("[probe] shaped(actions) = ", InputHub.shaped(0))
	print("[probe] frame = ", InputHub.frame)
	get_tree().quit(0)


func _settle() -> void:
	for _i in 3:
		await get_tree().physics_frame


func _joy(axis: int, value: float) -> void:
	var event := InputEventJoypadMotion.new()
	event.axis = axis
	event.axis_value = value
	event.device = 0
	Input.parse_input_event(event)
	await _settle()


func _describe(event: InputEvent) -> String:
	if event is InputEventKey:
		return "key %s (physical %s)" % [
				OS.get_keycode_string((event as InputEventKey).keycode),
				OS.get_keycode_string((event as InputEventKey).physical_keycode)]
	if event is InputEventJoypadMotion:
		var motion := event as InputEventJoypadMotion
		return "axis %d %+.1f" % [motion.axis, motion.axis_value]
	if event is InputEventJoypadButton:
		return "button %d" % (event as InputEventJoypadButton).button_index
	if event is InputEventMouseButton:
		return "mouse %d" % (event as InputEventMouseButton).button_index
	return str(event)
