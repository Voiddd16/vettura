extends Control
## 游戏内设置弹窗：音频 / 画面 / 车库 / 驾驶辅助 / 输入。
## 自包含模态层：宿主实例化后放进自己的 `CanvasLayer` 即可；盖住整屏吞输入，
## 关闭时发 `closed` 让宿主恢复 HUD。
## ```gdscript
## var popup := load("res://game/settings_popup.tscn").instantiate()
## popup.closed.connect(_on_settings_closed)
## add_child(popup)
## ```
## 设置值统一走 `GameSettings` / `GameInput` autoload，本脚本只管控件与值的双向同步。
## 按键绑定列表运行时生成，新动作加到 `GameInput.ACTIONS` 就会自动出现。

signal closed

const SafeArea := preload("res://game/safe_area.gd")
const BuildInfo := preload("res://game/build_info.gd")

@onready var _margin: MarginContainer = %Margin
@onready var _panel: PanelContainer = %Panel

@onready var _master: HSlider = %MasterSlider
@onready var _master_value: Label = %MasterValue
@onready var _fullscreen: CheckBox = %FullscreenCheck
@onready var _borderless: CheckBox = %BorderlessCheck
@onready var _adaptive_check: CheckBox = %AdaptiveCheck
@onready var _adaptive_label: Label = %AdaptiveLabel
@onready var _vsync: CheckBox = %VsyncCheck
@onready var _shadows: CheckBox = %ShadowsCheck
@onready var _brightness: HSlider = %BrightnessSlider
@onready var _brightness_value: Label = %BrightnessValue
@onready var _contrast: HSlider = %ContrastSlider
@onready var _contrast_value: Label = %ContrastValue
@onready var _saturation: HSlider = %SaturationSlider
@onready var _saturation_value: Label = %SaturationValue
@onready var _scale: HSlider = %ScaleSlider
@onready var _scale_value: Label = %ScaleValue
@onready var _upscaler_option: OptionButton = %UpscalerOption
@onready var _vrs_option: OptionButton = %VrsOption
@onready var _lod_option: OptionButton = %LodOption
@onready var _target_fps_option: OptionButton = %TargetFpsOption
@onready var _display_hint: Label = %DisplayHint
@onready var _orbit_speed: HSlider = %OrbitSpeedSlider
@onready var _orbit_speed_value: Label = %OrbitSpeedValue
@onready var _orbit_radius: HSlider = %OrbitRadiusSlider
@onready var _orbit_radius_value: Label = %OrbitRadiusValue
@onready var _garage_hint: Label = %GarageHint
@onready var _abs_check: CheckBox = %AbsCheck
@onready var _tc_check: CheckBox = %TcCheck
@onready var _camera_option: OptionButton = %CameraOption
@onready var _language_option: OptionButton = %LanguageOption
@onready var _hud_option: OptionButton = %HudOption
@onready var _tabs: TabContainer = $Margin/Center/Panel/PanelMargin/Body/Tabs
@onready var _input_box: VBoxContainer = %InputBox
@onready var _weekend_option: OptionButton = %WeekendOption
@onready var _ruleset_option: OptionButton = %RulesetOption
@onready var _match_note: Label = %MatchNote
@onready var _build_title: Label = %BuildTitle
@onready var _build_rows: GridContainer = %BuildRows
@onready var _build_note: Label = %BuildNote
@onready var _log_path_label: Label = %LogPathLabel
@onready var _export_button: Button = %ExportButton
@onready var _export_note: Label = %ExportNote
@onready var _reset_button: Button = %ResetButton
@onready var _apply_button: Button = %ApplyButton
@onready var _close_button: Button = %CloseButton

## 载入值时禁止滑杆/勾选框把“初始化”误当成用户修改。
var _syncing := false

## 设置里的周末清单在磁盘上已经找不到了（下拉里那条是"补显"出来的，置灰）。
var _selected_missing_weekend := false

## 重绑状态。
var _rebind_action := ""
var _rebind_started_ms := 0
var _rebind_buttons: Dictionary = {}
var _rebind_status: Label
var _device_status: Label
var _gyro_check: CheckBox
var _gyro_hint: Label
var _gyro_mode_option: OptionButton
var _gyro_sensitivity_hint_label: Label
## 倾斜转向滑杆行（key → {slider, label}），恢复默认后统一同步显示。
var _gyro_rows: Dictionary = {}
var _gyro_preview: HSlider
## 车声音量三档的滑杆（键 → 控件），冒烟用它验运行时生成的控件。
var _audio_rows := {}
var _gyro_preview_label: Label


func _ready() -> void:
	# 驾驶页打开设置会暂停整棵树；弹窗自己必须继续跑，否则陀螺仪实时预览不动。
	process_mode = Node.PROCESS_MODE_ALWAYS
	set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_apply_safe_area()
	get_viewport().size_changed.connect(_on_viewport_size_changed)

	_master.value_changed.connect(_on_master_changed)
	_build_audio_rows()
	_scale.value_changed.connect(_on_scale_changed)
	_upscaler_option.item_selected.connect(_on_upscaler_selected)
	_vrs_option.item_selected.connect(_on_vrs_selected)
	_lod_option.item_selected.connect(_on_lod_selected)
	_target_fps_option.item_selected.connect(_on_target_fps_selected)
	_orbit_speed.value_changed.connect(_on_orbit_speed_changed)
	_orbit_radius.value_changed.connect(_on_orbit_radius_changed)
	_fullscreen.toggled.connect(_on_fullscreen_toggled)
	_borderless.toggled.connect(_on_borderless_toggled)
	_adaptive_check.toggled.connect(_on_adaptive_toggled)
	_vsync.toggled.connect(_on_vsync_toggled)
	_shadows.toggled.connect(_on_shadows_toggled)
	_brightness.value_changed.connect(_on_brightness_changed)
	_contrast.value_changed.connect(_on_contrast_changed)
	_saturation.value_changed.connect(_on_saturation_changed)
	_abs_check.toggled.connect(_on_abs_toggled)
	_tc_check.toggled.connect(_on_tc_toggled)
	_camera_option.item_selected.connect(_on_camera_selected)
	_weekend_option.item_selected.connect(_on_weekend_selected)
	_ruleset_option.item_selected.connect(_on_ruleset_selected)
	_language_option.item_selected.connect(_on_language_selected)
	_hud_option.item_selected.connect(_on_hud_selected)
	_reset_button.pressed.connect(_on_reset_pressed)
	_apply_button.pressed.connect(_close)
	_close_button.pressed.connect(_close)

	_load_values()
	_build_input_tab()
	_fit_panel()
	GameInput.push_nav_handler(_handle_nav)
	GameInput.device_changed.connect(_on_device_changed)
	GameSettings.changed.connect(_on_external_setting_changed)
	RenderQuality.adaptive_changed.connect(_on_adaptive_changed)
	I18n.language_changed.connect(_on_language_changed)
	_apply_tab_titles()
	_fill_about_tab()
	_export_button.pressed.connect(_on_export_diagnostics)
	# 弹窗出现时把键盘焦点收到“完成”键，手柄/键盘用户可直接操作。
	_apply_button.grab_focus()


func _exit_tree() -> void:
	GameInput.pop_nav_handler(_handle_nav)
	GameInput.set_capture_input(false)


func _handle_nav(_kind: String) -> bool:
	_close()
	return true


