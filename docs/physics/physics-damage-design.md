# 碰撞损伤计划：外观损坏与性能衰减（A / B）

> 实施计划（未实现），非当前代码。**计划只含 A / B**：
> A＝分区定位 + AC 原生部件级外观，B＝损伤 → 性能衰减；
> C＝真塑性车身形变（node-beam / Rapier 0.36 软体）**不在本计划**，见
> [`project-roadmap.md`](../roadmap/project-roadmap.md) 第四优先。
> 输入来自 [`physics-collision-design.md`](physics-collision-design.md) 描述的
> `world::ImpactEvent`，以及 [`physics-events-design.md`](physics-events-design.md) 中的
> `EngineEvent::OverRev` / `ShiftEvent::Rejected(RpmMismatch)` 等非碰撞损伤事件；
> 本文只定义「受损之后车怎么坏、怎么表现、性能怎么变」。

## 0. 计划范围

| 档位 | 内容 | 落地阶段 | 是否在本计划 |
| --- | --- | --- | --- |
| **A** | 分区定位；AC `damage.ini` 语义的部件级变换/隐藏、划痕、玻璃裂纹、贴花、粒子、碎片 | P0、P2 | ✅ |
| **B** | `DamageState` → 有效参数乘子（气动/转向/悬架/制动/轮胎/动力/冷却）；维修与流程 | P1、P3、P4 | ✅ |
| C | 连续金属压溃：自研 node-beam 或 Rapier 0.36 塑性软体、顶点级形变 | — | ❌ 仅 roadmap 远期议题 |

## 1. 目标与边界

把一次碰撞的冲量，转成**可定位、可复现、可调参**的损伤，并分别驱动：

1. **真实损坏 → 车辆性能**：气动失衡、转向/悬架几何偏移、制动力不均、轮胎失压/爆胎、动力与冷却衰减；
2. **外观损坏 → 视觉表现**：车身部件位移/脱落、凹痕与裂纹、火花/烟雾、飞散碎片；
3. **比赛流程**：事故严重度上报 `race-control`，进维修区可修复，遥测可记录损伤状态。

边界约束：

- **KN5 车模没有损伤变形目标（morph / 分段破损网格）**：AC 原厂车模是静态网格，
  通用「顶点级挤压变形」无法跨任意 mod 车实现。外观走**部件级变换/隐藏 + 贴花 + 粒子 + 碎片**的降级方案。
- **`physics` 保持纯 Rust headless**：`DamageState` 与所有乘子放在 `world/`（纯数据），
  不进 `physics::VehicleBackend::step` 签名；`physics` 只消费已经算好的有效参数。
- **确定性**：同一撞击序列在固定 1/600 s 步长下产生同一损伤值，进入 golden replay 校验；
  不用随机数（需要随机外观时用种子）。

## 2. 现有可复用基础

| 现有能力 | 位置 | 在损伤系统中的角色 |
| --- | --- | --- |
| `ImpactEvent { a, b, position, normal, normal_impulse_ns, friction_impulse_ns, impact_speed_mps, severity }` | `world/src/world.rs:120` | 损伤输入；`severity` 已按法向速度变化归一化到 `0..=1`（约 12 m/s 饱和） |
| `VehicleTuning` 乘子（`grip_scale`、`brake_scale`、`engine_scale`、`drag_scale`、`max_steer_angle_deg`、`downforce_coefficient`） | `world/src/vehicle/mod.rs:115` | **性能衰减的现成落点**：损伤只做「有效乘子」叠加，不改车辆规格 |
| `VehicleSnapshot`（逐轮 `tyre_pressures_psi`、`tyre_wear`、`brake_temperatures_c`、`engine_power_multiplier` 等） | `world/src/vehicle/mod.rs:242` | 损伤与既有热/磨损模型叠加，并对外暴露 |
| `DebrisSpec` / `spawn_debris` | `world/src/debris.rs`、`docs/physics/physics-overview.md:518` | 撞掉的翼片/碎片作为真实刚体进世界，可继续碰撞 |
| `DetectKind::Impact`（`severity_at_least`、`hold_s`） | `race-control/src/control/detect.rs:185` | 事故检测已有；损伤状态只作纯数据补充，不反向依赖 `world` |
| 遥测帧 | `world/src/telemetry.rs` | 增加损伤区与有效乘子字段，便于回放分析 |

## 3. 数据流

