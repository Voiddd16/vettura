# AC 渲染：外部参考与草地/雨天事实

> 2026-12-13 核对 rustyAC 仓库文档 + 本地 Daytona / Nürburgring 实测的结果。
> 目的是回答两件事：**AC/CSP 真实怎么算草和雨**、**我们这边为什么看着不对**。
> 实现现状见 [`fx-architecture.md`](../fx/fx-architecture.md) 与 [`../../game/fx/README.md`](../../game/fx/README.md)。

> 更完整的 CSP 配置体系与官方资料索引见 [`../plans/csp-support.md`](../plans/csp-support.md)。

## 结论先行

1. **rustyAC 里没有 GrassFX / RainFX 的实现可抄。** `crates/rustyac-render/src` 有
   car/scene/sky/particles/skid 等模块，没有 `grass.rs` / `rain.rs`；它自己的 CSP 移植
   评估表里，GrassFX 标 **L（大工作量）**、RainFX 标 **XL**，两者都写 "none"（未移植）。
   它对我们的价值是**行为图谱**：把 CSP 的 section 名、键名、默认值、热更新语义公开了。
2. **我们的雨不是没生成，是被可见度公式压成了 0。** `RainSystem` 一直在跑（16000 粒），
   `rain_drop.gdshader` 的 `alpha = … max(light − bg, 0) …`：阴雨天 `bg` 全程偏亮，
   差值恒为 0 → 整屏雨丝透明。天空一亮就“雨没渲染”，这是唯一真因。
3. **草是两次 sRGB→线性 + 淡出带和撒点半径没对齐。** 图集自己转了线性、采样器又按
   `source_color` 转一次，草比脚下草皮暗三四倍（远看一条黑带）；`fade_end=74` 而撒点
   半径 78 m，最后 4 m 没有过渡，边界是一刀切。

> 逐项对照（材质/阴影/反射/后处理/车辆/平台）见
> [`rendering-vs-rustyac-comparison.md`](rendering-vs-rustyac-comparison.md)。

## 参考项目

### rustyAC — 保留（AC 原版行为的对照基准，禁止拷代码）

- 仓库 <https://github.com/thesupersupersigma/rustyAC> · Rust · 44★ / 5 fork
- 2026-10 建仓，**2026-12-12 仍在推送**；自家说法是 “AC（`acs.exe` 1.16）的逐位重写”。
- **许可证要看 `LICENSING.md`，不要看 GitHub 侧栏**：侧栏识别成 `Apache-2.0`，但 README
  写的是 “**GPL-3.0-or-later for the game and the physics**, MIT OR Apache-2.0 for the
  small standalone libraries and tools, BSD-3-Clause for the ODE port”。仓库根目录同时
  放 `LICENSE-GPL` / `LICENSE-APACHE` / `LICENSE-MIT`，所以侧栏按 Apache 识别。
  渲染器属于 “the game”，**仍然按 GPL 对待：只读行为，不拷代码**。
- 可用的部分：`docs/csp/rendering_config.md`（8.4 万字符，逐模块列 section/键/default/
  热更新行为）、`docs/csp/rendering_content.md`（shader program 名单、材质族）、
  `docs/port/*.md`（移植边界与截图）。这些是**观测记录**，不是引擎源码。
- 平台：Windows x64（D3D11）/ Linux x64（Vulkan）/ 浏览器（WebGPU）。macOS、Android、
  ARM 都没有产物——对我们的 macOS-arm64 + Android 目标没有可执行物料。

## CSP 语义 → 我们的对应

| CSP（rustyAC 文档里的观测） | 语义 | 我们的实现 |
| --- | --- | --- |
| `[GRASS_FX] GRASS_MATERIALS` | 只有列出的材质三角面上长草 | `grass_fx.gd::_is_grass_material`，按材质名/节点名匹配 |
| `ORIGINAL_GRASS_MATERIALS` | 保留原草皮贴图、只在上面加草叶 | 我们**总是**保留原贴图，只压 8% 亮度 |
| `OCCLUDING_MATERIALS(_ALPHA)` | 遮挡判定，给草做“不长在人造物上”的剔除 | 未做（靠三角形法线 up 分量粗筛） |
| `SHAPE_SIZE` / `SHAPE_TIDY` / `SHAPE_CUT` | 草丛尺寸、整齐度、割草高度 | `BLADE_WIDTH/HEIGHT` + 每株随机 scale/歪斜（`SHAPE_TIDY` 近似） |
| `TEXTURE` / `[GRASS_FX_TEXTURE_GROUP_n] PIECE_n / *_CHANCE` | 图集 + 变体权重 | `TEXTURE`/`TEXTURE_GRID`/`texture_group_*_chance` 已读；无 `PIECE_n` 矩形 |
| `[GRASS_FX_AREA_n]` / `MASK_*` | 区域/掩码裁剪 | 未做（只按材质） |
| `ac.configureGrassShading`（来自天气 style） | **草的着色随天气走** | `grass_blade.gdshader` 读全局 `wetness`：变暗 + 去饱和 + 偏冷 |
| `[RAIN_FX] PUDDLES_MATERIALS`（99/100 个赛道有） | 哪些材质积水 | 单一 `wetness` + 噪声 mask，**没有按材质分类** |
| `SMOOTH_MATERIALS` / `ROUGH_MATERIALS` / `SOAKING_MATERIALS` | 湿滑程度分类 | `wet_road.gdshader` 一套 PBR 参数走完 |
| `LINES_MATERIALS` / `STREAM_EDGE_n` / `PUDDLES_MESHES` | 车辙线、水沟、积水网格 | 未做 |
| wetness 电影：**涨 0.005/s、干 0.0002/s**（`base-schedule`） | 湿膜时间常数（≈200 s 湿透、≈5000 s 干透） | 直接取 WorldBody 的 wetness 目标值，8 s 线性过渡 |
| rain haze / `RAIN_OCCLUSION`（逐车烘） | 雨雾散射、车身遮挡雨丝 | 未做（只有距离雾） |