func _input(event: InputEvent) -> void:
	if _rebind_action.is_empty():
		return
	if event is InputEventKey:
		var key := event as InputEventKey
		if key.echo:
			return
		if key.pressed and key.physical_keycode == KEY_ESCAPE:
			_cancel_rebind()
			get_viewport().set_input_as_handled()
			return
	# 点击“重绑”按钮的那一下鼠标左键不要被当成新绑定。
	if Time.get_ticks_msec() - _rebind_started_ms < 250 \
			and event is InputEventMouseButton \
			and (event as InputEventMouseButton).button_index == MOUSE_BUTTON_LEFT:
		return
	if not GameInput.is_bindable_event(event):
		return
	var conflict := GameInput.rebind(_rebind_action, event)
	var action := _rebind_action
	_finish_rebind()
	if conflict.is_empty():
		_rebind_status.text = I18n.t("已绑定：%s → %s", [
			GameInput.action_label(action), GameInput.binding_text(action)])
	else:
		_rebind_status.text = I18n.t("已绑定：%s → %s（与「%s」冲突，已从对方移除）", [
			GameInput.action_label(action), GameInput.binding_text(action),
			GameInput.action_label(conflict)])
	get_viewport().set_input_as_handled()


func _unhandled_input(event: InputEvent) -> void:
	# GameInput 正常会先消费 Esc/B；这里保留兜底，避免焦点在 LineEdit 等
	# 控件里时 Esc 被吞掉。
	var key := event as InputEventKey
	if key != null and key.pressed and not key.echo \
			and key.physical_keycode == KEY_ESCAPE:
		get_viewport().set_input_as_handled()
		_close()


func _apply_safe_area() -> void:
	SafeArea.apply(_margin)


func _on_viewport_size_changed() -> void:
	_apply_safe_area()
	_fit_panel()


## 小屏 / 竖屏时把面板收进画布，避免标题和“完成”按钮被裁掉。
func _fit_panel() -> void:
	var canvas := get_viewport_rect().size
	var available := canvas - Vector2(32.0, 32.0)
	_panel.custom_minimum_size = Vector2(
		clampf(available.x, 420.0, 720.0),
		clampf(available.y, 320.0, 560.0))


## 车声三档：引擎 / 胎噪 / 特效。主音量管全局，这三项分开调车声。
##
## 行是运行时建的（`AudioBox` 里只有主音量那行），值直接读写 `GameSettings`，
## 驾驶场景监听 `changed` 后立刻把新音量铺到 FMOD 总线组。
func _build_audio_rows() -> void:
	var box := get_node_or_null(
			"Margin/Center/Panel/PanelMargin/Body/Tabs/音频/AudioBox") as VBoxContainer
	if box == null:
		return
	var rows := [
		["engine_volume", "引擎声", "发动机、排气、换挡、涡轮"],
		["tyres_volume", "胎噪 / 打滑", "轮胎滚动、打滑、路肩与路面"],
		["effects_volume", "特效声", "回火、喇叭、车门、碰撞"],
	]
	for row_spec: Array in rows:
		var key := String(row_spec[0])
		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", 14)
		var label := Label.new()
		label.text = String(row_spec[1])
		label.custom_minimum_size = Vector2(100, 0)
		label.add_theme_font_size_override("font_size", 20)
		var slider := HSlider.new()
		slider.min_value = 0.0
		slider.max_value = 100.0
		slider.step = 1.0
		slider.value = roundf(float(GameSettings.get_value("audio", key, 1.0)) * 100.0)
		slider.custom_minimum_size = Vector2(0, 34)
		slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		slider.size_flags_vertical = Control.SIZE_SHRINK_CENTER
		var value := Label.new()
		value.text = "%d%%" % int(slider.value)
		value.custom_minimum_size = Vector2(74, 0)
		value.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
		value.add_theme_font_size_override("font_size", 20)
		slider.value_changed.connect(func(changed: float) -> void:
			value.text = "%d%%" % int(changed)
			GameSettings.set_value("audio", key, changed / 100.0))
		_audio_rows[key] = slider
		row.add_child(label)
		row.add_child(slider)
		row.add_child(value)
		box.add_child(row)
		var hint := Label.new()
		hint.text = String(row_spec[2])
		hint.add_theme_font_size_override("font_size", 15)
		hint.add_theme_color_override("font_color", Color(0.60, 0.68, 0.80))
		box.add_child(hint)


func _load_values() -> void:
	_syncing = true
	_master.value = roundf(float(GameSettings.get_value("audio", "master_volume", 0.8)) * 100.0)
	var mode := int(GameSettings.get_value("video", "window_mode",
			GameSettings.WINDOW_WINDOWED))
	_fullscreen.button_pressed = mode == GameSettings.WINDOW_FULLSCREEN
	_borderless.button_pressed = mode == GameSettings.WINDOW_BORDERLESS
	_fullscreen.disabled = OS.has_feature("mobile")
	_borderless.disabled = OS.has_feature("mobile")
	_adaptive_check.button_pressed = bool(GameSettings.get_value("video", "fullscreen_adaptive", true))
	_vsync.button_pressed = bool(GameSettings.get_value("video", "vsync", true))
	_shadows.button_pressed = bool(GameSettings.get_value("video", "shadows", true))
	_brightness.value = roundf(float(GameSettings.get_value("video", "brightness", 1.0)) * 100.0)
	_contrast.value = roundf(float(GameSettings.get_value("video", "contrast", 1.0)) * 100.0)
	_saturation.value = roundf(float(GameSettings.get_value("video", "saturation", 1.0)) * 100.0)
	_scale.value = roundf(float(GameSettings.get_value("video", "render_scale", 1.0)) * 100.0)
	_fill_display_options()
	_orbit_speed.value = roundf(float(GameSettings.get_value("garage", "orbit_speed", 0.18)) * 100.0)
	_orbit_radius.value = roundf(float(GameSettings.get_value("garage", "orbit_radius", 7.0)))
	_abs_check.button_pressed = bool(GameSettings.get_value("race", "abs", true))
	_tc_check.button_pressed = bool(GameSettings.get_value("race", "tc", true))
	_fill_camera_option()
	_fill_race_options()
	_fill_language_option()
	_fill_hud_option()
	_syncing = false
	_refresh_labels()


## 赛规 / 周末清单下拉：两项都是「磁盘上有什么」、与当前世界无关，故问 `VetturaRaceCatalog`
## 而非 `WorldBody`（设置页各处都能开，不一定有世界节点）。装了但跑不了的包标灰 + 写原因，
## 不隐藏（隐藏会让人以为文件没放进去）。
func _fill_race_options() -> void:
	if _weekend_option == null:
		return
	var catalog: Object = null
	if ClassDB.class_exists("VetturaRaceCatalog"):
		catalog = VetturaRaceCatalog.new()

	# 周末清单：第一项是"不跑周末"（空 id）。
	_weekend_option.clear()
	var current_weekend := String(GameSettings.get_value("race", "weekend", ""))
	_weekend_option.add_item(I18n.t("不跑周末"))
	_weekend_option.set_item_metadata(0, "")
	var weekend_index := -1
	var weekends: PackedStringArray = catalog.weekends() if catalog != null else PackedStringArray()
	for id in weekends:
		var reason := String(catalog.weekend_error(id)) if catalog != null else ""
		var index := _add_catalog_item(_weekend_option, id, reason)
		if id == current_weekend:
			weekend_index = index
	_selected_missing_weekend = false
	if weekend_index < 0:
		if current_weekend.is_empty():
			weekend_index = 0
		else:
			# 设置里还留着一个已经不存在的清单：如实显示，不偷偷改成"不跑周末"
			# （那会在玩家没做任何操作的情况下改掉他的配置）。
			weekend_index = _add_missing_item(_weekend_option, current_weekend)
			_selected_missing_weekend = true
	_weekend_option.select(weekend_index)

	# 赛规：没有"不选"这一项，赛规永远有值。
	_ruleset_option.clear()
	var current_ruleset := String(GameSettings.get_value("race", "ruleset", "gt3"))
	var rulesets: PackedStringArray = catalog.rulesets() if catalog != null else PackedStringArray()
	var ruleset_index := -1
	for id in rulesets:
		var reason := String(catalog.ruleset_error(id)) if catalog != null else ""
		var index := _add_catalog_item(_ruleset_option, id, reason)
		if id == current_ruleset:
			ruleset_index = index
	if ruleset_index < 0:
		ruleset_index = _add_missing_item(_ruleset_option, current_ruleset)
	_ruleset_option.select(ruleset_index)

	_refresh_race_note()


