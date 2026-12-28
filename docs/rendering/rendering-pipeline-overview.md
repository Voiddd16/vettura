# 渲染层

本文描述 Vettura 的画面渲染层：渲染后端怎么选、天空/环境/后处理怎么叠、
AC 材质如何映射，以及哪些效果只在桌面 Forward+ 可用。

> 参考素材：`mods/imitate/acc-weatherfx-base`（CSP 天气/后处理 shader）与
> `mods/imitate/acc-shaders`（AC 原生 shader 参数语义）。Vettura 不运行
> CSP `.fx` / Lua，也不做运行时 shader 注入；这里是**同语义的原生近似**。

## 1. 后端：桌面 Forward+，移动端 Mobile

`project.godot`：

```ini
[rendering]
renderer/rendering_method="forward_plus"
renderer/rendering_method.mobile="mobile"
```

- **桌面（macOS / Windows / Linux）**：Forward+，完整屏幕空间效果；
- **Android / iOS**：Mobile，不把 SSAO/SSIL/SSR/体积雾带进 APK；
- `config/features` 标记为 `Forward Plus`；移动端由 `.mobile` 覆盖，导出脚本
  不需要改。

`game/render/render_quality.gd`（autoload `RenderQuality`）在启动时按后端给
`game_environment.tres` 的共享实例打开/关闭屏幕空间特性。**不要**把
`ssao_enabled` / `ssr_enabled` / `volumetric_fog_enabled` 直接写进 `.tres`：
Mobile 后端会对每个属性打印“仅 Forward+ 可用”的警告。

## 2. 天空

`game/render/sky.gdshader` 是程序化天空着色器：

- 大气渐变（天顶/地平线/地面）+ 太阳侧暖色地平线；
- 太阳盘 + 光晕（`LIGHT0_*`），夜间月亮；
- 云层从预生成的 `NoiseTexture2D`（FastNoiseLite fBm，256 seamless）
  采样，不再在每像素里跑 5 层 value noise；
- 桌面 4 次纹理采样（主云 + 细节 + 朝太阳采样 + 高层卷云），移动端只采 1 次；
- 夜间星空（三层哈希点阵）+ 低权重银河噪声；
- `WeatherRig`（`game/render/weather_rig.gd`）按 10 Hz 推进 `cloud_offset`，
  云连续缓慢移动（约 0.012/s，一个噪声周期约 5 分钟；以前 0.35/s 会让云
  几分钟跑完几十个周期，看起来像跟着车飞）；没有天气系统的
  大厅/车库由 `RenderQuality` 推进默认环境同一参数。10 Hz 的步进在噪声
  纹理上不到 1 像素，肉眼无差别，但天空 uniform 不会每帧触发 radiance
  cubemap 重算；
- 天空的 `process_mode = INCREMENTAL` 把辐射 cubemap 更新分摊到多帧，配合
  上面的 10 Hz 写入，辐射图有时间收敛，不再出现“每 0.5 s 跳一次”的卡顿。

天空资源在 `game_environment.tres` 里以 `ShaderMaterial` 形式挂到 `Sky`，
所有场景共享；`WeatherRig`（主游戏/大厅）duplicate 后按 wetness 改 uniform；
`WeatherVisuals`（ai_lap 探针的旧路径）仍保留同一套 uniform 接口。

## 3. 环境与后处理

`game_environment.tres` 的基线：

| 项 | 值 | 说明 |
| --- | --- | --- |
| tonemap | ACES（基线）/ AgX（WeatherRig 场景） | `game_environment.tres` 是 ACES；WeatherRig 在运行时切到 AgX 并插值白点/对比度 |
| exposure | 1.15 | ACES 下略提亮，避免画面发灰 |
| glow | screen blend / threshold 1.5 | 车灯、太阳盘、湿路高光 |
| adjustment | contrast 1.04 / saturation 1.0 | 很轻的色彩校正 |
| ambient | COLOR 2.0 | 4.7 的 `AMBIENT_SOURCE_SKY` 实测不亮，只能显式颜色 |
| fog | 默认关，天气开 | depth fog + height fog + aerial perspective |
| SSAO/SSIL/SSR | 桌面开 | 由 `RenderQuality` 打开 |

`game/render/post_fx.gd`（autoload `RenderFX`）在 3D 之后、HUD 之前挂
`CanvasLayer(-100)`：

- 桌面：`post_fx.gdshader`，暗角（0.22）/ 径向色散（0.0006）/ 胶片颗粒
  （0.012）/ 轻锐化（0.14）/ 可选桶形畸变；
- 移动端：`post_fx_vignette.gdshader`，只做一层**不读屏幕纹理**的径向暗角，
  避免 tile GPU 的全屏 framebuffer 读写。

因为层号低于 UI，按钮/文字不会被暗角或色散影响。可用
`VETTURA_POST_FX=0` 临时关闭做对比。预设：`subtle`（默认）/ `cinematic` /
`off`，通过 `RenderFX.set_preset()` 切换。

### 3.1 移动端档位

所有“移动端用哪一档数字”的常量集中在 `game/render/render_tier.gd`
（`class_name RenderTier`），其余模块只调用、不自己写数字 —— 以前这些值散在
`render_quality` / `weather_rig` / `display_pipeline` / `rain_system` 四处，
改一个忘一个就会出现“文档说 64 m、代码跑 120 m”。

