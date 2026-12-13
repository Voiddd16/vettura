extends Node
## 本地赛会冒烟：真车停在赛道上，验证 WorldBody → RaceControl → HUD 的
## 黄旗/VSC 链路。不是夹具：用的是真实 Jolt 世界与 Daytona。
##
## ```bash
## godot --path . res://probes/race_probe.tscn --resolution 1280x720
## ```
##
## 输出 `build/race_yellow.png`，最后一行 `[race-probe] PASS`。

const Drive := preload("res://game/drive.tscn")

var _ok := true
var _drive: Node


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	GameSettings.set_value("ui", "hud_style", "telemetry")
	_apply_track_and_car()
	GameSettings.save()

	_drive = Drive.instantiate()
	add_child(_drive)
	var started := Time.get_ticks_msec()
	while _drive._loading.visible and Time.get_ticks_msec() - started < 180000:
		await get_tree().process_frame
	if _drive._world == null or _drive._hud == null:
		_fail("世界或 HUD 没起来")
		_finish()
		return
	while _drive._hud.countdown_active():
		await get_tree().process_frame
	# 这是本地赛会的诊断探针：显式启动，不改变游戏默认（默认只留 race_info 接口）。
	# 注意赛制：`race` 默认带 **1 圈编队圈**（`ext/sim` 的 `default_start`），绿旗前
	# 赛会完全不推进（不计时/不判罚/不记圈），探针只跑几秒到不了 GREEN，黄旗/VSC
	# 就永远等不到。这里显式切到 `sprint`（编队圈 0），专门验「停车 → 黄旗 → VSC」。
	_drive._world.set_race_session("sprint")
	_drive._world.start_race(1)

	# 起步 4 秒，然后踩死刹车停在赛道上。
	Input.action_press("game_throttle")
	await get_tree().create_timer(4.0).timeout
	Input.action_release("game_throttle")
	Input.action_press("game_brake")
	await get_tree().create_timer(1.5).timeout
	Input.action_release("game_brake")

	# 停车 4 秒：赛会应在 2.5 s 后把这个区标黄。
	await get_tree().create_timer(4.0).timeout
	var state = _drive._hud.state
	var race: Dictionary = state.race
	if race.is_empty() or not bool(race.get("active", false)):
		_fail("赛会没有启动")
	else:
		print("[race-probe] phase=%s sectors=%s message=%s" % [
			race.get("phase"), race.get("sectors"), race.get("message", ""),
		])
		var phase := String(race.get("phase", ""))
		if not phase.contains("YELLOW") and not phase.contains("VSC"):
			_fail("停车后没有黄旗/VSC：%s" % phase)
	_save("race_yellow")

	# 继续停 14 秒：单区黄变双黄，双黄持续 4 s 后应部署 VSC。
	await get_tree().create_timer(14.0).timeout
	race = state.race
	var vsc_phase := String(race.get("phase", ""))
	print("[race-probe] long stop phase=%s message=%s" % [vsc_phase, race.get("message", "")])
	if not vsc_phase.contains("VSC"):
		_fail("长时间停车没有触发 VSC：%s" % vsc_phase)
	_save("race_vsc")
	_finish()


func _apply_track_and_car() -> void:
	for entry in ModLibrary.cars():
		if String(entry.path).get_file() == "trr_porsche_992_gt3r":
			GameSettings.set_value("garage", "car_path", entry.path)
			break
	for entry in ModLibrary.tracks():
		if String(entry.path).get_file() == "daytona_2017":
			GameSettings.set_value("race", "track_path", entry.path)
			GameSettings.set_value("race", "track_layout", "roadcourse")
			break


func _save(name: String) -> void:
	# 无头模式没有可回读的帧缓冲：`get_texture().get_image()` 返回 null，直接
	# `save_png` 会打 `SCRIPT ERROR: Cannot call method 'save_png' on a null value`。
	# 截图只是诊断产物，拿不到就跳过（探针本来就支持 headless 跑）。
	if DisplayServer.get_name() == "headless":
		return
	var texture := get_viewport().get_texture()
	var image := texture.get_image() if texture != null else null
	if image == null:
		return
	var path := ProjectSettings.globalize_path("res://build/%s.png" % name)
	if image.save_png(path) != OK:
		_fail("截图失败")
	else:
		print("[race-probe] shot %s" % path)


func _finish() -> void:
	print("[race-probe] %s" % ("PASS" if _ok else "FAIL"))
	get_tree().quit(0 if _ok else 1)


func _fail(message: String) -> void:
	_ok = false
	push_error("[race-probe] " + message)