```
ImpactEvent（世界坐标平均接触点 + 冲量 + severity）
   │ 1. 变换到车体局部坐标（用车辆朝向与 CG 偏移）
   ▼
DamageZone 判定（前翼 / 鼻锥 / 左前 / 右前 / 左侧 / 右侧 / 后翼 / 底板 / 座舱 / 四轮）
   │ 2. 按 zone 与冲量计算 DamageDelta（各区 0..=1 增量）
   ▼
DamageState（每车一份，单调累积，维修区/复位清零）
   ├──► 有效参数乘子 → VehicleTuning / 逐轮参数 → world 每步施力（性能影响）
   ├──► 外观驱动事件 → 部件位移/隐藏、贴花、裂纹、粒子、spawn_debris（视觉表现）
   ├──► VehicleSnapshot / Telemetry → 记录与 HUD 提示
   └──► race-control（纯数据）→ 事故、进站、退赛判定
```

**接触点定位**：`ImpactEvent.position` 是当前接触点的平均值，变换进车体局部帧后按预设包围盒
分区（`+X` 右、`+Y` 上、`-Z` 前）。多点接触流形可保留全部点取最大冲量所在区；
若接触点落在车体包围盒外（例如碎片撞击），按最近区归类或归入 `Other`，避免漏算。

## 4. 分区与性能影响映射

损伤程度 `d ∈ [0, 1]`（0 完好，1 报废），由 `severity` 与 `normal_impulse_ns`
经配置曲线计算并夹紧。**所有性能影响用乘子表达，与 `VehicleTuning` 相乘后再夹紧**：

| 损伤区 | 真实损坏假设 | 性能影响（有效参数） | 驾驶手感 |
| --- | --- | --- | --- |
| `FrontWing` 前翼 | 端板/襟翼断裂、攻角变形 | 前轴下压力按翼片权重衰减；前翼 `cd_area` 上升；左右不对称时产生附加偏航力矩 | 高速转向不足、直道阻力变大、车头「发飘」 |
| `RearWing` 后翼 | 主翼/端板损坏 | 后轴下压力衰减、阻力上升 | 高速弯甩尾、制动稳定性下降 |
| `Nose` / `FrontLeft` / `FrontRight` | 悬挂臂/转向节变形 | 对应前轮 `max_steer_angle_deg` 下降；该侧 toe/camber 偏移；悬架刚度/行程衰减 | 方向盘跑偏、单向推头、轮胎偏磨 |
| `SideLeft` / `SideRight` | 侧箱撞裂、底板撬起 | `drag_scale` 上升；地面效应 `gh_cl` 衰减；`side_force_coeff` 略降 | 直道掉速、高速侧向支撑变差 |
| `Floor` / `Diffuser` | 底板/扩散器破损 | 地面效应下压力整体衰减（按 `WingSpec.gh_cl` 权重） | 低速弯与高速弯同时失去贴地感 |
| `Wheel[i]` 车轮 | 轮辋变形、爆胎 | 该轮 `grip_scale` 骤降、气压泄漏（接 `tyre_pressures_psi` 与 `tyre_wear`）；严重时报失压 | 明显拉扯、制动跑偏、无法维持圈速 |
| `Brake[i]`（由前/侧区高冲量触发） | 制动管路/卡钳受损 | 单轮 `brake_scale` 下降 | 刹车跑偏、制动距离变长 |
| `Cooling` / `Powertrain` | 水箱/引擎/ERS 受损 | `engine_scale` / `engine_power_multiplier` 下降；散热能力下降导致更早过热；ERS deploy 功率受限 | 加速无力、长直道掉速、温度告警 |
| `Cockpit` / `Halo` | 座舱/防滚架受损 | 不直接改性能，触发安全/退赛判定 | — |

**叠加规则**（防止损伤直接把车变成「不可控」或数值爆炸）：

- 各乘子有独立下限，例如 `downforce_factor ≥ 0.35`、`grip_factor ≥ 0.25`、`engine_scale ≥ 0.3`、
  `drag_scale ≤ 2.5`、`brake_scale ≥ 0.2`；转向/几何偏移限制在几度内；
- 同一区多次撞击按 `1 - (1 - d_old)(1 - Δd)` 累积（边际递减，永不越界）；
- 性能只影响**有效参数**，不篡改 `VehicleSpec` 原值与 `VehicleState` 的运动学字段；
  复位/维修只需清 `DamageState`，无需重建刚体。

## 5. 外观损坏方案（适配任意 KN5 车模）

按「先便宜、后精细」三级降级，按损伤区触发：

