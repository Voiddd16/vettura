extends Node
## 全局运行期设置：音频 / 画面 / 车库展示。作为 `project.godot` autoload，启动时读 `user://settings.cfg`，
## 场景只经 `get_value()` / `set_value()` 读写；改动立即应用（音量/全屏/缩放）并发 `changed`，
## 由场景更新自己的灯光/相机等局部表现。
## 取舍：音频/显示属引擎全局状态，autoload 只应用一次；阴影需改具体灯光节点，autoload 不遍历场景树，
## 交给监听方；滑杆密集写入时 `set_value()` 只改内存发信号，`save()` 在弹窗关闭时落盘。

signal changed(section: String, key: String, value: Variant)

const CONFIG_PATH := "user://settings.cfg"
const DEFAULT_GARAGE_MOD := "res://mods/ltk_csr_garage"

## 窗口模式：0 = 窗口，1 = 全屏，2 = 无边框全屏。
const WINDOW_WINDOWED := 0
const WINDOW_FULLSCREEN := 1
const WINDOW_BORDERLESS := 2

## 所有设置项的默认值。新增字段只要加在这里，老配置文件自动补默认值。
const DEFAULTS := {
	"audio": {
		"master_volume": 0.8,
		## 车声三档（线性）：引擎 / 胎噪 / 特效。由 `FmodAudio.set_volume()` 铺到 FMOD 总线组（master 由 Godot Master 总线承担）。
		"engine_volume": 1.0,
		"tyres_volume": 1.0,
		"effects_volume": 1.0,
	},
	"video": {
		"window_mode": WINDOW_WINDOWED,
		"window_width": 1280,
		"window_height": 720,
		"fullscreen_adaptive": true,
		"vsync": true,
		"shadows": true,
		## 画面色彩（设置 → 画面）：3D 画面亮度/对比度/饱和度倍率，1.0 = 不改。
		## 只作用于 3D Environment.adjustment_*，不影响 HUD/菜单文字（见 RenderFX）。
		"brightness": 1.0,
		"contrast": 1.0,
		"saturation": 1.0,
		"render_scale": 1.0,
		"post_fx": true,
		## 上采样器：auto/native/fsr1/fsr2/fsr3_1/metalfx_spatial/metalfx_temporal。
		## 具体可用性由 autoload `DisplayPipeline` 探测；不可用时自动回退。
		"upscaler": "auto",
		## 可变着色率：auto/off/texture/xr。auto 在 XR 下用 VRS_XR，
		## 桌面 Forward+/Mobile 用中心清晰的纹理。
		"vrs": "auto",
		## 动态分辨率目标帧率：0=自动（最高 60），-1=跟随显示器刷新率，
		## 其他正数按 FPS 解释。
		"dynamic_target_fps": 0,
		## 网格 LOD 档位：auto/off/low/medium/high（见 `RenderTier`）。
		## auto：移动端生成并启用 LOD，桌面关闭（不付 meshopt 载入时间）。
		"lod": "auto",
	},
	"input": {
		# 桌面没有陀螺仪时这个开关自动失效；移动端/带体感的手柄会生效。
		"gyro_enabled": true,
		# 总开关下的两项：倾斜转向（重力）与体感视角（角速度）。
		"gyro_steer_enabled": true,
		"gyro_look_enabled": true,
		# 视角灵敏度：体感转头的快慢（与倾斜转向的灵敏度分开）。
		"gyro_sensitivity": 1.0,
		"gyro_invert": false,
		# 倾斜转向四项手感参数，含义见 `GameInput.steer_from_lean()`：
		# 响应速度 / 灵敏度 / 死区 / 饱和度。
		"gyro_steer_speed": 1.0,
		"gyro_steer_sensitivity": 1.0,
		"gyro_steer_deadzone": 0.08,
		"gyro_steer_saturation": 1.0,
		## 体感模式：off / steer / look / both。默认「转向」——转向联动视角默认开
		## （steer_view_strength=0.5），两者互斥，不能再默认叠加。
		"gyro_mode": "steer",
		## 转向联动视角强度（0..1，0=关）：满舵时相机偏向弯心，看弯用。
		"steer_view_strength": 0.5,
		"vibration": true,
		"touch_steering": true,
		# 触屏踏板布局：`buttons`（左右下角两个圆按钮）或 `screens`（左右半屏）。
		"touch_pedals": "buttons",
	},
	"garage": {
		"mod_path": DEFAULT_GARAGE_MOD,
		"car_path": "",
		"orbit_speed": 0.18,
		"orbit_radius": 7.0,
		## 每台车记住的涂装：`{车目录: skins/<目录名>}`；没有条目 = 原厂外观。
		"skins": {},
	},
	"ui": {
		## 空字符串 = 跟随系统；也可显式 "zh_CN" / "en"。
		"language": "",
		## HUD 风格 id（见 game/hud/hud_registry.gd）；空 = 跟随构建默认。
		"hud_style": "",
	},
	"mods": {
		## 用户选择的模组根目录（绝对路径）。Android 上是共享存储里的空文件夹
		## （例如 `/storage/emulated/0/vettura`），游戏在其中创建 `mods/`；
		## 空 = 只用 `res://mods` / `user://mods` 这些固定目录。
		## 详见 `game/mod_roots.gd`。
		"root": "",
	},
	"race": {
		## 大厅里选择的赛道与布局；空 = 使用 ModLibrary 自动挑选。
		"track_path": "",
		"track_layout": "",
		## 0=车后追随 1=驾驶位 2=前机盖。
		"camera": 0,
		"abs": true,
		"tc": true,
		## AI 对手数量（0 = 纯自由驾驶；上限见 drive.gd）。
		"opponents": 3,
		## 本地赛会：比赛圈数与赛规 id（`WorldBody.race_rulesets()`）。
		## 没有对手时不起赛会，这两项不生效。
		"laps": 3,
		"ruleset": "gt3",
		## 计时会话（练习/排位）的时长，分钟。0 = 不限时（只按圈数）。
		"minutes": 0,
		## 周末清单 id（`WorldBody.weekend_plans()`）。非空 = 按清单跑整个周末，
		## 圈数/赛规/赛制全部来自清单，上面三项不生效。
		"weekend": "",
		## 赛制：`WorldBody.race_session_kinds()` 的全部取值（19 种），例如
		## practice / qualifying / sprint_qualifying / hyperpole / race / sprint。
		## 判罚按它归并出的口径分流：排位类只删圈时、不罚时，名次表变成圈速榜；
		## 排位类不看 laps（没有「跑完 N 圈」这件事）。
		"session": "race",
		## 赛道天气：dry（晴天）/ drizzle（小雨）/ storm（暴雨）。
		## 进驾驶页时由 `drive.gd` 写进 WorldBody，物理抓地与视觉天气一起生效。
		"weather": "dry",
	},
}

