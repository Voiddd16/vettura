extends WorldEnvironment
## 天气渲染状态机。单一 `wetness ∈ [0,1]` 是全场唯一天气标量：
## `WeatherRig.wetness` → 全局 shader 参数 `wetness` → rain_drop / grass_blade / wet_road shader
## → Environment / DirectionalLight3D / glow / fog / ReflectionProbe
## → RainSystem（`rain_amount` / `ground_wetness` 由本节点派生写入）。
## 8 秒渐变（`move_toward(delta / 8.0)`），不瞬切、不叠全屏 ColorRect；dry / drizzle / storm
## 三个 preset 只定义目标 wetness 与插值端点。
## 用法：`set_weather("storm")` / `debug_set_wetness(0.65)` / `sync_from_world($WorldBody)`（WeatherFX 自动接入）。
## 反射亮源：桌面 Forward+ 用 SSR + ReflectionProbe；移动 Mobile 关 SSR、用同一 probe 的烘焙 cubemap。
## 雨天提高发光材质 / Light3D 能量配合 glow，湿路面才有拉长倒影。
## SSAO/SSIL/SSR/体积雾是 Forward+ 专用，Mobile 走 probe 分支。

const BASE_ENV := "res://game_environment.tres"
const WET_ROAD_SHADER := preload("res://game/render/wet_road.gdshader")
const VisualWeatherModel := preload("res://game/render/visual_weather_model.gd")
const MODEL_UPDATE_HZ := 12.0

## dry / storm 端点。中间用 wetness 线性插值。
const DRY := {
	"tonemap_exposure": 1.42,
	"tonemap_agx_white": 12.0,
	"tonemap_agx_contrast": 1.06,
	"ambient_color": Color(0.78, 0.83, 0.90),
	"ambient_energy": 1.90,
	"fog_density": 0.0008,
	"fog_aerial": 0.30,
	"fog_sky": 0.10,
	"glow_threshold": 1.5,
	"glow_intensity": 0.18,
	"glow_bloom": 0.015,
	"contrast": 1.04,
	"saturation": 1.0,
	"sun_energy": 3.2,
	"sun_color": Color(1.0, 0.94, 0.84),
	"shadow_opacity": 1.0,
	"shadow_blur": 1.0,
	"sun_angular": 0.5,
	"shadow_distance": 120.0,
	"sky_top": Color(0.13, 0.32, 0.66),
	"sky_horizon": Color(0.62, 0.76, 0.90),
	"cloud_coverage": 0.30,
	"cloud_opacity": 0.72,
	"sky_exposure": 1.0,
}

const STORM := {
	# 曝光 1.46 + 更高环境光提亮阴影与远景（移动端另乘增益），但 agx_white 收到 8.0、
	# contrast 微降到 0.98 压住高光，避免深色座舱塑料和仪表面板被拉白、白字对比度下降。
	"tonemap_exposure": 1.46,
	"tonemap_agx_white": 8.0,
	"tonemap_agx_contrast": 0.98,
	"ambient_color": Color(0.60, 0.65, 0.72),
	"ambient_energy": 1.80,
	"fog_density": 0.0055,
	"fog_aerial": 0.70,
	"fog_sky": 0.38,
	"glow_threshold": 1.25,
	"glow_intensity": 0.30,
	"glow_bloom": 0.055,
	"contrast": 0.96,
	"saturation": 0.82,
	"sun_energy": 1.90,
	"sun_color": Color(0.52, 0.62, 0.82),
	"shadow_opacity": 0.62,
	"shadow_blur": 3.8,
	"sun_angular": 7.0,
	"shadow_distance": 70.0,
	"sky_top": Color(0.42, 0.46, 0.52),
	"sky_horizon": Color(0.62, 0.65, 0.69),
	"cloud_coverage": 0.96,
	"cloud_opacity": 1.0,
	"sky_exposure": 0.95,
}

@export_group("Bindings")
## 不设时自动找当前场景第一盏 DirectionalLight3D；找不到则创建。
@export var sun: DirectionalLight3D
@export var camera: Camera3D
## 这些不参与 wet shader（避免把看台/墙体当路面）。
@export var wet_surface_keywords: PackedStringArray = PackedStringArray([
	"asphalt", "road", "tarmac", "rda", "surface", "line", "kerb", "apron",
	"pitlane", "concrete", "pavement", "startfinish", "sfline", "finishline",
	"startline", "tiles", "grille",
])

@export_group("Weather")
@export_range(0.0, 1.0, 0.001) var wetness := 0.0
@export_range(0.0, 1.0, 0.001) var target_wetness := 0.0
@export_range(1.0, 30.0, 0.1) var transition_seconds := 8.0
## 手动 set_weather/debug_set_wetness 后不再被 WorldBody 覆盖；调用
## `use_world_weather()` 恢复。
@export var manual_override := false
## 连续时间 × 天气参数模型。关闭只用于极端兼容/对照，默认启用。
@export var visual_weather_enabled := true

@export_group("Reflection")
@export var probe_size := Vector3(240.0, 70.0, 240.0)
@export var probe_refresh_interval := 4.0
@export var contact_shadow_enabled := true

var _forward_plus := false
## 移动端档位（2 级 CSM / 无探针阴影 / 2 级 glow）。判定集中在 RenderTier，
## 这里只缓存一次，避免每帧问 OS。
var _mobile := false
var _sky_material: ShaderMaterial
var _sun_auto: DirectionalLight3D
var _probe: ReflectionProbe
var _probe_refreshing := false
var _probe_timer := 0.0
var _scan_timer := 0.0
var _runtime_timer := 0.0
var _runtime: Dictionary = {}
var _wet_materials: Dictionary = {}
var _emissive: Dictionary = {}
var _lights: Dictionary = {}
var _bulbs: Dictionary = {}
var _wetness_mask: Texture2D
var _neutral_normal: Texture2D
## 每辆车一份车底接触阴影：`instance_id -> MeshInstance3D`。
## 只给一台车做过（旧实现只认 `_runtime["car"]`），而且位置在 2 Hz 的
## `_drive_runtime` 里更新——车跑到 40 m/s 时光影能落后 20 m，看起来就是
## “车飘着、影子在别处”。现在逐帧跟随 + 每辆车一份。
var _car_shadows: Dictionary = {}
var _car_shadows_plane: Dictionary = {}
var _car_shadows_grounded: Dictionary = {}
var _car_shadow_scan := 0.0
var _car_shadow_plane_timer := 0.0
var _car_shadows_logged := -1
const CAR_SHADOW_SCAN_S := 0.5
const CAR_SHADOW_PLANE_S := 0.1
var _cloud_offset := Vector2.ZERO
var _cloud_accum := 0.0
const CLOUD_UPDATE_HZ := 10.0
var _wet_scan_done := false
var _applied_wetness := -1.0
var _last_manual := false
var _weather_model: VisualWeatherModel
var _model_dirty := true
var _model_accum := 0.0
var _model_auto_advancing := false
var _studio_layer: CanvasLayer
var _lightning_flash := 0.0
var _lightning_timer := 1.0
var _lightning_counter := 0
## 场景结构变化时才重新发现 WorldBody/Car/RainSystem；否则每 0.5 s 全树
## `find_children` 在几千节点的赛道上纯属浪费。
var _runtime_dirty := true
## 只有场景新增节点时才重扫 Light3D（新车灯/路灯）；不每帧/每秒遍历。
var _lights_dirty := true


