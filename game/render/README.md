# game/render — 渲染层

画面渲染的“全局配置 + 后处理 + 天空”。与 `game/fx/` 的分工：

- `game/render/`：所有场景共享的渲染基线（后端档位、天空、环境、屏幕后处理）；
- `game/fx/`：赛道/车辆级效果（雨、草、灯光、粒子、刹车盘、轮胎）。

## 文件

| 文件 | 作用 |
| --- | --- |
| `render_tier.gd` | `class_name RenderTier`：移动端判定（`VETTURA_FORCE_MOBILE` 可强制）与移动端档位常量（非低端像素预算 1920 px / 分辨率下限 80%，低端 1600 px / 50%，阴影 2 级/64 m、glow 2 级、帧率上限、探针距离）。**其余模块只调用，不自己写数字** |
| `render_quality.gd` | autoload `RenderQuality`：按 Forward+/Mobile 打开或关闭 SSAO/SSIL/SSR/体积雾参数；glow 级别、AA/debanding（非低端 2x MSAA + FXAA、低端只留 FXAA）、移动端帧率上限；推进默认环境的云层漂移；把上采样/动态分辨率/VRS 委托给 `DisplayPipeline` |
| `display_pipeline.gd` | autoload `DisplayPipeline`：FSR1/FSR2/MetalFX/FSR3.1 能力探测与选择、动态分辨率（目标 FPS 在移动端夹到 `RenderTier.fps_cap()`）、VRS 纹理/VRS_XR、引擎扩展 manifest |
| `post_fx.gd` | autoload `RenderFX`：桌面完整后处理；移动端只挂廉价暗角；统一合成画面色彩（亮度/对比度/饱和度）到 `Environment.adjustment_*` |
| `post_fx.gdshader` | 桌面：暗角、径向色散、胶片颗粒、轻锐化、可选桶形畸变 |
| `post_fx_vignette.gdshader` | 移动端：不读屏幕纹理的径向暗角 |
| `sky.gdshader` | 程序化天空：大气渐变、太阳/月亮、两层云、夜间星空 |
| `weather_rig.gd` / `weather_rig.tscn` | 天气状态机：wetness 驱动天空/太阳/雾/湿路面/ReflectionProbe/每辆车一份的接触阴影（逐帧跟随、按地面法线躺平），10 Hz 云漂移 |
| `wet_road.gdshader` | 湿路面：albedo/normal/AO + 统一 wetness 的粗糙度/反射 |
| `car_mirror.gd` + `mirror_glass.gdshader` | 后视镜：4:1 的 `SubViewport` 纹理（384×96，high 档 MSAA + far 800 m），镜子相机排除整车层，车模 `MIRROR_*` 材质替换成镜面 shader |
| `contact_shadow.gdshader` | 车底接触阴影：每辆车一份、逐帧跟随、按地面法线躺平（倾斜赛道）、圆角矩形 SDF，尺寸取车模 AABB；强度 0.58（干）→ 0.86（湿），中心按光照方向水平偏移——雨里方向光阴影被削弱，这是主要的贴地线索 |

环境资源是工程根目录的 `game_environment.tres`（`project.godot` 的
`environment/defaults/default_environment`）。**屏幕空间特性的 enabled 开关
不要写进 `.tres`**，否则 Android 的 Mobile 后端会刷“仅 Forward+ 可用”警告；
统一由 `render_quality.gd` 在运行时处理。

## Godot 4.8 的引擎级开关（在 `project.godot`，不在 `Environment` 上）

| 键 | 桌面 | 移动端 | 作用 |
| --- | --- | --- | --- |
| `rendering/lights_and_shadows/contact_shadow/enabled` | on | off（`.mobile` override） | 屏幕空间接触阴影：方向光在 1 m 内按深度补一层短阴影，补车胎/路肩/护栏「贴地」的最后那一两厘米；与 `contact_shadow.gdshader`（车底跟随贴图，几何无关的近似）互补 |
| `rendering/lights_and_shadows/multi_bounce_occlusion/enabled` | on | off | 多次反弹 AO 近似：AO 结果带环境色反弹，亮路肩/白线旁边的墙和车身底面不再「一压就死黑」。比调 `ssao_intensity` 更保细节 |

两者都是渲染器**初始化时**读的 `ProjectSettings`，运行期再写不会重配渲染器，
所以只能落在 `project.godot`；用 `.mobile` feature override 关掉移动端，
Android 既不刷警告也不付这份带宽。这跟上面「.tres 里不写开关、运行时按后端分支」
是两条不同的路径：`Environment` 属性可以运行期改，引擎级开关不行。

