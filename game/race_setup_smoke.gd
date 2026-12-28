extends Node
## 开始游戏菜单无头冒烟：验证六项选择、按钮触控尺寸，以及按下开始后写入设置。

const ROOT := "user://mods/race_setup_smoke_tmp"
const RaceSetup := preload("res://game/race_setup.tscn")

var _ok := true
var _started := false
var _saved := {}


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	for pair in [
		["garage", "car_path"], ["garage", "skins"],
		["race", "track_path"], ["race", "track_layout"],
		["race", "weather"], ["race", "opponents"],
		["race", "session"], ["race", "weekend"],
	]:
		_saved["%s/%s" % [pair[0], pair[1]]] = \
				GameSettings.get_value(pair[0], pair[1], null)

	_remove_recursive(ProjectSettings.globalize_path(ROOT))
	_make_tree()
	ModLibrary.rescan()

	var panel: Control = RaceSetup.instantiate()
	add_child(panel)
	await get_tree().process_frame
	panel.start_requested.connect(_on_started)

	var car_path := ROOT.path_join("cars/smoke_car_ui")
	var track_path := ROOT.path_join("tracks/smoke_track_ui")
	var car_index := _find_meta(panel._car_option, car_path)
	if car_index < 0:
		_fail("开始菜单没有列出测试车辆")
	else:
		_choose(panel._car_option, car_index)
	var track_index := _find_track_meta(panel._track_option, track_path)
	if track_index < 0:
		_fail("开始菜单没有列出测试赛道")
	else:
		_choose(panel._track_option, track_index)

	if panel._livery_option.item_count < 1:
		_fail("涂装下拉为空（至少应包含原厂外观）")
	_choose(panel._livery_option, 0)
	_select_weather(panel, "storm")
	_select_ai(panel, 2)
	_select_mode(panel, "qualifying")

	# 触控目标：菜单按钮与所有选项/开始按钮至少 48 px 高。
	for control in [
		panel._car_option, panel._livery_option, panel._track_option,
		panel._weather_option, panel._ai_option, panel._mode_option,
		panel._start_button, panel._close_button,
	]:
		if (control as Control).custom_minimum_size.y < 48.0:
			_fail("%s 触控高度不足 48: %.0f" % [
					control.name, (control as Control).custom_minimum_size.y])

	panel._on_start_pressed()
	if not _started:
		_fail("开始游戏没有发出 start_requested")
	if String(GameSettings.get_value("garage", "car_path", "")) != car_path:
		_fail("车辆选择没有写入 GameSettings")
	if String(GameSettings.get_value("race", "track_path", "")) != track_path:
		_fail("赛道选择没有写入 GameSettings")
	if String(GameSettings.get_value("race", "weather", "")) != "storm":
		_fail("天气选择没有写入 GameSettings")
	if int(GameSettings.get_value("race", "opponents", -1)) != 2:
		_fail("AI 对手数量没有写入 GameSettings")
	if String(GameSettings.get_value("race", "session", "")) != "qualifying":
		_fail("模式没有写入 GameSettings")
	if not String(GameSettings.get_value("race", "weekend", "x")).is_empty():
		_fail("开始菜单应清掉周末清单覆盖")

	# 周末清单是同一「模式」下拉里的独立选项：选择后必须保留 weekend id。
	var weekend_index := _find_mode(panel, "race", "gt3-double")
	if weekend_index < 0:
		_fail("模式下拉缺少内置周末清单 gt3-double")
	else:
		_started = false
		_choose(panel._mode_option, weekend_index)
		panel._on_start_pressed()
		if not _started:
			_fail("周末模式没有发出 start_requested")
		if String(GameSettings.get_value("race", "weekend", "")) != "gt3-double":
			_fail("周末模式没有写入 weekend id")
		if String(GameSettings.get_value("race", "session", "")) != "race":
			_fail("周末模式的默认 session 应为 race")

	# 重新打开菜单时应选中已保存的周末清单，而不是悄悄回退到正赛。
	GameSettings.set_value("race", "weekend", "gt3-double")
	var reopened: Control = RaceSetup.instantiate()
	add_child(reopened)
	await get_tree().process_frame
	var reopened_meta: Variant = reopened._mode_option.get_item_metadata(
			reopened._mode_option.selected)
	if not (reopened_meta is Dictionary) \
			or String((reopened_meta as Dictionary).get("weekend", "")) != "gt3-double":
		_fail("重新打开开始菜单没有选中已保存的周末清单")
	reopened.queue_free()
	await get_tree().process_frame

	panel.queue_free()
	await get_tree().process_frame
	_restore_settings()
	_remove_recursive(ProjectSettings.globalize_path(ROOT))
	ModLibrary.rescan()
	if _ok:
		print("[race-setup-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[race-setup-smoke] FAIL")
		get_tree().quit(1)


