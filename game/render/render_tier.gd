class_name RenderTier
extends RefCounted
## 渲染档位的唯一判定点：谁是移动端、移动端用哪一档数字。
##
## 为什么单独一个文件：
## - `OS.has_feature("mobile")` 只有真机包为 true，桌面 headless 冒烟永远
##   走不到移动端分支；`VETTURA_FORCE_MOBILE=1` 让同一条路径在桌面上也能跑，
##   移动端档位改完至少能被冒烟测试证伪一次。
## - 阴影距离、glow 级别、3D 分辨率下限这些数字原本散在 `render_quality` /
##   `weather_rig` / `display_pipeline` / `rain_system` 四处，改一个忘一个
##   就会出现“文档说 64 m、代码跑 120 m”这种对不上的情况。
##
## 这里只放**常量与判定**，不放任何状态，方便静态调用；真正写 Viewport /
## Environment 的仍然是对应模块。

## 移动端 3D 内部渲染的目标宽度（像素）。
##
## 手机横屏普遍 1920~2400 px 宽，赛车场景的像素成本与分辨率接近线性；
## 1600 px 已经比 1080p 高一档，放大到屏幕上看不出软化，却省掉 30%~45%
## 的像素着色。低于这个宽度的屏幕（平板/低端机）不缩放，避免反向放大。
const MOBILE_TARGET_WIDTH := 1600.0
const MOBILE_MIN_SCALE := 0.60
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

## glow 的每一级 = 一次全屏降采样 + 上采样。桌面 7 级把光晕铺得很宽；
## 移动端只留 2 级：车灯/太阳仍有柔光，但省掉 5 次整屏读写，
## 在 tile GPU 上这是最划算的一刀（比关掉整个 glow 好看得多）。
const GLOW_LEVELS_DESKTOP := [0.0, 0.35, 0.55, 0.42, 0.28, 0.14, 0.0]
const GLOW_LEVELS_MOBILE := [0.0, 0.30, 0.30, 0.0, 0.0, 0.0, 0.0]

# ---------------------------------------------------------------- 网格 LOD 档位

## 网格 LOD 档位（设置 → 画面 → 几何细节）。
##
## 两个量一起决定：
## - **是否生成 LOD 数据**（`lod_generating_for`）：关掉就不跑 meshopt 简化，
##   载入更快，但之后没有低模可切；
## - **切换阈值**（`lod_threshold_for`）：`Viewport.mesh_lod_threshold`，
##   `0` = 不切 LOD（永远满细节），越大越早降模。
##
## `auto` 随平台：移动端 `medium`（生成 + 阈值 1.0），桌面 `off`
## （不生成 —— 桌面几何量吃得下，没必要多付载入时间）。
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

## 细碎几何的视距裁剪（geometry visibility range = 文档里的 HLOD 机制）。
##
## 值 = “屏幕投影不足这么多像素就不画”。`0` = 关闭。
## 只有小物件（AABB 对角 < ~1.5 m）会落到 200 m 以内，车身面板/看台/路面
## 不受影响 —— 规则与常量在 `godot/kn5/src/mesh.rs::apply_detail_cull`。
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


## 是否按移动端档位渲染。
##
## 真机走 feature / 系统名；桌面上用 `VETTURA_FORCE_MOBILE=1` 强制，
## 让 `game/display_smoke.tscn` 与截图探针能覆盖移动端分支。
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


## 低端移动端：物理内存不足阈值。可用 `VETTURA_MOBILE_LOW_END=0/1` 覆盖，
## 方便在一台机器上把两档都跑一遍。
##
## `state()` / 设置页标签会在每次分辨率变化时读这个值，所以结果缓存一次
## （`-1` 未判定）；`OS.get_memory_info()` 是系统调用，没必要 2 Hz 问一次。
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


static func fps_cap() -> int:
	return MOBILE_LOW_END_FPS_CAP if is_low_end() else MOBILE_FPS_CAP


## 当前湿度下的移动端阴影距离（米）。
static func shadow_distance(wetness: float) -> float:
	return lerpf(MOBILE_SHADOW_DISTANCE_DRY, MOBILE_SHADOW_DISTANCE_STORM,
		clampf(wetness, 0.0, 1.0))


## 只调 glow 的级别权重，不动强度/阈值 —— 那两个由天气（wetness）决定，
## 两边都写就会互相覆盖。
##
## 注意索引：`Environment.set_glow_level()` 是 0 基（0..6），对应资源里的
## `glow_levels/1`..`glow_levels/7`；上面的数组因此也是 0 基。
static func apply_glow_levels(env: Environment, mobile: bool) -> void:
	if env == null:
		return
	var levels: Array = GLOW_LEVELS_MOBILE if mobile else GLOW_LEVELS_DESKTOP
	for index in levels.size():
		env.set_glow_level(index, float(levels[index]))


## 把移动端阴影档位写到实际的太阳节点上。
##
## `max_distance` 只在移动端接管；桌面继续由天气（DRY/STORM 的
## shadow_distance）插值，改了会让桌面的远景阴影变短。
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
