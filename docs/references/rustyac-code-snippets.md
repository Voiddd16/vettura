# rustyAC 里值得抄的代码（逐文件）

> 2026-12-13，读 `crates/rustyac-render/src/*` 与 `crates/rustyac-game` 的实际实现后整理。
> 只收**能落到我们代码里**的东西，不评价项目思路（那部分在 [`rustyac-project-review.md`](rustyac-project-review.md)）。
>
> **许可提醒**：他们渲染/物理是 GPL-3.0-or-later。下面每一项都只写**算法、常量、数据来源**，
> 代码自己写；`body_shadow.png` / `camera_facing.ini` 这些是 **mod/AC 的资产**，不是他们的代码。

## 落地状态（2026-12-13）

| # | 项 | 状态 | 落在哪 |
| --- | --- | --- | --- |
| 1 | 车底假阴影（真贴图） | ✅ 已实现 | `game/render/weather_rig.gd`（`_create_car_shadow`）+ `contact_shadow.gdshader`（`use_texture` 分支）；尺寸来自 `ambient_shadows.ini`（Rust 读出，见下） |
| 2 | 后视镜 | ✅ 已实现 | `game/render/car_mirror.gd` + `mirror_glass.gdshader`，由 `fx_runtime` 的 `enable_mirror` 挂载 |
| 3 | 轮毂模糊 | ⛔ 数据缺失 | ACC 移植车没有 `blurred_objects.ini`（要原版 AC 车才常见），代码未写 |
| 4 | `lods.ini` 的 IN/OUT、COCKPIT_HR/DRIVER_HR | 🟡 数据已通、切换未接 | Rust 侧已暴露（`AcCar::lod_distances/cockpit_hr_distance/driver_hr_distance` → `VehicleBody` 的 `#[func]`），但我们的 LOD 是合并时生成的单网格，没有可切换的节点组；`COCKPIT_HR/DRIVER_HR` 还没有消费者 |
| 5 | 看台人群 | ⛔ 数据缺失 | 现有两条赛道都没有 `data/camera_facing.ini`（看台是贴图），代码未写 |
| 6 | 滑痕 | ✅ 已实现 | `game/fx/skid_marks.gd`（MultiMesh 环形缓冲），由 `fx_runtime` 的 `enable_skid_marks` 挂载 |
| 7 | 天气预设表 | ⏸ 未做 | 会改动刚调好的雨天观感，应作为独立的一轮“重调色”来做 |

验证：

```bash
# 车底阴影：贴图版（M4 / R8 / 992 都自带 body_shadow.png + tyre_n_shadow.png）
FX_CAR=res://mods/bmw_m4_gt3_acc FX_QUALITY=high FX_RAIN=0 FX_WET=0 \
  FX_SHOT_CAM="rel:0,5,9:0,0,-3" FX_SHOT_AT=4 FX_QUIT_AT=5 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 1280x720 \
  res://probes/fx_probe.tscn

# 后视镜：贴到左镜正面看
FX_CAR=res://mods/bmw_m4_gt3_acc FX_QUALITY=high FX_RAIN=0 FX_WET=0 \
  FX_SHOT_CAM="-23.84,2.27,-1.77:-25.14,2.12,-1.77" FX_SHOT_AT=1 FX_QUIT_AT=2 \
  /Applications/Godot.app/Contents/MacOS/Godot --path . --resolution 1280x720 \
  res://probes/fx_probe.tscn

# 滑痕：刹车段落地，看落段数量
VETTURA_SKID_DEBUG=1 FX_CAR=res://mods/bmw_m4_gt3_acc FX_SHOT_AT=6 FX_QUIT_AT=7 \
  /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fx_probe.tscn
```

## Rust 侧暴露的数据（2026-12-13）

`lods.ini` / `ambient_shadows.ini` 都在 `data.acd` 里，GDScript 解不了，所以在 Rust 侧读一次、
存到节点上：

| 来源 | Rust | GDScript 可见 |
| --- | --- | --- |
| `ambient_shadows.ini [SETTINGS] WIDTH/LENGTH` | `CarFolder::ambient_shadow_size()` → `AcCar` → `VehicleBody` | `car.ambient_shadow_size()`（**半长**，整块是 2w×2l） |
| `lods.ini [COCKPIT_HR]/[DRIVER_HR] DISTANCE_SWITCH` | `CarFolder::cockpit_hr_distance()` / `driver_hr_distance()` | `car.cockpit_hr_distance()` / `car.driver_hr_distance()` |
| `lods.ini [LOD_n] IN/OUT` | `CarFolder::lod_distances()` | 暂未接到 `VehicleBody`（没有可切换的 LOD 节点组） |

