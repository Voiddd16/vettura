extends CanvasLayer
## 天气工作台（F10）：时间、6 个语义总控和可展开的连续物理参数。
## 模板只载入参数快照；所有画面都从底层参数实时合成，不按天气名称分支。
## 仅驱动视觉；不会修改 WorldBody 的抓地/气动/热模型。

const VisualWeatherModel := preload("res://game/render/visual_weather_model.gd")
const PANEL_WIDTH := 440.0
const SAVE_PATH := "user://weather_studio.json"
const TIME_FLOW_VALUES := [0.0, 1.0, 10.0, 60.0, 300.0]

var _rig: Node
var _model: VisualWeatherModel
var _panel: PanelContainer
var _scroll: ScrollContainer
var _advanced: VBoxContainer
var _advanced_button: Button
var _preset_picker: OptionButton
var _time_slider: HSlider
var _time_edit: LineEdit
var _time_label: Label
var _time_flow_picker: OptionButton
var _pause_button: Button
var _sliders: Dictionary = {}
var _value_labels: Dictionary = {}
var _status: Label
var _syncing := false
var _last_play_scale := 60.0


func setup(rig: Node, model: VisualWeatherModel) -> void:
	_rig = rig
	_model = model
	layer = 60
	process_mode = Node.PROCESS_MODE_ALWAYS
	_build()
	if not _model.changed.is_connected(_on_model_changed):
		_model.changed.connect(_on_model_changed)
	visible = false
	_sync_all()


