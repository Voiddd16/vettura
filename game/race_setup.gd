extends Control
## 开始游戏菜单：在一个界面里选齐车辆、涂装、赛道、天气、AI 对手与模式。
##
## 所有选择先留在面板内，只有按下「开始游戏」才写回 `GameSettings` 并保存，
## 再发 `start_requested` 让大厅切到 `drive.tscn`。默认值取自当前设置；
## 找不到可用车辆/赛道时开始按钮置灰并给出提示，而不是静默进错场景。

signal start_requested
signal closed

const SafeArea := preload("res://game/safe_area.gd")
const MAX_OPPONENTS := 5

const WEATHER_OPTIONS := [
	{"id": "dry", "label": "晴天"},
	{"id": "drizzle", "label": "小雨"},
	{"id": "storm", "label": "暴雨"},
]

const MODE_OPTIONS := [
	{"id": "race", "label": "正赛"},
	{"id": "qualifying", "label": "排位赛"},
	{"id": "practice", "label": "练习赛"},
	{"id": "sprint", "label": "冲刺赛"},
]

@onready var _margin: MarginContainer = %Margin
@onready var _car_option: OptionButton = %CarOption
@onready var _livery_option: OptionButton = %LiveryOption
@onready var _track_option: OptionButton = %TrackOption
@onready var _weather_option: OptionButton = %WeatherOption
@onready var _ai_option: OptionButton = %AiOption
@onready var _mode_option: OptionButton = %ModeOption
@onready var _note: Label = %Note
@onready var _start_button: Button = %StartButton
@onready var _close_button: Button = %CloseButton

var _cars: Array = []
## 每一行：`{path, layout, name}`。
var _tracks: Array[Dictionary] = []
## 每一行：`{id, name}`；第 0 项固定是原厂外观（id 为空）。
var _liveries: Array[Dictionary] = []

var _car_path := ""
var _skin_id := ""
var _track_path := ""
var _track_layout := ""
var _weather_id := "dry"
var _ai_count := 3
var _mode_id := "race"
var _weekend_id := ""


func _ready() -> void:
	_apply_safe_area()
	get_viewport().size_changed.connect(_apply_safe_area)
	_car_option.item_selected.connect(_on_car_selected)
	_livery_option.item_selected.connect(_on_livery_selected)
	_track_option.item_selected.connect(_on_track_selected)
	_weather_option.item_selected.connect(_on_weather_selected)
	_ai_option.item_selected.connect(_on_ai_selected)
	_mode_option.item_selected.connect(_on_mode_selected)
	_start_button.pressed.connect(_on_start_pressed)
	_close_button.pressed.connect(_close)
	GameInput.push_nav_handler(_handle_nav)
	I18n.language_changed.connect(_on_language_changed)
	ModLibrary.rescan()
	_reload()


func _exit_tree() -> void:
	GameInput.pop_nav_handler(_handle_nav)


func _handle_nav(_kind: String) -> bool:
	_close()
	return true


func _unhandled_input(event: InputEvent) -> void:
	var key := event as InputEventKey
	if key != null and key.pressed and not key.echo \
			and key.physical_keycode == KEY_ESCAPE:
		get_viewport().set_input_as_handled()
		_close()


func _apply_safe_area() -> void:
	SafeArea.apply(_margin)


func _reload() -> void:
	_fill_cars()
	_fill_tracks()
	_fill_weather()
	_fill_ai()
	_fill_modes()
	_refresh_start_state()