var _values: Dictionary = {}
var _dirty := false
## 窗口模式切换期间忽略 `size_changed`：全屏/无边框会短暂报出屏幕尺寸，
## 不能把它当成用户想要的窗口尺寸存下来。
var _ignore_size_until := 0


func _ready() -> void:
	_values = _default_copy()
	_load()
	_apply_all()
	# 自动加载的 `_ready` 早于主窗口完全就绪；窗口模式延后一帧再设一次，
	# 避免被 project.godot 的默认窗口模式覆盖。
	call_deferred("_apply_window_mode", int(get_value("video", "window_mode", WINDOW_WINDOWED)))
	var root := get_tree().root
	if root != null and not root.size_changed.is_connected(_on_window_size_changed):
		root.size_changed.connect(_on_window_size_changed)


func _exit_tree() -> void:
	save()


## 读一个设置项。缺失时依次回落到默认值、调用方给的 `fallback`。
func get_value(section: String, key: String, fallback: Variant = null) -> Variant:
	if _values.has(section) and _values[section].has(key):
		return _values[section][key]
	if DEFAULTS.has(section) and DEFAULTS[section].has(key):
		return DEFAULTS[section][key]
	return fallback


## 写一个设置项：值不变时静默返回，变了就应用、发信号并标记待落盘。
func set_value(section: String, key: String, value: Variant) -> void:
	if not _values.has(section):
		_values[section] = {}
	if _values[section].has(key) and _values[section][key] == value:
		return
	_values[section][key] = value
	_apply_global(section, key, value)
	_dirty = true
	changed.emit(section, key, value)
	_enforce_look_exclusivity(section, key, value)