func _build() -> void:
	_panel = PanelContainer.new()
	_panel.name = "WeatherStudioPanel"
	_panel.anchor_left = 1.0
	_panel.anchor_right = 1.0
	_panel.anchor_top = 0.0
	_panel.anchor_bottom = 1.0
	_panel.offset_left = -PANEL_WIDTH - 12.0
	_panel.offset_right = -12.0
	_panel.offset_top = 74.0
	_panel.offset_bottom = -12.0
	_panel.add_theme_stylebox_override("panel", _panel_style())
	add_child(_panel)

	_scroll = ScrollContainer.new()
	_scroll.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	_panel.add_child(_scroll)

	var margin := MarginContainer.new()
	margin.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	margin.add_theme_constant_override("margin_left", 16)
	margin.add_theme_constant_override("margin_right", 16)
	margin.add_theme_constant_override("margin_top", 14)
	margin.add_theme_constant_override("margin_bottom", 14)
	_scroll.add_child(margin)

	var root := VBoxContainer.new()
	root.add_theme_constant_override("separation", 8)
	root.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	margin.add_child(root)

	var header := HBoxContainer.new()
	root.add_child(header)
	var title := Label.new()
	title.text = "天气工作台"
	title.add_theme_font_size_override("font_size", 20)
	title.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	header.add_child(title)
	var close_button := Button.new()
	close_button.text = "关闭 F10"
	close_button.pressed.connect(func() -> void: visible = false)
	header.add_child(close_button)

	var hint := Label.new()
	hint.text = "时间 × 天气参数连续合成；仅视觉，不改物理。"
	hint.modulate = Color(0.72, 0.78, 0.86, 0.92)
	hint.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	root.add_child(hint)

	# --- 时间 ---------------------------------------------------------------
	root.add_child(_section("时间"))
	_preset_picker = OptionButton.new()
	for key in VisualWeatherModel.PRESET_ORDER:
		_preset_picker.add_item(String(VisualWeatherModel.PRESET_LABELS[key]))
	_preset_picker.item_selected.connect(_on_preset_selected)
	root.add_child(_row("起始模板", _preset_picker, null))

	_time_label = Label.new()
	_time_label.text = "12:00:00"
	_time_label.add_theme_font_size_override("font_size", 26)
	_time_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_CENTER
	root.add_child(_time_label)

	_time_slider = HSlider.new()
	_time_slider.min_value = 0.0
	_time_slider.max_value = 86399.0
	_time_slider.step = 1.0
	_time_slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	_time_slider.value_changed.connect(_on_time_slider_changed)
	root.add_child(_time_slider)

	var time_controls := HBoxContainer.new()
	time_controls.add_theme_constant_override("separation", 6)
	root.add_child(time_controls)
	_time_edit = LineEdit.new()
	_time_edit.placeholder_text = "HH:MM:SS"
	_time_edit.custom_minimum_size.x = 104.0
	_time_edit.text_submitted.connect(_on_time_text_submitted)
	time_controls.add_child(_time_edit)
	var apply_time := Button.new()
	apply_time.text = "跳转"
	apply_time.pressed.connect(func() -> void: _on_time_text_submitted(_time_edit.text))
	time_controls.add_child(apply_time)
	_time_flow_picker = OptionButton.new()
	for label in ["暂停", "实时 1×", "10×", "60×", "300×"]:
		_time_flow_picker.add_item(label)
	_time_flow_picker.item_selected.connect(_on_time_flow_selected)
	time_controls.add_child(_time_flow_picker)
	_pause_button = Button.new()
	_pause_button.text = "▶"
	_pause_button.tooltip_text = "恢复/暂停时间流逝（F10 只开关面板）。"
	_pause_button.pressed.connect(_on_pause_pressed)
	time_controls.add_child(_pause_button)

	# --- 基础总控 -----------------------------------------------------------
	root.add_child(_section("基础控制"))
	_add_slider(root, "basic_cloud", "云量", 0.0, 1.0, 0.001, true)
	_add_slider(root, "basic_rain", "雨势", 0.0, 1.0, 0.001, true)
	_add_slider(root, "basic_wind", "风力", 0.0, 1.0, 0.001, true)
	_add_slider(root, "wind_direction_deg", "风向", 0.0, 360.0, 1.0, false)
	_add_slider(root, "basic_fog", "雾气", 0.0, 1.0, 0.001, true)
	_add_slider(root, "basic_thunder", "雷暴", 0.0, 1.0, 0.001, true)

	# --- 高级原始参数 -------------------------------------------------------
	_advanced_button = Button.new()
	_advanced_button.text = "▸ 高级参数（物理量）"
	_advanced_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
	_advanced_button.pressed.connect(_toggle_advanced)
	root.add_child(_advanced_button)
	_advanced = VBoxContainer.new()
	_advanced.add_theme_constant_override("separation", 4)
	_advanced.visible = false
	root.add_child(_advanced)

	_add_slider(_advanced, "cloud_cover", "云量覆盖", 0.0, 1.0, 0.001, false)
	_add_slider(_advanced, "cloud_optical_depth", "云层光学厚度", 0.1, 24.0, 0.05, false)
	_add_slider(_advanced, "cloud_base_m", "云底高度", 100.0, 5000.0, 10.0, false)
	_add_slider(_advanced, "rain_rate_mm_h", "降雨强度", 0.0, 100.0, 0.1, false)
	_add_slider(_advanced, "drop_diameter_mm", "雨滴直径", 0.2, 6.0, 0.05, false)
	_add_slider(_advanced, "fall_speed_mps", "雨滴下落速度", 1.0, 16.0, 0.1, false)
	_add_slider(_advanced, "snow_fraction", "降雪比例", 0.0, 1.0, 0.005, false)
	_add_slider(_advanced, "wind_speed_mps", "风速", 0.0, 40.0, 0.1, false)
	_add_slider(_advanced, "gust_strength", "阵风强度", 0.0, 1.0, 0.005, false)
	_add_slider(_advanced, "visibility_km", "能见度", 0.05, 60.0, 0.05, false)
	_add_slider(_advanced, "relative_humidity", "相对湿度", 0.0, 1.0, 0.005, false)
	_add_slider(_advanced, "air_temperature_c", "气温", -40.0, 55.0, 0.1, false)
	_add_slider(_advanced, "pressure_hpa", "海平面气压", 850.0, 1080.0, 0.5, false)
	_add_slider(_advanced, "lightning_rate_per_min", "闪电频率", 0.0, 30.0, 0.1, false)
	_add_slider(_advanced, "wetness", "视觉地表湿度", 0.0, 1.0, 0.001, false)

	# --- 预设文件 -----------------------------------------------------------
	var actions := HBoxContainer.new()
	actions.add_theme_constant_override("separation", 6)
	root.add_child(actions)
	var save_button := Button.new()
	save_button.text = "保存"
	save_button.pressed.connect(_save_preset)
	actions.add_child(save_button)
	var load_button := Button.new()
	load_button.text = "读取"
	load_button.pressed.connect(_load_preset)
	actions.add_child(load_button)
	var reset_button := Button.new()
	reset_button.text = "恢复默认"
	reset_button.pressed.connect(_reset_default)
	actions.add_child(reset_button)

	_status = Label.new()
	_status.modulate = Color(0.64, 0.80, 0.72)
	_status.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	root.add_child(_status)

	# 当前时相/派生量只读摘要
	var summary_title := Label.new()
	summary_title.text = "当前合成结果"
	summary_title.modulate = Color(0.75, 0.82, 0.92)
	root.add_child(summary_title)
	var summary := Label.new()
	summary.name = "Summary"
	summary.modulate = Color(0.72, 0.76, 0.82)
	summary.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	root.add_child(summary)


func _panel_style() -> StyleBoxFlat:
	var style := StyleBoxFlat.new()
	style.bg_color = Color(0.055, 0.070, 0.095, 0.93)
	style.border_color = Color(0.36, 0.48, 0.62, 0.55)
	style.set_border_width_all(1)
	style.set_corner_radius_all(12)
	style.shadow_color = Color(0.0, 0.0, 0.0, 0.45)
	style.shadow_size = 14
	return style


