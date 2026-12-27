extends Node
## 渲染档位：按后端给默认环境开关屏幕空间特性。桌面 Forward+、移动端 Mobile
## （`project.godot` 的 `rendering/renderer/rendering_method.mobile`）。SSAO / SSIL / SSR / 体积雾
## 只 Forward+ 支持，写进 `game_environment.tres` 会让 Android 启动时逐属性告警，故静态资源保持关、
## 由本 autoload 在桌面打开。
## 时序：`_ready()` 早于主场景，改的是共享实例，`weather_rig` / `rain_system` 后续 duplicate 继承；
## 移动端不打开，保持零额外 pass。
##
## Godot 4.8 的两项**引擎级**开关（接触阴影 / 多次反弹 AO）不在 `Environment` 上，是
## 渲染器初始化时读的 `ProjectSettings`，所以它们放在 `project.godot` 里，用 `.mobile`
## feature override 关掉移动端——运行时改这两个键对已建好的渲染器无效，写在这里只会
## 变成一行看似生效的代码。本脚本只负责把实际生效值打进启动日志，回归时一眼能看出
## 是不是被某个 override.cfg / 平台预设改掉了。

## 云层 uniform 写入频率：变化会标脏 radiance cubemap 并重渲 256² 天空辐射图。
## 云漂移仅 0.012/s，10 Hz 下单步位移约 0.0012（噪声纹理不到 1 像素）看不出跳格，
## 却把辐射图更新从每帧降到 10 Hz，各平台都省稳定 GPU 时间。
const CLOUD_UPDATE_HZ := 10.0

## 全屏自动分辨率：3D 内部目标宽度约 1440 px，按实际窗口宽度换算初始比例，
## 再用帧率在 [0.35, 1.0] 之间缓慢调整。UI/后处理仍在原生分辨率，只有 3D
## 走上采样（FSR1/FSR2/MetalFX/引擎补丁的 FSR3.1），避免整屏都糊。
##
## 上采样器选择、动态分辨率与 VRS 的 Viewport 写入都委托给 autoload
## `DisplayPipeline`；本脚本只负责“什么时候应用”和“同时调整 MSAA/后处理”。
signal adaptive_changed(scale: float, fps: float)

var _sky_material: ShaderMaterial
var _default_env: Environment
var _cloud_offset := Vector2.ZERO
var _cloud_accum := 0.0

func _ready() -> void:
	var env := load("res://game_environment.tres") as Environment
	if env == null:
		Log.load_warn("[render-quality] 缺少 game_environment.tres")
		return
	var forward_plus := RenderingServer.get_current_rendering_method() == "forward_plus"
	if forward_plus:
		_apply_forward_plus(env)
	else:
		# 移动端 / Compatibility：显式关闭，避免资源被别处打开后残留。
		env.ssao_enabled = false
		env.ssil_enabled = false
		env.ssr_enabled = false
		env.volumetric_fog_enabled = false
	# glow 级别按**设备档位**而不是后端决定：手机上不管跑 Mobile 还是
	# Compatibility，7 级 mip 都是 7 次整屏读写（比 SSAO 还贵）。级别由这里
	# 统一写死，weather_rig 只改强度/阈值，两边不会互相覆盖。
	RenderTier.apply_glow_levels(env, RenderTier.is_mobile())
	_apply_frame_cap()
	_apply_mesh_lod()
	_apply_sky_quality(env, forward_plus)
	_apply_viewport_quality(forward_plus)
	# 默认环境也接入用户的画面色彩设置（无 WeatherRig 的探针/场景同样生效）。
	RenderFX.apply_environment_adjustment(env, 1.0, 1.0, 1.0)
	# 大厅/车库/主菜单没有 WeatherRig，云彩也要动：由这个 autoload
	# 推进默认环境的 cloud_offset。天气场景会 duplicate 一份自己的材质并
	# 自行推进，两边互不影响。
	if env.sky != null and env.sky.sky_material is ShaderMaterial:
		_sky_material = env.sky.sky_material as ShaderMaterial
		_default_env = env
	GameSettings.changed.connect(_on_settings_changed)
	DisplayPipeline.scale_changed.connect(_on_display_scale_changed)
	_apply_fullscreen_profile()
	call_deferred("_apply_fullscreen_profile")
	# 云漂移仍由本脚本推进；动态分辨率在 DisplayPipeline 的 `_process` 里。
	set_process(true)
	print("[render-quality] method=%s ssao=%s ssr=%s bounce_ao=%s contact_shadow=%s upscaler=%s vrs=%s" % [
		RenderingServer.get_current_rendering_method(),
		str(env.ssao_enabled), str(env.ssr_enabled),
		_engine_flag("rendering/lights_and_shadows/multi_bounce_occlusion/enabled"),
		_engine_flag("rendering/lights_and_shadows/contact_shadow/enabled"),
		DisplayPipeline.active_upscaler(), String(DisplayPipeline.state().get("vrs", "off"))])


