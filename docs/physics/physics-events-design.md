# 物理事件系统设计：发动机、换挡与全车事件目录

> 未实现提案（设计层），非当前代码。
> 与 [`physics-backend-abstraction.md`](physics-backend-abstraction.md) v3、
> [`physics-collision-design.md`](physics-collision-design.md)、
> [`physics-damage-design.md`](physics-damage-design.md) 同属一套分层设计。

## 1. 问题与现状

当前 `world/` 只有**碰撞**是真正的事件流：

- `world/src/world.rs:120` `ImpactEvent` + `drain_impacts()`，遥测侧有 `ImpactFrame`；
- `world/src/world.rs:779` 的 `physics.take_events()` 仅用于把 Jolt 接触流形转成 `ImpactEvent`。

其余物理子系统**只有逐帧连续状态**，没有事件：

| 子系统 | 现有状态（非事件） | 位置 |
| --- | --- | --- |
| 发动机 | `fuel_cut_s`（升挡断油）、`soft_limiter_phase`（红线限转）、`turbo_boost_bar`、`engine_power_multiplier`、`coolant_c`、`oil_c` | `world/src/vehicle/mod.rs:441-448, 652-825` |
| 变速箱 | Jolt `shift_up_rpm`/`shift_down_rpm` 自动换挡、`previous_gear` 沿 | `world/src/vehicle/constraint.rs:419`、`world/src/vehicle/mod.rs:800` |
| ERS / 制动 / 轮胎 | `ers_*`、`brake_temperatures_c`、`tyre_pressures_psi/wear/water_film_mm`、`abs`/`tc` | `VehicleSnapshot`、`world/src/telemetry.rs` |

**为什么必须补事件**：600 Hz 下一次 20–50 ms 的升挡断油或限转脉冲，靠状态采样可能整段漏掉；
从 `fuel_cut_s > 0` 也分不清是「升挡断油」「红线限转」「损伤断油」还是「燃油耗尽」。
触觉、HUD、音效、遥测、损伤与赛会系统需要**发生了什么 + 为什么 + 何时结束**的边沿信号。

## 2. 统一事件契约

在 `world/`（纯 Rust、不依赖 Godot）定义 `PhysicsEvent`，`ImpactEvent` 作为其中一支；

```rust
pub enum PhysicsEvent {
    Impact(ImpactEvent),                 // 已有
    Shift(ShiftEvent),                   // 见第 4 节
    Engine(EngineEvent),                 // 见第 5 节
    Ers(ErsEvent),
    Tyre(TyreEvent),
    Brake(BrakeEvent),
    Suspension(SuspensionEvent),
}

/// 所有事件共有的定位信息，保证可按车、按 tick 过滤与重放。
pub struct EventMeta {
    pub vehicle: VehicleHandle,
    pub tick: u64,
    pub severity: f32,   // 0..=1，无严重度概念的事件取 0
}
```

- `World::drain_events(&mut self) -> Vec<PhysicsEvent>` 为唯一出口；
  保留 `drain_impacts()` 作为只筛 `Impact` 的兼容包装。
- **不进 `physics::VehicleBackend::step` 签名**（v3 分层不变）：`physics` 仍消费标量，
  事件由 `world` 在每步施力/求解后采集。
- **边沿语义**：状态跨越配置阈值时发 `Started` / `Ended` 各一次，不每帧刷屏；
  滞回与去抖阈值可配置，避免限转/ABS 在边界抖动产生事件风暴。
- **确定性**：事件按 `(tick, vehicle, variant)` 稳定排序，固定 1/600 s 下同一输入序列
  产生同一事件流；事件摘要进入 golden replay 校验（与碰撞冲量一起）。

## 3. 消费链路