## 往下拉里加一项：可用就只显示 id，不可用就 `id — 原因` 并置灰。
func _add_catalog_item(option: OptionButton, id: String, reason: String) -> int:
	var index := option.item_count
	if reason.is_empty():
		option.add_item(id)
	else:
		option.add_item("%s — %s" % [id, _short_reason(reason)])
		option.set_item_disabled(index, true)
	option.set_item_metadata(index, id)
	return index


## 设置里存着一个磁盘上已经没有的 id：如实列出来，置灰。
func _add_missing_item(option: OptionButton, id: String) -> int:
	var index := option.item_count
	option.add_item("%s — %s" % [id, I18n.t("文件已不存在")])
	option.set_item_disabled(index, true)
	option.set_item_metadata(index, id)
	return index


## 原因可能很长（含路径与"已定义：…"清单），下拉里只放得下前半句。
func _short_reason(reason: String) -> String:
	var line := reason.split("\n")[0]
	# 括号里通常是"已定义：a, b, c"或路径，下拉里既塞不下也没必要。
	var cut := line.find("（")
	if cut > 12:
		line = line.substr(0, cut)
	return line if line.length() <= 48 else line.substr(0, 47) + "…"


## 周末一旦生效，赛规由清单决定——把它置灰，并说清为什么。
##
## 清单文件被删掉时不算"生效"：比赛会退回单节，所以赛规要能选。
func _refresh_race_note() -> void:
	var weekend := String(GameSettings.get_value("race", "weekend", ""))
	var ruled_by_plan := not weekend.is_empty() and not _selected_missing_weekend
	_ruleset_option.disabled = ruled_by_plan
	if _selected_missing_weekend:
		_match_note.text = I18n.t("清单「%s」已找不到，比赛会退回单节。", [weekend])
	elif ruled_by_plan:
		_match_note.text = I18n.t("当前按清单「%s」跑：圈数、赛制、赛规都来自清单。", [weekend])
	else:
		_match_note.text = I18n.t("单节比赛：圈数与赛制在 settings.cfg 的 [race] 里改。")


func _on_weekend_selected(index: int) -> void:
	if _syncing:
		return
	GameSettings.set_value("race", "weekend", String(_weekend_option.get_item_metadata(index)))
	_refresh_race_note()


func _on_ruleset_selected(index: int) -> void:
	if _syncing:
		return
	if _ruleset_option.is_item_disabled(index):
		return
	GameSettings.set_value("race", "ruleset", String(_ruleset_option.get_item_metadata(index)))


func _fill_camera_option() -> void:
	_camera_option.clear()
	_camera_option.add_item(I18n.t("车后追随"))
	_camera_option.add_item(I18n.t("驾驶位"))
	_camera_option.add_item(I18n.t("前机盖"))
	_camera_option.select(clampi(int(GameSettings.get_value("race", "camera", 0)), 0, 2))


func _fill_language_option() -> void:
	_language_option.clear()
	var current := I18n.language_setting()
	var options := I18n.language_options()
	var selected := 0
	for index in options.size():
		var option: Dictionary = options[index]
		var id := String(option.get("id", ""))
		_language_option.add_item(String(option.get("label", id)))
		_language_option.set_item_metadata(index, id)
		if id == current:
			selected = index
	_language_option.select(selected)


func _fill_hud_option() -> void:
	_hud_option.clear()
	var styles: Array = HudManager.styles()
	if styles.size() <= 1:
		_hud_option.add_item(I18n.t("自动（跟随构建）"))
		_hud_option.set_item_metadata(0, "")
		_hud_option.select(0)
		_hud_option.disabled = true
		return
	_hud_option.add_item(I18n.t("自动（跟随构建）"))
	_hud_option.set_item_metadata(0, "")
	var current := String(GameSettings.get_value("ui", "hud_style", ""))
	var selected := 0
	for index in styles.size():
		var style: Dictionary = styles[index]
		var id := String(style.get("id", ""))
		_hud_option.add_item(String(style.get("name", id)))
		_hud_option.set_item_metadata(index + 1, id)
		if id == current:
			selected = index + 1
	_hud_option.select(selected)


func _apply_tab_titles() -> void:
	if _tabs == null:
		return
	# 顺序必须和 `.tscn` 里 Tabs 的子节点顺序一致；新增页要两边一起改，
	# 否则会张冠李戴（这个数组和场景是硬绑定的，别指望自动推导）。
	var titles := ["音频", "画面", "界面", "车库", "驾驶", "比赛", "输入", "关于"]
	for index in mini(titles.size(), _tabs.get_tab_count()):
		_tabs.set_tab_title(index, I18n.t(String(titles[index])))


func _on_language_changed(_locale: String) -> void:
	_syncing = true
	_apply_tab_titles()
	_fill_about_tab()
	_fill_language_option()
	_fill_camera_option()
	_fill_race_options()
	_fill_hud_option()
	_fill_display_options()
	_syncing = false
	_refresh_labels()
	_build_input_tab()


func _fill_display_options() -> void:
	_fill_upscaler_option()
	_fill_vrs_option()
	_fill_lod_option()
	_fill_target_fps_option()


## 几何细节（网格 LOD 档位）。
##
## 桌面默认 `auto` 解析成「关闭」（不生成 LOD、载入最快）；移动端解析成
## 「平衡」。选项里显式写出来的档位在两边都能选，桌面选了也会真的生成。
func _fill_lod_option() -> void:
	var requested := String(GameSettings.get_value("video", "lod", RenderTier.LOD_AUTO))
	var resolved := RenderTier.resolve_lod_level(requested)
	_lod_option.clear()
	var selected := 0
	for index in RenderTier.LOD_ORDER.size():
		var id := String(RenderTier.LOD_ORDER[index])
		var label := String(RenderTier.LOD_LABELS.get(id, id))
		# 两段分别翻译：拼起来的整串不在词典里。
		var text := I18n.t(label)
		if id == RenderTier.LOD_AUTO:
			text = "%s → %s" % [text,
				I18n.t(String(RenderTier.LOD_LABELS.get(resolved, resolved)))]
		_lod_option.add_item(text)
		_lod_option.set_item_metadata(index, id)
		if id == requested:
			selected = index
	_lod_option.select(selected)
	_lod_option.tooltip_text = I18n.t(
		"调低会减少远处网格的面数、提高帧率；改生成开关要等下次载入赛道/车模才生效。")