func _ready() -> void:
	_forward_plus = RenderingServer.get_current_rendering_method() == "forward_plus"
	_mobile = RenderTier.is_mobile()
	_prepare_environment()
	_prepare_resources()
	_find_bindings()
	_create_probe()
	call_deferred("_refresh_probe")
	_init_weather_model()
	# start at dry, then let the world weather drive if available.
	wetness = _weather_model.wetness if _weather_model != null else 0.0
	target_wetness = wetness
	# 调试：VETTURA_NO_CAR_SHADOW=1 关掉车底接触阴影，用来做贴地感 A/B。
	if OS.get_environment("VETTURA_NO_CAR_SHADOW") == "1":
		contact_shadow_enabled = false
	# 调试：VETTURA_WETNESS=0.85 直接冻结到指定湿度，方便 A/B 截图。
	var env_wet := OS.get_environment("VETTURA_WETNESS")
	if env_wet.is_valid_float():
		manual_override = true
		wetness = clampf(env_wet.to_float(), 0.0, 1.0)
		target_wetness = wetness
		if _weather_model != null:
			_weather_model.wetness = wetness
	if visual_weather_enabled and _weather_model != null:
		_apply_model(true)
	else:
		_apply_wetness(wetness, true)
	RenderingServer.global_shader_parameter_set("wetness", wetness)
	call_deferred("_install_weather_studio")
	set_process(true)
	print("[weather-rig] method=%s forward_plus=%s probe=%s" % [
		RenderingServer.get_current_rendering_method(), str(_forward_plus),
		str(_probe != null)])
	if get_tree() != null:
		# 不能用 current_scene.child_entered_tree：它只收到直接子节点，
		# 车辆挂在 WorldBody 下时永远触发不到。用全局 node_added/removed
		# 只置脏标记，真正的扫描仍由 0.5s 节流器做。
		get_tree().node_added.connect(_on_scene_child)
		get_tree().node_removed.connect(_on_scene_child)


func _init_weather_model() -> void:
	_weather_model = VisualWeatherModel.new()
	_weather_model.apply_preset("clear_noon", false)
	var want_preset := OS.get_environment("VETTURA_WEATHER_PRESET")
	if not want_preset.is_empty():
		_weather_model.apply_preset(want_preset, false)
	var want_time := OS.get_environment("VETTURA_TIME")
	if want_time.is_valid_float():
		_weather_model.set_time_seconds(want_time.to_float())
	var want_time_scale := OS.get_environment("VETTURA_TIME_SCALE")
	if want_time_scale.is_valid_float():
		_weather_model.time_scale = clampf(want_time_scale.to_float(), 0.0, 3600.0)
	if not _weather_model.changed.is_connected(_on_weather_model_changed):
		_weather_model.changed.connect(_on_weather_model_changed)
	_model_dirty = true


func _install_weather_studio() -> void:
	if DisplayServer.get_name() == "headless":
		return
	if _studio_layer != null and is_instance_valid(_studio_layer):
		return
	if not ResourceLoader.exists("res://game/render/weather_studio.gd"):
		return
	var script := load("res://game/render/weather_studio.gd") as Script
	if script == null:
		return
	var studio := script.new() as CanvasLayer
	if studio == null:
		return
	_studio_layer = studio
	add_child(studio)
	if studio.has_method("setup"):
		studio.call("setup", self, _weather_model)
	if OS.get_environment("VETTURA_WEATHER_STUDIO") == "1":
		studio.visible = true


func weather_model() -> VisualWeatherModel:
	return _weather_model


func _on_weather_model_changed() -> void:
	if _model_auto_advancing:
		return
	_model_dirty = true
	manual_override = true
	if _weather_model == null:
		return
	wetness = _weather_model.wetness
	target_wetness = wetness
	if visual_weather_enabled:
		_apply_model(true)
	else:
		_apply_wetness(wetness, true)
	RenderingServer.global_shader_parameter_set("wetness", wetness)


## 新模型驱动：时间给太阳与天空基准，天气给云/雨/雾/风/温压湿的连续修正。
func _apply_model(force: bool) -> void:
	if environment == null or _weather_model == null:
		return
	var d := _weather_model.derived()
	var w := clampf(float(d["wetness"]), 0.0, 1.0)
	if not force and absf(w - _applied_wetness) < 0.0004 and not _model_dirty:
		return
	_model_dirty = false
	_applied_wetness = w
	environment.tonemap_mode = Environment.TONE_MAPPER_AGX
	var exposure := float(d["exposure"])
	var ambient := float(d["ambient_energy"])
	if _mobile:
		exposure *= MOBILE_EXPOSURE_GAIN
		ambient *= MOBILE_AMBIENT_GAIN
	environment.tonemap_exposure = exposure
	if environment.get("tonemap_agx_white") != null:
		environment.set("tonemap_agx_white", lerpf(12.0, 8.0, clampf(float(d["rain_amount"]) * 0.8 + float(d["night"]) * 0.25, 0.0, 1.0)))
	if environment.get("tonemap_agx_contrast") != null:
		environment.set("tonemap_agx_contrast", lerpf(1.06, 0.97, clampf(float(d["rain_amount"]) * 0.8 + (1.0 - float(d["day"])) * 0.20, 0.0, 1.0)))
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = d["ambient_color"]
	environment.ambient_light_energy = ambient + _lightning_flash * 1.35
	if _forward_plus or w < 0.08:
		environment.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	else:
		environment.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	environment.fog_enabled = true
	environment.fog_density = float(d["fog_density"])
	environment.fog_aerial_perspective = float(d["fog_aerial"])
	environment.fog_sky_affect = float(d["fog_sky_affect"])
	environment.fog_light_color = d["fog_light_color"]
	environment.fog_light_energy = float(d["fog_light_energy"])
	environment.fog_height = 0.0
	environment.fog_height_density = 0.0
	if _forward_plus:
		environment.ssao_enabled = true
		environment.ssil_enabled = true
		environment.ssr_enabled = w > 0.05 and OS.get_environment("VETTURA_NO_SSR") != "1"
		environment.volumetric_fog_enabled = w > 0.10 or float(d["fog_density"]) > 0.0022
		environment.volumetric_fog_density = clampf(float(d["fog_density"]) * 1.15, 0.0, 0.012)
		environment.volumetric_fog_albedo = (d["fog_light_color"] as Color).lerp(Color(0.35, 0.40, 0.48), w * 0.45)
		environment.volumetric_fog_anisotropy = lerpf(0.35, 0.66, clampf(w + float(d["night"]) * 0.15, 0.0, 1.0))
		environment.volumetric_fog_length = lerpf(96.0, 54.0, clampf(w * 0.7 + (1.0 - float(d["visibility_km"]) / 24.0) * 0.3, 0.0, 1.0))
		environment.volumetric_fog_sky_affect = clampf(float(d["fog_sky_affect"]) * 0.75, 0.0, 0.35)
	else:
		environment.ssao_enabled = false
		environment.ssil_enabled = false
		environment.ssr_enabled = false
		environment.volumetric_fog_enabled = false
	environment.glow_enabled = true
	RenderTier.apply_glow_levels(environment, _mobile)
	environment.glow_hdr_threshold = float(d["glow_threshold"])
	environment.glow_intensity = float(d["glow_intensity"]) + _lightning_flash * 0.35
	environment.glow_bloom = float(d["glow_bloom"])
	environment.glow_hdr_scale = lerpf(2.0, 3.0, w)
	environment.glow_hdr_luminance_cap = lerpf(8.0, 14.0, w)
	environment.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN
	RenderFX.apply_environment_adjustment(environment, 1.0, float(d["contrast"]), float(d["saturation"]))
	if _probe != null:
		_probe.intensity = 1.0 if _forward_plus else lerpf(1.0, 0.18, smoothstep(0.10, 0.80, w))
	_apply_sky_model(d)
	_apply_sun_model(d)
	_apply_emissive(clampf(maxf(w, float(d["night"]) * 0.55), 0.0, 1.0))
	if _runtime.has("rain"):
		var rain: RainSystem = _runtime["rain"]
		if rain != null and is_instance_valid(rain):
			var liquid := float(d["rain_amount"]) * (1.0 - float(d["snow_fraction"]) * 0.85)
			rain.rain_amount = clampf(liquid, 0.0, 1.0)
			rain.ground_wetness = w
	RenderingServer.global_shader_parameter_set("wetness", w)


