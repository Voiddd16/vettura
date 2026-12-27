# 路线图

按“先能读、再能开、最后能像 AC”排序。

## 优先级总览

只排**未完成项**。阶段编号仍用于追溯上下文（`§Phase N`），但同一阶段里的项优先级
可以差很多，所以**按项排、不按阶段排**。

> 编号说明：§11 里的 iOS **P0–P4 是已搁置方案的历史里程碑**，与本节的
> 「第一/第二/第三/第四优先」不是同一套编号，且**不参与本排序**。

判据三条，从强到弱：

1. **是否阻塞真机/主线验证**（不做完，后面全卡）；
2. **是否影响驾驶时能感知到的东西**（声音、仪表、手感）；
3. **是否只是"更完整"**（内容、兼容、工程舒服度）。

> 状态：Phase 0 全部完成；Phase 1–7 只剩零星尾项；主线已经在移动端。

### 第一优先 · 现在做（移动端主线）

- 🟡 **升级 FMOD Engine SDK（§17）**：2026-12-26 小米 13 / Android 17 真机实测
  2.02.22 在 `Studio::create` 返回 error 28（进 drive **无音频**，游戏降级继续），
  且 `libfmod.so` / `libfmodstudio.so` 仍为 4 KiB ELF 对齐、不满足 16 KB 页设备。
  需升到 2.03+（当前 `libfmod ~2.222` 绑定只到 2.222.6，要同步 fork / 重新 bindgen）
  并重编 Distance Filter 插件，真机复测有声且 16 KB 告警消失。**阻塞「真机有声」主线**
  （不阻塞加载/触屏验收）。
- 🟡 **性能分析**（§8）：赛道四段计时已落地（§13）；网格上传 / 物理 step 分段待补。
  **这是所有移动端取舍的尺子**——§12 的后视镜、§9 的自动档位，没有它都只能靠猜。
- 🟡 **赛道异步加载整组**（§13）：桌面与真机验证均已完成——物理先就绪、赛道/车辆
  视觉与合批分帧、加载末段音频/HUD 拆帧并在撤遮罩前预热一帧；大厅空闲帧预热解析
  与 AI 线后，桌面 Daytona 最慢帧由 2.1 s 降到 **~0.24 s**（p95 ~34 ms）。真机
  （小米 13 / Android 17，Baku 4.6M 顶点）实测加载页可交互、可取消、返回键与触屏
  油门正常；发现并修复 3D 渲染争用（加载期间关 3D + 移动端预算 14 ms），进 drive
  墙钟由 48.3 s 降到 **37.5 s**（旧同步包约 26 s、期间不可交互）。
  已知边界：Jolt 世界创建、音频初始化、单个超大 KN5 节点上传与单个批次 LOD 生成
  仍是单帧/单调用原子开销；**真机遗留**：FMOD 2.02.22 在 Android 17 `Studio::create`
  返回 error 28（进 drive 无音频，游戏正常），已拆到 **§17 升级 FMOD** 跟踪。

### 已搁置 · 保留但不做

- **iOS 适配整组（§11）**：当前不具备适配能力（缺完整 Xcode，Jolt 的 iOS 交叉构建与
  真机验证无法完成）。方案与实测依据保留在 [`plans/ios-port.md`](../plans/ios-port.md)，
  **不排期、不进入下列优先级，也不是后续开工的前置或验收项**。

### 第二优先 · 接着做

- ✅ **触屏踏板无响应**（§16，已修）：**手机可玩性阻塞**——手机上唯一能踩油门刹车的入口，
  坏了真机验收那句"开上赛道"就过不了。头号嫌疑是踏板没避让安全区
  （系统底部手势条吞触摸），不是接线问题
- ✅ **声浪状态映射**（§5，已接）：rpm / load / 挡位 / slip 已在，本轮补上真实涡轮压力
   （`turbo_bar`）；路面湿度目前仍靠 speed/slip 驱动胎噪，未单列。
- ✅ **体感输入模式化**（§14，已实现）：四选一模式 + 老配置迁移 + 转向联动视角（看弯心）
   + 自由视角自动回中；`gyro_smoke` 补迁移/互斥断言。
- ✅ **仪表盘整组**（§12，5 项，已实现）：节点名识别 + 三类可动件（指针 / LED / 数码屏）+
   数据源唯一 + 无元数据降级 + 驾驶位相机近裁剪。**不依赖 RTT**，桌面就能验；
   手机玩家绝大多数时间看座舱，这项在移动端的收益比外观视角更大。
   真车实测（Porsche 992 GT3R）：8 颗换挡灯 + 6 块数码屏，指针因车模无
   `RPM_NEEDLE` 而安静降级——见 §12 的验收说明
- **GDScript 条件编译**（§15）：机制**已落地**——`platform/<tag>/` 约定 + 预设
   `exclude_filter`（不是导出插件：实测 `_export_file` 看不到 `.gd`）+ 两条检查脚本。
   剩下的是迁移：先收口 `game/` 里约 24 处裸 `OS.has_feature`
   （`grep -rn 'OS.has_feature' game/`，含 `build_info.gd` 的 flavor/架构判定），
   再把真差异搬进 `platform/`。

### 第三优先 · 随后（体验与内容层）

- **电子后视镜整组**（§12，5 项 + 移动端多相机实测）：要等第二优先的「性能分析」打底。
  **先只做车内后视镜 1 面**，左右电子镜与 HUD 虚拟镜条分开做；
  手机上「关」的开关必须同步到位。
- **自定义 HUD**（§10）：与 §12 共享"1080 设计像素 + `s = 画布高/基准高`"规则，
  谁先做谁把这套规则定下来，省得两边各写一套。
- **路面颠簸 / 3D 扫描路面**（§7）：拟真度提升，但不阻塞移动端。
- **每平台自动档位**（§9）：按 GPU/分辨率给默认 upscaler——手机的默认画质靠它，
  缺了会让低端机一上手就是幻灯片。

### 第四优先 · 可延后（不阻塞任何东西）

- **FSR3.1 补丁 / 帧生成**（§9）：引擎魔改 + 独立 UI/HUD 的延迟预算，
  工作量大、收益只在高端桌面。
- **涂装/皮肤**（§5）、**音频资源策略**（§5）：是"更完整"，不是"必需"。
- **Chrono 收尾**（§4：A/B 对比、跨编译器 golden replay、性能基准）：
  Chrono 是**可选**后端，主线走 Jolt；除非真要跨编译器确定性对拍。
- **真塑性车身形变（C 档：node-beam / Rapier 0.36 软体）**：车损计划只做 A/B
  （见 [`physics-damage-design.md`](../physics/physics-damage-design.md)），本项仅作远期跟踪。
  KN5 静态网格无 damage morph、Jolt 软体无塑性且车轮看不到软体；若要连续金属压溃，
  需在自研 node-beam（BeamNG 量级约 2 kHz）与 Rapier 0.36 塑性（需第二物理世界或换底座）
  之间选型，并先过桌面 + arm64 的 600 Hz 与 golden replay 探针。
- **CI 补 fmt + PR 触发**（§8）：现状 nightly 已跑 `check`（cargo check + clippy，
  警告视为错误）与 `test`，**只差 `fmt` 与 PR 触发**。注意 `physics/` 现在有格式差异，
  接 CI 前要先一次性 `cargo fmt` 并单独提交，别让首个 PR 变噪声。
- **`xtask` / 示例测试资产 / 文档补齐**（§8）：工程化舒适度。
- **`.kn5` 的 `ResourceFormatLoader`**（§1）：让 `load("res://x.kn5")` 可用；
  现在 `Kn5File` + `Kn5SceneBuilder` 已经够用。

### 被这条排序否掉的两个做法

- **不按阶段顺序做**：阶段编号是「讲清楚上下文」用的，不是执行顺序——
  例如 §12 排在后面，但其中的仪表盘先于后视镜落地。
- **不先做后视镜再做仪表**：后视镜是这轮里**唯一引入 RTT** 的东西，
  它必须等性能预算；仪表不引入新开销，可以先上。

## Phase 0：地基（已完成）