| 项 | 桌面 | 移动端 |
| --- | --- | --- |
| 后处理 | 完整 ppfilter | 仅暗角（无 screen texture） |
| SSAO/SSIL/SSR/体积雾 | 开 | 关 |
| glow | 7 级 mip | **2 级 mip**（省 5 次整屏读写，车灯仍有柔光） |
| 天空云层 | 4 次噪声纹理采样 / 256 cubemap | 1 次采样 / 128 cubemap |
| 阴影 | 4 级 CSM / 120 m / 软阴影 / 4096² | **2 级 CSM / 64 m（雨天 48 m）/ 2048²** |
| 反射探针 | 带阴影 / 500 m | **不渲染阴影 / 220 m** |
| MSAA + AA | 窗口 4x+debanding；全屏 2x | **非低端 2x MSAA + FXAA；低端只留 FXAA** |
| debanding | 开 | **开**（天空/雾纯渐变，8 bit 不抖色就是色带） |
| 各向异性 | 8× | **4×** |
| 帧率上限 | 不限（V-Sync） | **60（低端 30）** |
| 3D 分辨率 | 全屏动态 35%~100% | **非低端 1920 px 起手 + 动态 80%~100%；低端 1600 px + 50%~100%** |
| 网格 LOD | 默认不生成（可在设置里显式打开） | **运行时生成（3.7），档位可调，默认「平衡」= 阈值 1.0** |
| HLOD 细节裁剪 | 随档位（默认关） | **投影 < 4 px 的小件不画（3.7.2），可调 0/6/4/2.5 px** |
| 可变速率着色 | 硬件支持时开（Apple GPU 不支持） | 同左（3.8），骁龙 888+/天玑 9000+/Mali-G615+ |
| 草 | low/medium/high/ultra 2500/9000/16000/22000；半径 78 m，近景层 26 m；手写 4/2/1 段 LOD | low/medium/high 800/3000/6000（ultra 回退 high）；半径 42/50/58 m，近景 14/18/20 m；草叶 1/1/2 段近景、1 段远景 |
| 湿路面 | SSR + 0.30 粗糙度 + 0.10 介电高光 | 无 SSR；0.22~0.24 粗糙度 + 0.20 介电高光，靠天空 cubemap 反射 |

上表里 **2048² / 4× / 128 聚簇元素 / LOD 阈值 1.0** 这几项是
`project.godot` 的 **feature override**（`rendering/.../xxx.mobile`），只在
带 `mobile` 特性标签的导出包里生效，桌面调试不受影响。

> 顺带修掉一个历史值：`textures/default_filters/anisotropic_filtering_level`
> 的枚举是 `0=关 / 1=2× / 2=4× / 3=8× / 4=16×`，旧值写的是 `8`，会被钳到
> **16×** —— 注释说 8×、实际跑 16×。现在桌面 3（8×）、移动 2（4×）。

### 3.2 移动端动态分辨率（像素预算）

手机是全场最需要动态分辨率的地方：tile GPU 对像素数近乎线性敏感，1080p~1440p
原生跑赛车场景是纯浪费带宽。旧实现在 `DisplayPipeline.apply_profile()` 里把
`dynamic` 写死为 `... and not mobile`，等于把唯一能救帧率的旋钮锁死了。

现在的策略：

- 开局按**像素预算**起手：3D 内部目标宽度 `RenderTier.MOBILE_TARGET_WIDTH`
  （非低端 1920 px，低端 `MOBILE_LOW_END_TARGET_WIDTH=1600 px`）：2400 px 宽手机
  起手 80%、2160 px 宽约 89%；真机对比 60% 双线性放大颗粒明显，且 Baku 在
  60%~100% 之间主要是顶点/提交受限，降到 60% 换不到帧率，因此非低端下限从
  60% 提到 **80%**；
- 之后按帧率在 **80%~100%**（低端 50%~100%）之间缓慢调整，采样 2 Hz、降档 1 s、
  升档 3 s，和桌面同一套状态机；想固定到 100% 可在设置里关掉动态分辨率、
  把「3D 分辨率」滑杆拉到 100%；
- 上采样器：移动端默认**双线性**。官方 Resolution scaling 文档写明 FSR 1.0
  / 2.2 只在 Forward+ 可用（Mobile 后端不支持），MetalFX 只对 Metal 设备且
  需要显式选；引擎在 `scaling_3d_scale < 1` 时会自动加负的 mipmap bias，
  纯缩放的纹理细节不像以前那么糊。想要更锐可以在设置里手动挑上采样器；
- `scaling_3d_scale` **只有一个主人**：`DisplayPipeline`。`RainSystem` 的雨量
  画质档位不再直接写 Viewport，而是调 `DisplayPipeline.set_scale_cap(0.85~1.0)`
  给一个上限；`GameSettings` 的「3D 分辨率」滑杆同样走这个接口。旧实现里
  两处直接赋值互相覆盖，谁最后写谁生效，移动端因此从来没真正跑过动态分辨率；
  静态（关动态分辨率）时 cap 只是上限：`scale = min(用户固定比例, cap)`，不会再把
  用户设的 80% 等固定比例盖回 100%；
- 帧率封 60（低端 30）：120/144 Hz 屏 + V-Sync 会让引擎全速出帧，发热降频后
  帧时间抖动比稳定 60 更难受。设置里的「动态目标」在移动端会夹到
  `RenderTier.fps_cap()`（60，低端 30），不再列出高于上限的 90/120/144 档
  （`RenderQuality._apply_frame_cap()`）。

### 3.3 全屏动态分辨率（桌面）

`canvas_items` 拉伸在 Retina/全屏下会把根视口放大到窗口的若干倍；直接按原生
全屏渲染会让 M1 这类 GPU 掉到 15 fps。`DisplayPipeline` 因此对**全屏**做 3D
动态分辨率：

- 3D 内部目标约为屏幕宽度的 90%（上限 2880），再按帧率在 35%~100% 之间
  缓慢调整；UI 与后处理仍在原生分辨率，不是整屏 720p；
- 上采样器可选手动/自动，默认 auto 在 macOS 用 **MetalFX Spatial**、
  其他 Forward+ 用 **FSR1**；设置里可显式切 FSR2、MetalFX Temporal，
  或（引擎补丁后）FSR3.1；
- 全屏 MSAA 固定 2x（窗口仍是 4x）；
- 全屏后处理切到性能模式：保留暗角/锐化，去掉几乎看不见的径向色散与桶形
  畸变，颗粒改为细粒度；