func _apply_sky_model(d: Dictionary) -> void:
	if _sky_material == null:
		return
	_sky_material.set_shader_parameter("sky_top_color", d["sky_top"])
	_sky_material.set_shader_parameter("sky_horizon_color", d["sky_horizon"])
	_sky_material.set_shader_parameter("ground_color", d["ground_color"])
	_sky_material.set_shader_parameter("sun_color", d["sun_color"])
	_sky_material.set_shader_parameter("cloud_coverage", float(d["cloud_coverage"]))
	_sky_material.set_shader_parameter("cloud_opacity", float(d["cloud_opacity"]))
	_sky_material.set_shader_parameter("cloud_sharpness", float(d["cloud_sharpness"]))
	_sky_material.set_shader_parameter("cloud_altitude", float(d["cloud_altitude"]))
	_sky_material.set_shader_parameter("cloud_lit_color", d["cloud_lit_color"])
	_sky_material.set_shader_parameter("cloud_shadow_color", d["cloud_shadow_color"])
	_sky_material.set_shader_parameter("sky_exposure", float(d["sky_exposure"]))
	_sky_material.set_shader_parameter("sun_disc_intensity", float(d["sun_disc_intensity"]))
	_sky_material.set_shader_parameter("sun_glow_intensity", float(d["sun_glow_intensity"]))
	_sky_material.set_shader_parameter("night", float(d["night"]))
	_sky_material.set_shader_parameter("star_intensity", float(d["star_intensity"]))
	_sky_material.set_shader_parameter("moon_intensity", float(d["moon_intensity"]))
	_sky_material.set_shader_parameter("moon_direction", d["moon_direction"])
	_sky_material.set_shader_parameter("horizon_haze", float(d["horizon_haze"]))
	_sky_material.set_shader_parameter("lightning_flash", _lightning_flash)
	_sky_material.set_shader_parameter("cloud_quality", 1.0 if _forward_plus else 0.0)
	_sky_material.set_shader_parameter("cloud_offset", _cloud_offset)


func _apply_sun_model(d: Dictionary) -> void:
	if sun == null or not is_instance_valid(sun):
		_find_bindings()
		if sun == null:
			return
	var light_dir: Vector3 = d["sun_direction"]
	if light_dir.y < 0.07:
		light_dir = d["moon_direction"]
	light_dir.y = maxf(light_dir.y, 0.08)
	light_dir = light_dir.normalized()
	sun.transform.basis = Basis.looking_at(-light_dir, Vector3.UP)
	sun.light_energy = float(d["sun_energy"])
	sun.light_color = d["sun_color"]
	sun.shadow_enabled = OS.get_environment("VETTURA_NO_SUN_SHADOW") != "1"
	sun.shadow_opacity = float(d["shadow_opacity"])
	sun.shadow_blur = float(d["shadow_blur"])
	sun.light_angular_distance = float(d["sun_angular_deg"])
	var w := clampf(float(d["wetness"]), 0.0, 1.0)
	if _mobile:
		RenderTier.apply_sun_shadow(sun, true, w)
	else:
		sun.directional_shadow_max_distance = float(d["shadow_distance"])
	sun.light_volumetric_fog_energy = lerpf(1.6, 0.35, clampf(float(d["fog_density"]) * 150.0, 0.0, 1.0))
	sun.light_specular = clampf(float(d["sun_energy"]) / 3.0, 0.05, 1.0)


func _prepare_environment() -> void:
	if environment == null:
		var base := load(BASE_ENV) as Environment
		if base != null:
			environment = base.duplicate(true) as Environment
		else:
			environment = Environment.new()
	environment = environment.duplicate(true) as Environment
	if environment.sky != null:
		environment.sky = environment.sky.duplicate(true) as Sky
		var mat := environment.sky.sky_material
		if mat is ShaderMaterial:
			_sky_material = (mat as ShaderMaterial).duplicate() as ShaderMaterial
			environment.sky.sky_material = _sky_material
			# 继承共享材质已经漂移到的云相位，切场景时云不跳回 0。
			var inherited: Variant = _sky_material.get_shader_parameter("cloud_offset")
			if inherited is Vector2:
				_cloud_offset = inherited as Vector2
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	# 初始/干燥用 sky；Mobile wet 分支在 _apply_wetness 里切到 probe。
	environment.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	environment.tonemap_mode = Environment.TONE_MAPPER_AGX
	environment.fog_enabled = true
	environment.fog_height = 0.0
	environment.fog_height_density = 0.0
	# 桌面屏幕空间效果；移动端显式关闭，走 ReflectionProbe。
	environment.ssao_enabled = _forward_plus
	environment.ssil_enabled = _forward_plus
	environment.ssr_enabled = _forward_plus and OS.get_environment("VETTURA_NO_SSR") != "1"
	environment.ssr_max_steps = 96
	environment.ssr_fade_in = 0.12
	environment.ssr_fade_out = 2.0
	environment.ssr_depth_tolerance = 0.2
	environment.volumetric_fog_enabled = _forward_plus
	environment.volumetric_fog_density = 0.0
	environment.volumetric_fog_albedo = Color(0.66, 0.72, 0.80)
	environment.volumetric_fog_anisotropy = 0.45
	environment.volumetric_fog_length = 96.0
	environment.volumetric_fog_ambient_inject = 0.15
	environment.volumetric_fog_sky_affect = 0.15
	environment.glow_enabled = true
	RenderTier.apply_glow_levels(environment, _mobile)
	environment.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN
	environment.adjustment_enabled = true


func _prepare_resources() -> void:
	var noise := FastNoiseLite.new()
	noise.seed = 1337
	noise.noise_type = FastNoiseLite.TYPE_SIMPLEX_SMOOTH
	noise.frequency = 0.008
	noise.fractal_type = FastNoiseLite.FRACTAL_FBM
	noise.fractal_octaves = 4
	var mask := NoiseTexture2D.new()
	mask.width = 256
	mask.height = 256
	mask.seamless = true
	mask.generate_mipmaps = true
	mask.noise = noise
	_wetness_mask = mask

	var img := Image.create(1, 1, false, Image.FORMAT_RGBA8)
	img.set_pixel(0, 0, Color(0.5, 0.5, 1.0, 1.0))
	_neutral_normal = ImageTexture.create_from_image(img)


func _find_bindings() -> void:
	if sun == null:
		sun = _find_first_node(get_tree().current_scene, "DirectionalLight3D") as DirectionalLight3D
	if sun == null:
		_sun_auto = DirectionalLight3D.new()
		_sun_auto.name = "WeatherRigSun"
		_sun_auto.rotation_degrees = Vector3(-48.0, -125.0, 0.0)
		_sun_auto.shadow_enabled = true
		_sun_auto.shadow_bias = 0.0001
		_sun_auto.shadow_normal_bias = 0.08
		_sun_auto.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_4_SPLITS
		var parent := get_tree().current_scene if get_tree().current_scene != null else self
		parent.add_child.call_deferred(_sun_auto)
		sun = _sun_auto
	if camera == null:
		camera = _find_camera()


func _find_camera() -> Camera3D:
	var vp := get_viewport()
	if vp != null:
		var cam := vp.get_camera_3d()
		if cam != null:
			return cam
	return _find_first_node(get_tree().current_scene, "Camera3D") as Camera3D


func _find_first_node(root: Node, type_name: String) -> Node:
	if root == null:
		return null
	if root.is_class(type_name):
		return root
	for child in root.get_children():
		var found := _find_first_node(child, type_name)
		if found != null:
			return found
	return null


func _create_probe() -> void:
	_probe = ReflectionProbe.new()
	_probe.name = "WeatherReflectionProbe"
	_probe.size = probe_size
	_probe.origin_offset = Vector3(0.0, 8.0, 0.0)
	_probe.box_projection = true
	_probe.interior = false
	# 探针阴影 = 每刷新一次就重渲 6 个面的阴影图；手机上一张 4096² 方向光
	# 阴影都不能再乘 6。关掉后湿路面的反射仍由 cubemap 提供，只是反射里
	# 看不到车影（本来也只有 2 级 CSM 的阴影，看不出差别）。
	_probe.enable_shadows = not _mobile
	_probe.intensity = 1.0
	_probe.max_distance = RenderTier.MOBILE_PROBE_MAX_DISTANCE if _mobile else 500.0
	_probe.blend_distance = 2.0
	_probe.update_mode = ReflectionProbe.UPDATE_ONCE
	_probe.cull_mask = 0xFFFFFFFF
	add_child(_probe)
	_probe.global_position = _focus_position() + Vector3(0.0, 8.0, 0.0)