- [x] Rust crate 边界（无 workspace，扩展零依赖）
- [x] 坐标系/单位约定
- [x] KN5 v5/v6 解析：贴图、材质、节点、静态/蒙皮网格
- [x] `data.acd` 解密
- [x] INI / LUT
- [x] AC 车目录与初版 `VehicleSpec` 映射
- [x] 物理后端接口 + 固定步长
- [x] SimpleBackend 占位
- [x] CLI：`kn5-inspect`、`acd-inspect`
- [x] Godot 扩展骨架（`Kn5File` / `AcCar` / `VehicleBody`）

## Phase 1：把车显示出来

- [x] KN5 节点树 → Godot `Node3D` 层级（dummy / mesh，重名自动加后缀）
- [x] Mesh → `ArrayMesh`（批量顶点/索引/切线；蒙皮网格带 bones/weights + Skeleton）
- [x] DDS → `Image`/`ImageTexture`（含 KN5 mip 链不完整的兜底）
- [x] 基础材质映射（diffuse/normal/specular/AO/detail/alpha）
- [x] AC 车目录 → 主模型 `.kn5` 选择（`lods.ini` → 最大文件）
- [x] 冒烟测试：`probes/kn5_probe.tscn` 用真实 mod 车实例化三台车
- [ ] `ResourceFormatLoader` 支持 `.kn5`（现状：`Kn5File` 是 Resource 类，但 `load("res://xx.kn5")` 不可用）
- [x] 大文件加载缓存与进度反馈（0.0.1：按文件路径三级共享缓存 + `Kn5SceneBuilder` 分帧加载，见 CHANGELOG）

验收：能把一台 F1 2008 mod 车完整显示在 Godot 场景中，车轮位置正确。
（已完成：`kn5_probe` 对 F1 2008 的三台车输出 125/136/129 个 `MeshInstance3D`、
全部 surface 有贴图、四个车轮 dummy 位置与 KN5 一致。）

## Phase 2：把车开起来（占位物理）

- [x] `VehicleBody` 接入 `AcCar` 的 `VehicleSpec`
- [x] 车轮节点按 dummy 名称自动绑定
- [x] 输入 API 完整暴露（油门/刹车/转向/手刹/DRS/ABS/TC，`set_controls`）
- [x] 赛道地面/车身姿态由 `WorldBody` 的 Jolt 碰撞体与轮上 `VehicleSnapshot` 驱动
- [x] 相机跟随/车内视角（`game/main.tscn`：车后/驾驶位/绕车/前机盖四视角）
- [x] 基础 HUD（`game/main.tscn`：油门/刹车/车轮角速度；速度/挡位/转速仪表待补）
- [x] 键盘/手柄输入映射（`game/input/game_input.gd` 运行期注册 `InputMap`，键鼠/手柄
  默认绑定齐全且可在设置页改；触摸输入由 `game` 的 TouchOverlay 覆盖）

验收：能沿平面直行、转向、刹车，车轮转动和转向可见；`probes/baseline.tscn`
进一步验收“真实赛道 + 真实车能跑”，输出 `[baseline] PASS`。

## Phase 3：AC 物理数据完整映射

- [x] `power.lut` 完整扭矩曲线 + 车体惯性张量（`car.ini INERTIA`，带合理性校验）
- [x] 涡轮/混动/能量回收
- [x] 变速箱换挡时间、离合（`[GEARBOX]`/`[CLUTCH]`/`[AUTOCLUTCH]` → Jolt 切换/离合时间、离合器强度、转动惯量）
- [x] 自动补油（降挡油门跟随）：`physics::ShiftBlip`，离合器窗口内抬油门，`clutch_on_shifts` 控制
- [x] 差速器（power/coast/preload）
- [x] 轮胎温度/磨损/压力 + 载荷敏感（`FZ0`/`LS_EXP*`）+ 松弛长度（`RELAXATION_LENGTH`）
- [x] 轮胎垂直刚度（`RATE`/`PRESSURE_SPRING_GAIN`，与悬挂串联）+ 三层胎温 + `PERFORMANCE_CURVE`
- [x] 轮胎滑移曲线：Magic Formula 公式移植自 Project Chrono `ChPac89Tire`，按 `FRICTION_LIMIT_ANGLE`/`FALLOFF_LEVEL` 拟合
- [x] 悬架几何硬点、防倾杆、 bump stop（硬点仍由 Jolt `DoubleWishboneReduced` 近似；防倾杆/bump stop/渐进弹簧/限位/动态外倾与外倾抓地窗口/两级阻尼与非对称压缩回弹已落地）
- [x] 气动多翼面 + 高度/DRS 曲线（含 `LUT_AOA_CL`/`LUT_GH_CL` 逐翼攻角×离地表 = 地效与失速）
- [x] 制动/ABS/TC（刹车热衰减 + 转子核心热浸 `CORE_TRANSFER_*` + ABS/TC 闭环控制，见 docs/physics/physics-overview.md）

验收：同一辆车在相同输入下，关键状态（速度、转速、挡位）与 AC 接近。

## Phase 4：Chrono::Vehicle 后端

- [x] 固定 Chrono 版本与构建脚本（10.0.0，`third_party/chrono` + `build.rs` 调 CMake）
- [x] C ABI bridge（`cpp/chrono_bridge.h`，不是 cxx）：车辆创建、reset、step、状态读取
- [x] `VehicleSpec` → Chrono 参数（整车质量预算、质心、胎/悬架/转向/传动 JSON）
- [x] 轮胎/悬架/传动映射（v1 近似，见 [physics-overview.md](../physics/physics-overview.md) 的「spec → Chrono 的映射」）
- [ ] 与 SimpleBackend 的 A/B 对比测试
- [x] 同进程确定性回放（`identical_inputs_produce_bit_identical_states`）
- [ ] 跨编译器 golden replay（clang vs gcc 位模式对拍）
- [ ] 性能基准

验收：同一 `VehicleSpec` 可无缝切换后端，Godot 层无感知。

## Phase 5：赛道与内容

- [x] 赛道 `models*.ini` / `surfaces.ini` 解析（含多布局目录）
- [x] 碰撞体（所有模型中 `1` 开头的物理节点 → Jolt static mesh，分块 + 表面索引）
- [x] `fast_lane.ai` / `ideal_line.ai` v7 解析 + 起点位姿
- [x] 安全发车格（AI 线吸附 + 碰撞体坡度/净空检查）
- [x] 维修区（`pit_lane.ai` 复用 fast_lane 驱动/发车）
- [x] 计时（`sections.ini` 分段 + `LapTimer` 圈速/最佳圈/无效圈判定）
- [x] AI 车辆控制（沿 `fast_lane.ai` 纯跟踪 + 速度提示 + 周边车感知/超越与跟车）
- [x] 天气/时间对表面抓地的影响（`SurfaceMap` + `Weather`）
- [x] 赛道演进（`groove.ini` → `GrooveMap` 位置驱动橡胶堆积 → 每个车轮的抓地倍率）
- [x] 声音发现：`sfx/GUIDs.txt` 事件表 + bank 定位保留在 `vettura-audio`；原 Rust `FmodSystem` 运行时已在后续迁移中替换为 `addons/fmod` + GDScript `FmodAudio`
- [x] 历史：FMOD Engine 2.02.22 + `libfmod ~2.222` 动态链接已随 Rust runtime 删除；当前插件运行时与 Android 限制见 [`docs/audio/audio-integration.md`](../audio/audio-integration.md)
- [x] 发行打包：旧 `scripts/pack_fmod.py` 注入路径已退役；当前 FMOD 随 `addons/fmod` 插件与 Android AAR 进入导出产物
- [x] 声浪状态映射：rpm / load / 挡位 / slip / turbo（`turbo_bar` 真实增压）已接；路面湿度走 speed/slip 间接驱动，未单列
- [ ] 音频资源策略：bank 预加载、内存上限、总线和音量矩阵
- [ ] 涂装/皮肤

## Phase 6：车辆物理进阶（核心驾驶感）