## 引擎级开关的生效值（`project.godot` + feature override 合并后的结果）。
## 只用于日志：这两个键在渲染器初始化时就被读走，运行期改它不会重配渲染器。
func _engine_flag(setting: String) -> String:
	return "on" if bool(ProjectSettings.get_setting(setting, false)) else "off"


func _on_settings_changed(section: String, key: String, _value: Variant) -> void:
	if section == "video" and (key == "window_mode" or key == "fullscreen_adaptive" \
			or key == "render_scale" or key == "upscaler" or key == "vrs" \
			or key == "dynamic_target_fps"):
		call_deferred("_apply_fullscreen_profile")
	elif section == "video" and key == "lod":
		# LOD 阈值可以立刻生效；生成开关要等下一次载入赛道/车模。
		_apply_mesh_lod()


## 网格 LOD 档位。
##
## - 切换阈值写 Viewport，立刻生效（没有 LOD 数据时是空转，无害）；
## - 生成开关推给 kn5 扩展，下一次载入赛道/车模时才付 meshopt 的时间。
func _apply_mesh_lod() -> void:
	# 调试：`VETTURA_LOD_OFF=1` 关掉网格 LOD（阈值调到 1000 + 不生成 LOD）。
	# 排查“车壳/细节在某距离消失”时先关它，能立刻区分“LOD 丢面”和“材质/剔除”。
	if OS.get_environment("VETTURA_LOD_OFF") == "1":
		var view := get_viewport()
		if view != null:
			view.mesh_lod_threshold = 1000.0
		ProjectSettings.set_setting("vettura/mesh_lod", false)
		ProjectSettings.set_setting("vettura/mesh_detail_cull_px", 0.0)
		print("[render-quality] lod=off (VETTURA_LOD_OFF)")
		return
	var requested := String(GameSettings.get_value("video", "lod", RenderTier.LOD_AUTO))
	var level := RenderTier.resolve_lod_level(requested)
	var threshold := RenderTier.lod_threshold_for(level)
	var viewport := get_viewport()
	if viewport != null:
		viewport.mesh_lod_threshold = threshold
	var generate := RenderTier.lod_generating_for(level)
	var cull_px := RenderTier.detail_cull_px_for(level)
	# 走 `ProjectSettings`：每个扩展各链接一份 kn5 胶水库，进程内 `static`
	# 是各 dylib 独立的，只有引擎级设置能让 Kn5File / WorldBody 都读到。
	ProjectSettings.set_setting("vettura/mesh_lod", generate)
	# HLOD 细碎几何裁剪：屏幕投影不足 N 像素的物件不画（下次载入生效）。
	ProjectSettings.set_setting("vettura/mesh_detail_cull_px", cull_px)
	print("[render-quality] lod=%s threshold=%.2f generate=%s detail_cull=%.1fpx" % [
		level, threshold, str(generate), cull_px])


func _on_display_scale_changed(scale: float, fps: float) -> void:
	adaptive_changed.emit(scale, fps)


