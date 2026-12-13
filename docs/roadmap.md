# 路线图

按“先能读、再能开、最后能像 AC”排序。

## 优先级总览

只排**未完成项**。阶段编号仍用于追溯上下文（`§Phase N`），但同一阶段里的项优先级
可以差很多，所以**按项排、不按阶段排**。

> 编号说明：下文 iOS 里的 **P0–P4 是里程碑**（§11 的既有写法），与本节的
> 「第一/第二/第三/第四优先」**不是同一套编号**，别混着读。

判据三条，从强到弱：

1. **是否阻塞真机/主线验证**（不做完，后面全卡）；
2. **是否影响驾驶时能感知到的东西**（声音、仪表、手感）；
3. **是否只是"更完整"**（内容、兼容、工程舒服度）。

> 状态：Phase 0 全部完成；Phase 1–7 只剩零星尾项；主线已经在移动端。

### 第一优先 · 现在做（移动端主线，串行）

1. **iOS 环境与可行性**（§11 落地·P0）：完整 Xcode（`xcodebuild -showsdks` 要有
   `iphoneos`）、iOS 导出模板、`rustup target add aarch64-apple-ios`。
   **唯一的硬阻塞**，其余 iOS 项全等它。
2. **fork oxijolt 登记 iOS 目标**（§11 落地·P0）：2 文件 3 行 + `[patch.crates-io]`
   （`world/` 与 `ext/sim/` 都要加）。已完整实测，**可与装 Xcode 并行**，不占主线时间。
3. **iOS P1 空壳跑通**（§11 落地·P1）：不用任何 Rust 扩展，一次验证三件事——
   Xcode 链路、`user://` 真实落点、加了 `UIFileSharingEnabled` 后「文件」App 里
   出现 **Vettura** 目录。

> 空壳跑通之后，iOS 的 P2/P3 都建立在这条结论上；P4 的打磨（FMOD 静态链接）不要插队。

### 第二优先 · 接着做（一把尺子 + 一层感知）

- ✅ **触屏踏板无响应**（§16，已修）：**手机可玩性阻塞**——手机上唯一能踩油门刹车的入口，
  坏了 iOS 验收那句"开上赛道"就过不了。纯 GDScript，可与 iOS P0 并行修。
  头号嫌疑是踏板没避让安全区（iOS 底部手势条吞触摸），不是接线问题
- 🟡 **性能分析**（§8）：赛道四段计时已落地（§13）；网格上传 / 物理 step 分段待补。
  **这是所有移动端取舍的尺子**——§12 的后视镜、§9 的自动档位，没有它都只能靠猜。
- **赛道异步加载整组**（§13）：和上一条是同一件事的两半——第一步就是给
  `load_track` 的四段打点。分帧机制已经有了（`Kn5SceneBuilder`），只是赛道没接；
  移动端"进赛道卡黑屏"就是这条。
- ✅ **声浪状态映射**（§5，已接）：rpm / load / 挡位 / slip 已在，本轮补上真实涡轮压力
  （`turbo_bar`）；路面湿度目前仍靠 speed/slip 驱动胎噪，未单列。
- ✅ **体感输入模式化**（§14，已实现）：四选一模式 + 老配置迁移 + 转向联动视角（看弯心）
  + 自由视角自动回中；`gyro_smoke` 补迁移/互斥断言。
- ✅ **仪表盘整组**（§12，5 项，已实现）：节点名识别 + 三类可动件（指针 / LED / 数码屏）+
  数据源唯一 + 无元数据降级 + 驾驶位相机近裁剪。**不依赖 RTT**，桌面就能验；
  手机玩家绝大多数时间看座舱，这项在移动端的收益比外观视角更大。
  真车实测（Porsche 992 GT3R）：8 颗换挡灯 + 6 块数码屏，指针因车模无
  `RPM_NEEDLE` 而安静降级——见 §12 的验收说明
- **iOS 条件编译收敛**（§11 条件编译，6 项）：里程碑 P2 的前置——平台判定单一来源、
  5 个 `.gdextension` 的 `ios.*` 条目、构建矩阵、无文件对话框降级、权限面板隐藏。
- **GDScript 条件编译**（§15）：机制**已落地**——`platform/<tag>/` 约定 + 预设
  `exclude_filter`（不是导出插件：实测 `_export_file` 看不到 `.gd`）+ 两条检查脚本。
  剩下的是迁移：先收口 24 处裸 `OS.has_feature`，再把真差异搬进 `platform/`。