实测 M4：`ambient_shadow=(1.146, 2.760)` → 影子四边形 2.29 × 5.52 m，比车略大一圈；
`driver_hr=15 m`（ACC 车没有单独的 `COCKPIT_HR` 段，回退 2 m 的默认值没被触发，说明 ini 里写了 15）。

## 清单（按性价比排序）

| # | 我们缺什么 | 他们的文件 | 能拿走的核心 | 落到我们哪 | 代价 |
| --- | --- | --- | --- | --- | --- |
| 1 | 车底阴影是程序化圆角矩形 | `fake_shadow.rs` | `body_shadow.png` + `tyre_n_shadow.png`（**我们 mod 里有**）、`ambient_shadows.ini` 的 `WIDTH/LENGTH`、`height_gain`/`ambient_gain`、缺图时从车下 10 m 生成 512²/4×64² 剪影 | `game/render/weather_rig.gd` + `contact_shadow.gdshader` | 小（半天） |
| 2 | **没有后视镜** | `mirror.rs` | `[MIRROR] SIZE` → 高度 = SIZE/4 的单张纹理；HQ = MSAA + 透明 pass + far 800 m；画主画面**之前**、隐藏本车；镜面两种材质（座舱/车外） | `game/render/car_mirror.gd` + SubViewport | 中（1–2 天） |
| 3 | 轮子高速时是死的 | `blur.rs` | `data/blurred_objects.ini` 每段 `MIN_SPEED`/`MAX_SPEED`（轮角速度）切节点；`ksTyres` 每网格独立材质写 `blurLevel`/`dirtyLevel` | `ext/sim` 绑轮处 → `game` 侧节点可见性 | 小（**但我们的 ACC 移植车里没这个 ini，见下**） |
| 4 | LOD 是我们自己生成的 | `car.rs` + `scene.rs` | `lods.ini` 的 `[LOD_n] FILE/IN/OUT`、`COCKPIT_HR DISTANCE_SWITCH`(默认 2.0)、`DRIVER_HR`(15.0)、全局 `lod_multiplier` | `assets/src/car.rs` 读全表 → `godot/kn5` 生成节点组 | 中 |
| 5 | 看台是贴图，没有人群 | `crowds.rs` | `data/camera_facing.ini` + 在**具名不画的网格**三角形上撒点、`srand(0)` 确定性、billboard 竖直只绕世界上轴转 | 复用 `grass_fx.gd` 的三角形撒点 | 中（**我们这两条赛道没有这个 ini，见下**） |
| 6 | 没有滑痕渲染 | `skid.rs` | 每轮一条环形缓冲、每段两个三角形、UV 步进 0.2（贴图 1 m 一循环）、离地 0.02 m、`(nd_slip−1.5)` 当 alpha | `world` 已有滑移数据 → 新增 `game/fx/skid_marks.gd` | 中 |
| 7 | 天气只有 dry/storm 两端插值 | `lighting.rs` / `sky.rs` | `lighting.ini` + `weather.ini` + `colorCurves.ini` 的**曲线/预设表**结构（不是插值） | `game/render/weather_rig.gd` 的 `DRY/STORM` 常量 | 小 |

## 1. 车底假阴影（`fake_shadow.rs`，327 行）

**他们怎么做**：`CarFakeShadow::new` 先读车目录 `data/ambient_shadows.ini`：

```ini
[SETTINGS]
WIDTH = 2.0
LENGTH = 4.0
```

取不到就用 `2.0 × 4.0`。然后找 `body_shadow.png` + `tyre_0..3_shadow.png`；**找不到就自己生成**：
从车正下方 10 m 用正交投影（±w × ±l、near 0.1 / far 500）把车身渲进 **512×512**、四个轮子各
**64×64**，白在黑底上（下一次启动才用，本场不显示——和原版一致）。绘制时 6 个 quad
（1 车身 + 4 轮 + 1 备用），`BLEND_ALPHA` + `DEPTH_NO_WRITE` + `CULL_FRONT`，
`tyre_side_size = 0.3`，`ambient_gain = 0.5`，`height_gain` 让阴影随离地高度变化。

**怎么落到我们这儿**：`_create_car_shadow()` 现在无条件建 `PlaneMesh`。改成：