- 设置 → 画面可关闭「全屏自动分辨率」，改用「3D 分辨率」滑杆固定比例；
- 设置 → 画面 →「画面色彩」：**亮度 50%~200% / 对比度 70%~150% / 饱和度 0%~200%**
  的用户倍率写进 3D `Environment.adjustment_*`（只调 3D，不影响 HUD/菜单），由
  autoload `RenderFX.apply_environment_adjustment()` 把用户倍率叠在天气/雨/ExtraFX
  的基准上，设置变化即时刷新当前所有 Environment；默认 100%，存在
  `user://settings.cfg [video] brightness/contrast/saturation`；
- 动态分辨率的「目标 FPS」在移动端不超过 `RenderTier.fps_cap()`（60，低端 30）：
  设置页不再列出高于上限的 90/120/144 档；否则永远追不到目标、3D 会被压到 60% 下限
  再用双线性放大（画面颗粒/发糊）。需要画质优先可在设置里关掉动态分辨率、把 3D
  分辨率滑杆拉到 100%；
- 窗口尺寸被全屏切换写坏时（接近整屏/非法值）启动会自动回到 1280×720，
  避免下一次以超大窗口渲染导致帧率暴跌。

### 3.4 显示管线：上采样 / 动态分辨率 / VRS / XR

autoload `DisplayPipeline`（`game/render/display_pipeline.gd`）是所有这些
Viewport 显示状态的唯一入口。`RenderQuality` 只负责环境/天空/后处理档位，
不再直接写 `scaling_3d_mode` / `scaling_3d_scale` / `vrs_*`。

| 上采样器 | 可用条件 | Viewport 模式 |
| --- | --- | --- |
| `native` | 所有平台 | BILINEAR |
| `fsr1` | 非 headless、非 Compatibility | FSR |
| `fsr2` | 桌面 Forward+ | FSR2（时域） |
| `metalfx_spatial` | macOS/iOS + Metal + `RenderingDevice.SUPPORTS_METALFX_SPATIAL` | METALFX_SPATIAL |
| `metalfx_temporal` | macOS/iOS + Metal + `SUPPORTS_METALFX_TEMPORAL` | METALFX_TEMPORAL（时域） |
| `fsr3_1` | **魔改引擎**：Viewport 增加 `SCALING_3D_MODE_FSR3_1`，或 manifest 桥接 | 补丁枚举 / 引擎桥接 |

`auto` 策略（保守、优先稳定帧率）：

1. 有引擎补丁的 FSR3.1 就用 FSR3.1；
2. macOS/iOS 用 MetalFX Spatial（时域选项留给用户显式开）；
3. 其他 Forward+ 用 FSR1；
4. 移动端（Mobile 后端）用双线性 —— FSR1/FSR2 官方只支持 Forward+，
   MetalFX 需要用户显式开。

显式选择不可用的上采样器不会报错，运行时按 auto 回退并在日志里说明一次。
FSR 3.1 的补丁/扩展契约见 [`engine/README.md`](../../engine/README.md)。

**MetalFX/FSR 细节补偿**（参考 Apple WWDC22 10103 示例
`mods/imitate/ApplyingTemporalAntialiasingAndUpscalingUsingMetalFX`）：

- **纹理 LOD bias**：低分辨率输入如果仍按原分辨率 mip 采样会发糊。`DisplayPipeline`
  每帧按当前比例写 `Viewport.texture_mipmap_bias`：
  - Temporal（MetalFX Temporal / FSR2 / FSR3.1）：`log2(scale) - 1`；
  - Spatial（MetalFX Spatial / FSR1）：`log2(scale)`；
  - 0.67 比例 temporal ≈ **-1.58**（Apple 推荐公式），1.0 时 ≈ -1.0。
- **各向异性过滤 8x**：路面标线、护栏、树林在低角度下保持细节；
- **Temporal 轻锐化**：`RenderFX` 检测到时域上采样时把 unsharp 下限抬到 0.22，
  补偿 MetalFX 的柔化；Spatial/原生仍用预设值；
- **默认质量比例 0.8**：`AI_LAP_UPSCALER_SCALE` / `SHOT_SCALE` 默认 0.8；0.67
  留给性能档（1080p 输入 1296×729，0.8 为 1536×864）；
- **MSAA**：MetalFX Temporal/FSR2 与 3D MSAA 不兼容，引擎会关闭 MSAA；只有
  Spatial 才保留 2x/4x；
- **透明效果**：玻璃/粒子不写 motion vector，MetalFX 的 reactive mask 在 Godot
  4.8 尚未暴露；座舱玻璃重影明显时优先切 Spatial 或降低时域比例。挡风玻璃的
  屏幕空间折射已关闭，因为它会直接移动玻璃后的景物，与透明历史重投影无关。

**动态分辨率**：

- 每 0.5 s 采样一次 `Engine.get_frames_per_second()`；
- 低于目标约 10% 持续 1 s → 降 5%，冷却 1.5 s；
- 高于目标 1 FPS 持续 3 s → 升 5%，冷却 3 s；
- 目标 `dynamic_target_fps`：`0` = 自动（最高 60），`-1` = 跟随显示器刷新率，
  正数按 FPS；默认不追 120/144 Hz，避免赛车场景为高刷压分辨率；
- 时域上采样下限统一为 **0.67**（Apple MetalFX 示例把最小输入钳在 1280×720，
  1080p 即 0.67）；MetalFX Temporal 的驱动下限若更高则以驱动为准。0.5 的低分辨率
  历史缓冲即使把 mip bias 拉满也会明显发糊。

**VRS**：

- `auto`：XR 会话用 `VRS_XR`（由 `XRInterface` 提供每眼纹理）；桌面
  Forward+/Mobile 用 `VRS_TEXTURE`；否则关闭；
- `VRS_TEXTURE` 用 32×18 的中心清晰密度图：中心 1×1、中间 2×2、外围 4×4、
  上下边缘 2×4；`vrs_update_mode = ONCE`，静态纹理不产生每帧转换开销；