- **iOS P2 扩展上真机**（§11 落地·P2）：5 个扩展加载不报
  `Can't open dynamic library`。

### 第三优先 · 随后（体验与内容层）

- **电子后视镜整组**（§12，5 项 + 移动端多相机实测）：要等第二优先的「性能分析」打底。
  **先只做车内后视镜 1 面**，左右电子镜与 HUD 虚拟镜条分开做；
  手机上「关」的开关必须同步到位。
- **自定义 HUD**（§10）：与 §12 共享"1080 设计像素 + `s = 画布高/基准高`"规则，
  谁先做谁把这套规则定下来，省得两边各写一套。
- **iOS P3 文件模型**（§11 落地·P3）：拷进 `Documents/mods/` 的车模能被 `ModLibrary` 扫到。
- **路面颠簸 / 3D 扫描路面**（§7）：拟真度提升，但不阻塞移动端。
- **每平台自动档位**（§9）：按 GPU/分辨率给默认 upscaler——手机的默认画质靠它，
  缺了会让低端机一上手就是幻灯片。

### 第四优先 · 可延后（不阻塞任何东西）

- **FSR3.1 补丁 / 帧生成**（§9）：引擎魔改 + 独立 UI/HUD 的延迟预算，
  工作量大、收益只在高端桌面。
- **涂装/皮肤**（§5）、**音频资源策略**（§5）：是"更完整"，不是"必需"。
- **Chrono 收尾**（§4：A/B 对比、跨编译器 golden replay、性能基准）：
  Chrono 是**可选**后端，主线走 Jolt；除非真要跨编译器确定性对拍。
- **CI 补 fmt + PR 触发**（§8）：现状 nightly 已跑 `check`（cargo check + clippy，
  警告视为错误）与 `test`，**只差 `fmt` 与 PR 触发**。注意 `physics/` 现在有格式差异，
  接 CI 前要先一次性 `cargo fmt` 并单独提交，别让首个 PR 变噪声。
- **`xtask` / 示例测试资产 / 文档补齐**（§8）：工程化舒适度。
- **`.kn5` 的 `ResourceFormatLoader`**（§1）：让 `load("res://x.kn5")` 可用；
  现在 `Kn5File` + `Kn5SceneBuilder` 已经够用。
- **iOS P4 打磨**（§11 落地·P4）：FMOD iOS 静态链接、陀螺仪真机验证、内存上限。

### 被这条排序否掉的两个做法

- **不按阶段顺序做**：§12 排在最后，但它的仪表盘排在 iOS 的 P4 打磨之前——
  阶段编号是「讲清楚上下文」用的，不是执行顺序。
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

验收：能沿平面直行、转向、刹车，车轮转动和转向可见；`godot/baseline.tscn`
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
- [x] 制动/ABS/TC（刹车热衰减 + 转子核心热浸 `CORE_TRANSFER_*` + ABS/TC 闭环控制，见 docs/physics.md）

验收：同一辆车在相同输入下，关键状态（速度、转速、挡位）与 AC 接近。

## Phase 4：Chrono::Vehicle 后端

- [x] 固定 Chrono 版本与构建脚本（10.0.0，`third_party/chrono` + `build.rs` 调 CMake）
- [x] C ABI bridge（`cpp/chrono_bridge.h`，不是 cxx）：车辆创建、reset、step、状态读取
- [x] `VehicleSpec` → Chrono 参数（整车质量预算、质心、胎/悬架/转向/传动 JSON）
- [x] 轮胎/悬架/传动映射（v1 近似，见 [physics.md](physics.md) 的「spec → Chrono 的映射」）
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
- [x] 声音运行时：`sfx/GUIDs.txt` 事件表 + bank 定位 + FMOD Studio runtime 直达（`vettura-audio` / `FmodSystem`；bank 由 FMOD 加载，不做 FSB 解析）
- [x] FMOD Engine 2.02.22 + `libfmod ~2.222` 动态链接；SDK 二进制不入库，由主工程 `scripts/fetch_fmod.py` 本地拉取
- [x] 发行打包：`scripts/pack_fmod.py` 把运行期动态库拷进导出目录（macOS 已验证，Windows/Linux 支持跨平台下载打包）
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
- [x] stock 4.7：FSR1 / FSR2 / MetalFX Spatial / MetalFX Temporal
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

## Phase 11：iOS 移动端适配（规划）

方案与实测依据见 [`plans/ios-port.md`](plans/ios-port.md)。一句话取舍：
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
      见 `game/cockpit/dash_segments.gd`）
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