## 「手动/体感自由视角」与「转向联动视角（自动看弯心）」互斥：不允许同时开启。
## 座舱内转向联动视角开启时接管相机（`drive.gd` 也会屏蔽手动视角输入）；
## 配置层同样保证只有一个生效：
## - 打开体感自由视角（模式含 look）→ 把转向联动视角强度归零；
## - 调高转向联动视角强度 → 把含 look 的体感模式降为只转向（look→off，both→steer）。
## 这样从设置页、外部脚本或旧配置迁移进入的状态都不会同时开两套视角。
func _enforce_look_exclusivity(section: String, key: String, value: Variant) -> void:
	if section != "input":
		return
	if key == "gyro_mode":
		var mode := String(value)
		if (mode == "look" or mode == "both") \
				and float(get_value("input", "steer_view_strength", 0.0)) > 0.0:
			set_value("input", "steer_view_strength", 0.0)
	elif key == "steer_view_strength":
		if float(value) > 0.0:
			var mode := String(get_value("input", "gyro_mode", "steer"))
			if mode == "look":
				set_value("input", "gyro_mode", "off")
			elif mode == "both":
				set_value("input", "gyro_mode", "steer")


## 某台车上次选的涂装 id（`skins/<目录名>`）；没有记录返回空字符串。
func skin_for_car(car_path: String) -> String:
	if car_path.is_empty():
		return ""
	var map: Variant = get_value("garage", "skins", {})
	if not (map is Dictionary):
		return ""
	return String((map as Dictionary).get(car_path, ""))


## 记录某台车的涂装选择；`skin_id` 为空表示恢复原厂外观。
##
## 按车目录分开记：换车/换涂装后再切回来，还是上次那套外观。
func set_skin_for_car(car_path: String, skin_id: String) -> void:
	if car_path.is_empty():
		return
	var current: Variant = get_value("garage", "skins", {})
	var map: Dictionary = (current as Dictionary).duplicate() if current is Dictionary else {}
	if skin_id.is_empty():
		map.erase(car_path)
	else:
		map[car_path] = skin_id
	set_value("garage", "skins", map)


## 恢复默认值（逐项 set，场景收到完整通知）。`include_content = false` 时保留当前车/车库，
## 只重置画质/音频/镜头——弹窗的「恢复默认」不应清掉车库选择。
func restore_defaults(include_content: bool = false) -> void:
	for section: String in DEFAULTS:
		for key: String in DEFAULTS[section]:
			# 模组根目录是玩家路径（Android 上还是授权入口），恢复默认不能清掉，
			# 否则车模/赛道会突然“消失”。
			if section == "mods" and key == "root":
				continue
			if not include_content:
				if section == "garage" and key in ["mod_path", "car_path"]:
					continue
				if section == "race" and key in ["track_path", "track_layout"]:
					continue
			set_value(section, key, DEFAULTS[section][key])


## 把待写入的值落盘。失败只警告，不阻断游戏。
func save() -> void:
	if not _dirty:
		return
	var config := ConfigFile.new()
	for section: String in _values:
		for key: String in _values[section]:
			config.set_value(section, key, _values[section][key])
	var error := config.save(CONFIG_PATH)
	if error == OK:
		_dirty = false
	else:
		Log.core_warn("[settings] 无法写入 %s（错误码 %d）" % [CONFIG_PATH, error])