- 后端/会话不支持时设置页把选项标灰；硬件不支持时 Godot 会忽略该属性。

**XR**：`DisplayPipeline` 用 `XRServer.get_primary_interface()` 判断会话，
VRS 自动切 `VRS_XR`；动态分辨率仍作用于根 Viewport 的 3D 缩放。

**相关设置键**（`user://settings.cfg`，`video` 段）：

| 键 | 默认 | 说明 |
| --- | --- | --- |
| `upscaler` | `auto` | `auto/native/fsr1/fsr2/fsr3_1/metalfx_spatial/metalfx_temporal` |
| `vrs` | `auto` | `auto/off/texture/xr` |
| `dynamic_target_fps` | `0` | `0` 自动（≤60）、`-1` 跟随刷新率、正数 FPS |
| `fullscreen_adaptive` | `true` | 是否启用全屏动态分辨率 |
| `render_scale` | `1.0` | 关闭动态分辨率时的固定 3D 比例（50%~100%） |

调试：

```gdscript
print(DisplayPipeline.report())       # state + capabilities + 引擎扩展
print(DisplayPipeline.state())        # 当前 upscaler/scale/vrs/target
DisplayPipeline.refresh()             # 重新扫描 engine/mods 并探测能力
```

#### 3.4.1 调试：按原生分辨率出图

`VETTURA_RENDER_SCALE=1.0` 会跳过像素预算与动态分辨率，按窗口的原生像素渲染
（`display_pipeline.apply_profile()` 的早退分支）。验收小部件（后视镜、滑痕、轮胎印）
必须用它——默认全屏预算会把 2880×1800 渲在 40% 再上采样，细节全糊。

```bash
VETTURA_RENDER_SCALE=1.0 FX_SHOT_AT=1 FX_QUIT_AT=2 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 1280x720 \
  res://probes/fx_probe.tscn
```

### 3.5 视距与视锥剔除

Godot 会对每个 `MeshInstance3D` 自动做**视锥剔除**；赛道视觉按
`godot/kn5/src/merge.rs` 合并后，剔除单位是「材质 × 200 m 空间块」的批次
（约 1481 个，纽北），碰撞体是 Jolt 的静态三角网，**与视觉剔除完全独立**。

相机远平面是视锥的距离边界，`DisplayPipeline` 统一管理：

| 平台 | 视距 | 说明 |
| --- | --- | --- |
| 桌面 | 2500 m | `game/drive.tscn` 默认；2.5 km 处雾已遮住约 86% 远景 |
| Android / iOS | 1800 m | `DisplayPipeline.view_distance_m()` 自动切换 |

```gdscript
DisplayPipeline.apply_view_distance(camera)  # 相机进场景时调用一次
```

实测（M1 / 1280×720 / 纽北追逐视角）：

| far | draw call | 每帧三角形 | fps |
| --- | --- | --- | --- |
| 4000 m | ~1500 | 6.3M | 48 |
| 2500 m | ~1040 | 4.4M | 58 |
| 1800 m | ~950 | 4.1M | 60 |

> **不要按三角形再切空间块**：试过把每个三角形按质心分到 200 m 块，纽北的
> 批次从 1481 涨到 **10 208**（材质 × 沿整条赛道的块），Daytona 上
> 三角形反而从 1.2–1.5M 涨到 1.45–1.88M、fps 下降。长赛道几何的
> draw call/剔除粒度矛盾靠远平面解决更划算；真正需要更细剔除时应上
> 烘焙遮挡（occluder），而不是无限切块。

### 3.6 对照 Godot 官方 3D 优化文档逐条

来源：`tutorials/performance/optimizing_3d_performance`、`gpu_optimization`、
`occlusion_culling`、`visibility_ranges`。逐条核过一遍，**没做的也写清楚为什么**
—— 免得下次有人照着文档加一遍“优化”，结果只是多了一层开销。

| 文档条目 | 本项目做法 | 结论 |
| --- | --- | --- |
| 视锥剔除 | 引擎自动；相机远平面按平台 2500 / 1800 m（见 3.5） | 已用 |
| 遮挡剔除 | **不启用**。赛道是运行时从 KN5 拼出来的，没有可 `Bake Occluders` 的静态场景；遮挡剔除还要 CPU 侧 BVH（Embree）常驻，而赛车视角本来开阔，遮挡机会少。收益不抵风险（见 3.5 末尾的实测） | 不用 |
| 透明物体 | 车身玻璃、雨丝走 alpha blend；草在 Forward+/Mobile 走 alpha-to-coverage，移动 low/Compatibility 走 0.5 覆盖率硬裁剪；移动端雨量减半 | 已按可改的做 |
| LOD / 可见性范围 | 移动端运行时生成 LOD（3.7）：赛道合并批次 + 车模静态网格，阈值可调；HLOD 细节裁剪按屏幕投影像素数（3.7.2）；草用**手写草叶 LOD**（桌面 4/2/1 段，移动 2/1 或 low 档 1 段），按块内最近草叶距离保守降级；距离 dither 淡出（桌面 42→78 m，移动 28→42 / 34→50 / 38→58 m） | 已用 |
| Billboard / imposter | 未用。远景是合并后的赛道批次 + 雾，比贴片更容易保持一致 | 不用 |
| 自动实例化 | 需要同 mesh + 同材质。同一 KN5 里相同材质索引共享一个 `StandardMaterial3D`（材质缓存），但每条网格的 Mesh 都不同，实际很少触发；真正上量的地方（草、雨涟漪）用的是 MultiMesh | 已用 MultiMesh |
| 烘焙光照（LightmapGI） | 未用：赛道运行时加载，没有可预烘焙的场景；改用太阳 + 环境色 + 反射探针 | 不用 |
| 动画 / 蒙皮 | 车模无骨骼动画，只有轮胎/悬挂的节点变换 | 无此开销 |
| 大世界 | 单条赛道几十公里内 float32 足够，不需要 large world coordinates | 不用 |
| draw call / 材质复用 | 赛道视觉按「材质 × 200 m 块」合并（3.5）；贴图按内容哈希跨文件去重（纽北省 197 MB 显存） | 已用 |
| 像素成本 vs 顶点成本 | 移动端像素预算（3.2）不是万能旋钮：真机 Baku 在 80%~100% 帧率几乎不变，瓶颈更偏顶点/提交；60% 只换来糊和颗粒，因此非低端下限提到 80% | 已用 |
| 填充率 | 移动端两级 glow、无读屏后处理、雨量减半、非低端 1920 px / 低端 1600 px 预算 | 已用 |
| 纹理读取 | 天空移动端 1 次噪声采样；草图集单张；湿路面移动端不读屏幕纹理 | 已用 |
| 纹理压缩 | `import_etc2_astc=true`；移动端 4× 各向异性（桌面 8×） | 已用 |
| 后处理与阴影 | 移动端 2 级 CSM / 64 m / 2048² 阴影图、探针不渲阴影、glow 只 2 级（3.1） | 已用 |
| 移动端瓦片渲染 | 不读全屏 framebuffer（移动端暗角是纯叠加）；非低端实测 2x MSAA 单独不够，叠 FXAA 补着色/贴图闪烁（低端仍只留 FXAA） | 已用 |