## 这次改了什么

实测环境：Daytona roadcourse + BMW M4 GT3，`FX_QUALITY=high`，`rain=0.85 / wetness=0.9`，
`FX_SHOT_AT=13`（天气过渡 8 s，4 s 时 wetness 才到一半，按稳态验收要看 12 s 之后）。

| 文件 | 症状 | 根因 | 修法 |
| --- | --- | --- | --- |
| `game/fx/rain/rain_drop.gdshader` | 暴雨一帧都看不见雨丝 | `alpha` 乘 `max(light − bg·0.85, 0)`，阴天 `bg` 亮 → 差值恒 0 | 改成**双向对比度**（亮背景前雨丝是被吃暗的灰线）+ 覆盖度模型（`coverage 0.06..0.34`），新增 `rain_amount` 参与 |
| 同上 | 单根像白粉笔，短到只有十几个像素 | 长度 = `|v|·T`（60 fps ≈ 0.1 m）；alpha 再乘 `τ/T`（≈0.015）靠 `exposure_gain=7` 硬拉 | 长度取 `max(|v|·T, drop_length)`（标定 0.36 m，掉帧时物理项接管）；`exposure_gain` 语义改为亮度总增益，默认 1.0 |
| `game/fx/rain/rain_system.gd` | 雨“零星几根” | 1.6 万粒摊在横向 44–80 m 的盒子里 ≈ 0.1 粒/m³ | 发射盒收到 24–48 m（密度 ×2.5）、桌面 Forward+ 粒子 ×2、雨丝收细（7–12 mm）、`drop_length` 作为独立 uniform 下发 |
| `game/fx/grass_fx.gd` | 草比脚下草皮暗一大截，远看黑带 | 图集 `srgb_to_linear()` + 采样器 `source_color` = 转两次 | 只转一次并抬到阴天草地反照率（×2.4）；地形草皮只压 8%；新增 `ground_tint`（草贴图平均色）让草叶和地面同色相 |
| 同上 | 远处草边界是一条直线 | `fade_end=74` < 撒点半径 78 m，末端没有过渡 | `fade_end` 对齐撒点半径（桌面 78 / 移动 57），起点 42/32 |
| 同上 | `ultra` 实例数日志只有真值一半 | `_count_placed` 里多除了一次 2 | 修正 |
| `game/fx/grass_blade.gdshader` | 草读成“深色纸片/针床” | 根部压暗 0.5 + 叶尖 `(1.05,0.94,0.75)` 染黄 | 根部 0.28、叶尖只轻微暖偏；淡出带改成按屏幕像素散列 dither dissolve（边界化成颗粒） |
| `game/render/wet_road.gdshader` | 湿路面直接黑成一块，没有反光 | 自带 `*_wet` 材质的赛道，albedo 线性值只有 0.04–0.06，平方后 → 0.002 | 改乘 0.68 + 下限 0.008，让水膜还能接住 SSR/天空反射；标线额外压暗 0.72 |
| `probes/fx_probe.gd` | 只能跟车拍，没法固定机位看草/看雨 | — | 新增 `FX_SHOT_CAM="x,y,z:lx,ly,lz"`、`FX_SHOT_AT`、`FX_QUIT_AT`，并打印车坐标 |

## 验收

```bash
# 暴雨稳态（13 s 时截图），固定机位看草
FX_CAR=res://mods/bmw_m4_gt3_acc FX_QUALITY=high FX_SHOT_AT=13 FX_QUIT_AT=15 \
  FX_SHOT_CAM="-34,1.7,-4:-52,0.4,-9" \
  /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 1280x720 \
  res://probes/fx_probe.tscn

# 换真草地赛道（纽北 GP 全程有草）
FX_TRACK=res://mods/fn_nurburgring FX_LAYOUT=auto FX_CAR=res://mods/bmw_m4_gt3_acc \
  FX_QUALITY=high /Applications/Godot.app/Contents/MacOS/Godot --path . \
  --resolution 1280x720 res://probes/fx_probe.tscn
```

判据：雨丝整屏均匀、单根半透明、有长短抖动；草与脚下草皮同色相、边界是颗粒不是直线；
湿路面在雨天能看到天空/SSR 的反射而不是纯黑。

## 还没做的（按性价比排）

1. **按材质分类湿地**：`[RAIN_FX] PUDDLES/SMOOTH/ROUGH/SOAKING/LINES_MATERIALS` →
   逐材质给 roughness/specular/积水阈值。现在一个 `wetness` 打天下，赛道自带
   `*_wet` 材质的差异被抹平。
2. **湿膜时间常数**：涨 0.005/s、干 0.0002/s 才是 AC 的观感（雨停后路面要几十分钟才干）。
   我们现在跟着 WorldBody 的 wetness 目标值走 8 s 线性过渡。
3. **积水网格 / 水沟**（`PUDDLES_MESHES`、`STREAM_EDGE_n`）：有几何就能做真正的镜面积水。
4. **rain haze**：暴雨时远景对比度会被雨幕压掉，现在只靠距离雾。
5. 车身湿（wet car）+ 挡风玻璃雨滴（`enable_screen_drops` 默认关）。
