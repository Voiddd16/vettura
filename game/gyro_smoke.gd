extends Node
## 陀螺仪倾斜转向无头冒烟：映射曲线、参数夹紧/持久化、关掉后舵量归零。
##
## ```bash
## godot --headless --path . res://game/gyro_smoke.tscn
## ```
##
## 不需要真实传感器：直接验证纯函数 `GameInput.steer_from_lean()` 与设置读写；
## 真机上的手感靠设置页的「实时舵量」预览调。期望输出 `[gyro-smoke] PASS`。

var _ok := true


func _ready() -> void:
	# 断言中文提示；固定 locale，避免开发者系统语言是英文时误报。
	TranslationServer.set_locale("zh_CN")
	_check_sensor_settings()
	_check_curve()
	_check_clamp_and_reset()
	await _check_settings_ui()
	await _check_disabled_zero()

	if _ok:
		print("[gyro-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[gyro-smoke] FAIL")
		get_tree().quit(1)


func _check_sensor_settings() -> void:
	# 真机「倾斜转向没反应」最常见因：Godot 4.4 起 Android 传感器默认关（项目设置漏配则
	# `Input.get_gravity()` 恒为零且不报错）。此断言是回归护栏：删掉 project.godot 的
	# [input_devices] 就会红。
	var registered := {}
	for property in ProjectSettings.get_property_list():
		registered[String(property.get("name", ""))] = true
	for key in ["input_devices/sensors/enable_gravity", "input_devices/sensors/enable_gyroscope"]:
		if not bool(ProjectSettings.get_setting(key, false)):
			_fail("项目设置 %s 没打开：移动端倾斜转向/体感视角会静默失效" % key)
		# 键名写错和没写一样——引擎认不出就不注册传感器，所以连同注册表一起查。
		if not registered.has(key):
			_fail("引擎未注册设置 %s（Godot 版本改了键名？）" % key)
	if not GameInput.sensors_configured():
		_fail("GameInput.sensors_configured() 与项目设置不一致")
	# 桌面本来就没有传感器；这里只要求“开关开着时不会谎报可用”。
	if not OS.has_feature("mobile") and GameInput.gyro_available:
		_fail("桌面不该判定为有陀螺仪")


func _check_curve() -> void:
	# 中位不转向；100% 灵敏度时 30° 打满舵。
	_near(GameInput.steer_from_lean(0.0, 1.0, 0.08, 1.0), 0.0, "中位")
	_near(GameInput.steer_from_lean(30.0, 1.0, 0.0, 1.0), 1.0, "右 30° 满舵")
	_near(GameInput.steer_from_lean(-30.0, 1.0, 0.0, 1.0), -1.0, "左 30° 满舵")
	_near(GameInput.steer_from_lean(90.0, 1.0, 0.0, 1.0), 1.0, "超出行程夹在满舵")

	# 灵敏度翻倍 → 15° 就打满；减半 → 60° 才打满。
	_near(GameInput.steer_from_lean(15.0, 2.0, 0.0, 1.0), 1.0, "200% 灵敏度")
	_near(GameInput.steer_from_lean(30.0, 0.5, 0.0, 1.0), 0.5, "50% 灵敏度")

	# 死区：满舵行程的 10% 内不响应，刚出死区不能跳变。
	_near(GameInput.steer_from_lean(2.7, 1.0, 0.1, 1.0), 0.0, "死区内")
	var edge := GameInput.steer_from_lean(3.3, 1.0, 0.1, 1.0)
	_expect(edge > 0.0 and edge < 0.1, "过死区不跳变（实际 %.3f）" % edge)
	# 死区吃掉的行程要补回来：60° 仍然满舵。
	_near(GameInput.steer_from_lean(30.0, 1.0, 0.1, 1.0), 1.0, "死区后仍能满舵")

	# 上限压低输出；反转交换左右。
	_near(GameInput.steer_from_lean(30.0, 1.0, 0.0, 0.5), 0.5, "50% 上限")
	_near(GameInput.steer_from_lean(30.0, 1.0, 0.0, 1.0, true), -1.0, "反转倾斜")

	# 单调：同参数下倾角越大舵量越大。
	var last := -2.0
	for degrees in [0, 5, 10, 15, 20, 25, 30, 40]:
		var value := GameInput.steer_from_lean(float(degrees), 1.0, 0.05, 0.8)
		if value < last - 0.0001:
			_fail("舵量不单调：%d° → %.3f" % [degrees, value])
		last = value

	_check_gravity_axes()


