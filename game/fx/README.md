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

给草传鼠标/玩家位置（最小调用；假设上面的 `fx` 已保存为成员变量，相机用当前 Camera3D）：

```gdscript
# screen_pos 是鼠标在视口中的坐标；相机自己取当前 Camera3D。
func _on_mouse_moved(screen_pos: Vector2) -> void:
	var cam := get_viewport().get_camera_3d()
	if cam == null or fx == null:
		return
	var from := cam.project_ray_origin(screen_pos)
	var dir := cam.project_ray_normal(screen_pos)
	var hit: Variant = Plane(Vector3.UP, 0.0).intersects_ray(from, dir)
	if hit != null:
		fx.set_grass_player_push(hit as Vector3, 1.0, 2.2)
```

`set_grass_player_push(world_pos, strength, radius)` 只写共享材质的
`player_position` / `player_push_strength` / `player_push_radius` uniform，
不重建实例、不增加逐株数据。中途离开时调 `strength = 0` 即可收掉拨草。

## 模块

| 文件 | 效果 | 数据来源 |
| --- | --- | --- |
| `skid_marks.gd` | 滑痕：MultiMesh 环形缓冲（2200 段 / 0.25 m 一段 / 离地 0.02 m / alpha 随滑移），`VehicleBody` 的滑移与接地驱动 | `wheel_contact` / `max_wheel_slip_ratio` |
| `rain/rain_system.gd` | Mobile 3D 雨：双层 GPUParticles 雨丝、湿材质、水花、MultiMesh 涟漪、可选屏幕雨痕 | `RAIN_FX` / 天气 |
| `grass_fx.gd` + `grass_blade.gdshader`（另有 `grass_blade_scissor.gdshader` 低端外壳，公共实现 `grass_blade_common.gdshaderinc`） | 运行时草材质扫描 → 确定性分块流式撒草（远景层 + 近景高密度层）→ 手写 4/2/1 段草叶 LOD；圆柱 billboard、图集、世界噪声风场、有符号风浪、Flutter、车推草、玩家推草、湿草变暗 | `GRASS_FX` + track mesh / SurfaceMap + 天气 |
| `lighting_fx.gd` | `LIGHT_SERIES` / `EMISSIVE_LIGHT` / `LIGHT_POLLUTION` → Omni/SpotLight3D；赛道/车辆记录分开搜，车灯跟随网格 | `LIGHTING*` records |
| `particles_fx.gd` | `SMOKE_*` / `PARTICLES_*` → GPUParticles3D | particle records |
| `brake_disc_fx.gd` | 刹车盘温度 → emission | `BRAKE_DISC*` + `brake_temperature_c()` |
| `tyres_fx.gd` | `TYRES_FX_CUSTOMTEXTURE_*` → 轮胎贴图（含 zip） | tyre records |
| `extra_fx.gd` | Bloom/tonemap/adjustment，高画质 SSAO/SSIL | `EXTRA_FX*` |
| `weather_fx.gd` | 复用 `probes/weather_visuals.gd` | `WorldBody` 天气 |

## 草地的结构与预算

草地按 24 m 块按固定种子生成一次，实例数据用 `MultiMesh.buffer` 一次写入
（每株 20 个 float：12 个行主序变换 + 4 个颜色 + 4 个自定义数据），相机移动
不再清空重传所有草。

- **远景层**：每个有草块都有，密度 `(1 - NEAR_SHARE)`，铺到 `fade_end`；
- **近景层**：只在内圈块存在，密度由近景占比与环形面积换算（约是远景的 10–13 倍），按 `near_radius` 在
  `near_blend` 内淡出；
- 有草块按 `FIELD_TILE = 64 m` 的风场 B 通道在撒点阶段做拒绝采样，并限制
  稀疏区的草高；因此疏密/高矮是真实实例数和缩放，不是片元里“缩没”；
- 每块按到相机的最近距离做**保守 LOD**：块内只要还有一株没到阈值，整块就
  不降段，避免近草被提前降档。近→中→远是 4/2/1 段（顶点 10/6/4、三角形
  8/4/2）；移动端只有 2/1 段，low 档只有 1 段。
- 所有淡出由着色器按每株 3D 距离做，超出 `fade_end` 或近景圈外的株在顶点
  阶段塌缩为零面积三角形，不进入片元；块节点还有保守的 visibility range 做
  第一层裁剪。**不使用自动 Mesh LOD**（它按整个 MultiMesh 的最近 AABB 选级，
  对一株 6 三角形的草卡片既没有减面数据，也会把整块一起降级）。