func _focus_position() -> Vector3:
	if camera != null and is_instance_valid(camera):
		return camera.global_position
	if _runtime.has("car") and is_instance_valid(_runtime["car"]):
		return (_runtime["car"] as Node3D).global_position
	return Vector3.ZERO


func _refresh_probe() -> void:
	if _probe == null or _probe_refreshing:
		return
	_probe_refreshing = true
	_probe.global_position = _focus_position() + Vector3(0.0, 8.0, 0.0)
	_probe.update_mode = ReflectionProbe.UPDATE_ALWAYS
	await get_tree().process_frame
	await get_tree().process_frame
	if is_instance_valid(_probe):
		_probe.update_mode = ReflectionProbe.UPDATE_ONCE
	_probe_refreshing = false


## 雷暴闪光：频率来自天气参数，但用确定性哈希排期，回放/截图不依赖系统随机。
func _advance_lightning(delta: float) -> void:
	var rate := 0.0
	if _weather_model != null and visual_weather_enabled:
		rate = maxf(_weather_model.lightning_rate_per_min, 0.0)
	_lightning_flash = maxf(0.0, _lightning_flash - delta * 4.8)
	if rate <= 0.001:
		_lightning_timer = maxf(_lightning_timer, 1.0)
		_lightning_flash = 0.0
		return
	_lightning_timer -= delta
	if _lightning_timer <= 0.0:
		_lightning_counter += 1
		var hash := fposmod(sin(float(_lightning_counter) * 12.9898 + 4.1414) * 43758.5453, 1.0)
		_lightning_flash = clampf(0.65 + 0.35 * hash, 0.0, 1.0)
		var interval := 60.0 / maxf(rate, 0.1)
		_lightning_timer = interval * (0.55 + 0.45 * hash)


func _process(delta: float) -> void:
	_process_clouds(delta)
	# 车底阴影必须逐帧跟随：放在 `_drive_runtime`（2 Hz）里会拖影。
	_update_car_shadows(delta)
	if visual_weather_enabled and _weather_model != null:
		_model_auto_advancing = true
		_weather_model.advance(delta)
		_model_auto_advancing = false
		_advance_lightning(delta)
		if _lightning_flash > 0.005:
			_model_dirty = true
		wetness = _weather_model.wetness
		target_wetness = wetness
		_model_accum += delta
		if _model_dirty or _model_accum >= 1.0 / MODEL_UPDATE_HZ:
			_model_accum = 0.0
			_model_dirty = true
			_apply_model(false)
		RenderingServer.global_shader_parameter_set("wetness", wetness)
	else:
		wetness = move_toward(wetness, target_wetness, delta / maxf(transition_seconds, 0.01))
		RenderingServer.global_shader_parameter_set("wetness", wetness)
		if absf(wetness - _applied_wetness) > 0.0005:
			_apply_wetness(wetness, false)
	_runtime_timer -= delta
	if _runtime_timer <= 0.0:
		_runtime_timer = 0.5
		if _runtime_dirty or _runtime.is_empty():
			_runtime_dirty = false
			_discover_runtime()
		_drive_runtime()
	_scan_timer -= delta
	if _scan_timer <= 0.0:
		_scan_timer = 1.0
		_scan_wet_surfaces()
	_probe_timer -= delta
	if _probe_timer <= 0.0:
		_probe_timer = probe_refresh_interval
		if wetness > 0.15 or not _forward_plus:
			_refresh_probe()


## 云的缓慢漂移。10 Hz 写入：噪声纹理位移不到 1 像素，肉眼无差别，但天空
## uniform 不会每帧触发 radiance cubemap 重算。速率和 `render_quality.gd` /
## `weather_visuals.gd` 保持一致（约 5 分钟一个噪声周期）。
func _process_clouds(delta: float) -> void:
	if _sky_material == null:
		return
	var drift := Vector2(0.012, 0.004)
	if _weather_model != null and visual_weather_enabled:
		var rad := deg_to_rad(_weather_model.wind_direction_deg)
		var speed := clampf(_weather_model.wind_speed_mps, 0.0, 30.0)
		drift = Vector2(-sin(rad), -cos(rad)) * (0.0035 + 0.0011 * speed)
		drift += Vector2(0.0025, 0.0008)
	_cloud_offset += drift * delta
	_cloud_offset = _cloud_offset.posmod(1024.0)
	_cloud_accum += delta
	if _cloud_accum < 1.0 / CLOUD_UPDATE_HZ:
		return
	_cloud_accum = 0.0
	_sky_material.set_shader_parameter("cloud_offset", _cloud_offset)


func _on_scene_child(_node: Node) -> void:
	# 场景树每加/删一个节点都会到这里；只置脏，不做任何遍历。
	_runtime_dirty = true
	_lights_dirty = true


func _discover_runtime() -> void:
	_runtime.clear()
	var scene := get_tree().current_scene
	if scene == null:
		return
	_find_bindings()
	for node in scene.find_children("*", "", true, false):
		if node is RainSystem:
			_runtime["rain"] = node
		elif node.get_class() == "VehicleBody":
			if not _runtime.has("car"):
				_runtime["car"] = node
		elif node is WorldBody:
			_runtime["world"] = node
		elif node.name == "GrassFX" or String(node.get_script().resource_path if node.get_script() else "").ends_with("grass_fx.gd"):
			_runtime["grass"] = node
	if _runtime.has("rain"):
		var rain: RainSystem = _runtime["rain"]
		rain.auto_weather = false
		rain.wet_surface_enabled = false
		rain.rain_amount = wetness
		rain.ground_wetness = wetness
		# RainSystem 不再拥有雾/环境；WeatherRig 是唯一 owner。
		rain._environment = null
		var mist := rain.get_node_or_null("RainMist")
		if mist != null:
			(mist as GPUParticles3D).emitting = false
			mist.visible = false
		for child in rain.find_children("*", "BackBufferCopy", true, false):
			var copy := child as BackBufferCopy
			if copy != null:
				copy.copy_mode = BackBufferCopy.COPY_MODE_VIEWPORT
		for child in rain.find_children("*", "ColorRect", true, false):
			var rect := child as ColorRect
			if rect != null and rect.material is ShaderMaterial:
				var refr := rect.material as ShaderMaterial
				if refr.shader != null and String(refr.shader.resource_path).ends_with("rain_refraction.gdshader"):
					refr.set_shader_parameter("quality", 1 if _forward_plus else 0)
					refr.set_shader_parameter("blur_strength", 1.0 if _forward_plus else 0.7)
	if _runtime.has("car"):
		_scan_car_emissive(_runtime["car"] as Node3D)
	if camera == null or not is_instance_valid(camera):
		camera = _find_camera()


func _drive_runtime() -> void:
	if _runtime.has("rain"):
		var rain: RainSystem = _runtime["rain"]
		if is_instance_valid(rain):
			rain.rain_amount = wetness
			rain.ground_wetness = wetness
	if _runtime.has("world") and not manual_override:
		var world = _runtime["world"]
		if is_instance_valid(world) and world.has_method("get_weather"):
			var w: Dictionary = world.get_weather()
			target_wetness = clampf(maxf(float(w.get("wetness", 0.0)), float(w.get("rain", 0.0))), 0.0, 1.0)


