extends Node
## 遥测 HUD 的真车冒烟：在真实车辆/赛道上跑十几秒，截图并检查遥测不是全零。
##
## ```bash
## godot --path . res://probes/hud_drive_probe.tscn --resolution 1920x1080
## ```
##
## 输出 `build/hud_drive.png`，最后一行 `[hud-drive] PASS`。

const Drive := preload("res://game/drive.tscn")

var _ok := true
var _drive: Node


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	var style := OS.get_environment("VETTURA_HUD_STYLE").strip_edges()
	if style.is_empty():
		style = "telemetry"
	GameSettings.set_value("ui", "hud_style", style)
	_apply_track_and_car()
	GameSettings.save()

	_drive = Drive.instantiate()
	add_child(_drive)
	var started := Time.get_ticks_msec()
	while _drive._loading.visible and Time.get_ticks_msec() - started < 180000:
		await get_tree().process_frame
	if _drive._world == null or not _drive._world.is_track_loaded():
		_fail("赛道没加载")
		_finish()
		return
	if _drive._hud == null:
		_fail("HUD 没创建")
		_finish()
		return
	if String(_drive._hud.get_meta("hud_style", "")) != style:
		_fail("HUD 风格不是 %s：%s" % [style, _drive._hud.get_meta("hud_style", "")])
		_finish()
		return

	while _drive._hud.countdown_active():
		await get_tree().process_frame

	Input.action_press("game_throttle")
	await get_tree().create_timer(9.0).timeout
	Input.action_release("game_throttle")
	await get_tree().create_timer(0.6).timeout

	var hud = _drive._hud
	var state = hud.state
	if state == null or state.player == null:
		_fail("HUD 状态为空")
	else:
		var telemetry: Dictionary = state.player.telemetry
		var speed := float(telemetry.get("speed_kmh", 0.0))
		if speed < 20.0:
			_fail("车辆没有动：speed=%.1f" % speed)
		if state.cars.size() < 2:
			_fail("没有对手，计时塔/雷达测不到东西")
		if state.ai_points.size() < 100:
			_fail("AI 线点太少")
		if not _drive._world.has_method("race_info"):
			_fail("WorldBody 没有 race_info 接口")
		var race: Dictionary = state.race
		print("[hud-drive] race feed active=%s phase=%s" % [
			race.get("active", false), race.get("phase", "—"),
		])
		print("[hud-drive] speed=%.0f gear=%d rpm=%.0f cars=%d delta=%s" % [
			speed, state.player.gear(), state.player.rpm(), state.cars.size(), state.delta,
		])
	_print_hud_tree(hud)
	if OS.get_environment("HUD_DRIVE_DUMP_MATS") == "1":
		# `_drive` 声明成 `Node`，`_drive._car` 是动态访问，类型推不出来；
		# 显式标注，否则 `:=` 在"警告即错误"下直接让整个脚本解析失败。
		var car: Node = _drive._car
		if car != null:
			var seen := {}
			for node in car.find_children("*", "MeshInstance3D", true, false):
				var mi := node as MeshInstance3D
				if mi == null or mi.mesh == null:
					continue
				for surface in mi.mesh.get_surface_count():
					var mat := mi.get_surface_override_material(surface)
					if mat == null:
						mat = mi.mesh.surface_get_material(surface)
					var base := mat as BaseMaterial3D
					if base == null:
						continue
					var key := "%s|%d|%.2f|%.2f|%s" % [base.resource_name, base.transparency,
						base.albedo_color.a, base.roughness, str(base.shading_mode)]
					if seen.has(key):
						continue
					seen[key] = true
					print("[hud-drive] mat %s" % key)
	_save()
	_finish()


func _apply_track_and_car() -> void:
	var wanted_car := OS.get_environment("HUD_DRIVE_CAR").strip_edges()
	if wanted_car.is_empty():
		wanted_car = "trr_porsche_992_gt3r"
	for entry in ModLibrary.cars():
		if String(entry.path).get_file() == wanted_car:
			GameSettings.set_value("garage", "car_path", entry.path)
			break
	var wanted_skin := OS.get_environment("HUD_DRIVE_LIVERY").strip_edges()
	if not wanted_skin.is_empty():
		GameSettings.set_skin_for_car(String(ModLibrary.cars().filter(
			func(e): return String(e.path).get_file() == wanted_car)[0].path), wanted_skin)
	for entry in ModLibrary.tracks():
		if String(entry.path).get_file() == "daytona_2017":
			GameSettings.set_value("race", "track_path", entry.path)
			GameSettings.set_value("race", "track_layout", "roadcourse")
			break


func _print_hud_tree(hud: Control) -> void:
	var names: Array = []
	for child in hud.get_children():
		names.append(child.name)
	print("[hud-drive] modules=%s" % [names])


func _save() -> void:
	var image := get_viewport().get_texture().get_image()
	var path := ProjectSettings.globalize_path("res://build/hud_drive_%s.png" % OS.get_environment("VETTURA_HUD_STYLE").strip_edges())
	if image.save_png(path) != OK:
		_fail("截图失败")
	else:
		print("[hud-drive] shot %s" % path)


func _finish() -> void:
	print("[hud-drive] %s" % ("PASS" if _ok else "FAIL"))
	get_tree().quit(0 if _ok else 1)


func _fail(message: String) -> void:
	_ok = false
	push_error("[hud-drive] " + message)