func _fill_cars() -> void:
	_cars = ModLibrary.cars()
	_car_option.clear()
	if _cars.is_empty():
		_car_option.add_item(I18n.t("未找到可用车辆"))
		_car_option.disabled = true
		_car_path = ""
		_refresh_liveries()
		return
	_car_option.disabled = false
	var wanted := String(GameSettings.get_value("garage", "car_path", ""))
	var selected := -1
	for index in _cars.size():
		var entry = _cars[index]
		_car_option.add_item(String(entry.display_name))
		_car_option.set_item_metadata(index, String(entry.path))
		_car_option.set_item_tooltip(index, String(entry.path))
		if String(entry.path) == wanted:
			selected = index
	if selected < 0:
		# 设置里的车不在了：默认选列表第一辆，但只有按下「开始游戏」才落盘。
		selected = 0
	_car_option.select(selected)
	_car_path = String(_car_option.get_item_metadata(selected))
	_refresh_liveries()


func _fill_tracks() -> void:
	_tracks.clear()
	_track_option.clear()
	for entry in ModLibrary.tracks():
		var layouts: PackedStringArray = entry.layouts.duplicate()
		if layouts.is_empty():
			layouts.append("")
		var default_layout := String(entry.default_layout)
		var ordered: PackedStringArray = PackedStringArray()
		if layouts.has(default_layout):
			ordered.append(default_layout)
		for layout: String in layouts:
			if layout != default_layout:
				ordered.append(layout)
		for layout: String in ordered:
			var label := ModLibrary.layout_display_name(entry.path, layout)
			if not layout.is_empty() and label.to_lower().find(layout.to_lower()) == -1:
				label += " · " + layout
			var index := _track_option.item_count
			_track_option.add_item(label)
			var row := {
				"path": String(entry.path),
				"layout": layout,
				"name": label,
			}
			_tracks.append(row)
			_track_option.set_item_metadata(index, row)
			_track_option.set_item_tooltip(index, String(entry.path))
	if _tracks.is_empty():
		_track_option.add_item(I18n.t("未找到可用赛道"))
		_track_option.disabled = true
		_track_path = ""
		_track_layout = ""
		return
	_track_option.disabled = false
	var wanted_path := String(GameSettings.get_value("race", "track_path", ""))
	var wanted_layout := String(GameSettings.get_value("race", "track_layout", ""))
	var selected := -1
	for index in _tracks.size():
		var row: Dictionary = _tracks[index]
		if String(row.path) == wanted_path and String(row.layout) == wanted_layout:
			selected = index
			break
	if selected < 0:
		for index in _tracks.size():
			if String(_tracks[index].path) == wanted_path:
				selected = index
				break
	if selected < 0:
		selected = 0
	_track_option.select(selected)
	_remember_track(selected)


func _remember_track(index: int) -> void:
	if index < 0 or index >= _tracks.size():
		_track_path = ""
		_track_layout = ""
		return
	var row: Dictionary = _tracks[index]
	_track_path = String(row.path)
	_track_layout = String(row.layout)


func _fill_weather() -> void:
	_weather_option.clear()
	_weather_id = String(GameSettings.get_value("race", "weather", "dry")).to_lower()
	var selected := -1
	for index in WEATHER_OPTIONS.size():
		var option: Dictionary = WEATHER_OPTIONS[index]
		_weather_option.add_item(I18n.t(String(option.label)))
		_weather_option.set_item_metadata(index, String(option.id))
		if String(option.id) == _weather_id:
			selected = index
	if selected < 0:
		_weather_id = "dry"
		_weather_option.add_item(I18n.t("晴天"))
		selected = _weather_option.item_count - 1
		_weather_option.set_item_metadata(selected, "dry")
	_weather_option.select(selected)


func _fill_ai() -> void:
	_ai_option.clear()
	_ai_count = clampi(int(GameSettings.get_value("race", "opponents", 3)),
			0, MAX_OPPONENTS)
	for count in MAX_OPPONENTS + 1:
		var label := I18n.t("0（自由驾驶）") if count == 0 else I18n.t("%d 台", [count])
		_ai_option.add_item(label)
		_ai_option.set_item_metadata(count, count)
	_ai_option.select(_ai_count)