- [x] **气动套件**：`aero.ini` 汇总 `Cl·A` → 前后轴独立下压力、离地高度衰减、`v²/(v²+ref²)` 平滑
- [x] **差速器/锁止**：`drivetrain.ini [DIFFERENTIAL]` POWER/COAST/PRELOAD → Jolt 限滑比映射
- [x] **刹车热衰减/温度**：`brakes.ini` PERF_CURVE → 每碟升温/风冷、踏板效率随温度变化
- [x] **燃油载荷/重心迁移**：`car.ini [FUEL]/[FUEL_EXT]/[FUELTANK]` → 油箱位置惯性力 + `World::set_fuel_fraction`
- [x] **变速箱/离合器**：`drivetrain.ini [GEARBOX]/[CLUTCH]/[AUTOCLUTCH]` → 换挡/离合时间、离合器强度、齿轮惯量
- [x] **DRS/可调空气动力学**：`DrsSpec` + `Controls.drs` → 阻力按倍数下降（赛道激活区规则待补）

## Phase 7：高级车辆物理（耐力赛/现代方程式/专项）

- [x] **气动侧向力/横摆稳定性**：`YAW_CL_GAIN`/`ZONE_*_CL` → 侧滑侧向力，作用点在质心后产生回正力矩
- [x] **轮胎联合滑移（摩擦圆）**：椭圆预算 `√(1−u²)`，制动+转向互抢抓地，份额地板 0.6
- [x] **轮胎载荷敏感/松弛长度**：`FZ0`/`LS_EXP*` 载荷→摩擦系数、`RELAXATION_LENGTH` 侧向力随行驶距离建立
- [x] **气动 LUT**：逐翼 `LUT_AOA_CL` × `LUT_GH_CL`（攻角曲线 + 离地曲线）= 地效与失速，逐翼施力
- [x] **路面起伏**：`SIN_HEIGHT`/`SIN_LENGTH` → 确定性 bump 函数 + 坡度抓地折减
- [x] **轮胎热/压/磨损**：胎温窗口（冷/热都掉抓地）、理想胎压、滑动生热、磨损累积 → `GripState` 逐轮倍率
- [x] **ERS/混动**：电池 + 电机部署/回收，受电量与每圈额度限制，回收只在制动时
- [x] **发动机热/功率保护**：燃油能量入冷却液、水温/油温窗口、冷启动掉动力、过热保底
- [x] **主动悬挂/高度控制**：半主动/全主动执行器、目标车高/倾角、随速降低车高
- [x] **车体惯性张量**：`car.ini INERTIA` 带物理合理性校验映射进 Jolt 刚体
- [ ] **路面颠簸/3D 扫描路面**：PSD 颠簸谱、单独颠簸激励通道
- [x] **湿胎排水/水膜动力学**：轮胎动态水膜（驻留时间模型）+ 与路面水深叠加 + 水膜冷却胎热
- [x] **轮胎平点/抱死振动**：锁死轮真实功耗 → 平点损伤、每转一次的垂向冲击、抓地折减与恢复
- [x] **碰撞碎片**：世界持有刚体碎片（车身件/轮胎/锥桶/碎石），与赛道/墙体/其它碎片/车辆二次碰撞（清理与安全车属比赛规则，不在物理层）

## Phase 8：工具与工程化

- [ ] `xtask` 构建/复制扩展产物
- [ ] CI：fmt + clippy + test（无 Godot）
- [x] **nightly 构建**：GitHub Actions 矩阵（macOS / Windows / Linux / Android），
  `check` + `test` + 导出干净包（`--no-bundle`），产物上传 artifact
  （`.github/workflows/nightly.yml`）。**不含任何 mod 内容**——`mods/` 与 `bundled/`
  都不入库，公开产物不带版权素材
- [x] **导出预设入库模板**：`export_presets.example.cfg`（真 `export_presets.cfg`
  因每台机器 SDK 路径不同而不入库，CI 与新人复制它）
- [ ] 示例车/赛道测试资产（不提交大文件）
- [ ] 性能分析（解析、网格上传、物理 step）
- [ ] 文档：格式、API、迁移指南

## Phase 9：显示管线与引擎扩展（进行中）

- [x] 统一 `DisplayPipeline`：能力探测、上采样器解析、动态分辨率、VRS/XR
- [x] stock 4.8：FSR1 / FSR2 / MetalFX Spatial / MetalFX Temporal
- [x] VRS 纹理（中心清晰密度图）与 `VRS_XR`
- [x] 动态分辨率：目标帧率、滞回、时域上采样最低 0.5 比例
- [x] `engine/` 落点：补丁序列、能力契约、扩展 manifest 与桥接契约
- [ ] FSR3.1 引擎补丁（Viewport 枚举或 `VetturaEngineMod` 桥接）
- [ ] FSR3.1 帧生成（需要独立 UI/HUD 与延迟预算）
- [ ] 每平台自动档位（按 GPU/分辨率给默认 upscaler）

## Phase 10：HUD 定制（规划）

- [ ] **自定义 HUD**：玩家不改代码就能拼自己的 HUD——选模块、摆位置、调大小与配色，
  配置存 `user://hud/<name>.json`；内置 16 个风格退化为"预设"，`HudManager` 的切换
  与回退逻辑不变
  - 先把 `_place()` 从风格脚本里抽出来，变成"模块表 → 布局"的运行时描述
    （`{id, x, y, w, h, visible, options}`），风格脚本只提供自己的默认表；
  - 模块仍复用 `styles/telemetry/tm_*.gd`（14 个遥测家族已共享部件），自定义层不做
    新绘制；`tm_phone.gd` 那套手机布局作为手机上的默认表；
  - 编辑入口放设置 →「界面」：拖动 + 网格吸附 + 模块开关，支持导入/导出与"恢复预设"；
    加载时走 `hud_registry` 的可用性校验，缺模块/缺资源要回退而不是黑屏；
  - 需要一并定义"跨分辨率规则"：布局按 1080 设计像素存，沿用 `s = 画布高 / 基准高`
    的缩放，否则同一份配置在 16:9 与 21:9 上会错位。

验收：同一台机器上能从零拼出一套可用 HUD（模块/位置/配色），与内置预设可随时互切；
配置在 1280×720 / 1920×1080 / 超宽屏与手机横屏四种画布下都不越界、不重叠。

## Phase 11：iOS 移动端适配（已搁置）

> ⚠️ **本节已搁置（2026-12-26，保留但不做）**：当前不具备 iOS 适配能力，方案与实测记录
> 保留在 [`plans/ios-port.md`](../plans/ios-port.md)。以下条目是历史存档，
> **不是待办，不参与「优先级总览」，也不作为任何后续开工的前置或验收项**。

方案与实测依据见 [`plans/ios-port.md`](../plans/ios-port.md)。一句话取舍：
**iOS 比安卓简单**（沙盒天然隔离，`user://` 就落在「文件」App 可见的 `Documents`，
不需要 SAF、不需要「所有文件访问」），但有两个硬前提——完整 Xcode，和物理内核
Jolt 的目标登记。

### 条件编译与平台分支

先把「平台差异写在哪」定清楚，否则各处会散出第二套判断。

- [ ] **平台判定单一来源**：GDScript 侧只允许 `ModRoots.is_android()` / `is_ios()`
      （`OS.has_feature` 的裸调用不再散落），Rust 侧用 `#[cfg(target_os = "ios")]`；
      新增平台先加判定函数，再改调用点
- [ ] **`userdata.rs` 保持唯一解析入口**：iOS 走「没设根目录 → `user://<子目录>`」
      这条**已有**回退分支，预期零改动；不为 iOS 另写一套路径拼接
- [ ] **`.gdextension` 分平台条目**：5 个扩展各加 `ios.debug.arm64` /
      `ios.release.arm64`，指向 `.framework`（App Store 不接受裸 `.dylib`）
- [ ] **构建脚本平台矩阵**：`scripts/build/build.py` 的 `VARIANTS` 加
      `Variant("ios", "arm64", "aarch64-apple-ios", "iOS")`；
      `extensions.lib_filename()` 增 iOS/framework 分支
- [ ] **无原生文件对话框的降级**：iOS 上 `DisplayServer.file_dialog_show` 不可用，
      `pick_root()` 整条取消，「导入车模」改用内置 `FileDialog`（只能浏览沙盒内）
