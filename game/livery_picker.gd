extends Control
## 涂装选择器：列出车模 `skins/` 下的涂装（含“原厂外观”），带预览图。
##
## 数据来自 `AcCar.liveries()`（`vettura-assets` 的 `CarFolder::skins()`），
## 选择结果通过 `skin_selected` 交给调用方：大厅/展厅写 `GameSettings` 并重建
## 车模，驾驶页在生成车辆时套用。空字符串 = 原厂外观（不覆盖任何贴图）。

signal skin_selected(skin_id: String)
signal closed

const SafeArea := preload("res://game/safe_area.gd")

@onready var _margin: MarginContainer = %Margin
@onready var _list: ItemList = %LiveryList
@onready var _preview: TextureRect = %Preview
@onready var _info: Label = %InfoLabel
@onready var _select_button: Button = %SelectButton
@onready var _close_button: Button = %CloseButton

## 每一行的字典：`{id, name, preview}`；第 0 行固定是原厂外观。
var _rows: Array[Dictionary] = []
var _preview_texture: Texture2D
var _car_path := ""
var _current := ""


## 打开前由调用方注入车目录与当前涂装 id（空 = 原厂）。
func setup(car_path: String, current_skin: String) -> void:
	_car_path = car_path
	_current = current_skin


func _ready() -> void:
	_apply_safe_area()
	get_viewport().size_changed.connect(_apply_safe_area)
	_list.item_selected.connect(_on_item_selected)
	_list.item_activated.connect(_on_item_activated)
	_select_button.pressed.connect(_on_select_pressed)
	_close_button.pressed.connect(_close)
	GameInput.push_nav_handler(_handle_nav)
	I18n.language_changed.connect(_on_language_changed)
	_scan()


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


func _scan() -> void:
	_rows.clear()
	_list.clear()
	_rows.append({
		"id": "",
		"name": I18n.t("原厂外观"),
		"preview": "",
	})

	var error := ""
	if _car_path.is_empty() or not ClassDB.class_exists("AcCar"):
		error = I18n.t("没有可用的车模，无法列出涂装。")
	else:
		var car := AcCar.new()
		if not car.open(_car_path):
			error = I18n.t("车模打不开：%s", [_car_path])
		else:
			for skin: Dictionary in car.liveries():
				_rows.append({
					"id": String(skin.get("id", "")),
					"name": String(skin.get("name", "")),
					"preview": String(skin.get("preview", "")),
				})

	var selected := _fill_list()
	if not error.is_empty():
		_info.text = error
		_select_button.disabled = true
		_preview.texture = null
		return
	_select_button.disabled = false
	_on_item_selected(selected)
	if _rows.size() <= 1:
		_info.text = I18n.t("这辆车没有额外涂装（skins/ 为空）。")


## 填充列表并返回应选中的行（当前涂装所在行，找不到就是原厂）。
func _fill_list() -> int:
	var selected := 0
	for index in _rows.size():
		var row: Dictionary = _rows[index]
		var label := String(row.get("name", ""))
		if String(row.get("id", "")).is_empty():
			label = I18n.t("原厂外观")
		var item := _list.add_item(label)
		_list.set_item_metadata(item, index)
		_list.set_item_tooltip(item, String(row.get("id", "")))
		if String(row.get("id", "")) == _current:
			selected = index
	_list.select(selected)
	return selected


func _on_language_changed(_locale: String) -> void:
	# 标题/按钮走 auto_translate，列表项是动态文本：重扫一遍即可（会按当前
	# 涂装 id 重新选中）。
	_scan()


func _on_item_activated(index: int) -> void:
	_list.select(index)
	_on_select_pressed()


func _on_item_selected(index: int) -> void:
	if index < 0 or index >= _rows.size():
		return
	var row: Dictionary = _rows[index]
	var id := String(row.get("id", ""))
	var name := String(row.get("name", ""))
	if id.is_empty():
		_info.text = I18n.t("原厂外观：使用车模内嵌贴图，不套用任何涂装。")
	else:
		_info.text = name + "\n" + I18n.t("目录：skins/%s", [id])
	_select_button.disabled = false
	_show_preview(String(row.get("preview", "")))


func _show_preview(file: String) -> void:
	_preview.texture = null
	_preview_texture = null
	if file.is_empty() or not FileAccess.file_exists(file):
		return
	var image := Image.new()
	if image.load(file) != OK or image.is_empty():
		return
	if image.get_width() > 900:
		image.resize(900, int(900.0 * image.get_height() / image.get_width()),
				Image.INTERPOLATE_LANCZOS)
	_preview_texture = ImageTexture.create_from_image(image)
	_preview.texture = _preview_texture


func _on_select_pressed() -> void:
	if _rows.is_empty():
		return
	var selected := _list.get_selected_items()
	var index := selected[0] if not selected.is_empty() else 0
	var row: Dictionary = _rows[clampi(index, 0, _rows.size() - 1)]
	skin_selected.emit(String(row.get("id", "")))
	_close()


func _close() -> void:
	closed.emit()
	queue_free()