## 车底接触阴影：每辆车一份，逐帧贴合地面。
##
## 关键三点（旧实现全踩了）：
## 1. 不能只给主车做——追车镜头里 AI 车一样会“飘”；
## 2. 不能 2 Hz 更新位置——40 m/s 时影子能落后 20 m，看起来像两个物体；
## 3. 不能只用 yaw 摆一块水平面——Daytona 的tri-oval 有 31° 倾角，
##    平面会一半扎进路面一半悬空，反而更像“车浮着”。这里按地面法线摆。
func _update_car_shadows(delta: float) -> void:
	if not contact_shadow_enabled:
		return
	_car_shadow_scan -= delta
	var rescan := _car_shadow_scan <= 0.0
	if rescan:
		_car_shadow_scan = CAR_SHADOW_SCAN_S
		_rescan_car_shadows()
	if _car_shadows.is_empty():
		return
	# 地面法线/轮子接地每 10 Hz 采一次：车俯仰/倾角变化很慢，而 `surface_sample_at`
	# 是跨语言调用（4 车 × 3 次/帧 = 每秒 720 次）没必要。
	_car_shadow_plane_timer -= delta
	var refresh_plane := _car_shadow_plane_timer <= 0.0 or rescan
	if refresh_plane:
		_car_shadow_plane_timer = CAR_SHADOW_PLANE_S
	# 干燥时方向光阴影已经够（shadow_opacity=1.0），雨里它被压到 0.14，所以
	# 接触阴影要反过来：**越湿越重**。这是雨里唯一的贴地线索。
	var strength := lerpf(0.58, 0.86, wetness)
	for id in _car_shadows.keys():
		var shadow: Node3D = _car_shadows[id]
		var car := instance_from_id(id) as Node3D
		if shadow == null or not is_instance_valid(shadow):
			_car_shadows.erase(id)
			continue
		if car == null or not is_instance_valid(car) or not car.is_inside_tree():
			shadow.queue_free()
			_car_shadows.erase(id)
			continue
		if refresh_plane or not _car_shadows_plane.has(id):
			_car_shadows_plane[id] = _ground_plane_at(car.global_position)
			# 离地（腾空/翻车）时影子必须淡掉，否则“贴地感”反而暴露问题。
			_car_shadows_grounded[id] = _car_grounded(car)
		var plane: Vector4 = _car_shadows_plane[id]
		var materials: Array = shadow.get_meta("materials", [])
		# 没有地面（展厅的浮空车、车还没落地）就别画：一块影子吊在半空比没有影子更糟。
		if is_nan(plane.w) or car.global_position.y - plane.w > 1.2:
			shadow.visible = false
			for mat in materials:
				(mat as ShaderMaterial).set_shader_parameter("strength", 0.0)
			continue
		shadow.visible = true
		var normal := Vector3(plane.x, plane.y, plane.z)
		var basis := _basis_on_plane(car, normal)
		shadow.global_transform = Transform3D(
			basis, car.global_position + _shadow_ground_offset() + normal * 0.03)
		var grounded: bool = _car_shadows_grounded.get(id, true)
		var applied := strength * (1.0 if grounded else 0.15)
		for mat in materials:
			(mat as ShaderMaterial).set_shader_parameter("strength", applied)
		_update_wheel_shadows(car, shadow, basis, applied)


## 四个轮胎印记：位置取轮心在车体局部坐标的 XZ（贴地），朝向跟车身。
## 平面局部 +Z 是车头方向（`_basis_on_plane` 里 z 轴 = forward），而车体局部 +Z
## 是车尾，所以 Z 要取反。
func _update_wheel_shadows(car: Node3D, shadow: Node3D, _basis: Basis, strength: float) -> void:
	var wheels: Array = shadow.get_meta("wheels", [])
	if wheels.is_empty() or not car.has_method("wheel_world_position"):
		return
	var inverse := car.global_transform.affine_inverse()
	for index in wheels.size():
		var wheel := wheels[index] as MeshInstance3D
		if wheel == null or not is_instance_valid(wheel):
			continue
		var hub: Vector3 = car.call("wheel_world_position", index)
		if hub == Vector3.ZERO:
			wheel.visible = false
			continue
		var local := inverse * hub
		wheel.position = Vector3(local.x, 0.004, -local.z)
		# 轮胎印记只在有贴图时才画（没有 64² 贴图的 mod 不要四个黑方块）。
		wheel.visible = bool((wheel.material_override as ShaderMaterial).get_shader_parameter("use_texture")) \
			and strength > 0.01


func _rescan_car_shadows() -> void:
	var scene := get_tree().current_scene
	if scene == null:
		return
	for node in scene.find_children("*", "VehicleBody", true, false):
		var car := node as Node3D
		if car == null:
			continue
		var id := car.get_instance_id()
		if _car_shadows.has(id):
			continue
		_car_shadows[id] = _create_car_shadow(car)
	if _car_shadows.size() != _car_shadows_logged:
		_car_shadows_logged = _car_shadows.size()
		print("[weather-rig] car contact shadows=%d" % _car_shadows.size())
	# 车被移除（换车/换赛道）后清理孤儿节点。
	for id in _car_shadows.keys():
		if instance_from_id(id) == null:
			var stale: MeshInstance3D = _car_shadows[id]
			if stale != null and is_instance_valid(stale):
				stale.queue_free()
			_car_shadows.erase(id)


func _create_car_shadow(car: Node3D) -> Node3D:
	# 参考 AC 的 `CarFakeShadow`：车身用 `body_shadow.png`（512²），四个轮子各用
	# `tyre_n_shadow.png`（64²，贴地 0.3 m 见方），都没有才退回程序化 SDF。
	# 贴图是白在黑底上的 RGB（不是 alpha），见 contact_shadow.gdshader。
	# AC 用 `ambient_shadows.ini` 的 WIDTH/LENGTH 定影子尺寸（默认 2.0×4.0），
	# 不是车模包围盒；这两个值在 data.acd 里，由 Rust 侧读出来存在 VehicleBody 上。
	var footprint := _car_footprint(car)
	if car.has_method("ambient_shadow_size"):
		var ac_size: Vector2 = car.call("ambient_shadow_size")
		if ac_size.x > 0.05 and ac_size.y > 0.05:
			# AC 的 WIDTH/LENGTH 是**半长**：四边形顶点在 ±w、±l，所以整块是 2w × 2l
			# （M4 的 ini 里是 1.15 × 2.76 → 2.29 × 5.52 m，比车略大一圈，对得上）。
			footprint = ac_size * 2.0
	var root := Node3D.new()
	root.name = "CarContactShadow"
	add_child(root)
	var materials: Array[ShaderMaterial] = []

	var body_mat := _shadow_material(_load_car_texture(car, "body_shadow.png"), footprint, true)
	body_mat.set_shader_parameter("strength", 0.0)
	var body := MeshInstance3D.new()
	body.name = "Body"
	body.mesh = _shadow_plane(footprint * Vector2(1.04, 1.02), body_mat)
	body.material_override = body_mat
	_prepare_shadow_mesh(body)
	root.add_child(body)
	materials.append(body_mat)

	var wheels: Array[MeshInstance3D] = []
	for index in 4:
		var mat := _shadow_material(_load_car_texture(car, "tyre_%d_shadow.png" % index),
			Vector2(0.3, 0.42), false)
		mat.set_shader_parameter("strength", 0.0)
		var wheel := MeshInstance3D.new()
		wheel.name = "Wheel%d" % index
		wheel.mesh = _shadow_plane(Vector2(0.3, 0.42), mat)
		wheel.material_override = mat
		_prepare_shadow_mesh(wheel)
		wheel.visible = false
		root.add_child(wheel)
		wheels.append(wheel)
		materials.append(mat)

	root.set_meta("materials", materials)
	root.set_meta("wheels", wheels)
	return root


func _shadow_plane(size: Vector2, _mat: ShaderMaterial) -> PlaneMesh:
	var plane := PlaneMesh.new()
	plane.size = size
	return plane


func _prepare_shadow_mesh(mesh_instance: MeshInstance3D) -> void:
	mesh_instance.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	# 影子不参与探针/反射，否则会被当成一块黑片。
	mesh_instance.gi_mode = GeometryInstance3D.GI_MODE_DISABLED