- [ ] **权限面板按平台隐藏**：`permission_state()` / `open_storage_settings()`
      在 iOS 恒为「无需权限」，对应 UI 入口隐藏

### iOS 落地

- [ ] **P0 环境与可行性**：完整 Xcode（`xcodebuild -showsdks` 有 `iphoneos`）、
      iOS 导出模板、`rustup target add aarch64-apple-ios`
- [ ] **P0 fork oxijolt 加 iOS 目标**：`build/targets.rs` 登记 `aarch64-apple-ios`
      + `src/bindings/inputs.txt` 同步指纹（2 文件 3 行），
      `[patch.crates-io]` 指向 fork；**`world/` 与 `ext/sim/` 都要加**（无 workspace
      时 patch 不跨 crate 传播）
- [ ] **P1 空壳跑通**（不依赖 Rust 扩展）：iOS 导出预设 → Xcode 跑模拟器 →
      打印 `OS.get_user_data_dir()` 确认落点 → 加 `UIFileSharingEnabled` +
      `LSSupportsOpeningDocumentsInPlace`，验证「文件」App 出现 **Vettura** 目录
- [ ] **P2 扩展上真机**：framework 打包 + `Info.plist`，5 个扩展加载无
      `Can't open dynamic library`；`scripts/build/ios.py` 照 `android.py` 结构
- [ ] **P3 文件模型落地**：`mod_roots.gd` 加 iOS 分支，玩家拷进
      `Documents/mods/` 的车模能被 `ModLibrary` 扫到
- [ ] **P4 打磨**：FMOD iOS 静态链接（iOS 只有 `libfmod_iphoneos.a`，
      现有「运行期注入动态库」模型不适用）、陀螺仪体感转向真机验证、内存上限

验收：iPhone 真机上能从「文件」App 拷入一个车模，在车库里选中并开上赛道；
`export_presets.cfg` 的 iOS 预设能产出可签名的 Xcode 工程。

> ⚠️ **iOS 首版不开 FMOD、不开 `chrono` feature**：两者都是 CMake 构建的 C++，
> 与 Jolt 同级的交叉编译负担，串行做会拖慢主链验证。

## Phase 12：车内仪表盘与电子后视镜（规划）

现状：驾驶位视角已经有了（`drive.gd` 的 `CAMERA_COCKPIT`），但座舱里**读不到数、
看不到后面**——`in_cockpit` 目前只用来切音频的内外事件（`_int` / `_ext`，见 `audio/src/runtime/studio.rs`），
`render` 侧也只是记了个标志。这一阶段把「座舱内可读信息」补齐，并且要能活在手机上。

### 仪表盘：让三维仪表动起来

- [x] **节点名驱动，不跑 CSP Lua**：`godot/kn5/src/mesh.rs` 已把 KN5 节点名原样
      `set_name`，`RPM_NEEDLE` / `LIGHT_1` 这类名字可以直接 `find_child` 寻址；
      而 `ext/render` 的口径是「不执行任意 Lua」，所以
      `mods/imitate/acc-lua-examples/cars/dash_display_8100.lua` 那类脚本只当
      **规则来源**（读它的布局/映射语义），不引入 Lua 运行时
      （落地：`game/cockpit/dash_instruments.gd` 按节点名约定识别）
- [x] **先做三类可动件**：指针 = 节点 `rotation`（按 rpm 归一化 + 峰值偏移，参考
      该脚本的 `rpmNeedleOffsetRPM` / `rpmNeedleLimitRPM` 概念）；LED = 材质自发光
      强度/颜色（`kn5/src/model/material.rs` 已解析 shader 属性）；
      数码屏 = `ksDigitalScreen` / `smDigitalScreen` 家族材质的贴图换帧
      （落地：指针绕局部 Z 转、满量程 = 断油 × 1.05；LED 排按 `shift_light` 逐颗
      点亮并**独占材质**——KN5 里它们共享一个材质，不复制会把胎压灯一起点亮；
      数码屏用 CPU 端七段数码管画进小贴图，**不开 `SubViewport`**，
       见 `game/cockpit/dash_lcd.gd`）
- [x] **数据源唯一**：仪表读数走与 HUD 相同的遥测，不另开一套接口——Rust 侧出
      每帧快照（`rpm / rpm_max / gear / speed / 灯位`），GDScript 只做绑定，
      沿用「Rust 算、GDScript 画」的既有分工
      （落地：读 `VehicleBody.telemetry()`；`shift_light` / `shift_light_blink`
      两个键由 `ext/sim` 一次算好，仪表与 HUD 共用同一份）
- [x] **无元数据时按约定降级**：本地车模里**没找到** `digital_instruments.ini`
      一类声明文件，所以不能依赖数据文件——按节点名/材质名约定识别，识别不到就
      安静退回 HUD，不报错、不黑屏
      （落地：没有可动件时 `enabled = false`、`update()` 直接返回；
      `DISPLAY_ABS` 这类没有读数语义的锚点不生成屏幕）
- [x] **驾驶位相机与近裁剪**：当前是单相机一套参数，进 cockpit 时要改 near/far 与
      FOV，否则仪表被近裁剪面切掉或被广角拉变形
      （落地：`drive.gd` 的 `COCKPIT_NEAR = 0.03` / `COCKPIT_FOV = 62`，
      相机与数码屏朝向共用同一个 `COCKPIT_EYE`）

### 电子后视镜

- [ ] **先定形态再定数量**：车内后视镜（1）、左右电子后视镜（2）、HUD 上的虚拟
      后视镜条（1）是**三套不同实现**，不要混成一个「mirror」概念
- [ ] **RTT 预算**：全项目目前**没有任何 `SubViewport`**，这里是第一处 RTV。
      分辨率按「镜面在屏幕上的实际像素尺寸」反推而非写死；桌面 512² 封顶、
      手机 256² 起步
- [ ] **镜面映射与自遮挡**：车内后视镜映射到 KN5 的镜面 mesh（按材质名匹配），
      左右电子后视镜映射到镜壳内的屏；两者都要用裁剪层把镜面自身排除，
      否则会出现「镜子里有镜子」的递归
- [ ] **手机上必须有关**：设置项「后视镜质量：关 / 低 / 高」，关时退回 HUD 指示或
      静态贴图——这是移动端帧率的第一道保险
- [ ] **反射延迟可接受**：镜子用的是上一帧相机位姿（单帧延迟），座舱视角下要确认
      不产生眩晕感；需要时给「跟随度」参数

### 与移动端的接缝

- [ ] **移动渲染方法下的多相机代价**：`project.godot` 已把 `mobile` 特性压到
      `rendering_method.mobile="mobile"`、阴影 2048、聚簇 128，但 3 个额外相机 =
      3 次场景提交，必须在真机上实测，不能只看桌面
- [ ] **座舱屏的缩放规则**：与 Phase 10 的「按 1080 设计像素 + `s = 画布高/基准高`」
      保持一致，否则同一套仪表在手机横屏上会糊

验收：驾驶位视角下，转速/档位/车速能从车内仪表读到（指针与数码屏至少各一），
车内后视镜能看到后方来车；手机横屏开「后视镜=低」时不跌破目标帧率，
且关掉后视镜后画面与外观视角一致。

> **指针这条在部分车模上拿不到**：本地唯一的真车（Porsche 992 GT3R）里没有
> `RPM_NEEDLE` 节点，仪表盘是「8 颗换挡灯 + 6 块数码屏」的组合，转速由换挡灯排
> 与数码屏承担。这正是「无元数据时按约定降级」要的结果——不是缺项。
> 指针的驱动逻辑由 `game/cockpit_smoke.gd` 用合成节点覆盖（36 条断言）。

> 范围外：整车内饰的物理可动件（方向盘转角 / 挡杆 / 踏板动画）不在本阶段，
> 见文末「非目标」。

## Phase 13：赛道异步加载（移动端进入性能）—— 桌面与真机验证完成（遗留 Android 17 FMOD 启动失败）