func _fill_modes() -> void:
	_mode_option.clear()
	_mode_id = String(GameSettings.get_value("race", "session", "race"))
	_weekend_id = String(GameSettings.get_value("race", "weekend", ""))
	var selected := -1
	for index in MODE_OPTIONS.size():
		var option: Dictionary = MODE_OPTIONS[index]
		_mode_option.add_item(I18n.t(String(option.label)))
		var item_index := _mode_option.item_count - 1
		_mode_option.set_item_metadata(item_index, {
			"session": String(option.id),
			"weekend": "",
		})
		if _weekend_id.is_empty() and String(option.id) == _mode_id:
			selected = item_index
	if _weekend_id.is_empty() and selected < 0:
		# 配置文件里可能是更具体的赛制（endurance 等）：保留它，不偷偷改掉。
		_mode_option.add_item("%s · %s" % [_mode_id, I18n.t("当前设置")])
		selected = _mode_option.item_count - 1
		_mode_option.set_item_metadata(selected, {
			"session": _mode_id,
			"weekend": "",
		})

	# 周末清单和单节赛制放在同一个「模式」下拉里，开始菜单不再静默清掉玩家选好的清单。
	var catalog: Object = null
	if ClassDB.class_exists("VetturaRaceCatalog"):
		catalog = VetturaRaceCatalog.new()
	var weekends: PackedStringArray = catalog.weekends() if catalog != null else PackedStringArray()
	var found_weekend := false
	for plan_id: String in weekends:
		var reason := String(catalog.weekend_error(plan_id)) if catalog != null else ""
		var label := I18n.t("周末清单：%s", [plan_id])
		if not reason.is_empty():
			label += " — " + _short_reason(reason)
		_mode_option.add_item(label)
		var item_index := _mode_option.item_count - 1
		_mode_option.set_item_metadata(item_index, {
			"session": "race",
			"weekend": plan_id,
		})
		if not reason.is_empty():
			_mode_option.set_item_disabled(item_index, true)
		if not _weekend_id.is_empty() and plan_id == _weekend_id:
			found_weekend = true
			selected = item_index
	if not _weekend_id.is_empty() and not found_weekend:
		_mode_option.add_item("%s — %s" % [
				I18n.t("周末清单：%s", [_weekend_id]),
				I18n.t("文件已不存在"),
		])
		selected = _mode_option.item_count - 1
		_mode_option.set_item_metadata(selected, {
			"session": "race",
			"weekend": _weekend_id,
		})
		_mode_option.set_item_disabled(selected, true)
	if selected < 0:
		selected = 0
	_mode_option.select(selected)
	_read_mode_selection()


func _read_mode_selection() -> void:
	var index := _mode_option.selected
	if index < 0 or index >= _mode_option.item_count:
		return
	var meta: Variant = _mode_option.get_item_metadata(index)
	if meta is Dictionary:
		_mode_id = String((meta as Dictionary).get("session", "race"))
		_weekend_id = String((meta as Dictionary).get("weekend", ""))


func _short_reason(text: String) -> String:
	var line := text.split("\n")[0]
	return line if line.length() <= 48 else line.substr(0, 47) + "…"


## 换车后立刻重扫这台车的 `skins/`；选中的涂装仍按该车在设置里的记忆。
func _refresh_liveries() -> void:
	_liveries.clear()
	_livery_option.clear()
	_liveries.append({"id": "", "name": I18n.t("原厂外观")})
	if not _car_path.is_empty() and DirAccess.dir_exists_absolute(_car_path) \
			and ClassDB.class_exists("AcCar"):
		var car := AcCar.new()
		if car.open(_car_path):
			for skin: Dictionary in car.liveries():
				_liveries.append({
					"id": String(skin.get("id", "")),
					"name": String(skin.get("name", "")),
				})
	var wanted := GameSettings.skin_for_car(_car_path)
	var selected := 0
	for index in _liveries.size():
		var row: Dictionary = _liveries[index]
		var id := String(row.id)
		var label := I18n.t("原厂外观") if id.is_empty() else String(row.name)
		if label.is_empty():
			label = id
		_livery_option.add_item(label)
		_livery_option.set_item_metadata(index, id)
		if not wanted.is_empty() and id == wanted:
			selected = index
	_livery_option.select(selected)
	_skin_id = String(_liveries[selected].id)
	_livery_option.disabled = _liveries.size() <= 1