func _load() -> void:
	var config := ConfigFile.new()
	if config.load(CONFIG_PATH) != OK:
		return
	for section: String in _values:
		for key: String in _values[section]:
			# `.get_value()` 的默认值保证老配置文件缺字段时仍然完整。
			var value: Variant = config.get_value(section, key, _values[section][key])
			_values[section][key] = value
	# 旧版本只有 `video/fullscreen` 布尔值；没有 window_mode 时迁移过来。
	if config.has_section_key("video", "fullscreen") \
			and not config.has_section_key("video", "window_mode"):
		_values["video"]["window_mode"] = WINDOW_FULLSCREEN \
			if bool(config.get_value("video", "fullscreen")) else WINDOW_WINDOWED
	# 体感模式迁移：老配置只有 gyro_steer_enabled / gyro_look_enabled 两个 bool 没有 gyro_mode，
	# 必须在 `_load` 里做——放到调用点时 `get_value()` 已回落到 DEFAULTS 的 "both"，拿不到「未写过」信息。
	# 都假=关、只转=转向、只看=视角、都真=叠加（默认叠加，老用户手感不变）。
	if not config.has_section_key("input", "gyro_mode"):
		var steer_on := bool(_values["input"].get("gyro_steer_enabled", true))
		var look_on := bool(_values["input"].get("gyro_look_enabled", true))
		if steer_on and look_on:
			_values["input"]["gyro_mode"] = "both"
		elif steer_on:
			_values["input"]["gyro_mode"] = "steer"
		elif look_on:
			_values["input"]["gyro_mode"] = "look"
		else:
			_values["input"]["gyro_mode"] = "off"
		_dirty = true
	# 旧配置可能同时存着体感自由视角（look/both）与转向联动视角（默认 0.5）。
	# 这与「两者不允许同时开启」冲突：迁移时保留转向联动视角（用户正在用、
	# 真机反馈的自动看弯心），把体感模式降为只转向/关；玩家想用体感转视角时
	# 在设置里选「视角/叠加」会自动把转向联动视角归零。
	var saved_mode := String(_values["input"].get("gyro_mode", "steer"))
	if (saved_mode == "look" or saved_mode == "both") \
			and float(_values["input"].get("steer_view_strength", 0.0)) > 0.0:
		_values["input"]["gyro_mode"] = "off" if saved_mode == "look" else "steer"
		_dirty = true
	# 修一下被全屏切换写坏/超大的窗口尺寸：窗口不应接近整块屏幕，
	# 否则 canvas_items 会按接近全屏的尺寸渲染，帧率会莫名暴跌。
	var screen := DisplayServer.screen_get_size()
	var width := int(_values["video"].get("window_width", 1280))
	var height := int(_values["video"].get("window_height", 720))
	if width < 640 or height < 360 or width > screen.x * 0.9 or height > screen.y * 0.9:
		_values["video"]["window_width"] = 1280
		_values["video"]["window_height"] = 720
		_dirty = true


func _apply_all() -> void:
	for section: String in _values:
		for key: String in _values[section]:
			_apply_global(section, key, _values[section][key])


func _apply_global(section: String, key: String, value: Variant) -> void:
	match section:
		"audio":
			if key == "master_volume":
				_apply_master_volume(float(value))
		"video":
			match key:
				"window_mode":
					_apply_window_mode(int(value))
				"fullscreen":
					_apply_window_mode(WINDOW_FULLSCREEN if bool(value) else WINDOW_WINDOWED)
				"vsync":
					_apply_vsync(bool(value))
				"render_scale":
					_apply_render_scale(float(value))


func set_window_mode(mode: int) -> void:
	set_value("video", "window_mode", clampi(mode, WINDOW_WINDOWED, WINDOW_BORDERLESS))


func window_mode() -> int:
	return clampi(int(get_value("video", "window_mode", WINDOW_WINDOWED)),
			WINDOW_WINDOWED, WINDOW_BORDERLESS)


func is_fullscreen() -> bool:
	return window_mode() != WINDOW_WINDOWED


## F11 / Alt+Enter / 手柄 Start 的全局切换：窗口 ↔ 全屏。
func toggle_fullscreen() -> void:
	if OS.has_feature("mobile"):
		return
	set_window_mode(WINDOW_WINDOWED if is_fullscreen() else WINDOW_FULLSCREEN)
	save()