func _fill_upscaler_option() -> void:
	var requested := String(GameSettings.get_value("video", "upscaler", "auto"))
	var options := DisplayPipeline.upscaler_options()
	if options.is_empty():
		return
	_upscaler_option.clear()
	var selected := 0
	for index in options.size():
		var option: Dictionary = options[index]
		var id := String(option.get("id", "auto"))
		_upscaler_option.add_item(I18n.t(String(option.get("label", id))))
		_upscaler_option.set_item_metadata(index, id)
		if not bool(option.get("available", false)):
			_upscaler_option.set_item_disabled(index, true)
			_upscaler_option.set_item_tooltip(index,
				I18n.t("当前引擎/平台不可用；选中时运行时会自动回退。"))
		if id == requested:
			selected = index
	if not bool(options[selected].get("available", false)):
		selected = 0
	_upscaler_option.select(selected)


func _fill_vrs_option() -> void:
	var requested := String(GameSettings.get_value("video", "vrs", "auto"))
	var options := DisplayPipeline.vrs_options()
	if options.is_empty():
		return
	_vrs_option.clear()
	var selected := 0
	for index in options.size():
		var option: Dictionary = options[index]
		var id := String(option.get("id", "auto"))
		_vrs_option.add_item(I18n.t(String(option.get("label", id))))
		_vrs_option.set_item_metadata(index, id)
		if not bool(option.get("available", false)):
			_vrs_option.set_item_disabled(index, true)
			_vrs_option.set_item_tooltip(index, I18n.t("当前后端/硬件不支持。"))
		if id == requested:
			selected = index
	if not bool(options[selected].get("available", false)):
		selected = 0
	_vrs_option.select(selected)


func _fill_target_fps_option() -> void:
	var requested := int(GameSettings.get_value("video", "dynamic_target_fps", 0))
	var mobile := RenderTier.is_mobile()
	if mobile and requested > RenderTier.fps_cap():
		# 移动端帧率有上限（默认 60）：目标高于上限只会把动态分辨率压到最低。
		requested = RenderTier.fps_cap()
	var refresh := DisplayServer.screen_get_refresh_rate()
	if refresh <= 1.0:
		refresh = 60.0
	var options := [
		{"value": 0, "label": I18n.t("自动（最高 60 FPS）")},
		{"value": 60, "label": "60 FPS"},
		{"value": 90, "label": "90 FPS"},
		{"value": 120, "label": "120 FPS"},
		{"value": 144, "label": "144 FPS"},
		{"value": -1, "label": I18n.t("跟随显示器（%d Hz）", [int(roundf(refresh))])},
	]
	_target_fps_option.clear()
	var selected := 0
	for index in options.size():
		var option: Dictionary = options[index]
		var value := int(option.get("value", 0))
		if mobile and value > RenderTier.fps_cap():
			continue
		_target_fps_option.add_item(String(option.get("label", str(value))))
		var item_index := _target_fps_option.item_count - 1
		_target_fps_option.set_item_metadata(item_index, value)
		if value == requested:
			selected = item_index
	_target_fps_option.select(selected)


func _refresh_labels() -> void:
	_master_value.text = "%d%%" % int(_master.value)
	_brightness_value.text = "%d%%" % int(_brightness.value)
	_contrast_value.text = "%d%%" % int(_contrast.value)
	_saturation_value.text = "%d%%" % int(_saturation.value)
	_scale_value.text = "%d%%" % int(_scale.value)
	_orbit_speed_value.text = "%.2f rad/s" % (_orbit_speed.value / 100.0)
	_orbit_radius_value.text = "%.1f m" % _orbit_radius.value
	var mod_path := String(GameSettings.get_value("garage", "mod_path", GameSettings.DEFAULT_GARAGE_MOD))
	_garage_hint.text = I18n.t("当前车库模组：\n%s", [mod_path])
	_refresh_adaptive_label()
	_refresh_display_hint()


# ---------------------------------------------------------------- 关于页

## 「关于」页：构建信息 + 诊断入口。
##
## 大厅右下角那个构建戳只在 dev 显示，所以 release 玩家想确认"我装的是哪版"
## 只能来这里——这一页必须够全：版本、构建时间、提交、分支、引擎、运行环境。
func _fill_about_tab() -> void:
	if _build_rows == null:
		return
	_build_title.text = I18n.t("构建信息")
	for child in _build_rows.get_children():
		child.queue_free()
	for row: Array in BuildInfo.about_rows():
		var name_label := Label.new()
		name_label.text = I18n.t(String(row[0]))
		name_label.add_theme_color_override("font_color", Color(0.62, 0.69, 0.80))
		name_label.add_theme_font_size_override("font_size", 16)
		_build_rows.add_child(name_label)
		var value_label := Label.new()
		value_label.text = String(row[1])
		value_label.add_theme_font_size_override("font_size", 16)
		_build_rows.add_child(value_label)

	if BuildInfo.is_dev():
		_build_note.text = I18n.t("开发构建：日志强制开启、大厅显示构建戳，方便收集问题现场。")
	else:
		_build_note.text = I18n.t("正式构建：日志默认只记录错误，可在 user://log.cfg 调整。")

	var log_dir := I18n.t("未启用")
	if ClassDB.class_exists("VetturaLogger"):
		log_dir = VetturaLogger.new().log_dir()
	_log_path_label.text = I18n.t("日志目录：%s", [log_dir])
	_export_button.text = I18n.t("导出诊断包")


## 把本次会话的日志目录打成 zip。
##
## 志愿者报障时"把日志发我"这句话的完成率极低——不是不愿意，是找不到日志在
## 哪。所以这一步必须是一键的，而且**落点必须是用户能看见的地方**：桌面端放
## 桌面，移动端放在 `logs/`（与 `mods/` 同级，文件管理器可达）。
func _on_export_diagnostics() -> void:
	var raw := ""
	if ClassDB.class_exists("VetturaLogger"):
		raw = VetturaLogger.new().log_dir()
	var source := _absolute(raw)
	var target_dir := _export_dir(source)
	var stamp := Time.get_datetime_string_from_system().replace(":", "-")
	var target := target_dir.path_join("vettura-diagnostics-%s.zip" % stamp)
	var count := _zip_dir(source, target)
	if count < 0:
		_export_note.text = I18n.t("导出失败，请手动打包：%s", [source])
		Log.ui_error("导出诊断包失败：%s → %s" % [source, target])
		return
	_export_note.text = I18n.t("已导出 %d 个文件：%s", [count, target])
	Log.info("诊断包已导出：%s（%d 个文件）" % [target, count], "core")


## `VetturaLogger.log_dir()` 给的是原生绝对路径；只有虚拟路径才需要 globalize。
static func _absolute(path: String) -> String:
	if path.begins_with("user://") or path.begins_with("res://"):
		return ProjectSettings.globalize_path(path)
	return path


## 诊断包放哪：桌面端优先放桌面；移动端没有可用的"桌面"，就放在日志目录的
## 上一层——也就是软件根目录下的 `logs/`，与 `mods/` 同级。
static func _export_dir(source: String) -> String:
	var desktop := OS.get_system_dir(OS.SYSTEM_DIR_DESKTOP)
	if desktop != "" and DirAccess.dir_exists_absolute(desktop):
		return desktop
	var logs_base := source.get_base_dir()
	if logs_base != "" and DirAccess.dir_exists_absolute(logs_base):
		return logs_base
	return ProjectSettings.globalize_path("user://")