0. **先确认数据在哪**：`body_shadow.png` / `tyre_n_shadow.png` 是**松文件**（实测
   `mods/TRR_GT3_audi_r8_lms_evo_ii/` 下就有），但 `ambient_shadows.ini` 在 `data.acd` 里，
   GDScript 解不了 —— 要么在 Rust 侧给 `VehicleBody` 加一个
   `ambient_shadow_size() -> Vector2`（内部走 `AcCar::data().ini("ambient_shadows.ini")`，
   和我们读 `lods.ini` 同一条路），要么先只用贴图 + AABB 兜底（也够好看）。
1. 读 `WIDTH/LENGTH`（没有就用 AABB）；
2. `body_shadow.png` 存在 → 用 `Image.load_from_file`（我们已有这个路径，见 `_try_load_track_texture`）
   做成 `texture`，shader 里把 SDF 换成 `texture(alpha)` × `height_gain/ambient_gain`；
3. 四个 `tyre_n_shadow.png` 各自一个小 quad（0.3 m 见方，贴轮胎位置）；
4. 缺图时再退回现在的 SDF（也就是保留兜底）。

这一步直接消掉我们“程序化黑椭圆”和真车形状的差别。

## 2. 后视镜（`mirror.rs`，336 行）

**他们怎么做**：全游戏**一张**纹理——焦点车向后的画面，`[MIRROR] SIZE` 是宽、**高 = 宽/4**，
`R16G16B16A16_FLOAT`；在画主画面**之前**渲染、不带阴影、把本车自己隐藏。镜面玻璃挂两个材质
（座舱一个、车外一个），另有屏幕顶部的“虚拟镜”quad。`[MIRROR] HQ=1` 时渲进
**MSAA 目标（采样数 = 画面 `AASAMPLES`）**，把整个透明 pass 也画进去，far plane 拉到 **800 m**，
最后 resolve 成纹理。

**怎么落到我们这儿**：Godot 里就是 `SubViewport`：

- 尺寸 `Vector2i(SIZE, SIZE/4)`，`msaa_3d` 跟主视口一致（HQ 开关）；
- 一个 `Camera3D` 挂在车尾、`far = 800`（HQ）/ 默认（普通），`cull_mask` 去掉本车所在层；
- `render_target_update_mode = UPDATE_ALWAYS`，材质 `uniform sampler2D mirror_tex` 用 `SCREEN_UV`
  投到镜面网格上（镜框网格从 KN5 里按材质名 `MIRROR`/`mirror` 找）；
- 性能：桌面开、移动端关（或 1/8 分辨率 + 15 Hz）。

这条是**功能缺口**，不是画质优化——座舱视角没镜子在赛车游戏里很突兀。

## 3. 轮毂/轮胎模糊（`blur.rs`，164 行）

**他们怎么做**：`data/blurred_objects.ini` 里每个 section 给 `MIN_SPEED`/`MAX_SPEED`
（轮的**角速度**区间）和它要切换的节点（清晰轮 ↔ 模糊轮）；`update` 按轮速改节点可见性。
另外 `TyreBlur` 给每个 `ksTyres` 网格**单独一份材质**，写 `blurLevel` 和 `dirtyLevel` 两个变量
（胎面模糊和脏污是分开的两条曲线）。

**怎么落到我们这儿**：我们 `bind_wheels` 已经拿到 `WHEEL_LF..RR` 节点和每帧 `wheel_spin`。
加一步：读 `blurred_objects.ini` → 缓存 `(node_path, min, max, wheel_index)`；每帧按
`abs(wheel_spin_rate)` 切 `visible`。
**前提要先探**：我们手上这批是 ACC 移植车（`data.acd`），实测车目录里**没有**
`blurred_objects.ini`、KN5 里也可能没有 `_BLUR` 节点（原版 AC 车才有）。所以这条
**只对原版车或带该 ini 的 mod 生效**，做之前先 `acd-inspect` 查一下再决定值不值得。

## 4. LOD 规则（`car.rs` + `scene.rs`）

**他们怎么做**：`lods.ini` 的 `[LOD_0..n]` 有 `FILE`/`IN`/`OUT`（米），另有
`[COCKPIT_HR] DISTANCE_SWITCH`（默认 **2.0**）、`[DRIVER_HR] DISTANCE_SWITCH`（**15.0**）；
可见性判断 = 距离在 `[lod_in, lod_out]` 内 + 视锥 + layer + 全局 `lod_multiplier`（画质档位）。

**怎么落到我们这儿**：我们只在 `assets/src/car.rs` 读 `[LOD_HR]/[LOD_0] FILE` 选主模型，
**没有用 `LOD_1..N`**，改由 KN5 合并时生成 LOD。可以两步走：
先按 `lods.ini` 的 `IN/OUT` 给生成出来的 LOD 设阈值（比 Godot 的 `mesh_lod_threshold` 精确）；
再考虑加载 mod 自带的 `_lod_b/c/d`（面数更低、作者调过），生成只当兜底。

