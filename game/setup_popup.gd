extends Control
## 底盘调校页：控件完全由车模 `setup.ini` 的声明动态生成。
##
## 代码里没有 camber / toe / damper 这些字段名——`WorldBody.setup_items(car)`
## 给出 `key/label/tab/min/max/step/pos_x/pos_y/help`，按 TAB 分组生成滑杆。
## 车模没声明可调项时显示"此车无可调项"，不猜任何范围。
##
## ```gdscript
## var popup := SetupPopup.new()
## popup.configure(world, 0)
## popup.closed.connect(_on_closed)
## add_child(popup)
## ```

signal closed

const SafeArea := preload("res://game/safe_area.gd")
const AiSetupReference := preload("res://game/ai_setup_reference.gd")

var _world: Object
var _car_index := 0
var _rows: Dictionary = {}  # key -> {slider, value, item}
var _scroll: ScrollContainer
var _box: VBoxContainer
var _hint: Label
## AI 参考调校（来自 `game/ai_setup_reference.gd`）：`items` 为 key → 建议值。
var _reference: Dictionary = {}
var _ai_button: Button

## 载入/同步时禁止滑杆把初始化误当成用户修改。
var _syncing := false


func configure(world: Object, car_index: int) -> void:
	_world = world
	_car_index = car_index
	_build()


func _ready() -> void:
	set_anchors_preset(Control.PRESET_FULL_RECT)
	mouse_filter = Control.MOUSE_FILTER_STOP
	var dim := ColorRect.new()
	dim.color = Color(0, 0, 0, 0.72)
	dim.set_anchors_preset(Control.PRESET_FULL_RECT)
	add_child(dim)

	var panel := PanelContainer.new()
	panel.set_anchors_preset(Control.PRESET_CENTER)
	panel.custom_minimum_size = Vector2(720, 640)
	add_child(panel)

	var margin := MarginContainer.new()
	margin.add_theme_constant_override("margin_left", 24)
	margin.add_theme_constant_override("margin_right", 24)
	margin.add_theme_constant_override("margin_top", 20)
	margin.add_theme_constant_override("margin_bottom", 20)
	panel.add_child(margin)

	var body := VBoxContainer.new()
	body.add_theme_constant_override("separation", 12)
	margin.add_child(body)

	var title := Label.new()
	title.text = I18n.t("底盘调校")
	title.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	title.add_theme_font_size_override("font_size", 28)
	body.add_child(title)

	_hint = Label.new()
	_hint.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	_hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	body.add_child(_hint)

	_scroll = ScrollContainer.new()
	_scroll.size_flags_vertical = Control.SIZE_EXPAND_FILL
	_scroll.custom_minimum_size = Vector2(660, 440)
	body.add_child(_scroll)

	_box = VBoxContainer.new()
	_box.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_scroll.add_child(_box)

	var close := Button.new()
	close.text = I18n.t("返回")
	close.custom_minimum_size = Vector2(160, 44)
	close.pressed.connect(_on_close)
	body.add_child(close)

	# AI 参考：没有匹配条目时隐藏；有则一键把参考值写进当前调校（随后仍可手调）。
	_ai_button = Button.new()
	_ai_button.text = I18n.t("套用 AI 参考调校")
	_ai_button.custom_minimum_size = Vector2(200, 44)
	_ai_button.visible = false
	_ai_button.pressed.connect(_apply_ai_reference)
	body.add_child(_ai_button)

	_refresh()