## 递归打包一个目录；返回打包的文件数，失败返回 -1。
static func _zip_dir(source: String, target: String) -> int:
	if source.is_empty() or not DirAccess.dir_exists_absolute(source):
		return -1
	var packer := ZIPPacker.new()
	if packer.open(target) != OK:
		return -1
	var count := _zip_walk(packer, source, "")
	packer.close()
	return count


static func _zip_walk(packer: ZIPPacker, root: String, relative: String) -> int:
	var dir := DirAccess.open(root.path_join(relative) if relative != "" else root)
	if dir == null:
		return 0
	var count := 0
	dir.list_dir_begin()
	var entry := dir.get_next()
	while entry != "":
		if entry.begins_with("."):
			entry = dir.get_next()
			continue
		var rel := entry if relative == "" else relative.path_join(entry)
		if dir.current_is_dir():
			count += _zip_walk(packer, root, rel)
		else:
			var bytes := FileAccess.get_file_as_bytes(root.path_join(rel))
			if bytes.size() > 0:
				# `start_file` 会隐式结束上一个条目，Godot 4.7 的 ZIPPacker
				# 没有单独的 `end_file`。
				packer.start_file(rel)
				packer.write_file(bytes)
				count += 1
		entry = dir.get_next()
	dir.list_dir_end()
	return count


func _refresh_adaptive_label() -> void:
	if _adaptive_label == null:
		return
	var state := DisplayPipeline.state()
	var scale := int(roundf(float(state.get("scale", 1.0)) * 100.0))
	var upscaler := I18n.t(String(state.get("upscaler_label", "原生")))
	var min_scale := int(roundf(float(state.get("dynamic_min", 0.35)) * 100.0))
	var max_scale := int(roundf(float(state.get("dynamic_max", 1.0)) * 100.0))
	var target := int(roundf(float(state.get("target_fps", 60.0))))
	if RenderTier.is_mobile():
		if not bool(GameSettings.get_value("video", "fullscreen_adaptive", true)):
			_adaptive_label.text = I18n.t("移动端固定：3D 分辨率 %d%%，上采样 %s。", [
				scale, upscaler])
		else:
			_adaptive_label.text = I18n.t(
				"移动端动态：当前 3D %d%%（%s），目标 %d FPS，范围 %d%%~%d%%，上限 %d FPS。",
				[scale, upscaler, target, min_scale, max_scale, int(state.get("fps_cap", 60))])
	elif not GameSettings.is_fullscreen():
		_adaptive_label.text = I18n.t("窗口模式：3D 分辨率 %d%%，上采样 %s；全屏可启用动态分辨率。", [
			scale, upscaler])
	elif not bool(GameSettings.get_value("video", "fullscreen_adaptive", true)):
		_adaptive_label.text = I18n.t("全屏固定：3D 分辨率 %d%%，上采样 %s。", [scale, upscaler])
	else:
		_adaptive_label.text = I18n.t("全屏动态：当前 3D %d%%（%s），目标 %d FPS，范围 %d%%~%d%%。", [
			scale, upscaler, target, min_scale, max_scale])


func _refresh_display_hint() -> void:
	if _display_hint == null:
		return
	var caps := DisplayPipeline.capabilities()
	var state := DisplayPipeline.state()
	var mods: Array = caps.get("engine_mods", [])
	var parts := [
		I18n.t("后端 %s / %s", [String(caps.get("renderer", "")),
			String(caps.get("driver", ""))]),
	]
	if bool(caps.get("xr", false)):
		parts.append("XR")
	if mods.size() > 0:
		parts.append(I18n.t("引擎扩展 %d", [mods.size()]))
	if not bool(caps.get("vrs", {}).get("texture", false)):
		parts.append(I18n.t("VRS 纹理不可用"))
	var requested := String(state.get("requested_upscaler", "auto"))
	var active := String(state.get("active_upscaler", "native"))
	if requested != "auto" and requested != active:
		parts.append(I18n.t("请求 %s → 回退 %s", [
			I18n.t(DisplayPipeline.label_for(requested)),
			I18n.t(DisplayPipeline.label_for(active))]))
	_display_hint.text = I18n.t("%s。FSR 3.1 需要魔改引擎，见 engine/README.md。",
			[" · ".join(PackedStringArray(parts))])


func _on_adaptive_changed(_scale: float, _fps: float) -> void:
	_refresh_adaptive_label()


func _on_master_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("audio", "master_volume", value / 100.0)
	_refresh_labels()


func _on_scale_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "render_scale", value / 100.0)
	_refresh_labels()


func _on_brightness_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "brightness", value / 100.0)
	_refresh_labels()


func _on_contrast_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "contrast", value / 100.0)
	_refresh_labels()


func _on_saturation_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "saturation", value / 100.0)
	_refresh_labels()


func _on_upscaler_selected(index: int) -> void:
	if _syncing:
		return
	var id := String(_upscaler_option.get_item_metadata(index))
	GameSettings.set_value("video", "upscaler", id)
	_refresh_adaptive_label()


func _on_vrs_selected(index: int) -> void:
	if _syncing:
		return
	var id := String(_vrs_option.get_item_metadata(index))
	GameSettings.set_value("video", "vrs", id)
	_refresh_adaptive_label()


func _on_lod_selected(index: int) -> void:
	if _syncing:
		return
	var id := String(_lod_option.get_item_metadata(index))
	GameSettings.set_value("video", "lod", id)
	# `auto` 的展示依赖平台解析结果，选完刷新一次标签（→ 平衡/关闭）。
	_syncing = true
	_fill_lod_option()
	_syncing = false
	_refresh_adaptive_label()


func _on_target_fps_selected(index: int) -> void:
	if _syncing:
		return
	var value := int(_target_fps_option.get_item_metadata(index))
	GameSettings.set_value("video", "dynamic_target_fps", value)
	_refresh_adaptive_label()


func _on_orbit_speed_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("garage", "orbit_speed", value / 100.0)
	_refresh_labels()


func _on_orbit_radius_changed(value: float) -> void:
	if _syncing:
		return
	GameSettings.set_value("garage", "orbit_radius", value)
	_refresh_labels()


func _on_fullscreen_toggled(enabled: bool) -> void:
	if _syncing:
		return
	if enabled:
		GameSettings.set_window_mode(GameSettings.WINDOW_FULLSCREEN)
		_syncing = true
		_borderless.button_pressed = false
		_syncing = false
	elif not _borderless.button_pressed:
		GameSettings.set_window_mode(GameSettings.WINDOW_WINDOWED)


func _on_borderless_toggled(enabled: bool) -> void:
	if _syncing:
		return
	if enabled:
		GameSettings.set_window_mode(GameSettings.WINDOW_BORDERLESS)
		_syncing = true
		_fullscreen.button_pressed = false
		_syncing = false
	elif not _fullscreen.button_pressed:
		GameSettings.set_window_mode(GameSettings.WINDOW_WINDOWED)


func _on_adaptive_toggled(enabled: bool) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "fullscreen_adaptive", enabled)
	_refresh_adaptive_label()


func _on_vsync_toggled(enabled: bool) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "vsync", enabled)


func _on_shadows_toggled(enabled: bool) -> void:
	if _syncing:
		return
	GameSettings.set_value("video", "shadows", enabled)


func _on_abs_toggled(enabled: bool) -> void:
	if _syncing:
		return
	GameSettings.set_value("race", "abs", enabled)


func _on_tc_toggled(enabled: bool) -> void:
	if _syncing:
		return
	GameSettings.set_value("race", "tc", enabled)