```
world::World::step_exact(1/600)
   │  状态跨阈值 / 请求被拒 → 产出 PhysicsEvent（纯数据）
   ▼
drain_events()
   ├── FeedbackFrame（controls/src/feedback.rs:223）
   │     gear / impact / limiter / slip / kerb / engine / texture 七轨触觉与扭矩预算
   ├── HUD + i18n（拒挡原因、限转、过热、爆胎、事故提示）
   ├── 音效（打齿、回火、泄压、擦墙）
   ├── 遥测（world/src/telemetry.rs 增加事件帧）
   ├── DamageState（damage-design）→ 超转/打齿/过热 → 后续性能衰减与拒挡
   └── race-control（只消费纯数据，不引入 world 依赖）
```

**与现有七轨触觉的直接对应**（`TactileChannels`，`controls/src/feedback.rs:32`）：

| 事件 | 触觉轨 |
| --- | --- |
| `Shift::Completed` / `Rejected` | `gear`（换挡冲击/打齿） |
| `Impact` / `Suspension::BottomOut` | `impact` |
| `Engine::RevLimiter` / `FuelCut(Limiter)` | `limiter` |
| `Tyre::Lockup` / `Brake::AbsIntervention` | `slip` |
| `Suspension::KerbStrike` | `kerb` |
| `Engine::OverRev` / `Stall` / `Backfire` | `engine`（调制） |
| 连续路面 | `texture`（非事件，保留状态驱动） |

## 4. 换挡事件（`ShiftEvent`）

输入统一为 `set_gear(target)`（数据化为 `Controls.target_gear: Option<i8>`；
`ShiftIntent::Up/Down` 在输入层解析为 `current ± 1` 的糖，见
[`../plans/controls-interface.md`](../plans/controls-interface.md)），
接口内部按 `ShiftMode`（`Auto / Sequential / HPattern { gears }`，`controls/src/profile.rs:121`）分支：
**序列挡拒绝跨档；H 挡任意合法挡位；两种模式都要过通用失败检查**。

```rust
pub enum ShiftEvent {
    Completed { from: i8, to: i8, duration_s: f32, rev_matched: bool },
    Rejected  { requested: i8, reason: ShiftRejectReason },
    Aborted   { requested: i8, reason: ShiftRejectReason },
}

pub enum ShiftRejectReason {
    SequentialSkip { from: i8, to: i8 },
    OutOfRange { requested: i8, min: i8, max: i8 },
    ClutchNotDisengaged,
    RpmMismatch { current_rpm: f32, target_rpm: f32, redline_rpm: f32 },
    ReverseWhileMoving { speed_mps: f32 },
    GearboxDamaged { damage: f32 },
    GearboxOverheated,
    MechanicalFailure,
    AutoShiftInhibited,
}
```

| 触发 | 后果 |
| --- | --- |
| 序列挡 1→3 | `SequentialSkip` 拒绝，保持原挡，不近似连按两次 Up |
| H 挡未踩离合强挂 | 打齿/同步器磨损累积，`gear` 轨冲击 |
| 降挡超红线（money shift） | `RpmMismatch` 拒绝或超转打滑 → `DamageState` 累加发动机/变速箱损伤 |
| 低速 1→6 | 离合打滑或熄火（按配置） |
| 高速挂倒挡 | `ReverseWhileMoving` 拒绝 |
| 变速箱事故/卡挡 | `GearboxDamaged` / `MechanicalFailure` 拒绝，进维修区修复 |

## 5. 发动机事件（`EngineEvent`，优先落地）

把现有 `fuel_cut_s` / `soft_limiter_phase` / 涡轮 / 温控从「隐式状态」提升为显式事件：

```rust
pub enum EngineEvent {
    RevLimiter { phase: LimiterPhase, rpm: f32, redline_rpm: f32 }, // Started / Ended
    FuelCut { phase: Phase, reason: FuelCutReason },
    OverRev { rpm: f32, redline_rpm: f32, severity: f32 },
    Stall { rpm: f32, reason: StallReason },
    Backfire { intensity: f32 },
    Turbo { kind: TurboEventKind, boost_bar: f32, target_bar: f32 },
    Overheat { phase: Phase, coolant_c: f32, oil_c: f32 },
    Failure { kind: EngineFailureKind, damage: f32 },
    OutOfFuel,
}

pub enum FuelCutReason { Upshift, RevLimiter, Damage, OutOfFuel, DriverLift }
pub enum TurboEventKind { Spool, Wastegate, Overboost, Surge }
pub enum EngineFailureKind { OverRev, Overheat, Detonation, Mechanical }
```