func _check_gravity_axes() -> void:
	# 中位：屏幕竖直握持，重力沿 -y；左右各倾 10° 落在 x 上。
	var zero := Vector3(0.0, -1.0, 0.0)
	_near(GameInput.lean_from_gravity(Vector3(0.0, -1.0, 0.0), zero), 0.0, "握持中位")
	var right := Vector3(sin(deg_to_rad(10.0)), -cos(deg_to_rad(10.0)), 0.0)
	_near(GameInput.lean_from_gravity(right, zero), 10.0, "右倾 10°")
	var left := Vector3(-sin(deg_to_rad(10.0)), -cos(deg_to_rad(10.0)), 0.0)
	_near(GameInput.lean_from_gravity(left, zero), -10.0, "左倾 10°")

	# 前后俯仰（y/z 变化，x 不变）不能被当成转向。
	var pitch := Vector3(0.0, -cos(deg_to_rad(20.0)), sin(deg_to_rad(20.0)))
	_near(GameInput.lean_from_gravity(pitch, zero), 0.0, "俯仰 20° 不转向")

	# 单位不同（1g vs 9.8 m/s²）结果一致；零向量不产生倾斜。
	_near(GameInput.lean_from_gravity(right * 9.8, zero), 10.0, "按 m/s² 报的重力")
	_near(GameInput.lean_from_gravity(Vector3.ZERO, zero), 0.0, "无传感器数据")

	# 换一个握持中位（斜着拿）后，同一姿态应该读出 0。
	var tilted_zero := Vector3(sin(deg_to_rad(15.0)), -cos(deg_to_rad(15.0)), 0.0)
	_near(GameInput.lean_from_gravity(tilted_zero, tilted_zero), 0.0, "校准中位")


func _check_clamp_and_reset() -> void:
	var saved := {
		"speed": GameInput.gyro_steer_speed(),
		"sensitivity": GameInput.gyro_steer_sensitivity(),
		"deadzone": GameInput.gyro_steer_deadzone(),
		"saturation": GameInput.gyro_steer_saturation(),
	}
	GameInput.set_gyro_steer_speed(1.7)
	GameInput.set_gyro_steer_sensitivity(2.5)
	GameInput.set_gyro_steer_deadzone(0.15)
	GameInput.set_gyro_steer_saturation(0.6)
	_near(GameInput.gyro_steer_speed(), 1.7, "响应速度写入")
	_near(GameInput.gyro_steer_sensitivity(), 2.5, "灵敏度写入")
	_near(GameInput.gyro_steer_deadzone(), 0.15, "死区写入")
	_near(GameInput.gyro_steer_saturation(), 0.6, "上限写入")
	_near(GameInput.gyro_steer_full_lock_deg(), 12.0, "满舵角度随灵敏度变化")

	# 越界值要被夹在读得懂的范围内，不能写进配置。
	GameInput.set_gyro_steer_saturation(9.0)
	_near(GameInput.gyro_steer_saturation(), 1.0, "上限夹紧")
	GameInput.set_gyro_steer_deadzone(-1.0)
	_near(GameInput.gyro_steer_deadzone(), 0.0, "死区下限夹紧")
	GameInput.set_gyro_steer_speed(99.0)
	_near(GameInput.gyro_steer_speed(), GameInput.GYRO_STEER_SPEED_RANGE.y, "速度上限夹紧")

	# 恢复默认只动这四项。
	GameInput.reset_gyro_steer_params()
	_near(GameInput.gyro_steer_speed(), 1.0, "恢复默认速度")
	_near(GameInput.gyro_steer_sensitivity(), 1.0, "恢复默认灵敏度")
	_near(GameInput.gyro_steer_deadzone(), 0.08, "恢复默认死区")
	_near(GameInput.gyro_steer_saturation(), 1.0, "恢复默认上限")

	# 还原用户原本的参数，冒烟不写脏设置文件。
	GameInput.set_gyro_steer_speed(float(saved["speed"]))
	GameInput.set_gyro_steer_sensitivity(float(saved["sensitivity"]))
	GameInput.set_gyro_steer_deadzone(float(saved["deadzone"]))
	GameInput.set_gyro_steer_saturation(float(saved["saturation"]))