仍然“只有桌面有”的：SSAO/SSIL/SSR/体积雾、7 级 glow、4 级 CSM、FSR1/FSR2
（官方明确只支持 Forward+）。移动端没有 TAA（Mobile 后端不支持），用 MSAA +
双线性缩放下的自动 mipmap bias 代替。

### 3.7 网格 LOD（移动端降面数）

官方文档的 LOD 一节说“使用网格的细节级别（LOD）在网格**导入时**自动处理”。
问题是本项目的几何全是**运行时**从 KN5 拼出来的 `ArrayMesh`：`add_surface_from_arrays`
只产出 LOD0，`mesh_lod_threshold` 调多少都是空转 —— 上一节把移动端阈值设成
2.0 其实一点作用都没有。

现在 `godot/kn5` 在移动端给运行时网格补上 LOD：

| 位置 | 内容 |
| --- | --- |
| `godot/kn5/src/mesh.rs` | `surface_from_arrays()`：索引数 ≥ 900（300 三角）的车/道具网格走 `ImporterMesh::generate_lods(25°, 60°)` |
| `godot/kn5/src/merge.rs` | 合并后的赛道批次同样生成 LOD（`build_with_lods`） |
| 开关 | `mesh::mesh_lod_enabled()`：`mobile` 特性为真时开；`VETTURA_MESH_LOD=0/1` 强制 A/B；`VETTURA_FORCE_MOBILE=1` 在桌面上模拟 |
| 空间块 | 移动端 `VETTURA_MERGE_BUCKET` 默认 **64 m**（桌面 200 m）。LOD 是按批次 AABB 中心算距离的，200 m 的块会出现“近处一段被当成远处”而降模 |

实测（M1 / 1280×720 窗口 / 移动端档位 / `scaling_3d_scale = 0.90` /
`RenderingServer.RENDERING_INFO_TOTAL_PRIMITIVES_IN_FRAME`）：

| 场景 | 网格 LOD | 每帧图元 | draw call | fps |
| --- | --- | --- | --- | --- |
| 比赛（纽北 + AI 车） | 关 | 10 450 454 | 3453 | 39 |
| 比赛（纽北 + AI 车） | **开（阈值 1.0）** | **2 092 297** | 3453 | **58** |
| 比赛 · 关阴影（诊断） | 关 | 5 466 052 | 2158 | 48 |
| 展厅（单车，阈值 1.0） | 关 / 开 | 3 539 524 | 841 | 60 |
| 展厅（单车，阈值 2.0） | 开 | 780 053 | 841 | 60 |

几条读出来的结论：

- **近景是主力开销**：相机远平面从 1800 m 收到 300 m，图元只掉 5%，说明远处的
  三角形本来就不多，`mesh_lod_threshold` 能省的只有“中远景”，这也是为什么
  阈值 2.0 时展厅（车占屏幕大半）才掉到 78 万 —— 那是把主角资产降模了。
- **阴影 pass 占约一半**（关掉太阳阴影 10.45 M → 5.47 M、39 → 48 fps）。1 级/2 级
  CSM、64 m/30 m 都试过，图元几乎不变：它画的是“阴影视锥里的全部网格”，
  跟分级数无关。要再省只能减少投影网格（视觉取舍，留给画质档位）。
- 所以移动端阈值保持**引擎默认 1.0**，只有中远景降模；比赛场景仍有 -80% 图元、
  +49% 帧率。
- **加载成本**：LOD 生成是 CPU 端 meshopt 简化，纽北合并阶段 1.5 s → 3.0 s
  （其中 1.3 s 是 LOD，475/1313 个批次）。只在载入赛道时付一次，桌面不开。
  真机更慢，若要更快就把 `LOD_MIN_INDICES` 调大（少生成一些小批次）。

#### 3.7.1 档位（设置 → 画面 → 几何细节）

档位同时决定**要不要生成 LOD 数据**和**切换阈值**（`Viewport.mesh_lod_threshold`，
`0` = 永远满细节）：

| 档位 | 生成 LOD | 阈值 | 说明 |
| --- | --- | --- | --- |
| `auto`（默认） | 移动端是 / 桌面否 | 1.0 | 移动端「平衡」、桌面「关闭」 |
| `off` | 否 | 0.0 | 最清晰、载入最快（比开着省 1.3 s） |
| `low` | 是 | 3.0 | 降模最积极，省面数优先 |
| `medium` | 是 | 1.0 | 引擎默认阈值（本轮实测 -80% 图元就是这个档） |
| `high` | 是 | 0.3 | 降模最保守，接近满细节 |

实现要点：