func _on_camera_selected(index: int) -> void:
	if _syncing:
		return
	GameSettings.set_value("race", "camera", clampi(index, 0, 2))


func _on_language_selected(index: int) -> void:
	if _syncing:
		return
	I18n.set_language(String(_language_option.get_item_metadata(index)))


func _on_hud_selected(index: int) -> void:
	if _syncing:
		return
	var id := String(_hud_option.get_item_metadata(index))
	if id.is_empty():
		GameSettings.set_value("ui", "hud_style", "")
		GameSettings.save()
		return
	HudManager.set_style(id)


func _on_reset_pressed() -> void:
	GameSettings.restore_defaults()
	GameInput.reset_all_bindings()
	_load_values()
	_build_input_tab()


func _close() -> void:
	# 拖动滑杆时只改了内存，关闭时统一落盘。
	_cancel_rebind(false)
	GameSettings.save()
	closed.emit()
	queue_free()


# ---------------------------------------------------------------- 输入页

func _build_input_tab() -> void:
	for child in _input_box.get_children():
		child.free()
	_rebind_buttons.clear()
	_gyro_rows.clear()
	_gyro_preview = null
	_gyro_preview_label = null
	_gyro_sensitivity_hint_label = null
	_game_input_section()
	_gyro_section()
	_bindings_section()


func _game_input_section() -> void:
	_input_box.add_child(_section_title("输入设备"))
	_device_status = _text_label(GameInput.device_label(), 17, Color(0.78, 0.86, 0.96))
	_input_box.add_child(_device_status)

	var vibration := CheckBox.new()
	vibration.text = "手柄震动 / 触屏振动"
	vibration.button_pressed = bool(GameSettings.get_value("input", "vibration", true))
	vibration.add_theme_font_size_override("font_size", 19)
	vibration.toggled.connect(func(enabled: bool) -> void:
		GameSettings.set_value("input", "vibration", enabled))
	_input_box.add_child(vibration)

	if GameInput.is_touch_device():
		var touch := CheckBox.new()
		touch.text = "显示屏幕转向滑杆（触屏）"
		touch.button_pressed = bool(GameSettings.get_value("input", "touch_steering", true))
		touch.add_theme_font_size_override("font_size", 19)
		touch.toggled.connect(func(enabled: bool) -> void:
			GameSettings.set_value("input", "touch_steering", enabled))
		_input_box.add_child(touch)

		# 踏板布局：双按钮（左右下角）/ 半屏（左右半区）。
		# 与 `touch_steering` 同级、同样只在触屏设备上出现。
		_input_box.add_child(_text_label("踏板布局", 18, Color(0.85, 0.90, 0.98)))
		var pedals := OptionButton.new()
		pedals.add_item(I18n.t("双按钮（左右下角）"), 0)
		pedals.add_item(I18n.t("半屏（左右半区）"), 1)
		pedals.selected = 1 if String(GameSettings.get_value("input", "touch_pedals",
				"buttons")) == "screens" else 0
		pedals.add_theme_font_size_override("font_size", 19)
		pedals.item_selected.connect(func(index: int) -> void:
			GameSettings.set_value("input", "touch_pedals",
					"screens" if index == 1 else "buttons"))
		_input_box.add_child(pedals)


func _gyro_section() -> void:
	_input_box.add_child(_section_title("陀螺仪 / 体感"))
	_gyro_check = CheckBox.new()
	_gyro_check.text = "启用倾斜转向与体感视角"
	_gyro_check.button_pressed = GameInput.gyro_enabled
	_gyro_check.disabled = not GameInput.gyro_available
	_gyro_check.add_theme_font_size_override("font_size", 19)
	_gyro_check.toggled.connect(_on_gyro_toggled)
	_input_box.add_child(_gyro_check)

	_gyro_hint = _text_label(_gyro_hint_text(), 16, Color(0.62, 0.70, 0.82))
	_input_box.add_child(_gyro_hint)

	# 四选一模式（Phase 14）：互斥与叠加都是枚举取值，不再用两个 bool 自由组合。
	# 顺序与 `GameInput.GYRO_MODES` 一致，选中项即模式下标。
	_input_box.add_child(_text_label("体感模式", 18, Color(0.85, 0.90, 0.98)))
	_gyro_mode_option = OptionButton.new()
	for text in ["关", "转向（不转视角）", "视角（不转方向）", "叠加（转向 + 视角）"]:
		_gyro_mode_option.add_item(I18n.t(String(text)))
	_gyro_mode_option.selected = GameInput.GYRO_MODES.find(GameInput.gyro_mode_value())
	_gyro_mode_option.add_theme_font_size_override("font_size", 18)
	_gyro_mode_option.item_selected.connect(func(index: int) -> void:
		if index >= 0 and index < GameInput.GYRO_MODES.size():
			GameInput.set_gyro_mode(GameInput.GYRO_MODES[index])
			_set_gyro_controls_enabled())
	_input_box.add_child(_gyro_mode_option)
	_input_box.add_child(_text_label(
			"体感自由视角（视角/叠加）与转向联动视角互斥：开启一个会自动关闭另一个。",
			15, Color(0.60, 0.68, 0.80)))

	# 四项手感参数：响应速度 / 灵敏度 / 死区 / 饱和度；关掉总开关时置灰，
	# 但值仍然保存，换一台带传感器的手机或接上体感手柄就照旧生效。
	_gyro_row("gyro_steer_speed", "响应速度", _gyro_speed_hint(),
			30.0, 300.0, 5.0, GameInput.gyro_steer_speed() * 100.0,
			func(value: float) -> void: GameInput.set_gyro_steer_speed(value / 100.0))
	_gyro_sensitivity_hint_label = _gyro_row("gyro_steer_sensitivity", "倾斜灵敏度",
			_gyro_sensitivity_hint(), 20.0, 300.0, 5.0,
			GameInput.gyro_steer_sensitivity() * 100.0,
			func(value: float) -> void:
				GameInput.set_gyro_steer_sensitivity(value / 100.0)
				_refresh_gyro_sensitivity_hint())
	_gyro_row("gyro_steer_deadzone", "死区", _gyro_deadzone_hint(),
			0.0, 40.0, 1.0, GameInput.gyro_steer_deadzone() * 100.0,
			func(value: float) -> void: GameInput.set_gyro_steer_deadzone(value / 100.0))
	_gyro_row("gyro_steer_saturation", "上限", _gyro_saturation_hint(),
			30.0, 100.0, 5.0, GameInput.gyro_steer_saturation() * 100.0,
			func(value: float) -> void: GameInput.set_gyro_steer_saturation(value / 100.0))
	_gyro_row("gyro_sensitivity", "视角灵敏度", "体感转头看侧后方（自由视角）的快慢。",
			20.0, 300.0, 5.0, GameInput.gyro_sensitivity() * 100.0,
			func(value: float) -> void: GameInput.set_gyro_sensitivity(value / 100.0))
	# 转向联动视角（看弯心）：只作用于座舱视角——车后视角的机位绕车画圆、镜头
	# 不自转，再偏航就成了"打方向镜头跟着甩"。与传感器无关，触屏/手柄转向也生效。
	_gyro_row("steer_view_strength", "转向联动视角",
			"仅座舱视角：满舵时视线平滑偏向弯心（0=关）。开启后座舱由自动看弯接管，与体感自由视角互斥。",
			0.0, 100.0, 5.0,
			float(GameSettings.get_value("input", "steer_view_strength", 0.5)) * 100.0,
			func(value: float) -> void:
				GameSettings.set_value("input", "steer_view_strength", value / 100.0))

	var invert := CheckBox.new()
	invert.text = "反转倾斜转向"
	invert.button_pressed = GameInput.gyro_inverted()
	invert.add_theme_font_size_override("font_size", 19)
	invert.toggled.connect(func(enabled: bool) -> void:
		GameInput.set_gyro_invert(enabled))
	_input_box.add_child(invert)

	# 实时输出：一边倾斜手机一边看指针，比“试开一圈再回来改”快得多。
	_input_box.add_child(_text_label("实时舵量", 18, Color(0.85, 0.90, 0.98)))
	_gyro_preview = HSlider.new()
	_gyro_preview.min_value = -1.0
	_gyro_preview.max_value = 1.0
	_gyro_preview.step = 0.01
	_gyro_preview.value = 0.0
	_gyro_preview.editable = false
	_gyro_preview.focus_mode = Control.FOCUS_NONE
	_gyro_preview.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_gyro_preview.custom_minimum_size = Vector2(0, 32)
	_input_box.add_child(_gyro_preview)
	_gyro_preview_label = _text_label(_gyro_preview_text(), 16, Color(0.72, 0.80, 0.92))
	_input_box.add_child(_gyro_preview_label)

	var buttons := HBoxContainer.new()
	buttons.add_theme_constant_override("separation", 10)
	var calibrate := Button.new()
	calibrate.text = "校准陀螺仪（自然握持后点一下）"
	calibrate.custom_minimum_size = Vector2(0, 40)
	calibrate.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	calibrate.add_theme_font_size_override("font_size", 18)
	calibrate.disabled = not GameInput.gyro_available
	calibrate.pressed.connect(func() -> void:
		if GameInput.calibrate_gyro():
			_rebind_status.text = I18n.t("陀螺仪已校准：当前姿态作为中位。")
		else:
			_rebind_status.text = I18n.t("暂时读不到重力数据，请保持握持再点一次。"))
	buttons.add_child(calibrate)

	var reset_params := Button.new()
	reset_params.text = "恢复默认"
	reset_params.custom_minimum_size = Vector2(0, 40)
	reset_params.add_theme_font_size_override("font_size", 18)
	reset_params.pressed.connect(func() -> void:
		GameInput.reset_gyro_steer_params()
		_sync_gyro_rows()
		_rebind_status.text = I18n.t("倾斜转向参数已恢复默认。"))
	buttons.add_child(reset_params)
	_input_box.add_child(buttons)
	_set_gyro_controls_enabled()