草叶着色器全部风场计算在 `vertex()`：宏观风浪读 R（有符号：亮区顺风、暗区
逆风）＋细节读 G，Flutter 用 `TIME`+`INSTANCE_ID` 相位；根部权重、假 AO 和
渐变共用归一化高度 `UV.y`（根 0、尖 1）。每株实例有独立草高（0.12–0.35 m）
和簇宽，颜色明暗/枯草随机走实例颜色和 custom.y；`INSTANCE_CUSTOM.x` 选图集格，
`INSTANCE_CUSTOM.w` 标记近景层。`root_tint` / `tip_tint` 等是线性空间乘色。

质量档位与预算（流式实际缓冲数会因块跨近景圈边界而上浮：桌面实测约 +20%，
移动 low 半径小、块相对大，实测可接近 2 倍；它们中的圈外株在顶点阶段塌缩为
零面积三角形，不产生片元）：

| 平台/档位 | 目标密度预算 | 外半径 | 近景半径 | 草叶 LOD（近→远） | 说明 |
| --- | --- | --- | --- | --- | --- |
| 桌面 low / medium / high / ultra | 2500 / 9000 / 16000 / 22000 | 78 m（fade 42→78） | 26 m | 4 / 2 / 1 段 | ultra 不再有全赛道 3 万株常驻层 |
| 移动 low | 800 | 42 m（fade 28→42） | 14 m | 1 段 | 用 `grass_blade_scissor` 硬裁剪，不依赖 MSAA |
| 移动 medium | 3000 | 50 m（fade 34→50） | 18 m | 2 / 1 段 | 2 段 LOD 边界 22 m；无 curl、无额外细节层 |
| 移动 high | 6000 | 58 m（fade 38→58） | 20 m | 2 / 1 段 | 2 段 LOD 边界 26 m；无 curl |
| 移动 ultra | 回退 high | — | — | — | 移动端最高只到 high |

桌面用 `grass_blade.gdshader`（`alpha_to_coverage`，Forward+/Mobile MSAA）；
移动 low 和 Compatibility 用 `grass_blade_scissor.gdshader`（0.5 覆盖率硬裁剪），
避免无 MSAA 设备上 A2C 失效导致整张草卡片变成不透明矩形。远景融进环境雾，
不另做天空色雾；草投影始终关闭。

### 每帧预算

- 天气同步 5 Hz；刹车盘发光 20 Hz；赛道灯光能量 4 Hz（值不变不写）；
- 雨系统的灯光/粒子/雾/屏幕叠层 5~10 Hz 刷新，干燥天气直接跳过整条更新；
- 草地流式刷新节流 0.18 s，只有相机移动超过 1.5 m 才重算目标块；一次刷新只做
  最近块距离、desired/unload 和 LOD 切换，不做逐株计算；
- 新块撒点分片到多帧：每帧时间目标桌面约 2.5 ms、移动约 1.4 ms（单次调用
  250 次尝试会略微越过时间点），另限制 1200/700 次撒点尝试；初始加载可接受
  1~2 秒内由近到远逐渐铺满；
- SurfaceMap 回退先按 1.6 m 网格分片探测块，每帧最多 2/1 块；探测结果按块缓存；
- 草的风/成簇/枯草共用一张 setup 生成的 128² 可平铺噪声场（64 m 一循环），
  R 风-宏观 / G 风-细节 / B 撒点成簇 / A 枯草斑。顶点阶段 3 次 `textureLod`
  （宏观、细节、色斑+枯草共用一张），片元阶段只采图集和做 1 次散列淡出；
- 车推草每帧只写 3 个 uniform（最近两辆车）；玩家推草再写 3 个 uniform，均
  不重建实例、不逐株上传。

## 草地参数手感对照表

以下 uniform 在 Shader 编辑器按 `Wind` / `Blade` / `Colors` / `Distance` /
`Interaction` 分组，并带中文 Inspector 文档注释；`grass_blade_common.gdshaderinc`
是源文件。