- 档位常量、标签、阈值映射都在 `RenderTier`（`LOD_ORDER` / `LOD_THRESHOLDS` /
  `LOD_DETAIL_CULL_PX`）；
- `RenderQuality._apply_mesh_lod()` 把阈值写 Viewport（**立即生效**），把生成
  开关和细节裁剪像素写 `ProjectSettings` 的 `vettura/mesh_lod` /
  `vettura/mesh_detail_cull_px`（**下次载入赛道/车模生效**）；
- 为什么走 `ProjectSettings` 而不是静态变量：每个扩展各链接一份 `godot/kn5`
  胶水库，进程内 `static` 是各 dylib 独立的 —— 在 `ext/kn5` 里置位，`ext/sim`
  的 `WorldBody` 读不到。`ProjectSettings` 属于引擎，两边共享；
- Rust 判定顺序：`VETTURA_MESH_LOD`（开发 A/B）> `vettura/mesh_lod` > 平台默认。

#### 3.7.2 HLOD：细碎几何的视距裁剪

同一档位还带一个 **visibility range**（Godot 文档里的 HLOD 机制），规则在
`godot/kn5/src/mesh.rs::apply_detail_cull`：

```
end = AABB 对角长度 × 514 / 目标像素      # 720p、FOV 70° 推出来的常数
只对 end ≤ 200 m 的物件生效
```

也就是“这个物件在这个距离上已经不足 N 个像素”——到那儿就不画了。车身面板、
看台、路面算出来是几百米到几公里，**不会**被裁；被裁的是螺栓、线束、内饰小件、
远处车辆的细节件。档位对应关系：`off` 0 px（关）、`low` 6 px、`medium` 4 px、
`high` 2.5 px。

为什么不用 AC 的 `lod_out` 来做这件事：那是“切到下一级几何”，而本项目只加载
一份几何，按它裁会让整块网格凭空消失（Daytona 看台悬空就是这么来的，见
`finish_instance` 的注释）。

实测（比赛场景，`VETTURA_MESH_LOD=0` 关掉网格 LOD，只开细节裁剪）：

| 档位 | 每帧图元 | draw call | fps |
| --- | --- | --- | --- |
| `off`（0 px） | 10 474 346 | 3453 | 38 |
| `medium`（4 px） | 10 181 043 | 3074 | 38 |
| `low`（6 px） | 9 636 235 | 2942 | 40 |

图元只降 3%~8%，但 **draw call 降 11%~15%** —— 省的主要是提交开销（移动端
CPU 侧更在意这个）。截图逐张对比过：AI 车、护栏、看台、路肩没有可见缺口。

### 3.8 可变速率着色（VRS）

`DisplayPipeline` 的 `vrs` 状态控制 3D 视口的着色率密度图（HUD 是 2D 画布，
不受影响）。设置 → 画面 → **可变着色率**：`自动 / 关闭 / 纹理 / XR`。

- **密度图**：`_build_vrs_texture()` 生成 128×72 的 foveated 图 ——
  中心 1×1（黑 `#000000`）、中间 2×2（`#555500`）、外圈 4×4（`#aaaa00`）、
  上下边缘 2×4（`#55aa00`）。颜色必须精确匹配官方映射，否则整图被当成一档；
- **为什么是 128×72**：文档说“超过 viewport/瓦片尺寸没有收益”，瓦片通常 8×8 px，
  1080p 下是 240×135 个瓦片；旧版 32×18 会让分区边界出现大块阶梯；
- `VRS_UPDATE_ONCE`：密度图是静态的，不需要每帧上传。

**支持矩阵**（官方《可变速率着色》原文，`_vrs_texture_supported()` 按此判定）：

| 项 | 结论 |
| --- | --- |
| 渲染后端 | Forward+ / Mobile 支持；Compatibility 不支持 |
| 桌面 GPU | NVIDIA Turing+、AMD RDNA2+、Intel Arc 独显；Intel 核显不支持 |
| 移动 SoC | 骁龙 888+、天玑 9000+、Mali-G615+ |
| **Apple GPU** | **全系不支持**（Metal 后端也没有 VRS 实现） |
| 与 MSAA 的关系 | 可以叠加（与部分文章说的“互斥”不同，官方明确写了可与 MSAA/FXAA/TAA/SSAA 组合） |

所以在 macOS（Metal）上日志会是 `vrs={ "texture": false }` + `vrs=off` —— 这不是
没做，是这台机器的 GPU 真的不支持；显式选「纹理」会打一条 warning 说明原因，
不会静默假装启用。真机上想确认是否生效：

```bash
adb logcat | grep -i "vrs\|variable rate"          # 或
godot --verbose --path . res://game/drive.tscn     # 桌面：会打印 VRS 调试信息与瓦片尺寸
```

官方在 RTX 4090 上测的收益是 1080p +10.7%、1440p +12.3%、4K +16.2%（越吃像素
越明显）；移动端因为分辨率低、瓦片大，收益通常更小，属于“硬件支持就白拿”的
一档，不支持的机器上开了也没有视觉差异。

## 4. 材质映射（KN5 → StandardMaterial3D）

`godot/kn5/src/convert.rs` 是纯数据层，`godot/kn5/src/material.rs` 写引擎属性。
与 AC 语义相关的关键点：

| AC | Godot | 备注 |
| --- | --- | --- |
| `txDiffuse` | ALBEDO | |
| `txNormal` / `txNormalDetail` | NORMAL / DETAIL_NORMAL | |
| `txDetail` | DETAIL_ALBEDO（MUL, UV2 + `uv2_scale`）+ DETAIL_MASK | 车漆涂装颜色的来源；遮罩见 4.1 |
| `txMaps` | AO 贴图 | AC 的 R 通道是 specular 强度，这里近似成遮蔽 |
| `ksSpecularEXP` | `roughness = sqrt(2/(exp+2))` | 路面类下限 0.6 |
| `isAdditive == 2` | clearcoat | 车漆单独清漆层 |
| `ksEmissive` + `txEmissive`/`txDiffuse` | EMISSION + emission texture | 车灯/屏幕/招牌保留贴图细节 |
| `ksWindscreen` / glass | ALPHA（无屏幕空间折射） | 避免座舱内窗外景物相对窗框错位；反射类仍按金属/电介质区分 |
| `ksTree` / `ksGrass` / `ksFlags` | 双面渲染 | 单面卡片从背面看不再消失 |