func _check_settings_ui() -> void:
	# 设置页的陀螺仪区是运行时生成的：滑杆数量、双向同步、实时预览都要在。
	var popup: Control = load("res://game/settings_popup.tscn").instantiate()
	add_child(popup)
	await get_tree().process_frame
	if popup._gyro_rows.size() != 6:
		_fail("陀螺仪滑杆数量不对：%d（期望 6）" % popup._gyro_rows.size())
	if popup._gyro_mode_option == null or not is_instance_valid(popup._gyro_mode_option):
		_fail("没有四选一体感模式控件")
	elif popup._gyro_mode_option.item_count != GameInput.GYRO_MODES.size():
		_fail("体感模式选项数不对：%d" % popup._gyro_mode_option.item_count)
	if popup._gyro_preview == null or not is_instance_valid(popup._gyro_preview):
		_fail("没有实时舵量预览控件")
	# 弹窗打开时驾驶页是暂停的；预览要跟着 GameInput（PROCESS_MODE_ALWAYS）走。
	if popup.process_mode != Node.PROCESS_MODE_ALWAYS:
		_fail("设置弹窗在暂停时不处理输入，实时舵量预览会冻住")
	if popup._gyro_hint == null or String(popup._gyro_hint.text).is_empty():
		_fail("陀螺仪提示文案为空")
	# 视角互斥在设置页上的联动：选「视角」→ 转向联动滑杆归零；拖高转向联动 → 模式自动降为关。
	var ui_orig_mode := GameInput.gyro_mode_value()
	var ui_orig_strength := float(GameSettings.get_value("input", "steer_view_strength", 0.5))
	var look_idx := GameInput.GYRO_MODES.find(GameInput.GYRO_MODE_LOOK)
	popup._gyro_mode_option.item_selected.emit(look_idx)
	await get_tree().process_frame
	_expect(GameInput.gyro_mode_value() == GameInput.GYRO_MODE_LOOK,
			"设置页选择视角模式没有生效")
	var steer_view_slider: HSlider = popup._gyro_rows["steer_view_strength"]["slider"]
	_near(steer_view_slider.value, 0.0, "选择体感自由视角后转向联动滑杆未归零")
	steer_view_slider.value = 50.0
	await get_tree().process_frame
	_expect(GameInput.gyro_mode_value() == GameInput.GYRO_MODE_OFF,
			"拉高转向联动视角后体感模式没有自动降为关（实际 %s）" % GameInput.gyro_mode_value())
	_expect(popup._gyro_mode_option.selected == GameInput.GYRO_MODES.find(GameInput.GYRO_MODE_OFF),
			"体感模式下拉没有同步到自动降级后的值")
	GameSettings.set_value("input", "steer_view_strength", 0.0)
	GameInput.set_gyro_mode(ui_orig_mode)
	GameSettings.set_value("input", "steer_view_strength", ui_orig_strength)
	await get_tree().process_frame

	# 车声音量三档同样是运行时生成的（音频标签页里只有主音量那行）。
	if popup._audio_rows.size() != 3:
		_fail("车声音量滑杆数量不对：%d（期望 3）" % popup._audio_rows.size())
	else:
		var saved_engine := float(GameSettings.get_value("audio", "engine_volume", 1.0))
		var engine_slider: HSlider = popup._audio_rows["engine_volume"]
		_near(engine_slider.value, saved_engine * 100.0, "引擎音量滑杆初值")
		engine_slider.value = 40.0
		_near(float(GameSettings.get_value("audio", "engine_volume", 1.0)), 0.40,
				"音量滑杆 → 设置")
		GameSettings.set_value("audio", "engine_volume", saved_engine)

	var saved := GameInput.gyro_steer_deadzone()
	var slider: HSlider = popup._gyro_rows["gyro_steer_deadzone"]["slider"]
	slider.value = 20.0
	_near(GameInput.gyro_steer_deadzone(), 0.20, "滑杆 → 设置")
	# 外部改参数后「恢复默认」按钮走 `_sync_gyro_rows()`，滑杆要跟着回到 8%。
	GameInput.reset_gyro_steer_params()
	popup._sync_gyro_rows()
	_near(slider.value, 8.0, "设置 → 滑杆")
	GameInput.set_gyro_steer_deadzone(saved)
	popup.queue_free()
	await get_tree().process_frame


func _check_disabled_zero() -> void:
	# 桌面没有传感器（或陀螺仪关闭）时，倾斜舵量必须是 0，不能有残留。
	await get_tree().process_frame
	if not GameInput.gyro_steering_active():
		_near(GameInput.tilt, 0.0, "未激活时舵量为 0")
		_near(GameInput.tilt_raw, 0.0, "未激活时目标舵量为 0")
	# 设置默认值要能被 GameSettings 补齐（老配置文件没有这些键）。
	_near(float(GameSettings.get_value("input", "gyro_steer_deadzone")), 0.08, "默认死区")
	_near(float(GameSettings.get_value("input", "gyro_steer_saturation")), 1.0, "默认饱和度")
	# 默认「只转向」：转向联动视角默认开着（0.5），与体感自由视角互斥，不能默认叠加。
	_expect(GameInput.GYRO_MODES.has(GameInput.gyro_mode_value()), "模式值合法")
	_expect(GameInput.gyro_mode_value() == GameInput.GYRO_MODE_STEER,
			"默认模式应为只转向（实际 %s）" % GameInput.gyro_mode_value())
	_check_mode_migration()
	_check_mutual_exclusion()
	_check_look_exclusion()


