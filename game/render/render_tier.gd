class_name RenderTier
extends RefCounted
## 渲染档位的唯一判定点：谁是移动端、移动端用哪一档数字。
## `OS.has_feature("mobile")` 只有真机为 true，桌面用 `VETTURA_FORCE_MOBILE=1` 走同一分支，
## 让冒烟测试能证伪移动端档位。阴影距离、glow 级别、分辨率下限等数字集中在此，
## 避免散在 render_quality / weather_rig / display_pipeline / rain_system 四处而对不上。
## 只放常量与判定，不放状态；实际写 Viewport / Environment 的仍是对应模块。

## 移动端 3D 内部渲染的起手宽度（像素）。手机横屏普遍 1920~2400 px：
## 非低端机 1920 px（2400 宽的机器起手 80%，不再从 67% 起步）；
## 低端机仍用 1600 px 像素预算，避免一上来就压太狠。
## 动态分辨率允许的下限：非低端机 80%（真机对比 60% 双线性放大颗粒/发糊明显，
## 而且 Baku 在 60%~100% 之间主要是 CPU/顶点受限，压到 60% 换不来帧率）；
## 低端机保留 50% 保底。
const MOBILE_TARGET_WIDTH := 1920.0
const MOBILE_LOW_END_TARGET_WIDTH := 1600.0
const MOBILE_MIN_SCALE := 0.80
const MOBILE_LOW_END_MIN_SCALE := 0.50
const MOBILE_MAX_SCALE := 1.0

## 移动端帧率上限。手机 120/144 Hz 屏 + V-Sync 会让引擎全速出帧，
## 发热降频后帧时间抖动比稳定 60 更难受；30 是低端机的保底档。
const MOBILE_FPS_CAP := 60
const MOBILE_LOW_END_FPS_CAP := 30

## 移动端阴影：2 级 CSM + 64 m。4 级要把同一批几何按 4 段重画，是手机上
## 最大的一笔固定开销；64 m 之外靠雾和天空接管，跳动看不出来。
const MOBILE_SHADOW_SPLITS := 2
const MOBILE_SHADOW_SPLIT_1 := 0.18
const MOBILE_SHADOW_DISTANCE_DRY := 64.0
const MOBILE_SHADOW_DISTANCE_STORM := 48.0
const MOBILE_SHADOW_BIAS := 0.00012
const MOBILE_PROBE_MAX_DISTANCE := 220.0

## 低于这条物理内存（字节）按低端机处理：glow 更省、分辨率下限更低、
## 帧率封 30。实测 3 GB 级别的 Android 机跑 4 段 CSM + 1080p 必定低于 25 fps。
const LOW_END_PHYSICAL_MEMORY := 3_500_000_000

## glow 每级 = 一次全屏降采样 + 上采样。桌面 7 级铺得宽；移动端只留 2 级（车灯/太阳仍有柔光），
## 省掉 5 次整屏读写，在 tile GPU 上比关掉整个 glow 划算得多。
const GLOW_LEVELS_DESKTOP := [0.0, 0.35, 0.55, 0.42, 0.28, 0.14, 0.0]
const GLOW_LEVELS_MOBILE := [0.0, 0.30, 0.30, 0.0, 0.0, 0.0, 0.0]

# ---------------------------------------------------------------- 网格 LOD 档位

## 网格 LOD 档位（设置 → 画面 → 几何细节），由两个量决定：
## `lod_generating_for` 控制是否生成（关掉不跑 meshopt 简化，载入快但无低模可切）；
## `lod_threshold_for` 即 `Viewport.mesh_lod_threshold`（0 = 不切，越大越早降模）。
## `auto` 随平台：移动端 `medium`（生成 + 阈值 1.0），桌面 `off`（几何量吃得下，不付载入时间）。
const LOD_AUTO := "auto"
const LOD_OFF := "off"
const LOD_LOW := "low"
const LOD_MEDIUM := "medium"
const LOD_HIGH := "high"
const LOD_ORDER := [LOD_AUTO, LOD_OFF, LOD_LOW, LOD_MEDIUM, LOD_HIGH]
const LOD_LABELS := {
	"auto": "自动（随平台）",
	"off": "关闭（不生成，载入最快）",
	"low": "省面数（降模最积极）",
	"medium": "平衡（推荐）",
	"high": "精细（降模最保守）",
}
const LOD_THRESHOLDS := {
	"off": 0.0,
	"low": 3.0,
	"medium": 1.0,
	"high": 0.3,
}

## 细碎几何视距裁剪（HLOD）：屏幕投影不足这么多像素就不画，`0` = 关闭。
## 只有小物件（AABB 对角 < ~1.5 m）会落到 200 m 以内，车身/看台/路面不受影响；
## 规则与常量在 `godot/kn5/src/mesh.rs::apply_detail_cull`。
const LOD_DETAIL_CULL_PX := {
	"off": 0.0,
	"low": 6.0,
	"medium": 4.0,
	"high": 2.5,
}