`ksPerPixelReflection` / `ksMultilayer_fresnel_nm` 的高光在加载时被压掉
（没有 AC 的 envmap，低粗糙度会反射成纯白）。湿路面由 `WeatherRig` 在运行时
换成 `wet_road.gdshader`，按统一 wetness 部分恢复介电高光并压低金属度，
避免太阳低角度反射成过曝白斑。

### 4.1 `txDetail` 必须带 `1 - diffuse.a` 遮罩

AC 的 `considerDetails`（`mods/imitate/acc-shaders/recreated/include_new/base/utils_ps.fx`）
是**带遮罩**的乘法，不是无条件相乘：

```hlsl
txDiffuseValue = lerp(txDiffuseValue, txDetailValue * txDiffuseValue, 1 - txDiffuseValue.a);
```

权重是 `1 - diffuse.a`：`diffuse.a == 1` 的地方 detail 完全不生效。Godot 的
detail 层本身不带这个遮罩，必须由 `godot/kn5/src/texture.rs` 的
`detail_mask_from_diffuse()` 把 `1 - diffuse.a` 烘成一张 L8 贴图接到
`detail_mask`（该参数采样 UV1 的 R 通道，正好对齐）。

漏掉遮罩的后果是实打实的 bug：BMW M4 GT3 的 `EXT_Carpaint_Inst` 涂装贴图
（`EXT_Skin.dds`，alpha 是二值遮罩）被 detail 槽里的碳纤维纹
`T_CarbonFiber_Twill_R.dds`（均值 0.13）无条件乘遍全身，整车涂装变成深灰
拉丝——看上去就像"外部涂装根本没加载"。

同理 `detail_uv_layer` 必须是 **UV2（枚举值 1）**，否则 `uv2_scale`
（= `detailUVMultiplier`）不生效，detail 纹理按 1:1 铺满整个 UV 空间，
碳纤维/alcantara 的编织纹理会直接消失。

排查提示：`AcCar` 属于 **sim 扩展**，它静态链接了自己那份
`vettura-godot-kn5`。只重编 `ext/kn5` 不会改变 `AcCar.instantiate()` 的行为，
必须同时重编 `ext/sim`。

### 4.1 赛道视觉的投影策略

赛道视觉模型（`ext/sim/src/world/track_models.rs`）不整体关投影，而是按材质分流：

| 类别 | 投影 | 原因 |
| --- | --- | --- |
| 路面/路肩/标线/草地/场坪/赛道胶/天空环/湿层 | 关 | 跨度数公里的近共面大网格，CSM 深度精度不足会自遮挡出条纹（acne） |
| 小道具（底面短边 <1.5 m 且高 <1 m） | 关 | shadow pass 每个 split 都要重画，锥桶/小旗的阴影不值得 |
| 看台/建筑/帐篷/房车/围栏/灯杆/赛道边车辆 | 按 KN5 `cast_shadows` | 没有接触阴影时，明亮地面上的结构会读成“悬空/离地有缝” |

判定纯函数 `keeps_shadow_in()` 有单测覆盖（路面/草地图层、纽北帐篷/看台、
湿层、小道具）。静态网格合并按「材质 × 投影标志 × 200 m 块」分组，分流不增加
draw call。车辆由 `VehicleBody` 自己投射，不受此策略影响。

## 5. 天气联动

主游戏/大厅用 `game/render/weather_rig.gd`（节点 `WeatherRig`，`WorldEnvironment`），
把 `vettura-track::Weather` 的 wetness/rain 合成**单一 `wetness` 标量**，再驱动：

- 天空 uniform：天色、云量、云色，外加 10 Hz 云漂移；
- 太阳：能量/色温/角直径/阴影距离/体积雾贡献，雨天压低高光；
- 环境：AgX tonemap、环境光、雾；Forward+ 才开 SSAO/SSIL/SSR/体积雾；
- 湿路面：把赛道 `StandardMaterial3D` 换成 `wet_road.gdshader`，按
  `RenderingServer.global_shader_parameter("wetness")` 统一驱动；
- ReflectionProbe：Mobile 用探针 cubemap 代替 SSR；桌面同时用 SSR；
- 车底接触阴影、灯杆/车灯自发光增强、RainSystem 的雨量/地面湿度。

`sync_from_world()` 由 `game/fx/weather_fx.gd` 以 5 Hz 调用；玩家手动
`set_weather()/debug_set_wetness()` 后 `manual_override` 生效，不再被物理天气覆盖。
8 秒 `move_toward` 渐变，不瞬切。

`probes/weather_visuals.gd` 是旧版天气视觉（ai_lap / desktop_probe 仍在用），
接口相同但只做天空/太阳/雾/轻量雨丝；`WeatherFX` 会优先复用场景里任何带
`sync_from_world` 的节点（即 `WeatherRig`），找不到才创建这个旧节点。

RainSystem 额外把湿路面材料改成更低粗糙度、恢复一部分 `metallic_specular`，
并在 Forward+ 下打开 SSR/体积雾；Mobile 仍用旧的低成本近似（见
`game/fx/rain/README.md`）。

雨丝本身参考 `acc-weatherfx-base` 的 Garg–Nayar 雨滴光度模型，并做了两轮
“去卡通化”：横向用二次方软剖面代替满 alpha 的矩形；纵向改成亮头 + 渐隐
拖尾；每滴按实例 scale 和世界位置散列改变长宽/亮度；默认 `shutter_time`
1/30 让拖影更接近真实雨丝；细/小雨滴占比提高、颜色从高饱和蓝白改为灰蓝。
参考 `acc-shaders/custom/rain/accRainDrops_ps.fx` 又补了深度软相交
（靠近车/路面时淡出）和边缘 Fresnel 环境反射色。