`RenderQuality` 启动日志会打印实际生效值（含 `override.cfg` 覆盖后的结果）：

```text
[render-quality] method=forward_plus ssao=true ssr=true bounce_ao=on contact_shadow=on ...
```

A/B 对照：在工程根临时放 `override.cfg`，跑完删掉。

```bash
cat > override.cfg <<'EOF'
[rendering]
lights_and_shadows/contact_shadow/enabled=false
lights_and_shadows/multi_bounce_occlusion/enabled=false
EOF
SHOT_DIR=/tmp/track_off SHOTS="sf:-150,12,120:150,5,-84" \
    godot --path . res://probes/track_shots.tscn
rm override.cfg
```

`probes/track_shots.tscn` 固定机位截图，差异应集中在几何与地面的接触边
（看台排椅、护栏立柱底部、建筑墙角）；出现整屏噪点或大块暗晕才是没吃住，
该把对应开关退回 `false`。

## 整屏后处理的像素预算（实测）

M1 / 2880×1800 全屏 / 纽北 + 4 车（`drive.tscn`，动态分辨率已到 0.35 下限）：

| 配置 | GPU 帧时间 | FPS |
| --- | --- | --- |
| 默认（完整后处理 + 4.8 两个新效果） | 21~24 ms | 39~44 |
| 关掉 `RenderFX` | 17.7~22.5 ms | 42~53 |
| 换成廉价暗角 shader（不读屏幕纹理） | 比完整档少 ~1.3 ms | — |
| 关掉 SSAO+SSIL+SSR | 少 ~2.0 ms | +2.7 |
| 关掉 4.8 的接触阴影 + 多次反弹 AO | 无差异（噪声内） | — |

结论：前端（2D 画布 ≈2.1 ms + 整屏后处理 ≈2.2~3.4 ms）占一帧的 20%~25%，其余是 3D。
`scaling_3d_scale` 只压 3D，压不到后处理——所以 `post_fx.gd` 自己在窗口超过
12 MP（≈5K）时退到只做暗角的廉价档（`VETTURA_POST_FX_MAX_PIXELS` 可覆盖阈值，
0 = 永不降档）。4K（8.3 MP）仍保留完整档：它还要靠锐化补偿 3D 上采样。

> 坑：`Viewport.get_texture().get_size()` 在 `canvas_items` 拉伸下报的是**画布空间**
> 尺寸（窗口 × 拉伸系数，也就是设计分辨率 × 拉伸系数²），不是帧缓冲像素数。
> 全屏 2880×1800、基准 1280×720 时它报 6480×4050（2.25×），但实测后处理开销对应的
> 是窗口像素量级（5.2 MP），不是 26 MP。判断开销请用 `DisplayServer.window_get_size()`。

## 调试

```bash
# 关闭后处理做 A/B
VETTURA_POST_FX=0 godot --path . res://probes/fx_probe.tscn

# 强制移动端后端，确认没有桌面专属警告
godot --headless --rendering-method mobile --path . --quit-after 30 res://game/main.tscn

# 桌面模拟移动端档位（像素预算 / 2 级 glow / 2 级 CSM / 帧率上限）
VETTURA_FORCE_MOBILE=1 godot --path . res://game/drive.tscn
VETTURA_FORCE_MOBILE=1 VETTURA_MOBILE_LOW_END=1 godot --path . res://game/lobby.tscn

# 显示管线冒烟（上采样回退 / 动态分辨率 / VRS 状态 / 移动端档位）
godot --headless --path . res://game/display_smoke.tscn
VETTURA_FORCE_MOBILE=1 godot --headless --path . res://game/display_smoke.tscn
```

运行期查看/切换：

```gdscript
print(DisplayPipeline.report())
DisplayPipeline.set_upscaler("fsr2")   # 写 settings.cfg，RenderQuality 立即应用
DisplayPipeline.set_vrs("texture")
DisplayPipeline.set_dynamic(true, 60)
DisplayPipeline.set_scale_cap(0.85)   # 画质档位给的分辨率上限（移动端唯一的写入口）
```

运行期切换后处理预设：

```gdscript
RenderFX.set_preset("cinematic")   # off / subtle / cinematic
RenderFX.set_parameters({"vignette_strength": 0.1})
```

## 边界

- 不把 CSP `.fx` / Lua 搬进运行时；
- 后处理层低于 UI，避免给 HUD 做暗角；
- 移动端用单独的无屏幕采样暗角 shader，带宽留给 MSAA/雨/草；
- 新增桌面效果必须按 `RenderingServer.get_current_rendering_method()` 分支。

详见 [`docs/rendering/rendering-pipeline-overview.md`](../../docs/rendering/rendering-pipeline-overview.md)。
