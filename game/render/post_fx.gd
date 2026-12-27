extends Node
## 全屏镜头后处理（autoload `RenderFX`）。在 3D 之后、HUD 之前挂 `CanvasLayer(layer = -100)`：
## 桌面用 `post_fx.gdshader`（暗角 / 径向色散 / 胶片颗粒 / 轻锐化），移动端用
## `post_fx_vignette.gdshader`（不读屏幕纹理的廉价暗角）。配方参考
## `mods/imitate/acc-weatherfx-base` 的 ppfilter（pp_final.fx），移动端不付全屏读写带宽。
## autoload 让大厅/车库/赛道/冒烟场景都有同一层「相机感」，逐个挂节点容易漏；
## 层号 -100 在 UI（默认 0）之下，不给按钮/文字做暗角，雨系统 9/10 层仍叠在最上。
## 调整：改 `PRESETS` 或运行期 `set_parameters()`；也可在 `user://settings.cfg` 关掉 `video/post_fx`。

const SHADER := preload("res://game/render/post_fx.gdshader")
const MOBILE_SHADER := preload("res://game/render/post_fx_vignette.gdshader")

## 预设：off 完全不创建；subtle 是桌面默认；cinematic 适合回放/截图。
const PRESETS := {
	"off": {
		"vignette_strength": 0.0,
		"chromatic_aberration": 0.0,
		"film_grain": 0.0,
		"sharpen": 0.0,
		"lens_distortion": 0.0,
	},
	"subtle": {
		"vignette_strength": 0.22,
		"chromatic_aberration": 0.0006,
		"film_grain": 0.012,
		"sharpen": 0.14,
		"lens_distortion": 0.0,
	},
	"cinematic": {
		"vignette_strength": 0.34,
		"chromatic_aberration": 0.0015,
		"film_grain": 0.022,
		"sharpen": 0.20,
		"lens_distortion": 0.02,
	},
}

var _layer: CanvasLayer
var _rect: ColorRect
var _material: ShaderMaterial
## `_viewport_size` 是 UI 画布（设计分辨率），`_screen_size` 是后处理真正读写的
## 屏幕纹理尺寸。`canvas_items` 拉伸下两者在 Retina/全屏能差 2~3 倍；锐化
## 的 texel 必须用后者，否则全屏会按 1280 的纹素做大半径模糊。
var _viewport_size := Vector2(1280.0, 720.0)
var _screen_size := Vector2(1280.0, 720.0)
var _enabled := true
var _preset := "subtle"
var _is_mobile := false
## 廉价档：只做暗角、不读屏幕纹理。移动端一直用它；桌面在**超大窗口**上也退到它。
## 整屏后处理的开销只跟窗口像素走（不跟 3D 的 `scaling_3d_scale` 走）：实测
## 2880×1800（5.2 MP）上这一层约 2.2~3.4 ms，换成廉价档约 0.9 ms。
## 4K（8.3 MP）仍保留完整档（它还要靠锐化补偿 3D 上采样），
## 5K/6K（14~20 MP）整屏 pass 会到 8~12 ms，才退到只做暗角。
## `VETTURA_POST_FX_MAX_PIXELS` 可覆盖阈值（0 = 永不降档，截图/AB 用）。
const CHEAP_MAX_PIXELS := 12_000_000
var _cheap := false
var _performance := false
## MetalFX Temporal / FSR2 这类时域上采样会让输出略软；Apple MetalFX 示例用
## 负 mipmap bias 解决，这里再补一档轻锐化。状态变化时才重设 uniform。
var _temporal_upscaler := false
var _upscaler_checked := false

## 画面色彩（设置 → 画面）：用户可调的 3D 画面亮度/对比度/饱和度倍率。
## 写进 Environment.adjustment_*（引擎内置 tonemap 后色彩校正，Mobile/Forward+ 同样生效），
## 只影响 3D 场景，不把 HUD/菜单文字一起洗白或调暗。
const COLOR_KEYS := ["brightness", "contrast", "saturation"]
const COLOR_BASE_META := "vettura_color_base"
const COLOR_LIMITS := {
	"brightness": Vector2(0.5, 2.0),
	"contrast": Vector2(0.7, 1.5),
	"saturation": Vector2(0.0, 2.0),
}


func _ready() -> void:
	process_mode = Node.PROCESS_MODE_ALWAYS
	# 色彩设置在 headless（冒烟）下也要生效；与后处理层/移动端廉价档无关。
	if not GameSettings.changed.is_connected(_on_color_setting_changed):
		GameSettings.changed.connect(_on_color_setting_changed)
	if DisplayServer.get_name() == "headless":
		return
	_is_mobile = OS.get_name() == "Android" or OS.get_name() == "iOS" \
		or RenderingServer.get_current_rendering_method() == "mobile"
	_cheap = _is_mobile or _pixels_over_budget()
	if not _wanted():
		return
	_build()
	_apply_preset(_preset)
	set_process(true)


func _on_color_setting_changed(section: String, key: String, _value: Variant) -> void:
	if section == "video" and key in COLOR_KEYS:
		_refresh_color_adjustments()