## 一行“标题 + 滑杆 + 百分比”；值标签与滑杆记进 `_gyro_rows`，恢复默认后统一同步。
## 返回提示文案的 Label，便于随参数实时改写（如“倾斜 30° 打满舵”）。
func _gyro_row(key: String, title: String, hint: String, min_value: float, max_value: float,
		step: float, value: float, on_changed: Callable) -> Label:
	_input_box.add_child(_text_label(title, 18, Color(0.85, 0.90, 0.98)))
	var row := HBoxContainer.new()
	row.add_theme_constant_override("separation", 12)
	var slider := HSlider.new()
	slider.min_value = min_value
	slider.max_value = max_value
	slider.step = step
	slider.value = clampf(value, min_value, max_value)
	slider.custom_minimum_size = Vector2(0, 32)
	slider.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	var value_label := _text_label("%d%%" % int(slider.value), 18, Color(0.85, 0.90, 0.98))
	value_label.custom_minimum_size = Vector2(72, 0)
	value_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_RIGHT
	slider.value_changed.connect(func(changed: float) -> void:
		value_label.text = "%d%%" % int(changed)
		on_changed.call(changed))
	row.add_child(slider)
	row.add_child(value_label)
	_input_box.add_child(row)
	var hint_label := _text_label(hint, 15, Color(0.60, 0.68, 0.80))
	_input_box.add_child(hint_label)
	_gyro_rows[key] = {"slider": slider, "label": value_label}
	return hint_label


func _sync_gyro_rows() -> void:
	var values := {
		"gyro_steer_speed": GameInput.gyro_steer_speed() * 100.0,
		"gyro_steer_sensitivity": GameInput.gyro_steer_sensitivity() * 100.0,
		"gyro_steer_deadzone": GameInput.gyro_steer_deadzone() * 100.0,
		"gyro_steer_saturation": GameInput.gyro_steer_saturation() * 100.0,
		"gyro_sensitivity": GameInput.gyro_sensitivity() * 100.0,
		"steer_view_strength": float(GameSettings.get_value(
				"input", "steer_view_strength", 0.5)) * 100.0,
	}
	for key: String in _gyro_rows:
		var row: Dictionary = _gyro_rows[key]
		var slider: HSlider = row["slider"]
		if not is_instance_valid(slider):
			continue
		var value := float(values.get(key, slider.value))
		slider.set_value_no_signal(value)
		(row["label"] as Label).text = "%d%%" % int(value)
	if _gyro_hint != null and is_instance_valid(_gyro_hint):
		_gyro_hint.text = _gyro_hint_text()
	_refresh_gyro_sensitivity_hint()


func _refresh_gyro_sensitivity_hint() -> void:
	if _gyro_sensitivity_hint_label != null and is_instance_valid(_gyro_sensitivity_hint_label):
		_gyro_sensitivity_hint_label.text = _gyro_sensitivity_hint()


## 总开关关掉、或设备没有传感器时，模式选择与滑杆都置灰（数值仍可见）。
func _set_gyro_controls_enabled() -> void:
	var master: bool = GameInput.gyro_available and GameInput.gyro_enabled
	if _gyro_mode_option != null and is_instance_valid(_gyro_mode_option):
		_gyro_mode_option.disabled = not master
	# 手感参数属于转向，转向关掉就不必再调；视角灵敏度跟随体感视角开关。
	var steer_on: bool = master and GameInput.gyro_steer_enabled
	var look_on: bool = master and GameInput.gyro_look_enabled
	for key: String in _gyro_rows:
		var row: Dictionary = _gyro_rows[key]
		var slider: HSlider = row["slider"]
		if not is_instance_valid(slider):
			continue
		if key == "steer_view_strength":
			# 转向联动视角跟传感器无关（键鼠/触屏转向也生效），不能被陀螺仪门控置灰。
			slider.editable = true
		elif key == "gyro_sensitivity":
			slider.editable = look_on
		else:
			slider.editable = steer_on


func _gyro_preview_text() -> String:
	return I18n.t("倾角 %d° · 舵量 %d%%", [
			int(round(GameInput.tilt_angle_deg)), int(round(GameInput.tilt * 100.0))])


func _process(_delta: float) -> void:
	if _gyro_preview == null or not is_instance_valid(_gyro_preview):
		return
	_gyro_preview.set_value_no_signal(clampf(GameInput.tilt, -1.0, 1.0))
	if _gyro_preview_label != null and is_instance_valid(_gyro_preview_label):
		_gyro_preview_label.text = _gyro_preview_text()


func _gyro_speed_hint() -> String:
	# 译者/文案注意：默认字体在 macOS 上缺「稳」「饱」的字形（会显示成方框），
	# 界面文案里避开这两个字；参数名因此用「上限」而不是「饱和度」。
	return "舵量跟进的快慢：越大越跟手，越小越柔和。"


func _gyro_sensitivity_hint() -> String:
	return I18n.t("倾斜 %d° 打满舵（默认 30°）：数值越大越灵敏。",
			[int(round(GameInput.gyro_steer_full_lock_deg()))])


