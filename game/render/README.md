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
| `sky.gdshader` | 程序化天空：大气渐变、太阳/月亮、两层云、夜间星空、雷暴云内闪光 |
| `weather_rig.gd` / `weather_rig.tscn` | 天气渲染桥：消费 `VisualWeatherModel.derived()`，驱动天空/太阳/雾/曝光/湿路面/ReflectionProbe/每辆车一份的接触阴影；雷暴频率驱动的确定性闪光；10 Hz 云漂移 |
| `visual_weather_model.gd` | `class_name VisualWeatherModel`：时间层（太阳高度/方位）× 天气层（云/降水/风/雾/温压湿/雷暴）→ 渲染派生量；模板仅为参数快照；地表湿度带记忆 |
| `weather_studio.gd` | F10 天气工作台：精确 `HH:MM:SS`、6 个语义总控、可折叠的连续物理参数、模板/保存/读取；仅视觉，不写物理 |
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

## 连续视觉天气模型（Time × Weather）

`VisualWeatherModel` 不按 `clear/rain/storm` 分支，底层是连续参数：

- **时间层**：`time_of_day_s`、`day_of_year`、`latitude_deg` → 太阳高度/方位、白昼/黄昏/夜间权重；
- **天气层**：云量、云层光学厚度、云底高度、降雨强度、雨滴直径、下落速度、降雪比例、风速/风向、阵风、能见度、湿度、气温、气压、闪电频率；
- **派生**：太阳能量 / 实际辐照、天空渐变、云层亮暗面、雾密度/空气透视、曝光、glow、雨量、星月可见度、雷暴闪光；
- **地表记忆**：视觉 `wetness` 由降雨升湿、日照/风/湿度蒸发变干；与 `WorldBody` 物理 `wetness` 独立，工作台只改画面，不改操控。

`Clear/Rain` 等只是完整参数快照（`PRESETS`）。载入后继续拖任意总控/高级滑块，状态自然成为自定义，不强制归类。

### 基础总控与高级参数

| 基础控件 | 映射 |
| --- | --- |
| 云量 | 覆盖度 + 光学厚度/云底高度曲线 |
| 雨势 | 0–80 mm/h 非线性曲线 + 雨滴直径/下落速度联动 |
| 风力 | 0–35 m/s 曲线 + 阵风强度 |
| 风向 | 0–360° 连续（最短路径不在这里混时间） |
| 雾气 | 50–0.05 km 能见度曲线 + 湿度下限 |
| 雷暴 | 0–30 次/分钟闪电频率 + 云/雨/风下限 |

高级面板直接写物理量；基础映射和高级参数共享同一个 `VisualWeatherModel`，没有第二套简化数据。

### 工作台

场景中有 `WeatherRig` 时，`F10` 打开/关闭右侧工作台（headless 不创建 UI）。

- 时间：拖动到任意秒、`HH:MM` / `HH:MM:SS` 精确跳转、暂停/1×/10×/60×/300×；
- 基础：6 个连续总控；
- 高级：云/降水/风/能见度/温压湿/闪电/地表湿度原始参数；
- 模板：6 个起点；保存/读取 `user://weather_studio.json`；恢复默认。

环境变量：`VETTURA_WEATHER_PRESET=clear_noon|golden_hour|overcast|rain|storm|fog_night`、`VETTURA_TIME=<秒>`、`VETTURA_TIME_SCALE=<倍率>`。

### 冒烟

```bash
godot --headless --path . -s res://game/render/weather_model_smoke.gd
godot --headless --path . -s res://game/render/weather_studio_smoke.gd
```