## 车目录里的假阴影贴图（松文件；ACD 里的读不到，那就没有）。
func _load_car_texture(car: Node3D, file_name: String) -> Texture2D:
	if not car.has_method("car_path"):
		return null
	var root := String(car.call("car_path"))
	if root.is_empty():
		return null
	var path := root.path_join(file_name)
	if not FileAccess.file_exists(path):
		return null
	var image := Image.load_from_file(path)
	if image == null or image.is_empty():
		return null
	return ImageTexture.create_from_image(image)


func _shadow_material(texture: Texture2D, size: Vector2, is_body: bool) -> ShaderMaterial:
	var mat := ShaderMaterial.new()
	mat.shader = load("res://game/render/contact_shadow.gdshader")
	mat.set_shader_parameter("corner", 0.55)
	if texture != null:
		mat.set_shader_parameter("shadow_tex", texture)
		mat.set_shader_parameter("use_texture", true)
	else:
		# 没有贴图的兜底：程序化圆角矩形，按 AABB 撑开。
		mat.set_shader_parameter("use_texture", false)
		mat.set_shader_parameter("corner", 0.55 if is_body else 0.9)
	# 贴图是 512² / 64² 的正方形，平面按物理尺寸给；UV 直接铺满。
	return mat


## 车身在局部坐标里的 XZ 尺寸（车长 × 车宽），用网格 AABB 求，不写死车型。
func _car_footprint(car: Node3D) -> Vector2:
	var box := AABB()
	var first := true
	var inverse := car.global_transform.affine_inverse()
	for node in car.find_children("*", "MeshInstance3D", true, false):
		var mesh_instance := node as MeshInstance3D
		if mesh_instance == null or mesh_instance.mesh == null:
			continue
		var local := inverse * mesh_instance.global_transform * mesh_instance.mesh.get_aabb()
		box = local if first else box.merge(local)
		first = false
	if first or box.size.x <= 0.1 or box.size.z <= 0.1:
		return Vector2(2.0, 4.6)
	return Vector2(box.size.x, box.size.z)


func _car_grounded(car: Node3D) -> bool:
	if not car.has_method("wheel_contact"):
		return true
	var contacts := 0
	for index in 4:
		if bool(car.call("wheel_contact", index)):
			contacts += 1
	return contacts >= 2


## 地面平面：z = 法线，w = 高度。优先问 `WorldBody.surface_sample_at`
## （和草/湿路面用同一份表面数据），没有 WorldBody 就退回射线。
func _ground_plane_at(position: Vector3) -> Vector4:
	var world = _runtime.get("world")
	var step := 0.6
	if world != null and is_instance_valid(world) and world.has_method("surface_sample_at"):
		var center: Vector2 = world.call("surface_sample_at", position.x, position.z)
		var dx: Vector2 = world.call("surface_sample_at", position.x + step, position.z)
		var dz: Vector2 = world.call("surface_sample_at", position.x, position.z + step)
		var normal := Vector3(
			-(dx.y - center.y) / step, 1.0, -(dz.y - center.y) / step).normalized()
		return Vector4(normal.x, normal.y, normal.z, center.y)
	# WeatherRig 是 WorldEnvironment（Node，不是 Node3D），没有 `get_world_3d()`；
	# 从根视口拿同一份物理空间。
	var root := get_tree().root
	var space: PhysicsDirectSpaceState3D = root.world_3d.direct_space_state if root != null else null
	if space != null:
		var from := position + Vector3(0.0, 1.5, 0.0)
		var query := PhysicsRayQueryParameters3D.create(from, from + Vector3(0.0, -4.0, 0.0))
		var hit: Dictionary = space.intersect_ray(query)
		if not hit.is_empty():
			return Vector4((hit["normal"] as Vector3).x, (hit["normal"] as Vector3).y,
				(hit["normal"] as Vector3).z, (hit["position"] as Vector3).y)
	# 没有 WorldBody 也打不到地面：返回 NaN 让调用方把影子藏起来。
	return Vector4(0.0, 1.0, 0.0, NAN)


## 影子沿光照方向的水平偏移。
##
## 只做“正下方一坨”在追车视角里几乎全被车身挡住——玩家看不到影子，就读成
## 悬浮。真实阴影是往光的反方向铺出去的，这里按 |光水平分量| / |光竖直分量|
## 估一个投影长度（车高取 1.1 m），再把影子中心挪到一半处，让影子从车尾/
## 车侧露出来。太阳接近天顶（阴天）时偏移趋近 0，退回居中的接触阴影。
func _shadow_ground_offset() -> Vector3:
	if sun == null or not is_instance_valid(sun):
		return Vector3.ZERO
	var travel := -sun.global_transform.basis.z
	var horizontal := Vector3(travel.x, 0.0, travel.z)
	var vertical := absf(travel.y)
	if vertical < 0.05 or horizontal.length_squared() < 1e-6:
		return Vector3.ZERO
	var projected := 1.1 * horizontal.length() / vertical
	projected = clampf(projected, 0.0, 3.0)
	if OS.get_environment("VETTURA_SHADOW_DEBUG") == "1":
		print("[weather-rig] shadow offset=%.2f travel=%s" % [projected * 0.5, str(travel)])
	return horizontal.normalized() * projected * 0.5


## 让影子躺在法线平面上，同时保持车头方向（只把 -Z 投影到平面）。
func _basis_on_plane(car: Node3D, normal: Vector3) -> Basis:
	var forward := -car.global_transform.basis.z
	forward = forward - normal * forward.dot(normal)
	if forward.length_squared() < 0.01:
		forward = normal.cross(Vector3.RIGHT)
	forward = forward.normalized()
	var right := normal.cross(forward).normalized()
	return Basis(right, normal, forward)


func _f(key: String, w: float) -> float:
	return lerpf(float(DRY[key]), float(STORM[key]), w)


func _c(key: String, w: float) -> Color:
	return (DRY[key] as Color).lerp(STORM[key], w)


## 移动端屏幕常在户外直射光下看，Mobile 后端又少了桌面几项间接光效果；
## 同参数下观感明显更暗，统一在基准曝光/环境光上补一档（桌面不受影响）。
const MOBILE_EXPOSURE_GAIN := 1.15
const MOBILE_AMBIENT_GAIN := 1.20