原先是一次同步调用把所有事做完：`WorldBody.load_track_with_options` 里串着四段——
`TrackModule::load` 解析布局、`track.create_world()` 建 Jolt 世界与碰撞网、
`load_fast_lane` + `optimize_if_faster` 赛车线优化、`track_models::visual_models_instance`
视觉 KN5 实例化；`drive.gd` 的进度条在这段完全不动。随后生成玩家车（~2.1 s）与每辆
对手（~1 s）也是一次做完，加载末段音频/HUD 初始化又挤在同一帧里。

现在拆成可协作让出的几步：

1. **解析前移（大厅预热）**：`WorldBody.preheat_track(path, layout)`（静态方法）在
   大厅空闲帧解析 `TrackModule::load`、`fast_lane.ai`/赛车线优化、维修区线、发车格，
   写入 `TRACK_PREHEAT`（thread_local，只缓存最近一条）。`game/lobby.gd` 的
   `_preheat_selected_track()` 在 `_boot` 完成、换赛道、换模组根目录、设置改赛道后
   `call_deferred` 触发，同一选择只预热一次。`prepare_track` 命中同一路径+布局时直接
   取走缓存，只付建 Jolt 世界的开销；缓存未命中/预热失败照常同步解析。
2. **物理先就绪**：`WorldBody.load_track_physics(path, layout)` 只准备"可进入"的
   物理世界；`prepare_track` 不触碰旧状态，**失败时旧赛道保留**。同步入口
   `load_track` / `load_track_with_options` 保留兼容，内部走同一套准备逻辑。
3. **赛道视觉分帧**：`WorldBody.start_track_visual()` + 逐帧 `step_track_visual(max_nodes)`；
   `track_models::TrackModelsBuild` 复用 `vettura_godot_kn5::builder::Build`
   （与 `Kn5SceneBuilder` 同一条路径）分帧建 `models.ini` 视觉模型，进度按文件大小
   加权 + 当前模型节点进度；没有可用模型时回退碰撞低模。
4. **合批分步**：`godot/kn5/src/merge.rs` 的 `MergeJob` 按「扫描实例 → 构建批次 →
   移除原节点」三类工作项分步，`step_track_visual` 的同一份预算接着推进；
   `merge_static_children` 保留为一次性兼容包装，`VETTURA_NO_MERGE=1` 仍可跳过。
5. **车辆视觉分帧**：`AcCar::acquire_model_resources()` 先取共享资源；
   `spawn_vehicle_on_grid_staged` / `spawn_vehicle_staged` 立即生成物理车身并把车模
   `Build` 入队；`step_vehicle_visuals(max_nodes)` 分帧构建，每台车建完后自动
   `bind_wheels`；`vehicle_visuals_progress()` 给出进度；`drive.gd` 在车辆全部建完后
   再 `_setup_dash()`。
6. **每帧预算与步长**：`drive.gd` 的 `TRACK_LOAD_STEP_TASKS = 1`（单次只推进一个
   KN5 节点/合批工作项，内层循环按 `TRACK_LOAD_FRAME_BUDGET_MSEC = 8 ms` 反复调用，
   超支最多是一个原子节点），到预算就 `await process_frame` 让出；加载页「返回大厅」
   在加载期间可见并可立即取消（`cancel_track_visual()` + 每帧 token 检查）；旧扩展
   没有分帧 API 时自动退回一次性路径。
7. **首帧不抖**：加载末段拆成独立两帧——先显示「正在准备音频…」并 `_setup_audio`
   （~0.2–0.33 s），再显示「正在准备界面…」并 `_spawn_hud(true)`（~0.1 s）；随后
   `_started = true` 并额外 `await process_frame` 一帧作为预热帧（`_process` 首次
   相机/音频/HUD 更新与资源提交），之后才撤掉加载遮罩。`warm_up_vehicle` 在生成车辆
   时完成（实测 0.0–0.1 ms），不占尾帧。
8. **真机适配**（2026-12-26 小米 13 / Android 17）：加载期间 `get_viewport().disable_3d
   = true`（加载遮罩下不再渲染越建越多的赛道），最后在预热帧前恢复；移动端每帧
   预算 14 ms（桌面保持 8 ms）；触屏控件在 `_started` 前隐藏（加载遮罩层下仍可见的
   踏板层）；`GameInput._ready()` 关掉 `quit_on_go_back`，Android 返回键经
   `NOTIFICATION_WM_GO_BACK_REQUEST` 走导航栈（不再直接退出整个 Activity）。

`VETTURA_LOAD_TRACE=1` 时输出物理/视觉/车辆视觉/音频/HUD 耗时、步数、单步峰值，
以及 Rust 侧超过 20 ms 的慢动作（`[track visual] slow open/build step/merge step`）。
帧间隔探针实测（macOS 无头 · 内置 Daytona roadcourse + 3 辆对手，多轮取代表值）：

| 指标 | 仅赛道分帧 | + 合批与车辆视觉分帧 | + 单步粒度 1、末段拆帧与预热一帧 | + 大厅预热命中缓存 |
| --- | --- | --- | --- | --- |
| 最慢帧间隔 | ~2.1 s（玩家车生成） | ~0.68 s（物理段） | ~0.67 s（物理段） | **~0.24 s** |
| p95 帧间隔 | 65–107 ms | ~45 ms | ~33 ms | ~34 ms |
| 整体加载墙钟 | ~9.2 s | ~9.9 s | ~9.7–9.9 s | ~9.3 s（预热 ~0.36 s 在大厅空闲帧） |

- 预热实测：`parse≈196 ms + ai≈31 ms + 发车格/维修区 ≈ 144 ms`，大厅空闲帧耗时
  ~358–372 ms；进赛道后 `physics` 墙钟从 ~586–633 ms 降到 ~202 ms（只剩 Jolt 世界
  创建 ~200 ms，是当前最慢帧来源）。
- 视觉步长从每次 4 个节点降到 1 个节点后：赛道 `step_track_visual` 单步峰值
  138 ms → ~97–105 ms；车辆 `step_vehicle_visuals` 单步峰值 147 ms → ~72–81 ms。
  剩余尖峰来自单个超大网格节点（`daytona_2017.kn5` 单节点 ~82 ms）与单个合批批次的
  LOD 生成（最长 ~99 ms）——这是 Godot 单次 `add_surface_from_arrays` /
  `ImporterMesh.generate_lods` 调用的原子开销，已用 trace 标出。
- 赛道视觉 5 个模型约 2.6–3.3 s 分帧；合批 2008 → 804 批次（323 个带 LOD）累计忙时
  约 1.5 s；车辆视觉 4 台约 4.0–4.1 s 分帧；车辆物理生成（含取资源）玩家约 90–95 ms、
  首辆对手约 55–64 ms，其余命中缓存 2–4 ms。
- 末段：音频 ~210–330 ms 与 HUD ~130–160 ms 已拆到不同帧并各自更新提示文字；撤遮罩
  前多预热一帧。最慢帧 top（预热命中一次）：`[86, 97, 105, 153, 162, 212, 235, 242] ms`。

**真机实测**（2026-12-26 · 小米 13 `2211133C` · Android 17 / API 37 · arm64-v8a ·
1080×2400 · Baku GP 2022 + BMW M4 GT3 + 3 辆对手）：

| 配置 | 赛道视觉阶段 | 进 drive（点开始 → `[drive] ready`） |
| --- | --- | --- |
| 8 ms 预算、照常渲染 3D | 40.8 s（8 模型 16.6 s；合批忙时 11.45 s） | 48.8 s |
| 14 ms 预算、照常渲染 3D | 43.2 s（合批忙时 8.54 s，但帧时间被 3D 提交占满） | 53.2 s |
| 14 ms 预算 + 加载期间 `disable_3d` | **28.4 s**（8 模型 15.8 s；合批忙时 8.59 s / 墙钟 12.6 s） | **37.5 s** |

- 旧 APK（2026-12-22 同一台机器的同步加载日志）：大厅阶段切换 → dash 约 26.1 s，期间
  整段阻塞；新包 37.5 s 但加载页持续响应、进度条推进、可随时返回。真机合批为
  1486 → 1364 批次（4,624,153 顶点），`[drive] dash needles=0 leds=10 screens=0`
  （分帧车辆视觉建完后才绑定仪表，10 个 LED 全找到），`vehicles=4 opponents=3`。
