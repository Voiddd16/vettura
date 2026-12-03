extends Node
## 赛会接口冒烟：不启动本地赛会，只把一份外部 `race_info` 字典推给 WorldBody，
## 验证 HUD 的旗帜条/消息条会读它，清除后回到无赛会状态。

const Drive := preload("res://game/drive.tscn")

var _ok := true


func _ready() -> void:
	GameSettings.set_value("ui", "hud_style", "telemetry")
	var drive: Node = Drive.instantiate()
	add_child(drive)
	var started := Time.get_ticks_msec()
	while drive._loading.visible and Time.get_ticks_msec() - started < 180000:
		await get_tree().process_frame
	if drive._world == null:
		_fail("世界没起来")
		_finish()
		return

	var feed := {
		"active": true, "phase": "VSC", "total_laps": 5, "leader_lap": 2,
		"checkered": false, "sectors": PackedInt32Array([1, 1, 0]),
		"message": "VSC DEPLOYED · 90 KM/H", "tone": "warn",
		"player": {
			"position": 3, "laps": 2, "blue": false, "in_pit": false,
			"pit_requested": false, "pit_serviced": false, "pit_elapsed_s": 0.0,
			"pit_progress": 0.0, "pit_in_box": false, "pit_service_progress": 0.0,
			"penalty_s": 5.0, "strikes": 3, "lap_invalid": false,
			"finished": false, "retired": false,
		},
		"standings": [],
		"events": [{"text": "VSC DEPLOYED · 90 KM/H", "tone": "warn", "at_s": 10.0,
				"kind": "Flag", "car": -1}],
	}
	drive._world.set_race_feed(feed)
	await get_tree().create_timer(0.4).timeout
	var state = drive._hud.state
	if state.race.is_empty() or String(state.race.get("phase", "")) != "VSC":
		_fail("HUD 没读到外部赛会：%s" % [state.race])
	else:
		print("[race-feed] phase=%s penalty=%s" % [
			state.race.get("phase"), state.race.get("player", {}).get("penalty_s"),
		])
	_save()
	drive._world.clear_race_feed()
	await get_tree().create_timer(0.3).timeout
	if not state.race.is_empty() and bool(state.race.get("active", false)):
		_fail("clear_race_feed 后 HUD 仍然认为赛会激活")
	_finish()


func _save() -> void:
	var image := get_viewport().get_texture().get_image()
	var path := ProjectSettings.globalize_path("res://build/race_feed.png")
	if image.save_png(path) != OK:
		_fail("截图失败")
	else:
		print("[race-feed] shot %s" % path)


func _finish() -> void:
	print("[race-feed] %s" % ("PASS" if _ok else "FAIL"))
	get_tree().quit(0 if _ok else 1)


func _fail(message: String) -> void:
	_ok = false
	push_error("[race-feed] " + message)