| 事件 | 触发条件（基于现有状态） | 消费与后果 |
| --- | --- | --- |
| `RevLimiter` | `engine_rpm >= redline_rpm` 进入/退出软限转脉冲（`soft_limiter_phase`） | `limiter` 轨；HUD 红线告警；反复触限累加轻度热/机械损伤 |
| `FuelCut(Upshift)` | 挡位变化沿启动 `fuel_cut_s = auto_cutoff_time`（`mod.rs:790`） | `gear` 轨；明确区分于限转断油 |
| `FuelCut(Damage / OutOfFuel)` | `DamageState` 或 `fuel_kg <= 0` | HUD/音效；断油到恢复有 Started/Ended |
| `OverRev` | 转速越过红线的安全裕度（如 `redline + 300 rpm`），尤其由 `RpmMismatch` 引起 | `engine` 轨 + 严重度；写入 `DamageState` Powertrain/Cooling 区，降低 `engine_power_multiplier` |
| `Stall` | 转速低于怠速且离合接合/失速 | 熄火、需重新点火；`engine` 轨 |
| `Backfire` | 高转收油/降挡补油/回火条件（配置曲线） | `engine` 轨 + 音效 + 尾焰表现 |
| `Turbo` | `turbo_boost_bar` 越过 spool/wastegate/overboost 阈值 | 泄压音效、过压损伤、`engine` 轨 |
| `Overheat` | `coolant_c` / `oil_c` 越过告警与损伤阈值 | HUD 告警、`engine_power_multiplier` 热衰减（已有）+ 热损伤累积 |
| `Failure` / `OutOfFuel` | `DamageState` 越过报废阈值 / 燃油耗尽 | 限功率或停机；进维修区/补给恢复 |

## 6. 其它事件（后续阶段）

| 子系统 | 事件 | 主要消费 |
| --- | --- | --- |
| `Ers` | `DeployStart/End`、`HarvestStart/End`、`OverTemp`、`BatteryFault` | HUD/音效、`ers_deploy_factor` 受限、遥测 |
| `Tyre` | `Lockup`、`AbsIntervention`、`TcIntervention`、`Puncture`、`Aquaplane` | `slip` 轨、胎压/抓地衰减（`DamageState` 或磨损模型）、赛会/遥测 |
| `Brake` | `BrakeFade`、`BrakeFailure` | HUD、`brake_factor` 衰减、刹车跑偏 |
| `Suspension` | `BottomOut`、`KerbStrike`、`LinkageFailure` | `impact`/`kerb` 轨、悬架/toe/camber 偏移（接 `DamageState`） |

## 7. 分阶段落地

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| P0 | `PhysicsEvent` / `EventMeta` / `drain_events()` 骨架；`ImpactEvent` 纳入统一队列 | 现有碰撞遥测与 `drain_impacts()` 行为不变、确定性顺序稳定 |
| P1 | `ShiftEvent` + `EngineEvent` 全量（本轮优先） | 限转/断油/超转/失速事件在 600 Hz 下无漏发；触觉/HUD/损伤闭环可测 |
| P2 | `Ers` / `Tyre` / `Brake` / `Suspension` 事件 | 事件频率受滞回控制，无风暴；遥测完整 |
| P3 | 与 `race-control` / `FeedbackFrame` / i18n 文案接线 | 所有事件文案同时有 zh_CN / en；golden replay 含事件摘要 |

## 8. 显式不做

- 不把事件塞进 `physics::VehicleBackend::step` 或新增 setter trait（v3 分层不变）；
- 不做每帧重复事件（一律 Started/Ended 边沿，滞回去抖）；
- 不依赖 Godot 类型，事件全是纯 Rust 可序列化数据，保持 headless 可测。