- **大厅预热命中**：`[lobby] preheated track in 386.7–660.8 ms`（冷启动后空闲帧）；
  进 drive 日志 `parse=313–448 ms / ai=36–44 ms` 取自预热缓存，实际只建 Jolt 世界
  `world=6.1–11.7 ms`。
- **取消**：加载约 3 s 时点「返回大厅」，立即回到大厅并重新预热（397 ms 日志），无崩溃；
  从 drive 按 Android 返回键也回大厅且进程不退出（修复前会结束整个 Activity）。
- **触屏油门**：drive 内用 `adb shell input swipe` 在同一点按住油门 3 s，画面由
  `N / 0 km/h` 变为 `1 挡 / 21 km/h / 1506 RPM`；加载期间踏板已不再显示。
- **16 KB 页对齐**：Android 17 调试包首启弹系统「Android 应用兼容性 · 16 KB 对齐」；
  `pack_fmod.py` 改用 `zipalign -P 16 4` 后 `zipalign -c -P 16 4` 通过，未压缩 `.so`
  与自有/Godot 库 ELF LOAD 均 16 KB；但 FMOD 2.02.22 的 `libfmod.so` /
  `libfmodstudio.so` 自身 ELF LOAD 仍是 4 KB，真 16 KB 页设备仍不满足，需升级 SDK。
- **遗留 · FMOD 启动失败（已立项 §17）**：`_setup_audio` 在 `Studio::create` 失败，
  `FMOD_Studio_System_Create ... (28)` = `FMOD_ERR_INTERNAL`（还没走到 bank/插件加载）；
  游戏按降级路径继续无音频。旧包从未在真机验证过 FMOD 声音（见
  [`audio-integration.md`](../audio/audio-integration.md)「已知边界」），本次是首次
  真机实测证据；下一步升级 FMOD Engine SDK（2.03+）同时尝试解决 16 KB 对齐后复测。
- 测试套件：`scripts/android_device_test.py` 最终 **21 PASS / 0 FAIL / 3 WARN / 3 SKIP**；
  WARN 为环绕镜头运动/全屏 3D 场景边缘像素/LC04 文本格式，SKIP 为无基准图、系统方向锁、
  发行包无 headless 冒烟标记。报告：`build/android_test/20261226_190336/report.md`。

### 已落地

- [x] **四段计时** + **可进入的界**：`load_track_physics` / `start_track_visual` / `step_track_visual`
- [x] **视觉改走分帧循环**、**真实进度**（赛道按文件大小+节点，车辆按已完成+待建进度）
- [x] **合批分步**（`MergeJob`）与**车辆视觉分帧**（staged spawn + `step_vehicle_visuals` + `bind_wheels`）
- [x] **解析前移**：`WorldBody.preheat_track` 静态预热 + 大厅 `_preheat_selected_track` 延迟调用 + `prepare_track` 命中缓存取走
- [x] **每帧预算与单步粒度**：8 ms 时间预算 + `TRACK_LOAD_STEP_TASKS = 1`，把单步尖峰压到单个原子节点/批次
- [x] **真机适配**：加载期间关 3D 渲染、移动端 14 ms 预算、加载中隐藏触屏控件、Android 返回键进导航栈
- [x] **先不上线程**：保持主线程分帧 + 协作式让出，不引入线程
- [x] **首帧不抖**：末段音频/HUD 拆帧、各带进度文案、`_started` 后预热一帧再撤遮罩
- [x] **协作式取消**：加载期间「返回大厅」可见，点击立即中止并撤半成品容器
- [x] **失败不清空旧世界**：`prepare_track` 先建后换
- [x] **真机验证**（小米 13 / Android 17）：Baku 4.6M 顶点分帧进 drive、大厅预热命中、
      加载页取消、返回键回大厅、触屏油门全部实测通过

### 待做

- **Android 17 FMOD 启动失败与 16 KB ELF 对齐**：不在本阶段解决，已拆到 **§17** 跟踪
- 已知原子边界（非 TODO，记录备查）：Jolt 世界创建 ~0.2 s、音频初始化 ~0.2–0.33 s、
      单个超大 KN5 节点上传 ~80 ms、单个批次 LOD 生成 ~100 ms 仍不可再分帧；若真机
      仍嫌长，可把 LOD 生成/音频初始化移出主线程或后移到独立预热阶段（真机 Jolt 世界
      仅 6–11 ms，不再是瓶颈；真机 37.5 s 主要花在视觉节点与合批忙时）

验收：手机上进一条 1.8G 的赛道，进度条连续推进（不再 5% 卡死），期间点返回能立即
中止；视觉分帧补齐时车辆已经处在可交互的世界里。

## Phase 14：体感输入模式化（转向 / 视角 / 看弯）—— 主体已实现

现状是「一个总开关 + 两个子开关」，且两个子开关**默认同时开**
（`game_input.gd:80-81`，默认值也在 `game_settings.gd:56-57`），但它们不是「模式」，
只是 `_process` 里两段各跑各的代码（`game_input.gd:161-173`）+ 设置页三个复选框
（`settings_popup.gd:909-940`）。叠加上「视角只进不出」的实现
（`drive.gd:528` `_look_offset += InputHub.look_delta`，只在切视角/重置时清零），
结果就是：**打方向时镜头跟着晃，晃完还回不去**。

而「转向时看到弯心」这个需求，**现在哪个开关都没提供**——相机偏转只来自陀螺仪，
和转向输入毫无关系（`tilt` 只进 `ControlFrame`，不碰 `_look_offset`）。

> 先厘清一件事：**互斥解决不了"看弯心"**。选「只转向」镜头依旧正对前方，
> 你还是看不到弯内侧。真正解决它的是**转向联动视角**（相机 yaw 跟随转向输入），
> 那是第三个东西，不是陀螺仪的模式之一。所以下面把它单列一节。

### 一、把"模式"变成一等公民

- [x] **四选一**：`关 / 转向 / 视角 / 叠加（转向+视角）`。
      互斥与叠加都只是这个枚举的取值，不再靠两个 bool 自由组合
- [x] **约束收进 `GameInput`**：新增 `set_gyro_mode(mode)` 单一入口，
      设置页只读模式、不再各自 `set_gyro_steer_enabled/look_enabled`；
      「同时关闭」= `off`，「不能同时开启」由枚举天然保证
- [x] **老配置迁移**：`gyro_steer_enabled` / `gyro_look_enabled` 两个 bool →
      模式（都假=关，只转=转向，只看=视角，都真=叠加）。移动端老用户升级后
      手感不能变，所以默认落在「叠加」而不是「关」

### 二、转向联动视角（这才是"看弯心"）

- [x] **相机 yaw 跟随转向**：以 `tilt`（体感）或 `steer`（触屏/摇杆）为输入，
      按比例给 `_look_offset.x` 一个基底偏转，上限约 ±20°~25°；
      打满方向时刚好看向弯内侧
- [x] **带滞后与回中**：转向建立时缓慢跟进（不是硬绑），回正时回得快一点；
      否则打方向瞬间镜头猛甩，会晕
- [x] **只对座舱生效**：前机盖/车后/绕车不加（车后机位已绕车公转，再叠偏航会变成
      「一打方向镜头跟着甩」；见 CHANGELOG 2026-12-26 车后自由视角修复）
- [x] **强度可调（0 = 关）**：写进设置 →「驾驶」，默认给一个中等值；
      这是舒适性选项，不是所有人都要

### 三、修视角漂移（只累加不回中）

- [x] **自动回中**：无角速度持续 N 秒（或松手）后 `_look_offset` 平滑回零；
      修掉了「只在切视角 / 重置时清零、等于永久偏移」的问题
- [ ] **或者改成绝对映射**：陀螺仪给的是**角速度**，积分必然漂；若要走"转头即视角"
      的直觉，需要的是相对中位的**绝对姿态**（欧拉角积分 + 零速修正），
      而不是 `gyro.y * sensitivity * delta` 直接累加
- [ ] **中位定义**：倾斜转向已有重力中位（`_gyro_gravity_zero`），
      视角**没有 yaw 中位**——同开时两者必须共用一次校准，否则"中位"含义不一致

### 四、同开时的串扰