### 与移动端 / iOS 的接缝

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

## Phase 13：赛道异步加载（移动端进入性能）—— 四段计时已落地，分帧待做

现状是**一次同步调用把所有事做完**：`WorldBody.load_track_with_options`
（`ext/sim/src/world/mod.rs:218`）里串着四段——`TrackModule::load` 解析布局、
`track.create_world()` 建 Jolt 世界与碰撞网（`assets/src/track.rs:1128`）、
`load_fast_lane` + `optimize_if_faster` 赛车线优化、
`track_models::visual_models_instance` 的 `scene::instantiate`
（`godot/kn5/src/scene.rs:47`，注释自己写着"等价于把 `Build` 的所有任务一次做完"）。
于是 `drive.gd:161` 把进度设成 0.05，`load_track` 返回后才 `:171` 跳到 0.45——
**最重的那段正好是进度条不动的那段**。手机上体感就是"卡在黑屏"。

分帧机制**其实已经有了**（`Kn5SceneBuilder`，`ext/kn5/src/builder.rs:23`），
车模在用，赛道没用。这一阶段是把已有机制接到赛道上，不是造新轮子。

### 先量，再拆

- [x] **四段计时**：解析 / 建世界与碰撞网 / AI 线与赛车线优化 / 视觉 KN5 实例化（日志 `WorldBody.load_track timings`）
      现在这四段在一次调用里返回，日志没有分段耗时——**先打点再拆**，
      否则容易把最贵的那段放过、去优化便宜的那段
- [ ] **定「可进入」的界**：物理可用 = `create_world` + 发车格 + AI 线；视觉可用 =
      `visual_models_instance`。拆开后移动端才能"先进世界，视觉分帧补"

### 分帧（复用已有机制）

- [ ] **视觉改走 `Kn5SceneBuilder`**：车模是 `while not builder.step(STEP_BUDGET, self)`，
      赛道却是 `scene::instantiate` 一次做完——换成同一套分帧循环
- [ ] **真实进度**：按 `Build::progress()` + 已完成段数加权上报，替掉写死的 0.05/0.45
- [ ] **解析前移**：大厅选赛道时预热 `TrackModule::load` 与 `fast_lane.ai`
      （纯解析、不碰 Jolt 与渲染——贵的在后两段），进赛道时直接复用

### 移动端专项

- [ ] **每帧预算**：1.8G 的 `fn_nurburgring` 里纹理解码与 mesh 上传都在主线程，
      分帧不给"每帧多少"的硬预算，只是把一次卡顿摊成更长的卡顿
- [ ] **先不上线程**：全项目目前没有 `std::thread` 业务用法。分帧 + 协作式让出已能
      解决"主线程被占满"，线程化留到分段计时证明某一段是纯 CPU 大头再说——
      线程会撞上 Godot 场景树只能主线程改的限制
- [ ] **首帧不抖**：`warm_up_vehicle` 与首帧 shader 编译要和加载进度分开算，
      别让"进得去"变成"进去卡一下"

### 可取消 / 失败不毁现场

- [ ] **协作式取消**：loading 页的 Back（`drive.gd:110` 已 connect）在阻塞期间点了
      没反应。分帧后每步之间查一次 token，点了立刻回大厅
- [ ] **失败不清空旧世界**：现在 `load_track_with_options` **先 `self.unload()`**
      （`:224`）再加载，失败返回 `false` 时旧赛道已经没了。改成新世界建成后再换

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
- [x] **只对座舱/车后生效**：前机盖与绕车视角不加（那里转向联动只会让人困惑）
- [x] **强度可调（0 = 关）**：写进设置 →「驾驶」，默认给一个中等值；
      这是舒适性选项，不是所有人都要

### 三、修视角漂移（只累加不回中）

- [x] **自动回中**：无角速度持续 N 秒（或松手）后 `_look_offset` 平滑回零；
      现在只有切视角（`drive.gd:721`）和重置（`:753`）会清，等于永久偏移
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

- [x] `gyro_smoke.gd:183-186` 现在**断言两个开关默认 true**，改成断言模式
      与迁移结果；补互斥（选「转向」时 `gyro_look_delta` 恒为零）与回中用例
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
- [x] 文档：`docs/build.md` §5.7、`platform/README.md`、`scripts/README.md`、`AGENTS.md` 仓库地图

### 待做（迁移与收口）

- [ ] **门面 + 薄壳**：`Platform` 门面（唯一选择点）+ 各平台薄壳（≤80 行）。
      现在 `game/` 里有 **24 处** `OS.has_feature` 裸调用，**先收口再分文件**