func _apply_window_mode(mode: int) -> void:
	if DisplayServer.get_name() == "headless":
		return
	# 移动端由系统/项目设置决定，不能用桌面窗口 API。
	if OS.has_feature("mobile"):
		return
	_ignore_size_until = Time.get_ticks_msec() + 700
	match clampi(mode, WINDOW_WINDOWED, WINDOW_BORDERLESS):
		WINDOW_WINDOWED:
			DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, false)
			DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
			var size := Vector2i(
				maxi(640, int(get_value("video", "window_width", 1280))),
				maxi(360, int(get_value("video", "window_height", 720))))
			var screen := DisplayServer.window_get_current_screen()
			var screen_size := DisplayServer.screen_get_size(screen)
			size.x = mini(size.x, maxi(640, screen_size.x - 40))
			size.y = mini(size.y, maxi(360, screen_size.y - 80))
			DisplayServer.window_set_size(size)
			var position := DisplayServer.screen_get_position(screen) \
				+ (screen_size - size) / 2
			DisplayServer.window_set_position(position)
		WINDOW_FULLSCREEN:
			DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, false)
			# macOS 原生全屏沿用进入前的窗口尺寸：1280×720 的窗口全屏只会放大 720p 画面。
			# 先把窗口铺满屏幕再进全屏，确保渲染目标是屏幕分辨率。
			var screen := DisplayServer.window_get_current_screen()
			DisplayServer.window_set_size(DisplayServer.screen_get_size(screen))
			DisplayServer.window_set_position(DisplayServer.screen_get_position(screen))
			DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_FULLSCREEN)
		WINDOW_BORDERLESS:
			# macOS 原生全屏本就无标题栏，再叠 borderless 会被解释成「最大化 + 0x0 内容区」，直接走原生全屏。
			if OS.get_name() == "macOS":
				DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, false)
				var screen := DisplayServer.window_get_current_screen()
				DisplayServer.window_set_size(DisplayServer.screen_get_size(screen))
				DisplayServer.window_set_position(DisplayServer.screen_get_position(screen))
				DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_FULLSCREEN)
				return
		# 从全屏直接切无边框，同帧「退出全屏 + 去边框」会被 macOS 当成最大化；先回窗口，下帧再进。
			var current := DisplayServer.window_get_mode()
			if current == DisplayServer.WINDOW_MODE_FULLSCREEN \
					or current == DisplayServer.WINDOW_MODE_EXCLUSIVE_FULLSCREEN:
				DisplayServer.window_set_mode(DisplayServer.WINDOW_MODE_WINDOWED)
			call_deferred("_enter_borderless")


func _enter_borderless() -> void:
	if DisplayServer.get_name() == "headless" or OS.has_feature("mobile"):
		return
	_ignore_size_until = Time.get_ticks_msec() + 700
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_BORDERLESS, true)
	var screen := DisplayServer.window_get_current_screen()
	DisplayServer.window_set_position(DisplayServer.screen_get_position(screen))
	DisplayServer.window_set_size(DisplayServer.screen_get_size(screen))


func _on_window_size_changed() -> void:
	if OS.has_feature("mobile") or window_mode() != WINDOW_WINDOWED:
		return
	if Time.get_ticks_msec() < _ignore_size_until:
		return
	var size := DisplayServer.window_get_size()
	if size.x <= 0 or size.y <= 0:
		return
	# 接近整屏的“窗口”通常是全屏/无边框切换的中间态，不存成窗口尺寸。
	var screen := DisplayServer.screen_get_size()
	if size.x > screen.x * 0.9 or size.y > screen.y * 0.9:
		return
	# 直接写值，避免 `resize → set_value → _apply_window_mode → resize` 回环。
	_values["video"]["window_width"] = size.x
	_values["video"]["window_height"] = size.y
	_dirty = true


func _apply_master_volume(value: float) -> void:
	var bus := AudioServer.get_bus_index("Master")
	if bus < 0:
		return
	var volume := clampf(value, 0.0, 1.0)
	AudioServer.set_bus_mute(bus, volume <= 0.001)
	AudioServer.set_bus_volume_db(bus, linear_to_db(maxf(volume, 0.0001)))


func _apply_fullscreen(enabled: bool) -> void:
	_apply_window_mode(WINDOW_FULLSCREEN if enabled else WINDOW_WINDOWED)


func _apply_vsync(enabled: bool) -> void:
	if DisplayServer.get_name() == "headless":
		return
	DisplayServer.window_set_vsync_mode(
			DisplayServer.VSYNC_ENABLED if enabled else DisplayServer.VSYNC_DISABLED)


func _apply_render_scale(value: float) -> void:
	var root := get_tree().root
	if root == null:
		return
	# 只放大不缩小没有意义；下限 50% 保证低端设备仍能看清车辆细节。
	var scale := clampf(value, 0.5, 1.0)
	# 移动端的 3D 分辨率归 DisplayPipeline（像素预算 + 帧率反馈），直接写
	# `root.scaling_3d_scale` 会被下一次采样覆盖；交给它当上限。
	if RenderTier.is_mobile():
		var pipeline := get_node_or_null("/root/DisplayPipeline")
		if pipeline != null and pipeline.has_method("set_scale_cap"):
			pipeline.call("set_scale_cap", scale)
			return
	root.scaling_3d_scale = scale


func _default_copy() -> Dictionary:
	var copy := {}
	for section: String in DEFAULTS:
		copy[section] = DEFAULTS[section].duplicate()
	return copy