func _apply_wetness(w: float, force: bool) -> void:
	if environment == null:
		return
	_applied_wetness = w
	environment.tonemap_mode = Environment.TONE_MAPPER_AGX
	var exposure := _f("tonemap_exposure", w)
	var ambient := _f("ambient_energy", w)
	if _mobile:
		exposure *= MOBILE_EXPOSURE_GAIN
		ambient *= MOBILE_AMBIENT_GAIN
	environment.tonemap_exposure = exposure
	if environment.get("tonemap_agx_white") != null:
		environment.set("tonemap_agx_white", _f("tonemap_agx_white", w))
	if environment.get("tonemap_agx_contrast") != null:
		environment.set("tonemap_agx_contrast", _f("tonemap_agx_contrast", w))
	environment.ambient_light_source = Environment.AMBIENT_SOURCE_COLOR
	environment.ambient_light_color = _c("ambient_color", w)
	environment.ambient_light_energy = ambient
	# 桌面 Forward+ 用 SSR + Sky；Mobile wet 时关闭 env sky reflection，改由
	# ReflectionProbe 提供亮源反射（否则湿路面会被亮天空刷成灰色，和桌面
	# 的 SSR 暗反射不一致）。干燥时两边都用 sky，保持晴天光比一致。
	if _forward_plus or w < 0.08:
		environment.reflected_light_source = Environment.REFLECTION_SOURCE_SKY
	else:
		environment.reflected_light_source = Environment.REFLECTION_SOURCE_DISABLED
	environment.fog_enabled = true
	environment.fog_density = _f("fog_density", w)
	environment.fog_aerial_perspective = _f("fog_aerial", w)
	environment.fog_sky_affect = _f("fog_sky", w)
	environment.fog_light_color = Color(0.62, 0.68, 0.76).lerp(Color(0.55, 0.60, 0.66), w)
	environment.fog_light_energy = lerpf(1.0, 0.85, w)
	# 关键：不要 height fog 的平面雾带；雾由距离/体积负责。
	environment.fog_height = 0.0
	environment.fog_height_density = 0.0
	if _forward_plus:
		environment.ssao_enabled = true
		environment.ssil_enabled = true
		environment.ssr_enabled = w > 0.05 and OS.get_environment("VETTURA_NO_SSR") != "1"
		environment.volumetric_fog_enabled = w > 0.10
		environment.volumetric_fog_density = lerpf(0.0, 0.006, w)
		environment.volumetric_fog_albedo = Color(0.62, 0.68, 0.76).lerp(Color(0.35, 0.40, 0.48), w)
		environment.volumetric_fog_anisotropy = lerpf(0.35, 0.65, w)
		environment.volumetric_fog_length = lerpf(96.0, 56.0, w)
		environment.volumetric_fog_sky_affect = lerpf(0.10, 0.28, w)
	else:
		environment.ssao_enabled = false
		environment.ssil_enabled = false
		environment.ssr_enabled = false
		environment.volumetric_fog_enabled = false
	environment.glow_enabled = true
	# 级别由 RenderTier 决定（移动端 2 级），强度/阈值才跟湿度走。
	RenderTier.apply_glow_levels(environment, _mobile)
	environment.glow_hdr_threshold = _f("glow_threshold", w)
	environment.glow_intensity = _f("glow_intensity", w)
	environment.glow_bloom = _f("glow_bloom", w)
	environment.glow_hdr_scale = lerpf(2.0, 3.0, w)
	environment.glow_hdr_luminance_cap = lerpf(8.0, 14.0, w)
	environment.glow_blend_mode = Environment.GLOW_BLEND_MODE_SCREEN
	# 天气只提供基准对比度/饱和度，用户在设置里调的亮度/对比度/饱和度由
	# RenderFX 叠在外层并负责即时刷新。
	RenderFX.apply_environment_adjustment(
			environment, 1.0, _f("contrast", w), _f("saturation", w))
	if _probe != null:
		_probe.intensity = 1.0 if _forward_plus else lerpf(1.0, 0.18, smoothstep(0.10, 0.80, w))
	_apply_sky(w)
	_apply_sun(w)
	_apply_emissive(w)
	if _sky_material != null:
		_sky_material.set_shader_parameter("cloud_quality", 1.0 if _forward_plus else 0.0)


func _apply_sky(w: float) -> void:
	if _sky_material == null:
		return
	_sky_material.set_shader_parameter("sky_top_color",
		(DRY["sky_top"] as Color).lerp(STORM["sky_top"], w))
	_sky_material.set_shader_parameter("sky_horizon_color",
		(DRY["sky_horizon"] as Color).lerp(STORM["sky_horizon"], w))
	_sky_material.set_shader_parameter("cloud_coverage",
		lerpf(float(DRY["cloud_coverage"]), float(STORM["cloud_coverage"]), w))
	_sky_material.set_shader_parameter("cloud_opacity",
		lerpf(float(DRY["cloud_opacity"]), float(STORM["cloud_opacity"]), w))
	_sky_material.set_shader_parameter("cloud_sharpness", lerpf(0.24, 0.12, w))
	_sky_material.set_shader_parameter("cloud_lit_color",
		Color(0.96, 0.97, 0.99).lerp(Color(0.58, 0.62, 0.68), w))
	_sky_material.set_shader_parameter("cloud_shadow_color",
		Color(0.42, 0.46, 0.53).lerp(Color(0.26, 0.29, 0.34), w))
	_sky_material.set_shader_parameter("sky_exposure",
		lerpf(float(DRY["sky_exposure"]), float(STORM["sky_exposure"]), w))
	# 阴雨时太阳盘/光晕必须压掉；否则低粗糙度湿路面会反射出一个巨大的
	# 白色太阳斑（真实暴雨里看不到太阳）。
	_sky_material.set_shader_parameter("sun_disc_intensity", lerpf(1.0, 0.04, w))
	_sky_material.set_shader_parameter("sun_glow_intensity", lerpf(0.80, 0.08, w))


func _apply_sun(w: float) -> void:
	if sun == null or not is_instance_valid(sun):
		_find_bindings()
		if sun == null:
			return
	sun.light_energy = lerpf(float(DRY["sun_energy"]), float(STORM["sun_energy"]), w)
	sun.light_color = (DRY["sun_color"] as Color).lerp(STORM["sun_color"], w)
	sun.shadow_enabled = OS.get_environment("VETTURA_NO_SUN_SHADOW") != "1"
	sun.shadow_opacity = lerpf(float(DRY["shadow_opacity"]), float(STORM["shadow_opacity"]), w)
	# Godot 4.7 的 shadow_blur 是 0..4；阴雨给更宽的半影。
	sun.shadow_blur = lerpf(float(DRY["shadow_blur"]), float(STORM["shadow_blur"]), w)
	sun.light_angular_distance = lerpf(float(DRY["sun_angular"]), float(STORM["sun_angular"]), w)
	if _mobile:
		# 移动端 2 级 CSM + 64/48 m：4 级要把 120 m 内的几何按 4 段重画，
		# 是手机上最大的一笔固定开销。距离之外的阴影由雾和接触阴影接管。
		RenderTier.apply_sun_shadow(sun, true, w)
	else:
		sun.directional_shadow_max_distance = lerpf(float(DRY["shadow_distance"]), float(STORM["shadow_distance"]), w)
	sun.light_volumetric_fog_energy = lerpf(1.6, 0.35, w)
	# 暴雨里太阳的镜面高光会在湿路面上炸成一大块白斑；只保留漫反射。
	sun.light_specular = lerpf(1.0, 0.05, w)


func _apply_emissive(w: float) -> void:
	for id in _emissive:
		var entry: Dictionary = _emissive[id]
		var mat: StandardMaterial3D = entry["material"]
		if mat != null and is_instance_valid(mat):
			mat.emission_energy_multiplier = float(entry["base"]) * lerpf(1.0, 1.8, w)
	for id in _lights:
		var entry: Dictionary = _lights[id]
		var light: Light3D = entry["light"]
		if light != null and is_instance_valid(light):
			light.light_energy = float(entry["base"]) * lerpf(1.0, 1.5, w)
			light.light_specular = lerpf(1.0, 0.20, w)
	for id in _bulbs:
		var entry: Dictionary = _bulbs[id]
		var bulb: MeshInstance3D = entry["mesh"]
		var mat: StandardMaterial3D = entry["material"]
		if bulb != null and is_instance_valid(bulb):
			bulb.visible = w > 0.08
			mat.emission_energy_multiplier = lerpf(1.6, 6.0, w)


func _scan_wet_surfaces() -> void:
	if _wet_scan_done:
		if _lights_dirty:
			_lights_dirty = false
			_scan_lights()
		return
	var scene := get_tree().current_scene
	if scene == null:
		return
	var converted := 0
	var scanned := 0
	var sample: Array[String] = []
	for node in scene.find_children("*", "MeshInstance3D", true, false):
		var mesh := node as MeshInstance3D
		if mesh == null or mesh.mesh == null or _under_vehicle(mesh):
			continue
		for surface in mesh.mesh.get_surface_count():
			var src := mesh.get_surface_override_material(surface)
			if src == null:
				src = mesh.mesh.surface_get_material(surface)
			if not (src is StandardMaterial3D):
				continue
			scanned += 1
			var mat_name := String(src.resource_name).to_lower()
			if sample.size() < 40:
				sample.append(mat_name)
			if not _is_wet_surface(mat_name):
				continue
			if src.transparency != BaseMaterial3D.TRANSPARENCY_DISABLED:
				continue
			var key := src.get_instance_id()
			var wet: ShaderMaterial
			if _wet_materials.has(key):
				wet = _wet_materials[key]
			else:
				wet = _make_wet_material(src, mat_name)
				_wet_materials[key] = wet
			mesh.set_surface_override_material(surface, wet)
			converted += 1
		_scan_emissive(mesh)
	_scan_lights()
	if OS.get_environment("VETTURA_WET_DEBUG") == "1":
		print("[weather-rig] wet scan scanned=%d converted=%d sample=%s" % [
			scanned, converted, str(sample)])
	# 无论是否有材质命中，第一轮完整扫描后就停止：材质名不匹配的赛道
	# （Nordschleife 等）否则会每秒遍历全场景所有 MeshInstance3D。
	_wet_scan_done = true
	if converted > 0:
		_refresh_probe()