func _on_started() -> void:
	_started = true


func _select_weather(panel: Control, id: String) -> void:
	for index in panel._weather_option.item_count:
		if String(panel._weather_option.get_item_metadata(index)) == id:
			_choose(panel._weather_option, index)
			return
	_fail("天气下拉缺少：%s" % id)


func _select_ai(panel: Control, count: int) -> void:
	for index in panel._ai_option.item_count:
		if int(panel._ai_option.get_item_metadata(index)) == count:
			_choose(panel._ai_option, index)
			return
	_fail("AI 下拉缺少：%d" % count)


func _select_mode(panel: Control, id: String) -> void:
	for index in panel._mode_option.item_count:
		var meta: Variant = panel._mode_option.get_item_metadata(index)
		if meta is Dictionary and String((meta as Dictionary).get("session", "")) == id \
				and String((meta as Dictionary).get("weekend", "")).is_empty():
			_choose(panel._mode_option, index)
			return
	_fail("模式下拉缺少：%s" % id)


func _find_mode(panel: Control, session: String, weekend: String) -> int:
	for index in panel._mode_option.item_count:
		var meta: Variant = panel._mode_option.get_item_metadata(index)
		if meta is Dictionary \
				and String((meta as Dictionary).get("session", "")) == session \
				and String((meta as Dictionary).get("weekend", "")) == weekend:
			return index
	return -1


func _choose(option: OptionButton, index: int) -> void:
	option.select(index)
	option.item_selected.emit(index)


func _find_meta(option: OptionButton, value: String) -> int:
	for index in option.item_count:
		var meta: Variant = option.get_item_metadata(index)
		if meta is String and String(meta) == value:
			return index
	return -1


func _find_track_meta(option: OptionButton, value: String) -> int:
	for index in option.item_count:
		var meta: Variant = option.get_item_metadata(index)
		if meta is Dictionary and String((meta as Dictionary).get("path", "")) == value:
			return index
	return -1


func _restore_settings() -> void:
	for key: String in _saved:
		var parts := key.split("/", true, 1)
		GameSettings.set_value(parts[0], parts[1], _saved[key])
	GameSettings.save()


func _make_tree() -> void:
	var car := ProjectSettings.globalize_path(ROOT.path_join("cars/smoke_car_ui"))
	DirAccess.make_dir_recursive_absolute(car)
	_file(car.path_join("data.acd"), "not-a-real-acd")
	_file(car.path_join("smoke_car_ui.kn5"))
	var track := ProjectSettings.globalize_path(ROOT.path_join("tracks/smoke_track_ui"))
	DirAccess.make_dir_recursive_absolute(track)
	_file(track.path_join("models.ini"), "[MODEL_0]\nFILE=track.kn5\n")
	_file(track.path_join("track.kn5"))


func _file(path: String, contents: String = "") -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		_fail("无法写入 %s" % path)
		return
	file.store_string(contents)
	file.close()


func _remove_recursive(target: String) -> void:
	var dir := DirAccess.open(target)
	if dir == null:
		return
	dir.list_dir_begin()
	var entry := dir.get_next()
	while entry != "":
		var full := target.path_join(entry)
		if dir.current_is_dir():
			_remove_recursive(full)
			DirAccess.open(target).remove(entry)
		else:
			dir.remove(entry)
		entry = dir.get_next()
	dir.list_dir_end()
	DirAccess.open(target.get_base_dir()).remove(target.get_file())


func _fail(message: String) -> void:
	push_error("[race-setup-smoke] " + message)
	_ok = false