| 参数 | 调大 | 调小 |
| --- | --- | --- |
| `wind_direction` | 风从该 XZ 方向来/往该方向吹的观感随角度改变；由天气风向覆盖时以 `WorldBody` 风为准 | 无“小”的意义，只改方向 |
| `wind_strength` | 风浪摆幅大、草更贴地；过大会像被压平/穿地 | 更直立、更安静；0 关闭风浪 |
| `wind_speed` | 风浪与摆动更快 | 更缓、更接近静态 |
| `wind_noise_size` | 风浪带更宽、更疏（世界尺度更大） | 浪带更密、更碎 |
| `wind_noise_speed` | 浪带沿风向扫得更快 | 更慢；0 时浪带停住但草仍摆 |
| `wind_gain` | 天气风倍率更高（脚本按 `WorldBody` 风速 0.6–1.8） | 更接近静态 |
| `flutter_strength` | 单株高频抖动/碎摆更明显；过大会像触电 | 更柔、更少细节抖动 |
| `flutter_speed` | 抖动更快 | 更慢 |
| `blade_height` | 草整体更高；过高会遮挡视线/显得像芦苇 | 更贴地、更短 |
| `random_lean` | 每株静态歪斜更大、更乱 | 更整齐 |
| `gradient_strength` | 根深尖浅对比更强 | 更接近图集原色；0 关闭渐变 |
| `root_ao_strength` | 根部更暗、草丛体积感更强 | 根部更平 |
| `root_tint` / `tip_tint` | 线性乘色更亮/更偏该颜色 | 更暗/更偏暗色；草尖可略偏黄绿 |
| `variation_strength` | 世界色斑更明显 | 草地更均匀 |
| `dry_strength` / `tip_fade_strength` | 地面枯草斑/草尖随机褪色更多 | 更绿、更统一 |
| `far_start` / `far_end` | 远草更早/更晚开始加宽（单株更宽） | 更晚/更早开始；把加宽结束拉近会保近景细草 |
| `fade_start` / `fade_end` | 更远才开始/结束淡出 | 更早收边；`fade_end` 必须等于撒点外半径 |
| `near_radius` / `near_blend` | 近景高密度圈更大/过渡更宽 | 更小/过渡更利落；半径应与撒点块匹配 |
| `player_push_radius` / `player_push_strength` | 更大片/更狠地拨倒草 | 只动脚边/更轻；强度 0 关闭 |

由 `grass_fx.gd` 设置、调度统一下发的参数（不是手调项）：`atlas_grid`、
`tint`（`COLOR_FACTOR`）、`ground_tint`、`near_radius`/`near_blend`、
`fade_*`、`far_*`、车/玩家推草槽。`GRASS_FX` 的 `GRASS_MATERIALS`、`TEXTURE`、
`TEXTURE_GRID`、`COLOR_FACTOR`、`density`、`texture_group_N_chance` 仍从
`ext_config.records` 读取；`[GRASS_FX_AREA_n]` / `MASK_*` / `PIECE_n` 仍未实现。

## 验证

```bash
# 纯逻辑冒烟：档位、配置读取、LOD 网格、确定性撒点、图集格与 buffer 布局
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/grass_smoke.tscn

# 桌面上看雨/草/水花（会写 fx_probe.png）
/Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn

# 换赛道/车（内置 Daytona）；固定机位 + 打印草地状态
FX_TRACK=res://bundled/tracks/daytona_2017 \
  FX_CAR=res://bundled/cars/trr_porsche_992_gt3r FX_LAYOUT=roadcourse \
  FX_QUALITY=high VETTURA_GRASS_STATS=1 VETTURA_GRASS_TIMING=1 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . res://probes/fx_probe.tscn
```

```bash
# 模拟移动端 low（注意会走硬裁剪外壳）
FX_TRACK=res://bundled/tracks/daytona_2017 \
  FX_CAR=res://bundled/cars/trr_porsche_992_gt3r FX_LAYOUT=roadcourse \
  FX_QUALITY=low VETTURA_GRASS_STATS=1 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . --rendering-method mobile \
  res://probes/fx_probe.tscn

# Compatibility 渲染器（同一入口，自动换 grass_blade_scissor.gdshader）
FX_QUALITY=high /Applications/Godot.app/Contents/MacOS/Godot --path . \
  --rendering-method gl_compatibility --rendering-driver opengl3 res://probes/fx_probe.tscn
```

`VETTURA_GRASS_STATS=1` 打印的 `debug_stats()` 含层数、缓冲实例数、
`pending/jobs/probes`、`slice_max_ms`、`slice_avg_ms`、`refresh_max_ms` 等；
`VETTURA_GRASS_TIMING=1` 按块打印 `instances/lod`，便于对比不同赛道和平台。
headless 能跑通脚本与数据链路，但没有像素输出；画面验收必须用窗口运行并看
`user://fx_probe.png`。草地上的 `VETTURA_GRASS_TIMING` 计时与旧的“重建耗时”
不同：现在看 `slice_max_ms`（每帧分片的峰值）而不是单次重建。

## 边界

- 不执行 CSP `.fx` / Lua；
- 不保证 1:1 CSP 视觉；这里是“同语义的原生近似”；
- 雨/湿路面/挡风玻璃雨滴是程序化近似，不是 CSP RainFX 的逐像素复刻；
- 草叶 LOD 是手写 4/2/1 段卡片，不用自动 Mesh LOD；curl 风（风场梯度）尚未
  接入，`[GRASS_FX_AREA_n]`/`MASK_*`/遮挡材质仍未做；
- 车漆/轮胎贴图来自用户本地 mod，不能随游戏分发。