## 默认环境的云层漂移（没有天气系统的场景也保持云在动）。
func _process(delta: float) -> void:
	_process_clouds(delta)


func _process_clouds(delta: float) -> void:
	if _sky_material == null:
		return
	# 天气/自定义 WorldEnvironment 接管后，默认材质不再参与渲染；不要每帧
	# 无意义地写它，避免触发一份没人看的 cubemap 更新。
	var world := get_viewport().world_3d if get_viewport() != null else null
	if world != null and world.environment != null and world.environment != _default_env:
		return
	# 无天气系统的场景（大厅/车库）也保持云缓慢漂移；速率必须和
	# `weather_rig.gd` / `weather_visuals.gd` 一致，否则切场景时云会突然加速。
	_cloud_offset += Vector2(0.012, 0.004) * delta
	_cloud_offset = _cloud_offset.posmod(1024.0)
	_cloud_accum += delta
	if _cloud_accum < 1.0 / CLOUD_UPDATE_HZ:
		return
	_cloud_accum = 0.0
	_sky_material.set_shader_parameter("cloud_offset", _cloud_offset)


func adaptive_scale() -> float:
	return DisplayPipeline.scale()


func is_adaptive() -> bool:
	return DisplayPipeline.is_dynamic()


## 窗口尺寸 / 全屏切换后重设放大策略。分辨率、上采样、VRS 归 DisplayPipeline；
## 这里只管 MSAA、屏幕空间 AA、去色带与后处理档位。
func _apply_fullscreen_profile() -> void:
	var viewport := get_viewport()
	if viewport == null:
		return
	var mobile := RenderTier.is_mobile()
	var fullscreen := GameSettings.is_fullscreen()

	if mobile:
		# 移动端 3D 分辨率由 DisplayPipeline 动态控制，`RainSystem` 档位只经 `set_scale_cap()` 给上限。
		_call_render_fx(false)
		_apply_frame_cap()
		DisplayPipeline.apply_profile()
		adaptive_changed.emit(DisplayPipeline.scale(), Engine.get_frames_per_second())
		return

	if not fullscreen:
		viewport.msaa_3d = Viewport.MSAA_4X
		viewport.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
		viewport.use_debanding = true
		_call_render_fx(false)
	else:
		# 全屏像素多，MSAA 2x 已经足够；4x 的带宽在 4K 上代价过高。
		viewport.msaa_3d = Viewport.MSAA_2X
		viewport.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
		viewport.use_debanding = true
		_call_render_fx(true)

	DisplayPipeline.apply_profile()
	var state := DisplayPipeline.state()
	adaptive_changed.emit(float(state.get("scale", 1.0)), 0.0)
	print("[render-quality] fullscreen=%s upscaler=%s scale=%.2f vrs=%s msaa=%s" % [
		str(fullscreen),
		String(state.get("active_upscaler", "native")),
		float(state.get("scale", 1.0)),
		String(state.get("vrs", "off")),
		"2x" if fullscreen else "4x",
	])


func _call_render_fx(performance: bool) -> void:
	var fx := get_node_or_null("/root/RenderFX")
	if fx != null and fx.has_method("set_performance_mode"):
		fx.call("set_performance_mode", performance)

## 抗锯齿/去色带按后端选：桌面 MSAA 4x + debanding。移动端：
## 中高端 2x MSAA + FXAA（MSAA 修几何边/草 alpha-to-coverage，FXAA 补车漆高光、
## 护栏网格、贴图高频边缘的闪烁；实测 2x MSAA 单独用仍有明显镜面爬行/颗粒）；
## 低端关 MSAA 只留 FXAA（带宽优先）；debanding 保留（天空/雾纯渐变在 8 bit 上会出色带，比 glow 便宜一个数量级）。
func _apply_viewport_quality(forward_plus: bool) -> void:
	var viewport := get_viewport()
	if viewport == null:
		return
	if forward_plus:
		viewport.msaa_3d = Viewport.MSAA_4X
		viewport.screen_space_aa = Viewport.SCREEN_SPACE_AA_DISABLED
		viewport.use_debanding = true
	else:
		var low_end := RenderTier.is_low_end()
		viewport.msaa_3d = Viewport.MSAA_DISABLED if low_end else Viewport.MSAA_2X
		viewport.screen_space_aa = Viewport.SCREEN_SPACE_AA_FXAA
		viewport.use_debanding = true