func _scan_emissive(mesh: MeshInstance3D) -> void:
	for surface in mesh.mesh.get_surface_count():
		var mat := mesh.get_surface_override_material(surface)
		if mat == null:
			mat = mesh.mesh.surface_get_material(surface)
		if not (mat is StandardMaterial3D):
			continue
		var std := mat as StandardMaterial3D
		if not std.emission_enabled:
			continue
		var id := std.get_instance_id()
		if not _emissive.has(id):
			_emissive[id] = {"material": std, "base": std.emission_energy_multiplier}


func _scan_car_emissive(car: Node3D) -> void:
	for node in car.find_children("*", "MeshInstance3D", true, false):
		_scan_emissive(node as MeshInstance3D)


func _scan_lights() -> void:
	_lights_dirty = false
	var scene := get_tree().current_scene
	if scene == null:
		return
	for node in scene.find_children("*", "Light3D", true, false):
		var light := node as Light3D
		if light == null or light == sun:
			continue
		var id := light.get_instance_id()
		if not _lights.has(id):
			_lights[id] = {"light": light, "base": light.light_energy}
			_make_bulb(light)


func _make_bulb(light: Light3D) -> void:
	if light.get_node_or_null("WeatherBulb") != null:
		return
	var bulb := MeshInstance3D.new()
	var sphere := SphereMesh.new()
	sphere.radius = 0.085
	sphere.height = 0.17
	bulb.mesh = sphere
	bulb.name = "WeatherBulb"
	bulb.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	var mat := StandardMaterial3D.new()
	mat.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	mat.albedo_color = Color(0.0, 0.0, 0.0, 1.0)
	mat.emission_enabled = true
	mat.emission = light.light_color
	mat.emission_energy_multiplier = 2.0
	mat.disable_receive_shadows = true
	bulb.material_override = mat
	bulb.visible = wetness > 0.08
	light.add_child(bulb)
	_bulbs[light.get_instance_id()] = {"mesh": bulb, "material": mat}


func _make_wet_material(src: StandardMaterial3D, mat_name: String) -> ShaderMaterial:
	var wet := ShaderMaterial.new()
	wet.shader = WET_ROAD_SHADER
	wet.set_shader_parameter("albedo_texture", src.albedo_texture)
	wet.set_shader_parameter("normal_texture", src.normal_texture if src.normal_enabled else _neutral_normal)
	wet.set_shader_parameter("ao_texture", src.ao_texture if src.ao_enabled else null)
	wet.set_shader_parameter("wetness_mask", _wetness_mask)
	wet.set_shader_parameter("albedo_color", src.albedo_color)
	wet.set_shader_parameter("uv_scale", Vector2(src.uv1_scale.x, src.uv1_scale.y))
	wet.set_shader_parameter("normal_scale", src.normal_scale if src.normal_enabled else 1.0)
	wet.set_shader_parameter("base_roughness", src.roughness)
	wet.set_shader_parameter("base_specular", float(src.get("metallic_specular")))
	wet.set_shader_parameter("ao_strength", 1.0 if src.ao_enabled else 0.0)
	wet.set_shader_parameter("mask_scale", 0.055)
	wet.set_shader_parameter("is_line", 1.0 if _is_line(mat_name) else 0.0)
	return wet


func _is_wet_surface(name: String) -> bool:
	if name.is_empty():
		return false
	if name.contains("grass") or name.contains("tree") or name.contains("wall") or name.contains("crowd"):
		return false
	for key in wet_surface_keywords:
		if name.contains(String(key).to_lower()):
			return true
	return false


func _is_line(name: String) -> bool:
	return name.contains("line") or name.contains("startfinish") or name.contains("sfline")


func _under_vehicle(node: Node) -> bool:
	var current := node
	while current != null:
		if current.get_class() == "VehicleBody":
			return true
		current = current.get_parent()
	return false


func set_weather(kind: String) -> void:
	manual_override = true
	var preset := "clear_noon"
	match kind.to_lower():
		"dry":
			preset = "clear_noon"
		"drizzle":
			preset = "rain"
		"storm":
			preset = "storm"
		_:
			Log.load_warn("[weather-rig] unknown weather '%s'" % kind)
			return
	if _weather_model != null and visual_weather_enabled:
		_weather_model.apply_preset(preset, false)
		_weather_model.surface_memory_enabled = true
		target_wetness = _weather_model.wetness
		wetness = target_wetness
		_model_dirty = true
		_apply_model(true)
	else:
		target_wetness = 0.0 if kind.to_lower() == "dry" else (0.45 if kind.to_lower() == "drizzle" else 1.0)
	_probe_timer = 0.0
	_refresh_probe()
	print("[weather-rig] set_weather=%s target=%.2f" % [kind, target_wetness])


func debug_set_wetness(value: float) -> void:
	manual_override = true
	wetness = clampf(value, 0.0, 1.0)
	target_wetness = wetness
	if _weather_model != null:
		_weather_model.wetness = wetness
	if visual_weather_enabled and _weather_model != null:
		_model_dirty = true
		_apply_model(true)
	else:
		_apply_wetness(wetness, true)
	RenderingServer.global_shader_parameter_set("wetness", wetness)
	_probe_timer = 0.0


## 恢复用 WorldBody 物理天气驱动；WeatherFX 每帧调用也不覆盖手动值。
func use_world_weather() -> void:
	manual_override = false


func sync_from_world(world: Node) -> void:
	if manual_override or world == null or not world.has_method("get_weather"):
		return
	var w: Dictionary = world.call("get_weather")
	var target := clampf(maxf(float(w.get("wetness", 0.0)), float(w.get("rain", 0.0))), 0.0, 1.0)
	target_wetness = target
	if _weather_model != null and visual_weather_enabled:
		_weather_model.wetness = target
		_weather_model.surface_memory_enabled = false
		var rain_norm := clampf(float(w.get("rain", 0.0)), 0.0, 1.0)
		_weather_model.rain_rate_mm_h = float(w.get("rain_rate", 65.0 * rain_norm * rain_norm))
		rain_norm = clampf(sqrt(maxf(_weather_model.rain_rate_mm_h, 0.0) / 50.0), 0.0, 1.0)
		_weather_model.snow_fraction = clampf(float(w.get("snow", 0.0)), 0.0, 1.0)
		_weather_model.set_basic_cloud(maxf(0.28, minf(1.0, 0.28 + rain_norm * 0.72)))
		_weather_model.air_temperature_c = float(w.get("air_c", _weather_model.air_temperature_c))
		_weather_model.relative_humidity = float(w.get("humidity", _weather_model.relative_humidity))
		var pressure := float(w.get("pressure_hpa", 0.0))
		if pressure > 0.0:
			_weather_model.pressure_hpa = pressure
		_weather_model.visibility_km = clampf(24.0 * (1.0 - 0.80 * sqrt(rain_norm)), 1.0, 24.0)
		var wind: Vector3 = w.get("wind", Vector3.ZERO)
		_weather_model.wind_speed_mps = clampf(Vector2(wind.x, wind.z).length(), 0.0, 40.0)
		if _weather_model.wind_speed_mps > 0.05:
			_weather_model.wind_direction_deg = fposmod(rad_to_deg(atan2(-wind.x, -wind.z)), 360.0)
		_model_dirty = true
	# 让 RainSystem 的密度和道路湿材质与统一值一致。
	if _runtime.has("rain"):
		var rain: RainSystem = _runtime["rain"]
		if is_instance_valid(rain):
			rain.rain_amount = wetness
			rain.ground_wetness = wetness
