# game/fx — 真实视觉 FX 运行时

把 `vettura-render` 的 `ext_config` 绑定记录和 `WorldBody` 天气，接到真实
Godot 场景。它不是 CSP `.fx` 运行时，而是**原生 GDScript 效果近似实现**。

## 使用

把 `fx_runtime.tscn` 放到 `WorldBody` 同级（或任意场景根下）：

```gdscript
var fx := load("res://game/fx/fx_runtime.tscn").instantiate()
add_child(fx)
```

`FxRuntime` 会自动等待 `WorldBody` / `VehicleBody` 生成，然后：

- 扫描 track / car 的 `extension/ext_config.ini`；
- 读 `AcVisualCompat.inspect_json()` 的 `ext_config.records`；
- 按模块创建下面的 FX；天气从 `WorldBody.get_weather()` 以 5 Hz 同步
  （雨量/湿度以秒计，5 Hz + 值死区足够，避免每帧跨语言读取和重写环境）。

也可以手动：

```gdscript
fx.attach(world, [car], camera)
```

## 模块

| 文件 | 效果 | 数据来源 |
| --- | --- | --- |
| `skid_marks.gd` | 滑痕：MultiMesh 环形缓冲（2200 段 / 0.25 m 一段 / 离地 0.02 m / alpha 随滑移），`VehicleBody` 的滑移与接地驱动 | `wheel_contact` / `max_wheel_slip_ratio` |
| `rain/rain_system.gd` | Mobile 3D 雨：双层 GPUParticles 雨丝、湿材质、水花、MultiMesh 涟漪、可选屏幕雨痕 | `RAIN_FX` / 天气 |
| `grass_fx.gd` + `grass_blade.gdshader` | 按 GRASS_MATERIALS 三角形 / SurfaceMap 分块铺草 + 图集草卡片 + 世界空间噪声风场 + 车推草 + alpha-to-coverage 软边 + 湿草变暗 | `GRASS_FX` + track mesh + 天气 |
| `lighting_fx.gd` | `LIGHT_SERIES` / `EMISSIVE_LIGHT` / `LIGHT_POLLUTION` → Omni/SpotLight3D；赛道/车辆记录分开搜，车灯跟随网格 | `LIGHTING*` records |
| `particles_fx.gd` | `SMOKE_*` / `PARTICLES_*` → GPUParticles3D | particle records |
| `brake_disc_fx.gd` | 刹车盘温度 → emission | `BRAKE_DISC*` + `brake_temperature_c()` |
| `tyres_fx.gd` | `TYRES_FX_CUSTOMTEXTURE_*` → 轮胎贴图（含 zip） | tyre records |
| `extra_fx.gd` | Bloom/tonemap/adjustment，高画质 SSAO/SSIL | `EXTRA_FX*` |
| `weather_fx.gd` | 复用 `probes/weather_visuals.gd` | `WorldBody` 天气 |

## 质量与开关

`FxRuntime` 导出：

- `enable_rain` / `grass` / `lighting` / `particles` / `brake_disc` / `tyres` /
  `extra` / `weather`
- `quality`：`off` / `low` / `medium` / `high` / `ultra`

湿材质默认最多 1400 个 surface；草 medium 9000（相机局部，62% 进 26 m 近景层）、high 16000、ultra 22000 + 全赛道底色 30000；灯光最多 48 盏。
雨：low/medium/high = 2500/10000/16000 粒，桌面 Forward+ 再 ×2（high = 32000），
移动端按渲染方式 ×0.5；雨丝按 0.34/0.48/0.62 m 标定长度画，发射盒 24–48 m。
草叶淡出到撒点半径（桌面 78 m / 移动 57 m），边界用 dither dissolve，不是均匀 alpha 渐变。
这些是 v1 的移动端安全上限，后续按真实性能数据调。草地/雨天的取色与依据见
[`docs/rendering/rendering-references.md`](../../docs/rendering/rendering-references.md)。

### 每帧预算

- 天气同步 5 Hz；刹车盘发光 20 Hz；赛道灯光能量 4 Hz（值不变不写）；
- 雨系统的灯光/粒子/雾/屏幕叠层 5~10 Hz 刷新，干燥天气直接跳过整条更新；
- 草的表面采样按 1.25 m 网格筛候选点（`WorldBody.surface_sample_at`，一次
  同时返回类型编号与高度），避免每株做一次字符串格式化 + 两次跨语言查询；
  需要 A/B 时设 `VETTURA_GRASS_TIMING=1` 打印单次重建耗时。
- 草的风/成簇/枯草用一张 setup 时生成的 128² 可平铺噪声场（64 m 一循环），
  顶点 2 次 `textureLod`、片元 3 次采样，不在着色器里算 hash；车推草每帧只写
  3 个 uniform（最近两辆车），不重建实例。

## 验证

```bash
# 桌面上看雨/草/水花（会写 fx_probe.png）
/Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn

# 换赛道/车
FX_TRACK=res://mods/fn_nurburgring FX_LAYOUT=auto \
  /Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn
```

```bash
FX_TRACK=res://mods/fn_nurburgring FX_LAYOUT=auto FX_QUALITY=high \
  /Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn
```

headless 也能跑通脚本与数据链路，但没有像素输出。

## 边界

- 不执行 CSP `.fx` / Lua；
- 不保证 1:1 CSP 视觉；这里是“同语义的原生近似”；
- 雨/湿路面/挡风玻璃雨滴是程序化近似，不是 CSP RainFX 的逐像素复刻；
- 车漆/轮胎贴图来自用户本地 mod，不能随游戏分发。