## 移动端帧率上限（桌面交给 V-Sync / 显示器，不动 Engine.max_fps）。
func _apply_frame_cap() -> void:
	if not RenderTier.is_mobile():
		return
	# headless 没有渲染循环要省，限帧只会把冒烟脚本按 16.6 ms/帧拖慢。
	if DisplayServer.get_name() == "headless":
		return
	var cap := RenderTier.fps_cap()
	# 显式设置优先：-1 = 跟随显示器（不限），正数按 FPS，默认 0 用平台档位
	# （既别把手机烧了，也不堵死 120 Hz 屏）。
	var requested := float(GameSettings.get_value("video", "dynamic_target_fps", 0))
	if requested < 0.0:
		cap = 0
	elif requested > 0.0:
		cap = int(requested)
	if Engine.max_fps != cap:
		Engine.max_fps = cap

## 天空也分档：移动端用 3 octave 云 + 128 辐射 cubemap，桌面用完整 5 octave。
## 云 shader 每像素的 fBm 是手机上最容易被低估的开销。
func _apply_sky_quality(env: Environment, forward_plus: bool) -> void:
	if env.sky == null:
		return
	env.sky.radiance_size = Sky.RADIANCE_SIZE_256 if forward_plus else Sky.RADIANCE_SIZE_128
	var material := env.sky.sky_material
	if material is ShaderMaterial:
		(material as ShaderMaterial).set_shader_parameter(
			"cloud_quality", 1.0 if forward_plus else 0.0)

## Forward+ 桌面基线。数值与旧 `game_environment.tres` 保持一致：
## SSAO 压暗接缝、SSIL 补一点反弹光、SSR 给湿路面/玻璃可反射内容。
## 体积雾不在大厅默认开（车展悬浮场景会显得发灰），由天气系统按雨/雾开。
func _apply_forward_plus(env: Environment) -> void:
	env.ssao_enabled = true
	env.ssao_radius = 1.1
	env.ssao_intensity = 1.15
	env.ssao_power = 2.0
	env.ssao_detail = 0.8
	env.ssao_horizon = 0.06
	env.ssao_sharpness = 0.98
	env.ssao_light_affect = 0.1
	env.ssao_ao_channel_affect = 0.0

	env.ssil_enabled = true
	env.ssil_radius = 4.5
	env.ssil_intensity = 0.55
	env.ssil_sharpness = 0.98
	env.ssil_normal_rejection = 1.0

	env.ssr_enabled = true
	env.ssr_max_steps = 96
	env.ssr_fade_in = 0.12
	env.ssr_fade_out = 2.0
	env.ssr_depth_tolerance = 0.2

	# 先写好参数；`volumetric_fog_enabled` 留给天气系统决定。
	env.volumetric_fog_density = 0.004
	env.volumetric_fog_albedo = Color(0.72, 0.78, 0.88)
	env.volumetric_fog_emission = Color(0.0, 0.0, 0.0)
	env.volumetric_fog_emission_energy = 0.0
	env.volumetric_fog_gi_inject = 0.0
	env.volumetric_fog_anisotropy = 0.35
	env.volumetric_fog_length = 96.0
	env.volumetric_fog_detail_spread = 2.0
	env.volumetric_fog_ambient_inject = 0.15
	env.volumetric_fog_sky_affect = 0.1
	env.volumetric_fog_temporal_reprojection_enabled = true
	env.volumetric_fog_temporal_reprojection_amount = 0.9