## 老配置两个 bool → 四选一模式，四种组合都要对。
func _check_mode_migration() -> void:
	_expect(GameInput.mode_from_bools(false, false) == GameInput.GYRO_MODE_OFF,
			"都关 → 关")
	_expect(GameInput.mode_from_bools(true, false) == GameInput.GYRO_MODE_STEER,
			"只转向 → 转向")
	_expect(GameInput.mode_from_bools(false, true) == GameInput.GYRO_MODE_LOOK,
			"只看 → 视角")
	_expect(GameInput.mode_from_bools(true, true) == GameInput.GYRO_MODE_BOTH,
			"都开 → 叠加")


## 互斥保证：选"转向"时视角增量恒为零，选"视角"时舵量恒为零。
func _check_mutual_exclusion() -> void:
	var original := GameInput.gyro_mode_value()
	GameInput.set_gyro_mode(GameInput.GYRO_MODE_STEER)
	_expect(GameInput.gyro_steer_enabled and not GameInput.gyro_look_enabled,
			"转向模式：只转向")
	_expect(GameInput.gyro_look_delta == Vector2.ZERO, "转向模式：视角增量为零")
	GameInput.set_gyro_mode(GameInput.GYRO_MODE_LOOK)
	_expect(not GameInput.gyro_steer_enabled and GameInput.gyro_look_enabled,
			"视角模式：只看")
	_expect(GameInput.tilt == 0.0 and GameInput.tilt_raw == 0.0, "视角模式：舵量为零")
	GameInput.set_gyro_mode(GameInput.GYRO_MODE_OFF)
	_expect(not GameInput.gyro_steer_enabled and not GameInput.gyro_look_enabled,
			"关模式：两项都关")
	GameInput.set_gyro_mode(original)


## 体感自由视角（look/both）与转向联动视角（steer_view_strength>0）互斥：
## 设置层任一个打开都会自动关闭另一个，不能同时生效。
func _check_look_exclusion() -> void:
	var original_mode := GameInput.gyro_mode_value()
	var original_strength := float(GameSettings.get_value("input", "steer_view_strength", 0.5))
	# 打开体感自由视角 → 自动看弯心归零。
	GameSettings.set_value("input", "steer_view_strength", 0.5)
	GameInput.set_gyro_mode(GameInput.GYRO_MODE_BOTH)
	_expect(GameInput.gyro_look_enabled, "both 模式应启用体感视角")
	_expect(float(GameSettings.get_value("input", "steer_view_strength", 0.5)) <= 0.001,
			"开体感自由视角后转向联动视角未归零")
	# 调高转向联动视角 → 含 look 的模式降为只转向（both→steer、look→off）。
	GameSettings.set_value("input", "steer_view_strength", 0.5)
	_expect(GameInput.gyro_mode_value() == GameInput.GYRO_MODE_STEER,
			"开转向联动后 both 未降为 steer（实际 %s）" % GameInput.gyro_mode_value())
	_expect(not GameInput.gyro_look_enabled, "开转向联动后体感视角仍在生效")
	GameInput.set_gyro_mode(GameInput.GYRO_MODE_LOOK)
	_expect(float(GameSettings.get_value("input", "steer_view_strength", 0.5)) <= 0.001,
			"look 模式开启后转向联动未归零")
	GameSettings.set_value("input", "steer_view_strength", 0.5)
	_expect(GameInput.gyro_mode_value() == GameInput.GYRO_MODE_OFF,
			"look 模式遇转向联动未降为 off（实际 %s）" % GameInput.gyro_mode_value())
	# 恢复，保证不影响后续断言与用户配置。
	GameSettings.set_value("input", "steer_view_strength", 0.0)
	GameInput.set_gyro_mode(original_mode)
	GameSettings.set_value("input", "steer_view_strength", original_strength)


func _near(actual: float, expected: float, label: String) -> void:
	if absf(actual - expected) > 0.002:
		_fail("%s：期望 %.3f，实际 %.3f" % [label, expected, actual])


func _expect(condition: bool, label: String) -> void:
	if not condition:
		_fail(label)


func _fail(message: String) -> void:
	push_error("[gyro-smoke] " + message)
	_ok = false