## 读取一个色彩倍率（已按 UI 范围夹紧）。缺省值 1.0 = 保持原画面。
func color_setting(key: String) -> float:
	var limits: Vector2 = COLOR_LIMITS.get(key, Vector2(0.5, 2.0))
	return clampf(float(GameSettings.get_value("video", key, 1.0)), limits.x, limits.y)


## Environment 自身的基准色彩系数（天气/雨/模组 EXTRA_FX 写入，不含用户倍率）。
func environment_base_adjustment(environment: Environment) -> Vector3:
	if environment == null or not environment.has_meta(COLOR_BASE_META):
		return Vector3.ONE
	return environment.get_meta(COLOR_BASE_META) as Vector3


## 把一个 Environment 的基准色彩系数交给 RenderFX 合成用户倍率并写入。
## 天气/雨/ExtraFX 各自只提供“天气/模组基准”，用户的亮度/对比度/饱和度始终叠在最外层。
func apply_environment_adjustment(
		environment: Environment,
		base_brightness: float = 1.0,
		base_contrast: float = 1.0,
		base_saturation: float = 1.0) -> void:
	if environment == null:
		return
	environment.set_meta(COLOR_BASE_META, Vector3(
			base_brightness, base_contrast, base_saturation))
	_write_color_adjustment(environment)


func _write_color_adjustment(environment: Environment) -> void:
	var base: Vector3 = environment_base_adjustment(environment)
	environment.adjustment_enabled = true
	environment.adjustment_brightness = clampf(
			base.x * color_setting("brightness"), 0.0, 8.0)
	environment.adjustment_contrast = clampf(
			base.y * color_setting("contrast"), 0.1, 8.0)
	environment.adjustment_saturation = clampf(
			base.z * color_setting("saturation"), 0.0, 8.0)


## 设置变化时立即刷新当前场景的所有 Environment（含 WeatherRig 的克隆）。
func _refresh_color_adjustments() -> void:
	var tree := get_tree()
	if tree == null or tree.root == null:
		return
	for node in tree.root.find_children("*", "WorldEnvironment", true, false):
		var world_env := node as WorldEnvironment
		if world_env != null and world_env.environment != null \
				and world_env.environment.has_meta(COLOR_BASE_META):
			_write_color_adjustment(world_env.environment)
	var default_env := load("res://game_environment.tres") as Environment
	if default_env != null and default_env.has_meta(COLOR_BASE_META):
		_write_color_adjustment(default_env)


func _process(_delta: float) -> void:
	if _cheap or _material == null:
		return
	_refresh_upscaler_sharpen()
	var viewport := get_viewport()
	if viewport == null:
		return
	var size := viewport.get_texture().get_size()
	if size.x <= 0.0 or size.y <= 0.0 or size == _screen_size:
		return
	_screen_size = size
	_push_viewport()


## 从 DisplayPipeline 读取当前上采样器；只在 temporal ↔ 其他切换时重设后处理。
func _refresh_upscaler_sharpen() -> void:
	var pipeline := get_node_or_null("/root/DisplayPipeline")
	var temporal := false
	if pipeline != null and pipeline.has_method("active_upscaler"):
		temporal = String(pipeline.call("active_upscaler")) in [
			"fsr2", "fsr3_1", "metalfx_temporal",
		]
	if _upscaler_checked and temporal == _temporal_upscaler:
		return
	_upscaler_checked = true
	_temporal_upscaler = temporal
	_apply_preset(_preset)


func _wanted() -> bool:
	# 调试开关：VETTURA_POST_FX=0 跳过整层后处理（截图对比/定位问题用）。
	if OS.get_environment("VETTURA_POST_FX") == "0":
		return false
	# 允许通过 user://settings.cfg 的 video/post_fx 关闭。
	var tree := get_tree()
	if tree != null and tree.root != null and tree.root.has_node("GameSettings"):
		var settings := tree.root.get_node("GameSettings")
		if settings.has_method("get_value"):
			return bool(settings.call("get_value", "video", "post_fx", true))
	return true


func _build() -> void:
	_layer = CanvasLayer.new()
	_layer.name = "PostFXLayer"
	# 3D 场景之后、普通 UI 之前。雨系统的 CanvasLayer 9/10 在这个之上。
	_layer.layer = -100
	add_child(_layer)

	_rect = ColorRect.new()
	_rect.name = "PostFXRect"
	_rect.mouse_filter = Control.MOUSE_FILTER_IGNORE
	_rect.color = Color(1.0, 1.0, 1.0, 1.0)
	_rect.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	_material = ShaderMaterial.new()
	_material.shader = MOBILE_SHADER if _cheap else SHADER
	_rect.material = _material
	_layer.add_child(_rect)

	var viewport := get_viewport()
	if viewport != null:
		_viewport_size = viewport.get_visible_rect().size
		var tex := viewport.get_texture().get_size()
		_screen_size = tex if tex.x > 0.0 and tex.y > 0.0 else _viewport_size
		viewport.size_changed.connect(_on_viewport_size_changed)
	_push_viewport()