1. **部件级变换/隐藏（首选）**：为常见外露件（前翼、尾翼、端板、后视镜、侧箱盖板）
   建立可配置的 **KN5 节点名 → 损伤区** 映射清单；受损时按 `d` 施加位移、倾斜、
   卡扣脱落（隐藏），并把脱落件交给 `world::spawn_debris()` 成为真实碎片。
   找不到节点就静默跳过该级，不报错。
2. **表面效果**：凹痕/刮擦贴花、玻璃裂纹 shader、碳纤断裂纹理，按区挂载在车体局部坐标。
3. **粒子与灯光**：高冲量撞击触发火花、轮胎烟、冒烟（动力/制动损伤），由 `game/fx/` 表现层消费事件，
   物理层只发纯数据。

外观与性能**同源**：同一个 `DamageState` 决定「前翼歪了多少」和「前轴下压力掉了多少」，
避免「看着完好却突然推头」或「翼断了却没性能变化」。

## 6. 数据模型草案

```rust
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DamageZone {
    FrontWing, RearWing, Nose, FrontLeft, FrontRight,
    SideLeft, SideRight, Floor, Cockpit, Wheel(Wheel), Cooling, Other,
}

/// 一次撞击在某一区造成的增量（0..=1）。
pub struct DamageDelta { pub zone: DamageZone, pub amount: f32 }

/// 每车累积损伤与有效乘子，纯数据、可序列化进遥测与回放。
pub struct DamageState {
    pub zones: [f32; DamageZone::COUNT],
    pub aero_front_factor: f32,   // 前轴下压力保留比例
    pub aero_rear_factor: f32,    // 后轴下压力保留比例
    pub drag_multiplier: f32,
    pub steer_lock_factor: f32,
    pub toe_offset_rad: [f32; 4],
    pub camber_offset_rad: [f32; 4],
    pub grip_factor: [f32; 4],
    pub brake_factor: [f32; 4],
    pub engine_factor: f32,
    pub ers_deploy_factor: f32,
    pub cooling_factor: f32,
}
```

阈值与曲线放 `damage.toml`（每车可覆写）：

```toml
[impact]
severity_curve = "quadratic"   # severity -> 区损伤增量
zone_radius_scale = 1.0
[limits]
min_downforce_factor = 0.35
max_drag_multiplier = 2.5
[visual]
node_map = "damage_nodes/<car_id>.toml"   # KN5 节点名 -> DamageZone
```

## 7. 分阶段落地（仅 A / B）

| 阶段 | 档位 | 内容 | 验收 |
| --- | --- | --- | --- |
| P0 定位与分区 | A | `ImpactEvent.position` 转车体局部坐标，输出 `DamageDelta`；把 `a/b` 与 `normal` 保留在遥测 | 正撞前翼/侧撞/追尾分别命中正确分区；无 NaN/越界 |
| P1 性能衰减 | B | `DamageState` 汇总为有效乘子，接入 `world` 的气动、悬架/转向、轮胎、制动、动力链 | 前翼坏了出现可测的前后下压力差；爆胎单轮抓地下降；所有乘子夹紧；确定性与 golden replay 稳定 |
| P2 外观表现 | A | KN5 节点映射（`damage.ini [VISUAL_OBJECT_n]` 优先）+ 部件变换/隐藏 + `spawn_debris` + 贴花/粒子 | 缺节点清单的车不崩、只降级；外观与性能同源 |
| P3 维修与流程 | B | 维修区/复位清零、赛会事故与退赛判定、遥测/HUD 损伤提示 | 进维修区后性能完全恢复；`race-control` 只消费纯数据 |
| P4 平衡调校 | B | 调 `damage.toml` 曲线与上下限，跑同一撞击脚本对比圈速/手感 | 轻擦不毁车、重撞可继续开回维修区但不「瞬移报废」 |

## 8. 显式不做

- 不做 C：通用顶点级车身挤压、node-beam 或 Rapier 0.36 塑性软体（KN5 静态网格无变形目标，
  跨 mod 不可行；Jolt 软体无塑性且车轮看不到软体）——只在 roadmap 第四优先跟踪，
  待桌面 + arm64 的 600 Hz / 确定性探针达标后再评估；
- 不做损伤对物理后端 trait 的侵入（`physics::VehicleBackend` 签名不变）；
- 不做随机损毁；碎片的视觉随机需固定种子以保证回放一致；
- 损伤不直接改 `VehicleSpec`，只改每步使用的有效参数。