func _on_car_selected(index: int) -> void:
	if index < 0 or index >= _car_option.item_count:
		return
	_car_path = String(_car_option.get_item_metadata(index))
	_refresh_liveries()
	_refresh_start_state()


func _on_livery_selected(index: int) -> void:
	if index < 0 or index >= _livery_option.item_count:
		return
	_skin_id = String(_livery_option.get_item_metadata(index))
	_refresh_start_state()


func _on_track_selected(index: int) -> void:
	_remember_track(index)
	_refresh_start_state()


func _on_weather_selected(index: int) -> void:
	if index < 0 or index >= _weather_option.item_count:
		return
	_weather_id = String(_weather_option.get_item_metadata(index))


func _on_ai_selected(index: int) -> void:
	if index < 0 or index >= _ai_option.item_count:
		return
	_ai_count = int(_ai_option.get_item_metadata(index))


func _on_mode_selected(index: int) -> void:
	if index < 0 or index >= _mode_option.item_count:
		return
	_mode_option.select(index)
	_read_mode_selection()
	_refresh_start_state()


func _refresh_start_state() -> void:
	var has_car := not _car_path.is_empty() and DirAccess.dir_exists_absolute(_car_path)
	var has_track := not _track_path.is_empty() and DirAccess.dir_exists_absolute(_track_path)
	var mode_index := _mode_option.selected
	var has_mode := mode_index >= 0 and mode_index < _mode_option.item_count \
			and not _mode_option.is_item_disabled(mode_index)
	_start_button.disabled = not (has_car and has_track and has_mode)
	if not has_car:
		_note.text = I18n.t("没有可用车辆：请把车模放进模组目录后重试。")
	elif not has_track:
		_note.text = I18n.t("没有可用赛道：请把含 models.ini 的赛道放进模组目录后重试。")
	elif not has_mode:
		_note.text = I18n.t("当前模式不可用，请重新选择模式。")
	else:
		_note.text = I18n.t("开始后会把这里的选择写入设置并进入赛道。")


func _on_start_pressed() -> void:
	if _car_path.is_empty() or not DirAccess.dir_exists_absolute(_car_path):
		_refresh_start_state()
		return
	if _track_path.is_empty() or not DirAccess.dir_exists_absolute(_track_path):
		_refresh_start_state()
		return
	if _mode_option.selected < 0 or _mode_option.selected >= _mode_option.item_count \
			or _mode_option.is_item_disabled(_mode_option.selected):
		_refresh_start_state()
		return
	GameSettings.set_value("garage", "car_path", _car_path)
	GameSettings.set_skin_for_car(_car_path, _skin_id)
	GameSettings.set_value("race", "track_path", _track_path)
	GameSettings.set_value("race", "track_layout", _track_layout)
	GameSettings.set_value("race", "weather", _weather_id)
	GameSettings.set_value("race", "opponents", _ai_count)
	GameSettings.set_value("race", "session", _mode_id)
	GameSettings.set_value("race", "weekend", _weekend_id)
	GameSettings.save()
	print("[race-setup] start car=%s livery=%s track=%s layout=%s weather=%s ai=%d mode=%s weekend=%s"
			% [_car_path, _skin_id if not _skin_id.is_empty() else "(stock)",
			_track_path, _track_layout, _weather_id, _ai_count, _mode_id,
			_weekend_id if not _weekend_id.is_empty() else "-"])
	start_requested.emit()


func _on_language_changed(_locale: String) -> void:
	_reload()


func _close() -> void:
	closed.emit()
	queue_free()