func _section(text: String) -> Label:
	var label := Label.new()
	label.text = text
	label.add_theme_font_size_override("font_size", 15)
	label.modulate = Color(0.64, 0.80, 0.96)
	return label


func _row(label_text: String, control: Control, value_label: Label) -> HBoxContainer:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	var label := Label.new()
	label.text = label_text
	label.custom_minimum_size.x = 108.0
	row.add_child(label)
	control.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	row.add_child(control)
	if value_label != null:
		value_label.custom_minimum_size.x = 98.0
		value_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		row.add_child(value_label)
	return row


func _add_slider(parent: Control, id: String, label_text: String, min_value: float,
		max_value: float, step: float, in_basic: bool) -> void:
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 8)
	var label := Label.new()
	label.text = label_text
	label.custom_minimum_size.x = 108.0
	row.add_child(label)
	var slider := HSlider.new()
	slider.min_value = min_value
	slider.max_value = max_value
	slider.step = step
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	slider.value_changed.connect(_on_slider_changed.bind(id))
	row.add_child(slider)
	var value_label := Label.new()
	value_label.custom_minimum_size.x = 98.0
	value_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	row.add_child(value_label)
	parent.add_child(row)
	_sliders[id] = slider
	_value_labels[id] = value_label
	if id == "basic_rain":
		# 方便在基础面板直接看到物理单位；不改变滑块本身的无级比例。
		slider.tooltip_text = "0–100% 映射到 0–80 mm/h，并联动雨滴直径与下落速度。"
	elif id == "basic_wind":
		slider.tooltip_text = "0–100% 映射到 0–35 m/s。"
	elif id == "basic_fog":
		slider.tooltip_text = "0–100% 映射到 50–0.05 km 能见度。"
	elif id == "basic_thunder":
		slider.tooltip_text = "0–100% 映射到 0–30 次/分钟闪电。"


func _toggle_advanced() -> void:
	_advanced.visible = not _advanced.visible
	_advanced_button.text = ("▾" if _advanced.visible else "▸") + " 高级参数（物理量）"


func _input(event: InputEvent) -> void:
	if event is InputEventKey:
		var key := event as InputEventKey
		if key.pressed and not key.echo and key.keycode == KEY_F10:
			visible = not visible
			if visible:
				_sync_all()
			get_viewport().set_input_as_handled()


func _on_model_changed() -> void:
	if not visible:
		return
	_time_slider.set_value_no_signal(_model.time_of_day_s)
	_time_label.text = _format_time(_model.time_of_day_s)
	_time_edit.text = _time_label.text
	_refresh_values()
	_refresh_summary()


func _refresh_values() -> void:
	for id in _sliders:
		var slider: HSlider = _sliders[id]
		if not slider.has_focus():
			slider.set_value_no_signal(_value_of(id))
		var label: Label = _value_labels[id]
		label.text = _format_value(id, _value_of(id))


func _sync_all() -> void:
	_syncing = true
	_time_slider.set_value_no_signal(_model.time_of_day_s)
	_time_label.text = _format_time(_model.time_of_day_s)
	_time_edit.text = _time_label.text
	for id in _sliders:
		var slider: HSlider = _sliders[id]
		slider.set_value_no_signal(_value_of(id))
	_refresh_values()
	_refresh_summary()
	_update_time_flow_picker()
	_syncing = false


func _value_of(id: String) -> float:
	match id:
		"basic_cloud": return _model.basic_cloud()
		"basic_rain": return _model.basic_rain()
		"basic_wind": return _model.basic_wind()
		"basic_fog": return _model.basic_fog()
		"basic_thunder": return _model.basic_thunder()
	return float(_model.get(id))


func _format_time(seconds: float) -> String:
	var total := int(floor(fposmod(seconds, 86400.0)))
	var h := total / 3600
	var m := (total % 3600) / 60
	var s := total % 60
	return "%02d:%02d:%02d" % [h, m, s]


func _format_value(id: String, value: float) -> String:
	match id:
		"basic_cloud", "cloud_cover":
			return "%d%%" % int(round(value * 100.0))
		"basic_rain", "rain_rate_mm_h":
			return "%.1f mm/h" % _model.rain_rate_mm_h
		"basic_wind", "wind_speed_mps":
			return "%.1f m/s" % _model.wind_speed_mps
		"wind_direction_deg":
			return "%d°" % int(round(value))
		"basic_fog", "visibility_km":
			return "%.1f km" % _model.visibility_km
		"basic_thunder", "lightning_rate_per_min":
			return "%.1f 次/分" % _model.lightning_rate_per_min
		"cloud_optical_depth":
			return "%.1f" % value
		"cloud_base_m":
			return "%d m" % int(round(value))
		"drop_diameter_mm":
			return "%.2f mm" % value
		"fall_speed_mps":
			return "%.1f m/s" % value
		"snow_fraction", "gust_strength", "relative_humidity", "wetness":
			return "%d%%" % int(round(value * 100.0))
		"air_temperature_c":
			return "%.1f °C" % value
		"pressure_hpa":
			return "%.0f hPa" % value
	return "%.2f" % value


