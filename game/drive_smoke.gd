extends Node3D
## 自由驾驶页无头冒烟：真实赛道 + 真实车 + WorldBody + HUD 能否起来。
##
## ```bash
## godot --headless --path . res://game/drive_smoke.tscn
## ```
##
## 本地没有 mods/ 时输出 SKIP；不要求完成一圈，只验证加载、车辆生成、HUD 与
## 重置/暂停设置链路。

const Drive := preload("res://game/drive.tscn")
const LOAD_TIMEOUT_MS := 180000

var _ok := true


func _ready() -> void:
	# 断言中文 HUD；固定 locale，避免系统语言为英文时误报。
	TranslationServer.set_locale("zh_CN")
	if ModLibrary.tracks().is_empty() or ModLibrary.cars().is_empty():
		print("[drive-smoke] SKIP: 没有可用车辆/赛道")
		get_tree().quit(0)
		return

	var drive: Node3D = Drive.instantiate()
	add_child(drive)
	var started := Time.get_ticks_msec()
	while drive._loading.visible and Time.get_ticks_msec() - started < LOAD_TIMEOUT_MS:
		await get_tree().process_frame
	await get_tree().process_frame

	if drive._world == null or not drive._world.is_track_loaded():
		_fail("WorldBody 没有加载赛道")
	if drive._car == null:
		_fail("没有生成车辆")
	if drive._hud == null:
		_fail("HUD 没有创建")
	elif String(drive._hud.get_meta("hud_style", "")) != HudManager.current_id():
		_fail("HUD 风格与 HudManager 不一致")
	elif HudManager.available_ids().is_empty():
		_fail("没有可用 HUD 风格")
	if drive._camera_button.text.find("视角") == -1:
		_fail("相机按钮文本异常：%s" % drive._camera_button.text)

	print("[drive-smoke] HUD=%s 可用=%s" % [HudManager.current_id(), HudManager.available_ids()])

	# 发车倒计时会锁住输入，等它结束再测油门。
	var waited := Time.get_ticks_msec()
	while drive._hud != null and drive._hud.countdown_active() \
			and Time.get_ticks_msec() - waited < 8000:
		await get_tree().process_frame

	# 真的给 1.5 秒油门，确认 WorldBody → VehicleBody 物理链路在驾驶页里是通的。
	if drive._car != null:
		var start: Vector3 = drive._car.global_position
		Input.action_press("game_throttle")
		await get_tree().create_timer(1.5, true).timeout
		Input.action_release("game_throttle")
		await get_tree().process_frame
		if start.distance_to(drive._car.global_position) < 1.0:
			_fail("油门 1.5 秒车辆没有移动")
		else:
			print("[drive-smoke] moved %.2f m" % start.distance_to(drive._car.global_position))

	if drive._car != null:
		drive._on_reset_pressed()
		await get_tree().process_frame
		if not (is_finite(drive._car.global_position.x)
				and is_finite(drive._car.global_position.y)
				and is_finite(drive._car.global_position.z)):
			_fail("重置后车辆位置不是有限数")

	# 车后自由视角：必须以车本身为轴公转（机位绕车中心转、车留在画面同一位置），
	# 不是相机在车后机位原地自转；座舱视角保持"头在原地转"，向下俯瞰不能钻进地面。
	if drive._car != null:
		var car_xf: Transform3D = drive._car.global_transform
		# 与 drive.gd 的 CHASE_PIVOT_LOCAL / CHASE_MIN_PITCH 对应。
		var pivot: Vector3 = car_xf * Vector3(0.0, 0.75, 0.0)
		drive._camera_mode = 0
		drive._look_offset = Vector2.ZERO
		drive._camera_snap = true
		drive._update_camera(0.016)
		var base_pos: Vector3 = drive._camera.global_position
		var base_fwd: Vector3 = -drive._camera.global_transform.basis.z
		var base_angle := base_fwd.angle_to((pivot - base_pos).normalized())
		var base_radius := base_pos.distance_to(pivot)

		# 右偏航：机位应绕到车左侧、半径不变、车中心在画面中的构图角不变。
		drive._look_offset = Vector2(0.8, 0.0)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var yaw_pos: Vector3 = drive._camera.global_position
		var yaw_fwd: Vector3 = -drive._camera.global_transform.basis.z
		var yaw_angle := yaw_fwd.angle_to((pivot - yaw_pos).normalized())
		if yaw_pos.distance_to(base_pos) < base_radius * 0.25:
			_fail("车后自由视角仍原地转：机位只移动了 %.2f m" % yaw_pos.distance_to(base_pos))
		if absf(yaw_pos.distance_to(pivot) - base_radius) > 0.02:
			_fail("车后公转半径变化：%.3f → %.3f" % [base_radius, yaw_pos.distance_to(pivot)])
		if (car_xf.affine_inverse() * yaw_pos).x > -1.0:
			_fail("车后自由视角方向不对：右偏航应把机位绕到车左侧")
		if absf(yaw_angle - base_angle) > 0.01:
			_fail("车后公转时构图角度变了：%.3f → %.3f" % [base_angle, yaw_angle])

		# 向上俯仰（look.y > 0）：机位升高、仍绕车中心，构图角不变。
		drive._look_offset = Vector2(0.0, 0.4)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var high_pos: Vector3 = drive._camera.global_position
		var high_fwd: Vector3 = -drive._camera.global_transform.basis.z
		var high_angle := high_fwd.angle_to((pivot - high_pos).normalized())
		if high_pos.y <= base_pos.y + 0.5:
			_fail("车后向上俯仰没有抬升机位：y %.2f → %.2f" % [base_pos.y, high_pos.y])
		if absf(high_pos.distance_to(pivot) - base_radius) > 0.02:
			_fail("车后向上俯仰后公转半径变了：%.3f → %.3f" % [base_radius, high_pos.distance_to(pivot)])
		if absf(high_angle - base_angle) > 0.01:
			_fail("车后向上俯仰后构图角度变了：%.3f → %.3f" % [base_angle, high_angle])

		# 向下俯仰到 LOOK_PITCH_LIMIT：机位被净空钳住，不能低于车原点地面 0.35 m。
		drive._look_offset = Vector2(0.0, -0.55)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var low_pos: Vector3 = drive._camera.global_position
		if low_pos.y < car_xf.origin.y + 0.35:
			_fail("车后向下俯仰钻进地面：camera.y=%.3f car.y=%.3f" % [low_pos.y, car_xf.origin.y])
		if absf(low_pos.distance_to(pivot) - base_radius) > 0.02:
			_fail("车后向下俯仰后公转半径变了：%.3f → %.3f" % [base_radius, low_pos.distance_to(pivot)])

		# 座舱视角仍是原地转头：自由视角不移动眼位。
		drive._camera_mode = 1
		drive._look_offset = Vector2(0.5, 0.2)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var eye: Vector3 = car_xf * Vector3(0.0, 0.93, 0.05)
		if drive._camera.global_position.distance_to(eye) > 0.02:
			_fail("驾驶位自由视角不应移动机位")

		# 安全角度钳制：超出范围的大角度（绕过输入层直接塞给相机）也不能把
		# 机位甩进护栏/车身下方。
		drive._camera_mode = 0
		drive._look_offset = Vector2(99.0, 99.0)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var max_local: Vector3 = car_xf.affine_inverse() * drive._camera.global_position
		var max_yaw := absf(atan2(-max_local.x, max_local.z))
		if max_yaw > 0.36 or max_local.y > 4.0:
			_fail("车后自由视角最大角度未钳制：yaw=%.2f height=%.2f" % [max_yaw, max_local.y])
		drive._look_offset = Vector2(-99.0, -99.0)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var low_local: Vector3 = car_xf.affine_inverse() * drive._camera.global_position
		if absf(atan2(-low_local.x, low_local.z)) > 0.36 or low_local.y < 0.35:
			_fail("车后自由视角低角度/侧向未钳制：yaw=%.2f height=%.2f" % [
				atan2(-low_local.x, low_local.z), low_local.y])

		drive._camera_mode = 0
		drive._look_offset = Vector2.ZERO
		drive._camera_snap = true
		drive._update_camera(0.016)
		print("[drive-smoke] chase orbit ok radius=%.2f framing=%.1f°" % [base_radius, rad_to_deg(base_angle)])

	# 自动看弯心：死区/柔化/慢滤波防抖 + 与手动自由视角互斥。
	if drive._car != null:
		var orig_strength := float(GameSettings.get_value("input", "steer_view_strength", 0.5))
		var orig_gyro_mode := String(GameSettings.get_value("input", "gyro_mode", "steer"))
		var full: float = drive.steer_view_target(1.0, 1.0)
		if absf(drive.steer_view_target(0.09, 1.0)) > 0.0001:
			_fail("转向联动视角死区没吃掉中心微抖（±0.09 舵量仍转动）")
		if absf(full - drive.STEER_VIEW_MAX_YAW) > 0.002:
			_fail("转向联动视角满舵目标角异常：%.3f" % full)
		var half: float = drive.steer_view_target(0.5, 1.0)
		if half <= 0.0 or half > full * 0.55:
			_fail("转向联动视角中段没有柔化：half=%.3f full=%.3f" % [half, full])
		var jitter_yaw := 0.0
		for i in 60:
			var noisy := 0.08 if i % 2 == 0 else -0.08
			jitter_yaw = drive.steer_view_next(jitter_yaw,
					drive.steer_view_target(noisy, 1.0), 1.0 / 60.0)
		if absf(jitter_yaw) > 0.0001:
			_fail("中性附近 ±8%% 抖动仍让视角摆动：%.4f rad" % jitter_yaw)
		var first_step: float = drive.steer_view_next(0.0, full, 1.0 / 60.0)
		if first_step > full * 0.05:
			_fail("转向联动视角单帧跟进太快（一帧到 %.1f%%），防抖不足" % [
				first_step / full * 100.0])
		# 配置层互斥：开体感自由视角（look/both）会把自动看弯心归零；
		# 反过来调高自动看弯心会把含 look 的模式降为 steer/off。
		GameSettings.set_value("input", "steer_view_strength", 0.5)
		GameSettings.set_value("input", "gyro_mode", "both")
		if float(GameSettings.get_value("input", "steer_view_strength", 0.5)) > 0.001:
			_fail("体感自由视角与转向联动视角仍可同时开启（模式 both 后强度未归零）")
		GameSettings.set_value("input", "steer_view_strength", 0.5)
		if String(GameSettings.get_value("input", "gyro_mode", "steer")) != "steer":
			_fail("转向联动视角开启时体感模式仍含自由视角：%s" % [
				GameSettings.get_value("input", "gyro_mode", "")])
		# 运行时互斥：座舱 + 自动看弯心开启时，手动自由视角不得再叠加到镜头上。
		drive._camera_mode = 1
		drive._steer_view_yaw = 0.0
		drive._look_offset = Vector2.ZERO
		drive._camera_snap = true
		drive._update_camera(0.016)
		var apex_q: Quaternion = drive._camera.global_transform.basis.get_rotation_quaternion()
		drive._look_offset = Vector2(0.30, 0.15)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var overlaid_q: Quaternion = drive._camera.global_transform.basis.get_rotation_quaternion()
		if apex_q.angle_to(overlaid_q) > 0.002:
			_fail("自动看弯心开启时座舱仍叠加了手动视角（偏转 %.3f rad）" % apex_q.angle_to(overlaid_q))
		GameSettings.set_value("input", "steer_view_strength", 0.0)
		drive._look_offset = Vector2(0.30, 0.15)
		drive._camera_snap = true
		drive._update_camera(0.016)
		var manual_q: Quaternion = drive._camera.global_transform.basis.get_rotation_quaternion()
		if apex_q.angle_to(manual_q) < 0.05:
			_fail("关闭转向联动视角后手动自由视角不生效")
		drive._camera_mode = 0
		drive._look_offset = Vector2.ZERO
		drive._steer_view_yaw = 0.0
		drive._camera_snap = true
		drive._update_camera(0.016)
		GameSettings.set_value("input", "gyro_mode", orig_gyro_mode)
		GameSettings.set_value("input", "steer_view_strength", orig_strength)
		print("[drive-smoke] steer-view deadzone/filter/exclusion ok")

	# 画面色彩配置：亮度/对比度/饱和度必须写进 3D Environment，且与天气/雨的基准叠乘。
	var weather_rig := drive.get_node_or_null("WeatherRig") as WorldEnvironment
	if weather_rig == null or weather_rig.environment == null:
		_fail("缺少 WeatherRig/Environment，无法验证画面色彩设置")
	else:
		var color_env: Environment = weather_rig.environment
		var orig_b := float(GameSettings.get_value("video", "brightness", 1.0))
		var orig_c := float(GameSettings.get_value("video", "contrast", 1.0))
		var orig_s := float(GameSettings.get_value("video", "saturation", 1.0))
		GameSettings.set_value("video", "brightness", 1.5)
		GameSettings.set_value("video", "contrast", 1.2)
		GameSettings.set_value("video", "saturation", 0.5)
		await get_tree().process_frame
		var live_base: Vector3 = RenderFX.environment_base_adjustment(color_env)
		if absf(color_env.adjustment_brightness - live_base.x * 1.5) > 0.05:
			_fail("亮度设置没有叠进 Environment：%.2f vs %.2f" % [
				color_env.adjustment_brightness, live_base.x * 1.5])
		if absf(color_env.adjustment_contrast - live_base.y * 1.2) > 0.05:
			_fail("对比度设置没有叠进 Environment：%.2f vs %.2f" % [
				color_env.adjustment_contrast, live_base.y * 1.2])
		if absf(color_env.adjustment_saturation - live_base.z * 0.5) > 0.05:
			_fail("饱和度设置没有叠进 Environment：%.2f vs %.2f" % [
				color_env.adjustment_saturation, live_base.z * 0.5])
		var probe_env := Environment.new()
		RenderFX.apply_environment_adjustment(probe_env, 1.0, 1.04, 0.82)
		if absf(probe_env.adjustment_brightness - 1.5) > 0.01 \
				or absf(probe_env.adjustment_contrast - 1.04 * 1.2) > 0.01 \
				or absf(probe_env.adjustment_saturation - 0.82 * 0.5) > 0.01:
			_fail("天气/雨基准与用户色彩倍率没有叠乘：%s" % str([
				probe_env.adjustment_brightness, probe_env.adjustment_contrast,
				probe_env.adjustment_saturation]))
		GameSettings.set_value("video", "brightness", orig_b)
		GameSettings.set_value("video", "contrast", orig_c)
		GameSettings.set_value("video", "saturation", orig_s)
		await get_tree().process_frame
		print("[drive-smoke] color settings ok brightness=%.2f contrast=%.2f saturation=%.2f" % [
			live_base.x * 1.5, live_base.y * 1.2, live_base.z * 0.5])

	# 设置弹窗会暂停整棵树；用 process_always 计时器等一帧，验证暂停时 UI 仍能跑。
	drive._on_settings_pressed()
	if not get_tree().paused:
		_fail("设置弹窗没有暂停游戏")
	await get_tree().create_timer(0.2, true).timeout
	if drive._settings_layer == null:
		_fail("暂停后设置弹窗没有保持存在")
	drive._close_settings()
	await get_tree().create_timer(0.05, true).timeout
	if get_tree().paused:
		_fail("关闭设置后没有恢复游戏")

	# 天气选择：开始菜单写进 [race] weather，进驾驶页后必须写进 WorldBody。
	if drive._world != null:
		var orig_weather := String(GameSettings.get_value("race", "weather", "dry"))
		GameSettings.set_value("race", "weather", "storm")
		drive._apply_selected_weather()
		await get_tree().process_frame
		var wet := float(drive._world.get_weather().get("wetness", 0.0))
		if wet < 0.9:
			_fail("暴雨天气没有写进 WorldBody：wetness=%.2f" % wet)
		GameSettings.set_value("race", "weather", orig_weather)
		drive._apply_selected_weather()
		await get_tree().process_frame

	# 控制菜单：展开自动暂停（含音频），按钮够大，继续后恢复。
	if drive._menu_button.size.y < 48.0:
		_fail("控制菜单按钮高度不足 48：%.0f" % drive._menu_button.size.y)
	for button in [drive._resume_button, drive._camera_button, drive._reset_button,
			drive._settings_button, drive._lobby_button]:
		if (button as Button).custom_minimum_size.y < 48.0:
			_fail("控制菜单按钮 %s 高度不足 48：%.0f" % [
					button.name, (button as Button).custom_minimum_size.y])
	drive._on_menu_pressed()
	if not get_tree().paused:
		_fail("展开控制菜单没有自动暂停")
	if not drive._actions.visible:
		_fail("控制菜单面板没有展开")
	await get_tree().create_timer(0.05, true).timeout
	if not drive._actions.visible:
		_fail("暂停状态下控制菜单不能保持显示")
	drive._on_resume_pressed()
	await get_tree().create_timer(0.05, true).timeout
	if get_tree().paused:
		_fail("继续游戏后没有恢复")
	if drive._actions.visible:
		_fail("继续游戏后控制菜单没有收起")
	print("[drive-smoke] control menu pause/resume + weather ok")

	# 底盘调校页：控件由车模 setup.ini 动态生成，打开/关闭都要能走通。
	drive._open_setup_popup()
	if not get_tree().paused:
		_fail("调校页没有暂停游戏")
	await get_tree().create_timer(0.1, true).timeout
	if drive._settings_layer == null:
		_fail("调校页没有创建")
	drive._close_settings()
	await get_tree().create_timer(0.05, true).timeout
	if get_tree().paused:
		_fail("关闭调校页后没有恢复游戏")

	if _ok:
		print("[drive-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[drive-smoke] FAIL")
		get_tree().quit(1)


func _fail(message: String) -> void:
	push_error("[drive-smoke] " + message)
	_ok = false