- [ ] **轴向本来就不同**：转向取 `gravity.x`（roll），视角取 `gyro.y`(yaw) /
      `gyro.x`(pitch)。**物理上不冲突**，但握持时手腕转 roll 会带出一点 yaw →
      转向动作会渗进视角
- [ ] **去串扰**：叠加模式下从视角增量里扣掉与转向同相位的分量，或给视角死区
      加一档；低通现在固定 `delta * 18`（`game_input.gd:164`），可考虑按模式调
- [x] **不要用一个灵敏度治两种手感**：现在 `gyro_sensitivity` 只管视角，
      转向的四项参数另算——扩成模式后要保持这个分离，别合并成一个"体感灵敏度"

### 五、验证

- [x] `gyro_smoke.gd` 已改为断言四模式、老配置迁移结果，并补了互斥
      （选「转向」时 `gyro_look_delta` 恒为零）与回中用例（不再断言两个 bool 默认 true）
- [ ] 真机验收：横屏握持打完一把方向，能从画面里看到弯内侧；松手 1 秒内回正；
      选「关」后不再读传感器（现在 `_process` 首行就 return，这点已经对）

验收：手机上选「转向 + 视角」，打满方向时镜头自动偏向弯心，松手约 1 秒回正且无抖动；
选「转向」时镜头完全不动；选「视角」时转向只吃触屏/摇杆；选「关」时传感器不被读取。
四种模式在设置页互切后，`gyro_smoke` 全过。

## Phase 15：GDScript 平台条件编译（机制已落地，迁移待做）

前提：**GDScript 没有预处理器**（没有 `#if` / `#define`，官方口径就是"用 feature tags"）。

### 实测结论（别再重复试）

| 机制 | 能裁脚本吗 | 能裁场景/资源吗 | 结论 |
| --- | --- | --- | --- |
| `EditorExportPlugin._export_file` + `skip()` | ❌ **看不到 `.gd`** | ✅ | 不单独用 |
| 同上，但 `script_export_mode=0`（文字模式） | ✅ | ✅ | 源码进包 + 加载变慢，不要 |
| 预设 `exclude_filter` | ✅ | ✅（含嵌套） | ✅ **采用** |
| 构建脚本物理改写仓库文件 | ✅ | ✅ | ❌ 本地编辑器会直接坏掉 |

实测细节（Godot 4.7，本项目预设 `script_export_mode=2` 二进制 tokens）：

- 插件钩子对 `.tres` / `.json` / 场景都会触发，`skip()` 生效；
- 对 `.gd` **完全不触发**——脚本编译成 `.gdc` 后绕过钩子，照样进包；
- 把 macOS 预设临时改成 `script_export_mode=0` 后钩子才看得到 `.gd`；
- `exclude_filter="platform/android/*"` 连 `platform/android/sub/x.gd` 一起排除
  （`*` 跨 `/`），一条规则覆盖整棵子树。

> 这条纠正了本方案早期的判断：当时以为"扩展现有 `_export_file` 就能裁代码"，
> 实测才知道二进制 tokens 模式下脚本根本走不到钩子。

### 已落地（机制）

- [x] 约定：`platform/<tag>/` + `platform/common/`（`platform/README.md`）
- [x] 三个预设补 `exclude_filter`（Android / Linux / macOS；example 里 Windows 也补了）
- [x] `scripts/check_platform_excludes.py`：预设是否排除了别的平台目录（含"误排自己"）
- [x] `scripts/check_platform_refs.py`：有没有被 `.tscn` / `preload()` 静态引用
- [x] 负向测试：故意删掉 Android 的一条 `platform/desktop/*`，检查脚本准确点名
- [x] 文档：`docs/build/build-guide.md` §5.7、`platform/README.md`、`scripts/README.md`、`AGENTS.md` 仓库地图

### 待做（迁移与收口）

- [ ] **门面 + 薄壳**：`Platform` 门面（唯一选择点）+ 各平台薄壳（≤80 行）。
      现状 `game/` 里约 **24 处** `OS.has_feature` 裸调用（含 `build_info.gd` 的
      flavor/架构判定），**先收口再分文件**
- [ ] **只把真差异迁进 `platform/`**：`mod_root_picker` 的 SAF 分支（iOS 没有）、
      桌面调试工具这类；不要为了"整齐"搬家
- [ ] **CI 接线**：nightly 跑两条检查；Android job 导出后核对 PCK 里只有本平台目录
      （将来启用其它平台预设时同理）
- [ ] **本机旧预设的迁移提示**：真 `export_presets.cfg` 不入库，老机器不会自动获得新规则；
      导出前跑一次 `check_platform_excludes.py`，缺了就明确提示 `cp`（别让它静默漏裁）
- [ ] **i18n 不分裂**：平台差异走参数，不写两套文案（`I18n.t("中文原文")` 用中文当 key）

验收：导出 Android 包，PCK 里**只有本平台脚本**（将来启用其它平台预设时同理）；`game/` 的裸
`OS.has_feature` 收敛到门面一处；**本地编辑器在任何平台都能直接运行**
（不需要先跑构建脚本预处理——这一条同时否掉了"物理改写仓库"）。

## Phase 16：触屏踏板无响应（移动端可玩性阻塞）—— 代码级修复 + Android 真机验收通过

症状：手机上按油门/刹车没反应。

先说清楚**已经排除**的部分：接线本身是好的——`touch_pedals_smoke` 用
`button_down.emit()` 验证过 `InputHub.set_touch_brake/throttle()` 会生效。
所以问题不在"值没写进去"，而在**事件根本没到按钮**，或者**到了又被别的层吃掉**。
冒烟只证明"信号接上了"，不证明"手上真能点到"。

### 三个已定位的代码级疑点（均已修）

- [x] **踏板不避让安全区（头号嫌疑）**：`TouchPedals.MARGIN` 原写死 28px，
      踏板层 `_pedal_layer` 也不在 `_safe` 这个 `MarginContainer` 里，
      `SafeArea.apply()` 只给 `_safe` 算边距；系统底部手势条/导航条正好压在贴底边缘，
      那一片的触摸会被系统吞掉——表现就是"按下去没反应"
  - 已修：安全区换算出的左/右/下边距作为参数传进 `TouchPedals.build()`，
    边距取 `max(MARGIN, inset + SAFE_GAP)`（`game/controls/touch_pedals.gd`）
- [x] **踏板层与设置层撞号**：原 `_pedal_layer.layer = 3` 与 `SETTINGS_LAYER = 3` 相同，
      同号 `CanvasLayer` 谁在上面由树序决定，设置弹窗打开时行为不确定
  - 已修：`SETTINGS_LAYER = 10`、`PEDAL_LAYER = 3`（`game/drive.gd`），不再共用层号
- [x] **踏板层没有门控**：原 `_touch_layer` 在加载中/设置页会被隐藏，`_pedal_layer`
      从不隐藏——设置页开着时踏板还可点，正好和需求相反
  - 已修：`_set_touch_visible()` 统一门控 `_touch_layer` 与 `_pedal_layer`
    （加载中、设置页、非触屏设备任一成立即隐藏并 `InputHub.clear_touch()`）

### 真机验收（2026-12-26，小米 13 / Android 17）

- [x] **油门按住有效**：进 drive 后 `adb shell input swipe 2206 912 2206 912 3000` 在油门
      按钮上按住 3 s，HUD 由 `N / 0 km/h` 变为 `1 挡 / 21 km/h / 1506 RPM`，车真的动了
      ——事件能到按钮，安全区/层序/输入链路均通
- [x] **加载中不误触**：`_set_touch_visible(false)` 直到 `_started`；加载页截图里踏板
      已隐藏，点加载页「返回大厅」可以取消加载并回大厅
- [x] **设置页打开时隐藏踏板**：`_set_touch_visible` 门控 + `touch_pedals_smoke` /
      `TouchPedals` 安全区几何断言通过；真机 FN01 设置弹窗打开/返回通过（未在真机上
      做"设置页开着按油门"的额外操作）
- [x] **返回键**：弹窗按 Android 返回关闭弹窗；drive 按返回回大厅、进程不退出
- [ ] 未单独实测：刹车长按、触屏转向滑杆拖动、外接手柄震动；iPhone 随 iOS 整组搁置