## 把设置里的值解析成实际档位（`auto` / 非法值都落到平台默认）。
static func resolve_lod_level(requested: String) -> String:
	if LOD_THRESHOLDS.has(requested):
		return requested
	return LOD_MEDIUM if is_mobile() else LOD_OFF


static func lod_threshold_for(level: String) -> float:
	return float(LOD_THRESHOLDS.get(level, 0.0))


## 只有 `off` 不生成 LOD 数据；其余档位都生成，差别在切换阈值。
static func lod_generating_for(level: String) -> bool:
	return level != LOD_OFF


## 细碎几何裁剪阈值（像素）；`0` = 关闭。
static func detail_cull_px_for(level: String) -> float:
	return float(LOD_DETAIL_CULL_PX.get(level, 0.0))


## 是否按移动端档位渲染：真机走 feature / 系统名，桌面用 `VETTURA_FORCE_MOBILE=1` 强制，
## 让 `game/display_smoke.tscn` 与截图探针覆盖移动端分支。
static func is_mobile() -> bool:
	if OS.has_feature("mobile"):
		return true
	var os_name := OS.get_name()
	if os_name == "Android" or os_name == "iOS":
		return true
	return OS.get_environment("VETTURA_FORCE_MOBILE") == "1"


## 是否只是“桌面模拟移动端”（日志/调试用，真机返回 false）。
static func is_forced_mobile() -> bool:
	if OS.has_feature("mobile"):
		return false
	var os_name := OS.get_name()
	if os_name == "Android" or os_name == "iOS":
		return false
	return OS.get_environment("VETTURA_FORCE_MOBILE") == "1"


## 低端移动端按物理内存判定，可用 `VETTURA_MOBILE_LOW_END=0/1` 覆盖以便单机跑两档。
## `state()` / 设置页标签会频繁读取，而 `OS.get_memory_info()` 是系统调用，故缓存一次（`-1` 未判定）。
static var _low_end_cached := -1

static func is_low_end() -> bool:
	if not is_mobile():
		return false
	var override := OS.get_environment("VETTURA_MOBILE_LOW_END")
	if override == "1":
		return true
	if override == "0":
		return false
	if _low_end_cached >= 0:
		return _low_end_cached == 1
	_low_end_cached = 0
	if OS.has_method("get_memory_info"):
		var physical := int(OS.get_memory_info().get("physical", 0))
		if physical > 0 and physical < LOW_END_PHYSICAL_MEMORY:
			_low_end_cached = 1
	return _low_end_cached == 1


static func min_scale() -> float:
	return MOBILE_LOW_END_MIN_SCALE if is_low_end() else MOBILE_MIN_SCALE


static func target_width() -> float:
	return MOBILE_LOW_END_TARGET_WIDTH if is_low_end() else MOBILE_TARGET_WIDTH


static func fps_cap() -> int:
	return MOBILE_LOW_END_FPS_CAP if is_low_end() else MOBILE_FPS_CAP


## 当前湿度下的移动端阴影距离（米）。
static func shadow_distance(wetness: float) -> float:
	return lerpf(MOBILE_SHADOW_DISTANCE_DRY, MOBILE_SHADOW_DISTANCE_STORM,
		clampf(wetness, 0.0, 1.0))


## 只调 glow 级别权重，不动强度/阈值（由天气 wetness 决定，两边都写会互相覆盖）。
## 索引：`set_glow_level()` 是 0 基（0..6），对应资源里的 `glow_levels/1`..`glow_levels/7`。
static func apply_glow_levels(env: Environment, mobile: bool) -> void:
	if env == null:
		return
	var levels: Array = GLOW_LEVELS_MOBILE if mobile else GLOW_LEVELS_DESKTOP
	for index in levels.size():
		env.set_glow_level(index, float(levels[index]))


## 把移动端阴影档位写到太阳节点。`max_distance` 只在移动端接管；桌面继续由天气插值，
## 若一并改了会让桌面远景阴影变短。
static func apply_sun_shadow(sun: DirectionalLight3D, mobile: bool, wetness: float) -> void:
	if sun == null or not is_instance_valid(sun):
		return
	if not mobile:
		return
	sun.directional_shadow_mode = DirectionalLight3D.SHADOW_PARALLEL_2_SPLITS
	sun.directional_shadow_split_1 = MOBILE_SHADOW_SPLIT_1
	sun.directional_shadow_max_distance = shadow_distance(wetness)
	sun.shadow_bias = MOBILE_SHADOW_BIAS
	sun.shadow_blur = minf(sun.shadow_blur, 1.5)