- [ ] **只把真差异迁进 `platform/`**：`mod_root_picker` 的 SAF 分支（iOS 没有）、
      桌面调试工具这类；不要为了"整齐"搬家
- [ ] **CI 接线**：nightly 跑两条检查；Android / iOS job 导出后核对 PCK 里只有本平台目录
- [ ] **本机旧预设的迁移提示**：真 `export_presets.cfg` 不入库，老机器不会自动获得新规则；
      导出前跑一次 `check_platform_excludes.py`，缺了就明确提示 `cp`（别让它静默漏裁）
- [ ] **i18n 不分裂**：平台差异走参数，不写两套文案（`I18n.t("中文原文")` 用中文当 key）

验收：导出 Android 与 iOS 包，各自 PCK 里**只有本平台脚本**；`game/` 的裸
`OS.has_feature` 收敛到门面一处；**本地编辑器在任何平台都能直接运行**
（不需要先跑构建脚本预处理——这一条同时否掉了"物理改写仓库"）。

## Phase 16：触屏踏板无响应（移动端可玩性阻塞）—— 代码级问题已修，待真机验收

症状：手机上按油门/刹车没反应。

先说清楚**已经排除**的部分：接线本身是好的——`touch_pedals_smoke` 用
`button_down.emit()` 验证过 `InputHub.set_touch_brake/throttle()` 会生效。
所以问题不在"值没写进去"，而在**事件根本没到按钮**，或者**到了又被别的层吃掉**。
冒烟只证明"信号接上了"，不证明"手上真能点到"。

### 三个已定位的代码级疑点（按嫌疑排序）

- [x] **踏板不避让安全区（头号嫌疑）**：`TouchPedals.MARGIN` 写死 28px
      （`game/controls/touch_pedals.gd:27`），踏板层 `_pedal_layer` 也不在 `_safe`
      这个 `MarginContainer` 里；`SafeArea.apply()` 只给 `_safe` 算边距。
      iOS 横屏的 Home 指示条、Android 手势导航条正好压在贴底边缘，那一片的触摸
      会被系统吞掉——表现就是"按下去没反应"
  - 修法：把安全区换算出的左/右/下边距作为参数传进 `TouchPedals.build()`，
    `MARGIN` 取 `max(MARGIN, inset + 8)`
- [x] **踏板层与设置层撞号**：`_pedal_layer.layer = 3`（`drive.gd:876`）与
      `SETTINGS_LAYER = 3`（`drive.gd:19`）相同。同号 `CanvasLayer` 谁在上面由树序
      决定，设置弹窗打开时行为不确定
  - 修法：把设置层提到独立层号（或踏板降到 2），别共用 3
- [x] **踏板层没有门控**：`_touch_layer` 在加载中/设置页会被隐藏
      （`drive.gd:801`、`:841`），`_pedal_layer` 从不隐藏——设置页开着时踏板还可点，
      正好和需求相反

### 先分诊，再改

- [ ] 临时在 `TouchPedals._pedal()` 的 `button_down` 回调里打一行日志，真机按一次：
      **有日志** = 接线没问题（回到上面三条）；**没日志** = 事件没到按钮
- [ ] 全局 `_input` 里打印 `InputEventScreenTouch` 的坐标与命中控件，确认是
      "没命中" 还是 "命中后被系统吞"
- [ ] `VETTURA_FORCE_TOUCH=1` 桌面用鼠标点：能点着就排除接线/层序，剩下就是真机安全区

### 顺带修（同一片代码，别拆开做）

- [x] `_apply_safe_area()` 只重建踏板、不重建滑杆（`drive.gd:137-140`）→
      转屏后滑杆 `inset` 不同步（已同时调 `_build_touch_steering()`）
- [x] `touch_pedals_smoke` 补几何断言：按钮矩形必须落在安全区内
      （`_check_safe_area_geometry()` 用传入的 insets 验四边留白）

验收：iPhone 横屏按住油门/刹车有响应、松手立刻归零；设置弹窗打开时踏板不可点；
转屏后踏板与滑杆都在安全区内、不被系统手势吞掉。

## 非目标（当前阶段）

- 自研渲染器
- 自研完整轮胎模型（优先复用成熟实现）
- 支持所有 AC 特殊 shader
- 编辑器内实时调车
- 整车内饰的物理可动件（方向盘转角 / 挡杆 / 踏板动画）——Phase 12 只做
  「能读数、能看后」，内饰动画是独立议题