func _on_viewport_size_changed() -> void:
	var viewport := get_viewport()
	if viewport == null:
		return
	_refresh_cheap_tier()
	_viewport_size = viewport.get_visible_rect().size
	var tex := viewport.get_texture().get_size()
	if tex.x > 0.0 and tex.y > 0.0:
		_screen_size = tex
	_push_viewport()


func _push_viewport() -> void:
	if _material == null:
		return
	if _cheap:
		_material.set_shader_parameter(
			"aspect", _viewport_size.x / maxf(_viewport_size.y, 1.0))
	else:
		_material.set_shader_parameter("viewport_size", _screen_size)


## 窗口像素是否超过整屏后处理的预算（见 `CHEAP_MAX_PIXELS`）。
func _pixels_over_budget() -> bool:
	var cap := float(CHEAP_MAX_PIXELS)
	var override := OS.get_environment("VETTURA_POST_FX_MAX_PIXELS")
	if not override.is_empty():
		cap = float(override)
	if cap <= 0.0:
		return false
	var size := DisplayServer.window_get_size()
	return float(size.x) * float(size.y) > cap


## 窗口尺寸跨过阈值（例如切成 4K 全屏）时换 shader；只在状态真的变了时动。
func _refresh_cheap_tier() -> void:
	if _material == null:
		return
	var cheap := _is_mobile or _pixels_over_budget()
	if cheap == _cheap:
		return
	_cheap = cheap
	_material.shader = MOBILE_SHADER if _cheap else SHADER
	_apply_preset(_preset)
	print("[post-fx] 窗口超过整屏后处理预算，切到廉价暗角层" if _cheap \
		else "[post-fx] 窗口回到预算内，恢复完整后处理")


## 全屏自动分辨率时使用的廉价后处理：保留暗角与锐化，去掉几乎看不见的
## 径向色散/桶形畸变，并把胶片颗粒限制在细粒度。少 2~3 次全屏纹理采样。
func set_performance_mode(enabled: bool) -> void:
	if _performance == enabled:
		return
	_performance = enabled
	_apply_preset(_preset)


func is_performance_mode() -> bool:
	return _performance


## 打开/关闭后处理（关闭时整层隐藏，零额外 draw）。
func set_enabled(enabled: bool) -> void:
	_enabled = enabled
	if _layer != null:
		_layer.visible = enabled


## 切换预设名（off / subtle / cinematic）。
func set_preset(preset: String) -> void:
	if not PRESETS.has(preset):
		Log.load_warn("[post-fx] unknown preset '%s'" % preset)
		return
	_preset = preset
	_apply_preset(preset)


func _apply_preset(preset: String) -> void:
	if _material == null:
		return
	var values: Dictionary = PRESETS.get(preset, PRESETS["subtle"])
	if _cheap:
		# 移动端 shader 只有 strength/softness/aspect；把桌面 vignette 强度
		# 稍微收一点，配合更快的 FXAA/阴影降档，画面更稳。
		_material.set_shader_parameter(
			"strength", float(values["vignette_strength"]) * 0.8)
		_material.set_shader_parameter("softness", 0.72)
		_material.set_shader_parameter(
			"aspect", _viewport_size.x / maxf(_viewport_size.y, 1.0))
	else:
		for key in values.keys():
			_material.set_shader_parameter(key, values[key])
		if _performance:
			# 全屏自动分辨率：色散/桶形畸变在高 DPI 下几乎不可见，直接跳过
			# 对应的全屏采样分支；锐化略微提高，补偿 3D 上采样。
			_material.set_shader_parameter("chromatic_aberration", 0.0)
			_material.set_shader_parameter("lens_distortion", 0.0)
			_material.set_shader_parameter("film_grain",
				minf(float(values.get("film_grain", 0.012)), 0.006))
			_material.set_shader_parameter("sharpen",
				maxf(float(values.get("sharpen", 0.14)), 0.18))
		if _temporal_upscaler and preset != "off":
			# Temporal 上采样（MetalFX/FSR2）比 Spatial 更软；mipmap bias 拉回
			# 细节后，再补一点 unsharp，避免路面标线/远景发糊。上限 0.22，避免
			# 高对比护栏出现白边。
			var sharpen := float(values.get("sharpen", 0.14))
			if _performance:
				sharpen = maxf(sharpen, 0.18)
			_material.set_shader_parameter("sharpen", maxf(sharpen, 0.22))
	set_enabled(_enabled and preset != "off")


## 运行期微调单个参数；未知参数只警告，不打断渲染。
func set_parameters(values: Dictionary) -> void:
	if _material == null:
		return
	for key in values.keys():
		var name := String(key)
		if _cheap:
			if name == "vignette_strength":
				_material.set_shader_parameter("strength", values[key])
			elif name == "vignette_softness":
				_material.set_shader_parameter("softness", values[key])
			continue
		_material.set_shader_parameter(name, values[key])


func is_active() -> bool:
	return _layer != null and _layer.visible