func _gyro_deadzone_hint() -> String:
	return "中位附近的无效区，防止手抖误转向；按满舵行程的比例计算。"


func _gyro_saturation_hint() -> String:
	return "倾斜到底时最多打出多少舵：调低后打不满舵，转向更柔和。"


func _bindings_section() -> void:
	_input_box.add_child(_section_title("按键绑定"))
	_input_box.add_child(_text_label(
		"点右侧按钮后按下新键/手柄按钮。键鼠与手柄各保留一个绑定。",
		16, Color(0.62, 0.70, 0.82)))
	_rebind_status = _text_label(I18n.t("尚未重绑。"), 16, Color(0.72, 0.80, 0.92))
	_input_box.add_child(_rebind_status)

	for action in GameInput.actions_in_order():
		var row := HBoxContainer.new()
		row.add_theme_constant_override("separation", 10)
		var label := _text_label(GameInput.action_label(action), 18, Color(0.86, 0.91, 0.98))
		label.custom_minimum_size = Vector2(170, 0)
		row.add_child(label)
		var bind_button := Button.new()
		bind_button.text = GameInput.binding_text(action)
		bind_button.custom_minimum_size = Vector2(0, 38)
		bind_button.size_flags_horizontal = Control.SIZE_EXPAND_FILL
		bind_button.alignment = HORIZONTAL_ALIGNMENT_LEFT
		bind_button.add_theme_font_size_override("font_size", 17)
		bind_button.pressed.connect(func() -> void: _begin_rebind(action))
		row.add_child(bind_button)
		_rebind_buttons[action] = bind_button
		var reset := Button.new()
		reset.text = "重置"
		reset.custom_minimum_size = Vector2(64, 38)
		reset.add_theme_font_size_override("font_size", 16)
		reset.pressed.connect(func() -> void:
			GameInput.reset_action(action)
			_refresh_binding_buttons()
			_rebind_status.text = I18n.t("已重置：%s", [GameInput.action_label(action)]))
		row.add_child(reset)
		_input_box.add_child(row)

	var reset_all := Button.new()
	reset_all.text = "全部恢复默认键位"
	reset_all.custom_minimum_size = Vector2(0, 42)
	reset_all.add_theme_font_size_override("font_size", 18)
	reset_all.pressed.connect(func() -> void:
		GameInput.reset_all_bindings()
		_refresh_binding_buttons()
		_rebind_status.text = I18n.t("已恢复默认键位。"))
	_input_box.add_child(reset_all)


func _begin_rebind(action: String) -> void:
	_rebind_action = action
	_rebind_started_ms = Time.get_ticks_msec()
	GameInput.set_capture_input(true)
	_rebind_status.text = I18n.t("请按下新键/手柄按钮…（Esc 取消）")
	var button: Button = _rebind_buttons.get(action, null)
	if button != null:
		button.text = I18n.t("请按下新键…")


func _finish_rebind() -> void:
	_rebind_action = ""
	GameInput.set_capture_input(false)
	_refresh_binding_buttons()


func _cancel_rebind(update_status: bool = true) -> void:
	if _rebind_action.is_empty():
		return
	_rebind_action = ""
	GameInput.set_capture_input(false)
	_refresh_binding_buttons()
	if update_status and _rebind_status != null:
		_rebind_status.text = I18n.t("已取消重绑。")


func _refresh_binding_buttons() -> void:
	for action in _rebind_buttons:
		var button: Button = _rebind_buttons[action]
		if is_instance_valid(button):
			button.text = GameInput.binding_text(action)


func _on_gyro_toggled(enabled: bool) -> void:
	GameInput.set_gyro_enabled(enabled)
	if _gyro_hint != null:
		_gyro_hint.text = _gyro_hint_text()
	_set_gyro_controls_enabled()


func _gyro_hint_text() -> String:
	if not GameInput.gyro_available:
		# 移动端“不可用”多半是构建时漏了项目设置（Godot 4.4 起传感器默认关闭），
		# 给一句能直接指向代码的提示，别让人以为是手机没陀螺仪。
		if OS.has_feature("mobile"):
			return "读不到重力/陀螺仪数据：这台设备可能没有传感器，或本次构建未启用（project.godot 的 input_devices/sensors）。"
		return "当前设备没有可用的陀螺仪/体感传感器；桌面默认无。接入手柄的体感传感器会自动识别。"
	if GameInput.gyro_enabled:
		return "已启用：横屏握持时左右倾斜设备即可转向，手感在下方四项里调；转头看侧后方由「视角灵敏度」控制。调好后点校准把它设为中位。"
	return "传感器可用，但当前关闭。"


func _on_device_changed(_device: String) -> void:
	if _device_status != null and is_instance_valid(_device_status):
		_device_status.text = GameInput.device_label()
	if _gyro_check != null and is_instance_valid(_gyro_check):
		_gyro_check.disabled = not GameInput.gyro_available
	if _gyro_hint != null and is_instance_valid(_gyro_hint):
		_gyro_hint.text = _gyro_hint_text()
	_set_gyro_controls_enabled()


func _on_external_setting_changed(section: String, key: String, value: Variant) -> void:
	if section == "input":
		# 视角互斥：改体感模式会把转向联动视角归零，调高转向联动又会把含 look 的
		# 模式降成只转向；这里把另一个控件同步过去，不能只靠信号改内存值。
		if key == "gyro_mode" or key == "steer_view_strength":
			_sync_gyro_rows()
			if _gyro_mode_option != null and is_instance_valid(_gyro_mode_option):
				_gyro_mode_option.select(GameInput.GYRO_MODES.find(GameInput.gyro_mode_value()))
			_set_gyro_controls_enabled()
		return
	if section != "video":
		return
	if key == "window_mode":
		_syncing = true
		var mode := int(value)
		_fullscreen.button_pressed = mode == GameSettings.WINDOW_FULLSCREEN
		_borderless.button_pressed = mode == GameSettings.WINDOW_BORDERLESS
		_syncing = false
		_refresh_adaptive_label()
	elif key == "fullscreen_adaptive":
		_syncing = true
		_adaptive_check.button_pressed = bool(value)
		_syncing = false
		_refresh_adaptive_label()
	elif key == "render_scale":
		_refresh_adaptive_label()
	elif key == "brightness" or key == "contrast" or key == "saturation":
		_syncing = true
		_brightness.value = roundf(float(GameSettings.get_value("video", "brightness", 1.0)) * 100.0)
		_contrast.value = roundf(float(GameSettings.get_value("video", "contrast", 1.0)) * 100.0)
		_saturation.value = roundf(float(GameSettings.get_value("video", "saturation", 1.0)) * 100.0)
		_syncing = false
		_refresh_labels()
	elif key == "upscaler":
		_syncing = true
		_fill_upscaler_option()
		_syncing = false
		_refresh_adaptive_label()
		_refresh_display_hint()
	elif key == "vrs":
		_syncing = true
		_fill_vrs_option()
		_syncing = false
		_refresh_display_hint()
	elif key == "dynamic_target_fps":
		_syncing = true
		_fill_target_fps_option()
		_syncing = false
		_refresh_adaptive_label()


func _section_title(text: String) -> Label:
	return _text_label(text, 20, Color(0.98, 0.72, 0.35))


func _text_label(text: String, size: int, color: Color) -> Label:
	var label := Label.new()
	label.text = text
	label.add_theme_font_size_override("font_size", size)
	label.add_theme_color_override("font_color", color)
	label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	return label
