# 渲染对照：rustyAC vs 我们

> 2026-12-13 核对 [rustyAC](https://github.com/thesupersupersigma/rustyAC) 的
> `docs/port/renderer_core.md`、`renderer_scene.md`、`renderer_car.md`、`renderer_leftovers.md`、
> `docs/atlas/renderer.md` 与 `crates/rustyac-render/src`（GPL-3.0-or-later，只读行为），
> 对照本仓库 `docs/rendering/rendering-pipeline-overview.md`、`game/render/`、`game/fx/`。
>
> 用途：分清**路线差异**（不必追）和**我们真的缺**（可以补）。
> 项目级的优点/缺点与“能拿走什么”见 [`rustyac-project-review.md`](../references/rustyac-project-review.md)。
>
> ⚠️ 更正（同日）：本文件第一版按 `docs/port/renderer_scene.md`（Task 22 时的状态）写了
> “他们后处理/AA/镜子/滑痕没做”——**过时了**。v1.1.9 的 README 明确这些在 Windows 上都已逐像素一致，
> 下面各表已按当前状态修正。教训：他们的 `docs/port/*` 是**每个 task 当时**的记录，不是现状；
> 现状以 README 的 “What works” + `docs/platform_differences.md` 为准。

## 0. 一句话

两条根本不同的路线：

- **rustyAC**：位级复刻 AC 自己的 **D3D11 渲染器**——直接从玩家的 AC 安装里加载
  `system/shaders/win/*.fxo`（72 个着色器 / 216 个文件）、材质、`cubemap_model.kn5`，
  按 `acs.exe` 的命令顺序重放，目标是**每帧命令表逐行一致、像素逐字节一致**。
- **我们**：在 **Godot 4.8 Forward+ / Mobile** 上按 AC/CSP 语义**重建**——自己解 KN5/DDS、
  自己写 `.gdshader`、自己用 `ext_config.ini` 驱动参数，**不需要玩家装 AC**。

一句话的后果：他们赢在“和原作一模一样”，我们赢在“能跑在 macOS arm64 / Android / 没有 AC 的机器上”。

## 1. 规模与形状

| | rustyAC | 我们 |
| --- | --- | --- |
| 渲染实现 | `crates/rustyac-render` **约 7000 行 Rust**（kgl/scene/material/shader/lighting/sky/car/cubemap…） | `game/render` + `game/fx` **6316 行 GDScript** + **31 个 `.gdshader`（1596 行）**；`render/src` 另有 3721 行 Rust，只做 `ext_config` 解析与兼容报告，不画东西 |
| 着色器来源 | AC 的 72 个编译产物（`_vs.fxo` / `_ps.fxo` / `_meta.ini`，含 `ALPHATEST/SKINNED/PARTICLE` 元数据） | 自写 31 个 + Godot 内建 PBR；AC 材质被**映射**到 `StandardMaterial3D` |
| 常量缓冲 | 4 个系统 CB（camera 0 / per-object 1 / lighting 2 / shadow 3），提交顺序固定 | Godot 内建（`MODEL/VIEW/PROJECTION`、`INV_VIEW`、全局 `wetness` 等） |
| 一帧的 pass | cube map → 3 张阴影图 → 不透明 → 天空 → 透明 →（Windows）YEBIS 后处理 | Godot：深度预pass → 阴影(4/2 级) → 不透明 → 天空 → 透明 → 后处理 |
| 每帧命令量 | 3400–6300 个 D3D 命令（21+27 帧序列实测） | 不做命令级统计；我们量的是帧时间与 draw call |
| 目标帧率 | 离屏 122–199 fps（软件光栅/WARP 的 oracle 只用来比对，不是性能基准） | 桌面 60 fps 目标；移动端像素预算 + 动态分辨率 + MetalFX/FSR 上采样 |
| 平台 | Windows x64(D3D11)、Linux x64(Vulkan)、浏览器(WebGPU) | macOS arm64、Android（APK）、桌面 |
| 依赖 | **必须**有玩家自己的 AC 安装（shader/贴图/模型都从那里读） | 自带 KN5/DDS 解析，mod 目录即可 |

## 2. 逐项对照

### 2.1 材质与着色器

| 维度 | rustyAC | 我们 |
| --- | --- | --- |
| 材质语义 | 原生：AC 的 `.fxo` 直接跑，`Material::apply` 按 shader 变量逐个绑 | 映射表（`docs/rendering/rendering-pipeline-overview.md` §4）：`txDiffuse→ALBEDO`、`txNormal→NORMAL`、`txDetail→DETAIL_ALBEDO`、`ksSpecularEXP→roughness=sqrt(2/(exp+2))`、`isAdditive==2→clearcoat`、`ksEmissive→EMISSION` |
| 丢掉的东西 | — | `ksPerPixelReflection`/`ksMultilayer_fresnel_nm` 的高光被**压掉**（没有 AC 的 envmap，低粗糙度会反射成纯白）；`txMaps` 的 R（specular 强度）当 AO 用 |
| alpha test / 双面 | 由 `.fxo` 元数据处理（ALPHATEST/SKINNED） | `ksTree/ksGrass/ksFlags` 双面；草用 `alpha_to_coverage` 而不是 `discard` |
| 运行时改写 | 无（AC 也不改） | `WeatherRig` 把赛道 `StandardMaterial3D` **换成 `wet_road.gdshader`**，按统一 `wetness` 压 albedo / 降 roughness / 抬 specular |
| CSP 材质扩展 | **不实现**（CSP 层标 L/XL，未移植） | `ext_config.ini` → `FxConfigPatch`（`SHADER_REPLACEMENT_*`、`TEXTURE_OVERRIDE_*`、`EMISSIVE_*`…），能覆盖材质/贴图参数 |

### 2.2 光照与阴影

| 维度 | rustyAC | 我们 |
| --- | --- | --- |
| 太阳 | 从 `SUN_ANGLE` + 赛道 `lighting.ini` + `weather.ini`/`colorCurves.ini` 复刻 AC 的曲线；`SunAnimator` 随比赛时间走 | `WeatherRig` 在 dry/storm 两个端点之间线性插值（`sun_energy/color/angular_distance/shadow_*`），8 s 过渡 |
| 阴影级联 | AC 原生 **3 级**，`SHADOW_MAP_SIZE` 来自 `video.ini`；阴影 pass 用专用 `ksShadowGen` / `ksShadowGenAT` / `ksShadowGenSKIN` | Godot CSM：桌面 **4 级**、移动 **2 级**（`render_tier.gd`）；投影按材质分流（路面/草/小道具关，看台/建筑/灯杆开），见 `docs/rendering/rendering-pipeline-overview.md` §4.1 |
| 车底阴影 | **`CarFakeShadow`**：读车目录的 `body_shadow.png` + `tyre_0..3_shadow.png`，尺寸取 `data/ambient_shadows.ini [SETTINGS] WIDTH/LENGTH`（默认 2.0×4.0），带 `height_gain` / `ambient_gain`；没有贴图时从车下 10 m 渲染 512² 车身 + 4×64² 轮胎剪影 | 程序化圆角矩形 SDF（`contact_shadow.gdshader`）按车模 AABB 定尺寸、跟地面法线、按光照方向偏移；**没有用 mod 自带的 `body_shadow.png`** |
| 接触阴影 | 无（AC 靠上面的假阴影 + 阴影图） | Godot 4.8 屏幕空间 contact shadow + 我们自己的车底 blob |
| CSP Smart Shadows / 彩色阴影 / VAO 补丁 | 不实现 | 不实现（VAO 只解析不烘） |

### 2.3 反射

| | rustyAC | 我们 |
| --- | --- | --- |
| 来源 | **载入时烘一张静态 cubemap**：`content/objects3D/cubemap_model.kn5`（或赛道自己的）+ 天空，`CubeMapRenderer::render` 只跑一次 | `ReflectionProbe`（240×70×240，按 `probe_refresh_interval` 刷新）+ 桌面开 SSR；移动端湿天切到 probe |
| 动态性 | 无（CSP 的逐帧重投影/局部 cubemap 未移植） | 有（probe 周期刷新 + SSR 逐像素），但精度/时滞不如真 cubemap |

### 2.4 天空、云、雾

| | rustyAC | 我们 |
| --- | --- | --- |
| 天空 | 复刻 AC 的**半球网格 + 天空 shader**，颜色来自 weather preset | 自写**程序化天空 shader**（`weather_visuals.gd` / `sky` shader），色/云量/云色随 `wetness` 插值 |
| 云 | 40–50 张**面向相机的 billboard**，按 AC 的随机种子摆放，慢速漂移，镜子和反射里也有 | shader 里的程序化云噪声（无 billboard 层），10 Hz 漂移 |
| 雾 | `weather.ini` 的雾参数 + 天空影响 | `fog_density/aerial/sky_affect/light_color` + Forward+ 体积雾（湿天开） |

### 2.5 后处理 / 抗锯齿

| | rustyAC | 我们 |
| --- | --- | --- |
| 色调映射 | AC 的 **YEBIS** 也移植了：每种 AC 自带滤镜、每档设置都逐像素一致（只有黑白/棕褐在极端回放变焦下的 airy disc 例外）。**仅 Windows/D3D11**——Linux、macOS、浏览器完全没有后处理 | Godot **AgX** + `glow` + `adjustment`；全平台都有，但只有一套调色/眩光，没有色差/DOF/God rays |
| 抗锯齿 | MSAA / FXAA / 动态模糊都在（README 的渲染器条目） | MSAA 2×（移动端按档）+ **上采样**（MetalFX/FSR1/FSR2，`scale` 由像素预算算，这台机 2880×1800 → 0.40） |
| 全屏后处理链 | YEBIS（Windows） | `game/render/post_fx.gd`（bloom/tonemap/adjustment，`EXTRA_FX*` 驱动） |

> 这一格是**他们强**：YEBIS 的 122 个参数逐像素复刻，我们只有 AgX + glow。我们的优势只在“全平台都有”和“有上采样/动态分辨率”，Linux/macOS/浏览器那边他们干脆没有后处理。

### 2.6 车辆

| | rustyAC | 我们 |
| --- | --- | --- |
| LOD | 按 `lods.ini` 加载 4 个 LOD 文件（`_lod_b/c/d`），按距离切车身/座舱 | KN5 合并时**生成** LOD（`kn5 merge: LOD generated for 323/804 batches`）+ Godot `mesh_lod_threshold` |
| 轮 | 轮毂 + **模糊轮**（按轮速换贴图）、悬架摆臂（`SuspensionAvatar`）、方向盘、skinned mesh、`.ksanim` 动画（F2004 那类） | 只做转向 + 自转（`bind_wheels` + `apply(steer, spin)`），无摆臂/模糊轮/方向盘动画 |
| 车漆 | AC 原 shader（clearcoat、envmap、多层） | `isAdditive==2` 映射成 clearcoat，反射靠 probe/SSR |
| 车底阴影 | `CarFakeShadow`（见 2.2） | 程序化 blob |

### 2.7 场景装饰

| | rustyAC | 我们 |
| --- | --- | --- |
| 看台人群 | **最多 28,800 个**面向相机的 billboard，位置用 AC 的随机种子固定 | 没有（看台是烘焙贴图） |
| 赛道胶（racing line） | `DynamicTrackManager` + cube map 的两个 groove handler，随圈数变深 | 有 `groove` 表面数据（`track module ... groove=true`），视觉上没做 |
| 动态物（锥桶/广告牌/热气球） | 做了（AC 的渲染器原本不画，rustyAC 补上） | 靠 KN5 静态模型 |
| 后视镜 | 普通镜 + `[MIRROR] HQ=1`（采样数 = `AASAMPLES`，看得到烟/玻璃/火焰），镜面用 AC 自己的 `ksMirror` | **没有实现**：座舱视角没有后视镜（全仓只有 KN5 转换里的一个镜像矩阵单测） |

### 2.8 FX（雨 / 草 / 粒子 / 滑痕）

| | rustyAC | 我们 |
| --- | --- | --- |
| RainFX / GrassFX | **完全没有**（CSP 层，自己评估表里标 XL/L 未移植） | 自写近似：`game/fx/rain/`（双层雨丝、湿材质、水花、涟漪、屏幕雨痕）、`grass_fx.gd`（按草材质三角形撒点 + 图集草卡片 + 风场 + 车推草） |
| 轮胎烟 / 滑痕 | **未移植** | `particles_fx.gd`（`SMOKE_*`/`PARTICLES_*`）、滑痕数据在 `track`/`world` 侧 |
| 刹车盘发光 / 车灯 | **未移植** | `brake_disc_fx.gd`（温度→emission）、`lighting_fx.gd`（`LIGHT_SERIES`/`EMISSIVE_LIGHT`→Omni/Spot） |

### 2.9 CSP 兼容

| | rustyAC | 我们 |
| --- | --- | --- |
| 态度 | 明确“不跑 CSP”，把 CSP 的 section/键当**观测对象**写进 `docs/csp/*` | 解析 `ext_config.ini`（约 20 类 section）→ 参数/材质覆盖/FX 报告；**不执行** `.fx`/Lua |
| 结果 | 装 CSP 的赛道在他们那儿只剩原版材质 | 装 CSP 的赛道在我们这儿能吃到一部分参数（草/雨/灯/粒子/贴图替换） |

## 3. 我们明显落后的三处（都是可修的）

1. **车底阴影没用真贴图**。AC/rustyAC 用的是车目录里现成的 `body_shadow.png` +
   `tyre_0..3_shadow.png`，尺寸读 `data/ambient_shadows.ini [SETTINGS] WIDTH/LENGTH`，
   还有 `height_gain`（离地越高越淡）和 `ambient_gain`。我们现在是一块程序化 SDF 圆角矩形，
   形状和图集都不对。**mod 里这些 PNG 是现成的**，换成贴图是最直观的提升。
2. **分辨率**。这台机器 2880×1800 上按像素预算渲染在 **40%** 再 MetalFX 上采样，
   锐度天然不如他们原生渲染 + 无 AA。要么把桌面预算调高，要么给“质量优先”档关掉上采样。
3. **车辆细节层级**。轮毂模糊贴图、悬架摆臂、方向盘、`lods.ini` 四档——这些是“看着像不像 AC”
   的大头，我们现在只有整车的 Godot LOD。
4. **后视镜根本没有**。他们有普通镜和 HQ 镜（`MirrorTextureRenderer` + `ksMirror`）；我们
   `CAMERA_COCKPIT` 有座舱视角却没有镜子，这对赛车游戏是个硬缺口，不是画质问题。

## 4. 他们缺 / 我们不必追的

- **后处理只在 Windows**：Linux/macOS/浏览器没有 YEBIS（`docs/platform_differences.md`），我们在所有平台都有 AgX/glow/上采样。
- **没有 CSP 图形层**：雨/草/湿/灯/粒子这些 CSP 模块他们一个都没有，靠原版材质硬撑。
- **平台**：没有 macOS、没有 Android、没有 arm64；必须装 AC。
- **CSP**：RainFX/GrassFX/ParticlesFX 一个都没有；我们的雨/草/湿/灯已经能跑。
- **位级一致**：他们的 oracle（命令表 + 像素逐字节比对）是**验证方法**，不是画面目标——我们追的是“看着像”，不必追命令表。

## 5. 结论

| 问题 | 答案 |
| --- | --- |
| 为什么他们画面更“像 AC” | 他们跑的是 AC 自己的 shader 和材质参数；我们是映射 + 近似 |
| 为什么我们能跑手机/macOS | 我们不依赖 AC 安装，也不依赖 D3D11 |
| 谁的画面更好 | 材质精度、阴影、YEBIS 后处理、镜子、人群他们赢（都是原版复刻）；雨/草/湿/CSP 近似、全平台后处理、上采样我们赢。综合：他们更“精确”，我们更“广” |
| 最值得抄的一条 | `CarFakeShadow` 的贴图 + `ambient_shadows.ini` 尺寸，直接补上“车贴地”的最后一环 |
| 最不值得抄的一条 | 位级复刻命令表——那是他们的验证手段，代价是绑死 AC 安装和 D3D11 |