### 其余机型仍无响应时的分诊步骤（本机已通过，保留备查）

- [ ] 临时在 `TouchPedals._pedal()` 的 `button_down` 回调里打一行日志，真机按一次：
      **有日志** = 接线没问题；**没日志** = 事件没到按钮，继续下面两条
- [ ] 全局 `_input` 里打印 `InputEventScreenTouch` 的坐标与命中控件，确认是
      "没命中" 还是 "命中后被系统吞"
- [ ] `VETTURA_FORCE_TOUCH=1` 桌面用鼠标点：能点着就排除接线/层序，剩下就是真机安全区

### 顺带修（同一片代码，已一起做）

- [x] `_apply_safe_area()` 原先只重建踏板、不重建滑杆 → 已同时调
      `_build_touch_steering()`，转屏后滑杆 `inset` 同步
- [x] `touch_pedals_smoke` 补几何断言：按钮矩形必须落在安全区内
      （`_check_safe_area_geometry()` 用传入的 insets 验四边留白）

验收：Android 真机横屏按住油门有响应（0 → 21 km/h），松手归零由
`touch_pedals_smoke` 的按钮释放断言覆盖；设置弹窗/加载中踏板隐藏；转屏后踏板与滑杆
都在安全区内、不被系统手势吞掉（几何断言通过；`VS06` 真机旋转被系统方向锁跳过）。
iOS/iPhone 部分随 iOS 整组搁置，不作为当前验收阻塞。

## Phase 17：升级 FMOD Engine SDK 2.03+（解决 Android 17 无声与 16 KB 对齐）

> **状态标注**：以下内容是迁移到 `addons/fmod` 插件之前的 Rust/libfmod 方案档案。
> 音频现已改由 fmod-gdextension + GDScript `FmodAudio` 承担，不再走 `ext/audio`、
> `fetch_fmod.py` 注入或 Rust `libfmod` 绑定；Android 17 启动失败与 FMOD 2.02.22
> 原生库的 16 KiB 对齐问题仍未解决，当前事实与限制见
> [`docs/audio/audio-integration.md`](../audio/audio-integration.md) 和 `CHANGELOG.md`。

**为什么现在做**：2026-12-26 在小米 13（Android 17 / API 37 / arm64-v8a）上，
进 drive 时 `_setup_audio` 报 `FmodSystem: FMOD runtime error: Studio::create:
FMOD_Studio_System_Create: An error occured in the FMOD system. (28)`（`FMOD_ERR_INTERNAL`），
发生在 `initialize` / 插件 / bank 加载之前，游戏按降级路径继续但**真机没有声音**。
同一轮还确认 APK 里 `libfmod.so`、`libfmodstudio.so` 的 ELF LOAD 仅 4 KiB 对齐
（`libfmod_distance_filter.so` 与自有库已是 16 KiB），不满足 Android 15+ 的 16 KB
page size 要求；`pack_fmod.py` 已改为 `zipalign -P 16 4`，剩下的是 FMOD 预编译库
本身。该问题不阻塞加载/触屏/UI 的真机验收，但阻塞「真机有声」这条主线。

**现状与约束**：

- 当前锁定 **FMOD Engine 2.02.22**（`scripts/fetch_fmod.py` 的 `DEFAULT_VERSION =
  "20222"`），2022 年发布；desktop FMOD 正常，Android 此前一直没跑过真机测试。
- Rust 绑定 `audio/Cargo.toml` 是 `libfmod = "~2.222"`，上游 crate 最新只到
  `2.222.6`；升到 FMOD 2.03/2.04 需要自己 fork `libfmod` 重新 bindgen（或换维护中的
  绑定/手写 FFI），不是只改 `fetch_fmod.py` 版本号。
- 车 bank / `common.bank`（FEV `0x50`）与 `libfmod_distance_filter.so` 都要在新版
  runtime 上重验；Distance Filter 由 NDK 用桌面 SDK 源码编译，需随 SDK 版本重编。
- 当前降级行为必须保留：`--no-fmod` 仍可出无声包；FMOD 缺失/启动失败时游戏不崩，
  只是 `[drive] FMOD 未启动：…`。

### 任务

- [ ] **确认根因**：用 FMOD 官方 logging 版运行库（或最小 Android 原生样例）复现
      `Studio::create` error 28，确认是 2.02.22 与 Android 17 / 当前打包方式的兼容性
      问题，再决定目标版本（2.03 最新 patch 或 2.04）；
- [ ] **升级 SDK 获取**：更新 `scripts/fetch_fmod.py` 的 `DEFAULT_VERSION` 与版本
      校验（注意 `product_major` / runtime 布局可能随 2.03 变化），拉 Android / macOS /
      Windows / Linux 包并重建 `.cache/fmod/runtime/`；
- [ ] **升级 Rust 绑定**：fork `libfmod` 到 2.03+ 并重新生成绑定（或替换绑定方案），
      同步 `audio/Cargo.toml` / `audio/Cargo.lock`；保持 `vettura-audio` 的
      `AudioEngine` / `SoundManifest` / `FmodSystem` 对外接口不变；
- [ ] **重编 Distance Filter 插件**：用新版 SDK 的插件源码重建各平台
      `libfmod_distance_filter`，确认 `pack_fmod.py` 仍能把 3 个库注入 APK；
- [ ] **16 KB 对齐**：检查新版 `libfmod.so` / `libfmodstudio.so` 的 ELF `PT_LOAD`
      对齐 ≥ 16 KiB；`pack_fmod.py` 保持 `zipalign -P 16 4` 并跑
      `zipalign -c -P 16 4 build/android/Vettura.apk`。若新版仍只有 4 KiB，记录上游
      限制并在真 16 KB 页设备验证前给出明确降级/不支持的结论；
- [ ] **桌面回归**：`cargo test --manifest-path audio/Cargo.toml --features fmod`、
      `fmod_probe`、`drive_smoke`、`scripts/record_ai_lap.py`（`VETTURA_AUDIO_WAV`）
      与 `--no-fmod` 无声构建全部复测；确认现有 `common.bank` 与 mod 车 bank 事件、
      GUID 参数兼容；
- [ ] **Android 真机复测**：小米 13 / Android 17 装新 APK 进 drive，确认
      `Studio::create` error 28 消失、日志能走到 bank/插件加载并实际出声
      （`vettura-race` / `vettura-audio` 日志）；检查 Android 17 调试包 16 KB 兼容性
      提示不再列出 FMOD 库；顺带复测音频初始化耗时与首帧不抖；
- [ ] **文档与脚本同步**：`docs/audio/audio-integration.md` 的「版本与链接」「已知边界」、
      `docs/build/build-guide.md` 的 Android 打包/FAQ、`AGENTS.md` 已知坑 4、
      `scripts/README.md` 与 `CHANGELOG.md` 更新为复测结果。

### 验收

- Android 真机（Xiaomi 13 / Android 17）进入 drive 有声音，无 `FMOD_ERR_INTERNAL` /
  `[drive] FMOD 未启动`；`libfmod.so` / `libfmodstudio.so` 的 ELF LOAD 为 16 KiB，
  `zipalign -c -P 16 4` 通过，Android 17 兼容性提示不再点名 FMOD 库；
- 桌面 `fmod_probe` / WAV 录制 / `audio` 测试全过，`--no-fmod` 仍可构建；
- 若 2.03+ 实测仍无法在 Android 17 启动或仍不满足 16 KB：保留降级路径并明确记录
  阻塞版本/上游 issue、是否需要在 Android 上默认关闭 FMOD 或换音频后端（需另立方案）。

## 非目标（当前阶段）

- 自研渲染器
- 自研完整轮胎模型（优先复用成熟实现）
- 支持所有 AC 特殊 shader
- 编辑器内实时调车
- 整车内饰的物理可动件（方向盘转角 / 挡杆 / 踏板动画）——Phase 12 只做
  「能读数、能看后」，内饰动画是独立议题
- 通用顶点级车身挤压 / 真塑性车损（node-beam、Rapier 软体）——只在上面第四优先跟踪