func _build() -> void:
	if _box == null:
		return
	for child in _box.get_children():
		child.queue_free()
	_rows.clear()
	if _world == null:
		return
	var items: Array = _world.setup_items(_car_index)
	if items.is_empty():
		var empty := Label.new()
		empty.text = I18n.t("此车无可调项")
		empty.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
		_box.add_child(empty)
		return

	# AI 参考（按赛道 + 可调项匹配；没有就什么都不显示）。
	_reference = AiSetupReference.match_items(
		str(_world.track_root()), str(_world.track_layout()), items)
	if _ai_button != null:
		_ai_button.visible = not _reference.is_empty()
		if not _reference.is_empty():
			_ai_button.tooltip_text = I18n.t(String(_reference.get("note", "")))

	# 按 TAB 分组，保持模组里出现的顺序（setup.ini 的节顺序）。
	var groups: Dictionary = {}
	var order: Array = []
	for variant in items:
		var item: Dictionary = variant
		var tab := String(item.get("tab", "OTHER"))
		if not groups.has(tab):
			groups[tab] = []
			order.append(tab)
		groups[tab].append(item)

	for tab in order:
		var header := Label.new()
		header.text = tab
		header.add_theme_font_size_override("font_size", 18)
		_box.add_child(header)
		for variant in groups[tab]:
			var item: Dictionary = variant
			_add_row(item)


func _add_row(item: Dictionary) -> void:
	var key := String(item.get("key", ""))
	if key.is_empty():
		return
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 10)
	_box.add_child(row)

	var label := Label.new()
	label.text = String(item.get("label", key))
	label.custom_minimum_size = Vector2(170, 0)
	row.add_child(label)

	var slider := HSlider.new()
	slider.min_value = float(item.get("min", 0.0))
	slider.max_value = float(item.get("max", 1.0))
	slider.step = maxf(0.01, float(item.get("step", 0.0)))
	slider.custom_minimum_size = Vector2(280, 0)
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(slider)

	var value := Label.new()
	value.custom_minimum_size = Vector2(72, 0)
	value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	row.add_child(value)

	var help_text := String(item.get("help", ""))
	if not help_text.is_empty():
		label.tooltip_text = I18n.t(help_text)

	_rows[key] = {"slider": slider, "value": value, "item": item}
	slider.value_changed.connect(func(new_value: float) -> void: _on_slider(key, new_value))

	# AI 建议值：只在有参考的项后面显示一个小标签（手动滑杆照常可调）。
	var reference_items: Dictionary = _reference.get("items", {})
	if reference_items.has(key):
		var ai_value := Label.new()
		ai_value.text = "AI %s" % _format_value(
			float(reference_items[key]), float(item.get("step", 0.0)))
		ai_value.tooltip_text = I18n.t(String(_reference.get("note", "")))
		ai_value.modulate = Color(0.55, 0.85, 1.0)
		row.add_child(ai_value)


func _refresh() -> void:
	if _world == null:
		return
	var locked := bool(_world.setup_locked(_car_index))
	var current: Dictionary = _world.setup_for(_car_index)
	_syncing = true
	for key in _rows.keys():
		var row: Dictionary = _rows[key]
		var slider: HSlider = row["slider"]
		var value_label: Label = row["value"]
		var number := float(current.get(key, slider.min_value))
		slider.value = number
		value_label.text = _format_value(number, float(row["item"].get("step", 0.0)))
		slider.disabled = locked
	_syncing = false

	if locked:
		_hint.text = I18n.t("已沿用排位赛出库设置，围场封闭后不能修改")
	else:
		_hint.text = I18n.t("调整后立刻生效；出库锁定后不能再改")
		if not _reference.is_empty():
			_hint.text += "\n" + I18n.t("AI 参考调校可用（标有 AI 建议值的项），可一键套用后再手动微调")


func _on_slider(key: String, value: float) -> void:
	if _syncing or _world == null:
		return
	if not _world.set_setup(_car_index, key, value):
		_refresh()
		return
	var row: Dictionary = _rows.get(key, {})
	var label: Label = row.get("value")
	if label != null:
		label.text = _format_value(value, float(row["item"].get("step", 0.0)))


func _format_value(value: float, step: float) -> String:
	if step >= 1.0:
		return "%d" % int(round(value))
	return "%.2f" % value


func _apply_ai_reference() -> void:
	if _world == null or _reference.is_empty():
		return
	var items: Dictionary = _reference.get("items", {})
	for key in items.keys():
		_world.set_setup(_car_index, String(key), float(items[key]))
	_refresh()


func _on_close() -> void:
	closed.emit()
	queue_free()


func _gui_input(event: InputEvent) -> void:
	if event is InputEventKey and event.pressed and event.keycode == KEY_ESCAPE:
		_on_close()
		accept_event()