func _refresh_summary() -> void:
	var d := _model.derived()
	var summary := _panel.find_child("Summary", true, false) as Label
	if summary == null:
		return
	summary.text = "太阳高度 %.1f°（方位 %.0f°） · 白昼 %.0f%% · 云透过率 %.0f%%\n实际辐照 %.0f W/m² · 降雨 %.1f mm/h · 能见度 %.1f km · 视觉湿度 %.0f%%" % [
		float(d["sun_elevation_deg"]), float(d["sun_azimuth_deg"]),
		float(d["day"]) * 100.0, float(d["cloud_transmittance"]) * 100.0,
		float(d["sun_actual_w_m2"]), float(d["rain_rate_mm_h"]),
		float(d["visibility_km"]), float(d["wetness"]) * 100.0,
	]


func _on_slider_changed(value: float, id: String) -> void:
	if _syncing or _model == null:
		return
	_model.surface_memory_enabled = true
	if id.begins_with("basic_"):
		_model.call("set_" + id, value)
	elif id == "wetness":
		_model.wetness = value
		_model.changed.emit()
	else:
		_model.set(id, value)
		_model.clamp_all()
		_model.changed.emit()


func _on_time_slider_changed(value: float) -> void:
	if _syncing or _model == null:
		return
	_model.set_time_seconds(value)


func _on_time_text_submitted(text: String) -> void:
	if _model == null:
		return
	var parts := text.strip_edges().split(":")
	if parts.size() < 2:
		_set_status("时间格式应为 HH:MM 或 HH:MM:SS")
		return
	var h := int(parts[0])
	var m := int(parts[1])
	var s := int(parts[2]) if parts.size() >= 3 else 0
	if h < 0 or h > 23 or m < 0 or m > 59 or s < 0 or s > 59:
		_set_status("时间超出范围")
		return
	_model.set_time_seconds(float(h * 3600 + m * 60 + s))
	_set_status("已跳转到 %02d:%02d:%02d" % [h, m, s])


func _on_time_flow_selected(index: int) -> void:
	_model.time_scale = float(TIME_FLOW_VALUES[index])
	if _model.time_scale > 0.0:
		_last_play_scale = _model.time_scale
	_model.changed.emit()


func _update_time_flow_picker() -> void:
	var best := 0
	var best_dist := 1.0e20
	for i in TIME_FLOW_VALUES.size():
		var dist := absf(float(TIME_FLOW_VALUES[i]) - _model.time_scale)
		if dist < best_dist:
			best_dist = dist
			best = i
	_time_flow_picker.select(best)
	_pause_button.text = "⏸" if _model.time_scale > 0.0 else "▶"


func _on_pause_pressed() -> void:
	if _model.time_scale > 0.0:
		_last_play_scale = _model.time_scale
		_model.time_scale = 0.0
	else:
		_model.time_scale = _last_play_scale if _last_play_scale > 0.0 else 1.0
	_model.changed.emit()
	_update_time_flow_picker()


func _on_preset_selected(index: int) -> void:
	if _model == null:
		return
	var key: String = VisualWeatherModel.PRESET_ORDER[index]
	_model.apply_preset(key)
	_sync_all()
	_set_status("已载入模板“%s”，可继续无级调节" % VisualWeatherModel.PRESET_LABELS[key])


func _save_preset() -> void:
	var file := FileAccess.open(SAVE_PATH, FileAccess.WRITE)
	if file == null:
		_set_status("保存失败：无法写入用户目录")
		return
	file.store_string(JSON.stringify(_model.to_dict(), "\t"))
	file.close()
	_set_status("已保存到 user://weather_studio.json")


func _load_preset() -> void:
	if not FileAccess.file_exists(SAVE_PATH):
		_set_status("还没有保存过预设")
		return
	var file := FileAccess.open(SAVE_PATH, FileAccess.READ)
	if file == null:
		_set_status("读取失败")
		return
	var parsed: Variant = JSON.parse_string(file.get_as_text())
	file.close()
	if parsed is Dictionary:
		_model.from_dict(parsed as Dictionary)
		_sync_all()
		_set_status("已读取 user://weather_studio.json")
	else:
		_set_status("预设文件格式无效")


func _reset_default() -> void:
	_model.apply_preset("clear_noon")
	_sync_all()
	_set_status("已恢复默认：晴日正午")


func _set_status(text: String) -> void:
	if _status != null:
		_status.text = text