## 5. 看台人群（`crowds.rs`，537 行）

**他们怎么做**：`data/camera_facing.ini` 指定“在哪些**具名但不画**的网格上撒什么图”，
每个 section 有 `max_particles`、`half_size`、`min_distance`、`shaded/emissive/diffuse/ambient`
参数；撒点是**按三角形面积**在网格上随机（`Triangle::computeArea`），随机数用 `srand(0)`，
所以每次同一条赛道人群位置完全一样；每个人是一个**竖直** billboard，只绕世界上轴转向相机。
最多一条赛道 28,800 个。

**怎么落到我们这儿**：`grass_fx.gd` 的 `_add_surface_triangles` + `_scatter_triangles` 已经是
同一套（按三角形重心采样 + chunk 缓存）。换个够用的版本：MultiMesh + `use_colors`，
每帧在 `vertex()` 里做柱面 billboard（和我们的草同一个技巧）。
**前提要先探**：实测 `mods/daytona_2017`、`mods/fn_nurburgring` 都**没有 `data/` 目录**
（Daytona 2017 的看台就是画在贴图里的），所以这条目前**没有数据可用**；等有带
`camera_facing.ini` 的赛道（原版 AC 赛道、或 BV 版）再做，或者干脆自己按看台网格写死一块区域。

## 6. 滑痕（`skid.rs`，303 行）

**他们怎么做**：每轮一条 `SkidMarkBuffer` 环形缓冲（`SKID_BUFFER` 节点下，两个三角形一段），
材质 `ksSkidMark` + `content/texture/skids.dds`；UV 步进 **0.2**（贴图 1 m 一循环），
离地 **0.02 m**，`HEIGHT_FROM_GROUND`/`SPECULAR`/`AMBIENT` 从 `system/cfg/skidmarks.ini` 读；
alpha 用 `(nd_slip − 1.5) × 0.3` —— 也就是**滑移超过峰值 1.5 倍才开始出痕**，越滑越黑。

**怎么落到我们这儿**：`world` 侧已经有滑移/载荷（`max_wheel_slip_ratio`/`wheel_load`），
缺的是渲染。用一个 `MeshInstance3D` + `ArrayMesh` 环形缓冲（每段 4 顶点、索引环形覆盖），
`0.02 m` 离地、按 `(slip−1.5)` 写顶点色（alpha 用 `Color` 的 A 通道传进 shader）。
成本主要在“什么时候落段”，照他们的阈值即可。

## 7. 天气预设表（`lighting.rs` / `sky.rs`）

**他们怎么做**：不是两端插值，而是**表**——`lighting.ini`（赛道）+ `weather.ini`（天气预设）+
`colorCurves.ini`（颜色曲线），按天气 id 取一整套；太阳角度来自 `SUN_ANGLE`，云/雾/环境光都查表。

**怎么落到我们这儿**：`weather_rig.gd` 现在是 `DRY`/`STORM` 两个 Dictionary 线性插值。
可以保留插值，但把表扩成 4–6 个预设（晴/多云/小雨/暴雨/黄昏/夜），插值发生在**相邻两个预设**之间；
参数键完全一样，改动只是数据不是逻辑。

## 明确不抄的

| 文件 | 为什么不抄 |
| --- | --- |
| `kgl.rs` / `shader.rs` / `fw1*.rs` | D3D11 薄封装 + `.fxo` 反射绑定，Godot 里没有对应层，抄了也用不上 |
| `particles.rs` | CPU 逐粒子建 quad、`rand()`、不排序——我们是 GPUParticles3D，反而更好 |
| `heat_shimmer.rs` / `yebis*.rs` | 依赖 YEBIS 的后处理位图字段，我们没有 YEBIS，做热浪要另起 pass |
| `damage.rs` | 需要 `damage.ini` 的网格映射 + 他们的顶点动画，我们有 Jolt 侧损伤，收益低 |
| 物理（`chassis.rs` 等） | 位级复刻，和我们的 Jolt/Chrono 后端不是一条路 |

## 一条通用经验

他们的每个模块头部都写清了“**哪个结构体、多大、哪个函数地址、依赖哪个 ini**”。
我们自己的模块也可以照这个格式写 `//!` 头（数据结构 + 数据来源 + 边界），
比现在“先讲设计理念”的注释更省后来人的时间。