GrassFX v5 把“运行时草材质扫描”保留为骨架，实例生成改为**确定性分块 stream**：
24 m 块按固定种子生成一次，相机只加载/释放块，不再每次移动 9 m 清空重传全部
实例。每块分远景层（铺到 `fade_end`）与近景高密度层（`near_radius` 内淡出）；
实例数据用 `MultiMesh.buffer` 一次写入，风场 B 通道在撒点阶段做拒绝采样，所以
稀疏区真的少株、矮株，而不是在片元里把草缩没。程序化 128² 风场（64 m 一循环）
照旧由小整数晶格放大生成，R 风-宏观 / G 风-细节 / B 成簇 / A 枯草；顶点取 3 次
`textureLod`（风浪两采样 + 色斑/枯草共用一次），片元只采图集和做屏幕散列淡出。

草叶形态与光照在 v5 融合了风格化方案：根→尖渐变、根部假 AO、草尖随机褪色，
图集剪影底宽尖细；草叶高度由实例 Y 缩放给出（默认 0.12–0.35 m），宽高分开；
`INSTANCE_ID` 提供摆动相位/静态微倾（`gl_InstanceID` 不存在），`INSTANCE_CUSTOM`
选图集格并标记近景层。风浪 R 通道取有符号值（亮区顺风、暗区逆风）再叠 G 细节
和 `TIME` 驱动的 Flutter；根部不动，草尖按 `height²` 加权。圆柱 billboard、湿草
（global `wetness`，只变暗/去饱和/略贴伏）、双车推草保留；局部风格化草叶的
`root_tint`/`tip_tint` 等是线性空间乘色，避免再踩 sRGB 两次转换的坑。

车推草：最近的 2 辆车按车速给推倒强度（停着的车 0.45、高速封顶 1.1），半径
1.9 m；每帧只写 3 个 uniform。玩家/鼠标拨草是材质上的 `player_position` /
`player_push_radius` / `player_push_strength` 三个 uniform，由
`FxRuntime.set_grass_player_push()` 转发，不重建实例。

草叶 LOD 不用自动 Mesh LOD：草卡片只有 4~8 个三角形且是运行时 ArrayMesh，没有
可减面的 LOD 数据；自动 Mesh LOD 又按整个 MultiMesh 的最近 AABB 选级，会把整块
一起降档。这里手写 4/2/1 段网格，按块内最近草叶距离保守降级（块里还有草在阈值
以内就不降），远景不再额外提交 3 万株全赛道常驻层。移动 low 与 Compatibility
改用 `grass_blade_scissor.gdshader` 的 0.5 覆盖率硬裁剪，因为 Compatibility 的
MSAA 不支持 alpha-to-coverage；常规 Forward+/Mobile 走 `grass_blade.gdshader`。

## 6. 验证

```bash
# Rust 侧材质映射单测
cargo test --manifest-path ext/sim/Cargo.toml

# 桌面窗口看真实效果（会写 user://fx_probe.png）
/Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn

# 晴/雨对比
FX_RAIN=0 FX_WET=0 FX_SUN=1 FX_FOG=0 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn
FX_RAIN=0.85 FX_WET=0.9 FX_SUN=0.6 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn

# 车模预览 + 赛道追逐（会写 /tmp/.../vettura_shots/*.png）
/Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/desktop_probe.tscn

# 移动端后端冒烟：确认不打印 Forward+ 专属警告
/Applications/Godot.app/Contents/MacOS/Godot --headless --rendering-method mobile \
  --path . --quit-after 30 res://game/main.tscn

# 显示管线冒烟：能力探测 / 上采样回退 / 动态分辨率范围 / VRS 状态
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/display_smoke.tscn

# 移动端档位冒烟：像素预算 / 分辨率下限 / 2 级 glow / 帧率上限
VETTURA_FORCE_MOBILE=1 /Applications/Godot.app/Contents/MacOS/Godot --headless \
  --path . res://game/display_smoke.tscn
VETTURA_FORCE_MOBILE=1 VETTURA_MOBILE_LOW_END=1 /Applications/Godot.app/Contents/MacOS/Godot \
  --headless --path . res://game/display_smoke.tscn

# 桌面模拟移动端看画面（会真的按 1920 px 预算 + 2 级 CSM 渲染）
VETTURA_FORCE_MOBILE=1 /Applications/Godot.app/Contents/MacOS/Godot --path . res://game/drive.tscn
```

## 7. 与 rustyAC 的差异

`docs/rendering/rendering-vs-rustyac-comparison.md` 是逐项对照（材质/阴影/反射/天空/后处理/车辆/装饰/FX/平台），
`docs/references/rustyac-project-review.md` 是项目级的优点/缺点与取舍。
一句话：他们位级复刻 AC 的 D3D11 渲染器（跑玩家安装里的 `.fxo`），我们在 Godot Forward+ 上
按语义重建。**值得抄的**：车底假阴影用 mod 自带的 `body_shadow.png` +
`ambient_shadows.ini` 尺寸；**我们领先的**：后处理、雨/草/湿、移动端与 macOS。

## 8. 边界

- 不执行 CSP `.fx` / Lua，不做运行时 shader 注入；
- 云/星空/湿路面是程序化近似，不是 CSP WeatherFX 的逐像素复刻；
- 材质贴图来自用户本地 mod，不随游戏分发；
- 新增桌面效果必须先判断 `RenderingServer.get_current_rendering_method()`，
  或在 `RenderQuality` 里按后端开关，不能假设一定跑 Forward+；
- FSR3.1/帧生成属于引擎级能力，补丁与契约只放 `engine/`，不把引擎源码或
  native 二进制提交进仓库；运行时必须保留 stock 引擎回退路径。

## 参考资料

详见 [rendering-references.md](rendering-references.md)。
