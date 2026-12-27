# 物理后端 trait 组设计（v3 统一口径）

> 未实现提案，非当前代码。

> 碰撞与多体世界（车撞墙、车撞车、碎片、触发区）不能塞进单车辆控制面；
> 世界级 `WorldBackend` 契约与测试矩阵见 [`physics-collision-design.md`](physics-collision-design.md)。

> **v3 口径**：本节取代早期「7 个 setter + `PhysicsBackend` 组合 trait」草稿。
> 统一原则：**不新增与 `Controls` 重复的控制 trait，不改现有 `VehicleBackend` 签名，
> 只补一层世界级 `WorldBackend`**。碰撞后的损伤是纯数据，见
> [`physics-damage-design.md`](physics-damage-design.md)。

## 计划概述

**目标**：移除 `ChronoBackend`，引入 `Rapier3D` 作为主要物理后端，同时保留 `Jolt` 作为备选/回退方案。

**核心范式**：引擎后端必须实现全部控制面接口，模组通过配置决定运行时行为。这就像操作系统内核必须实现所有系统调用，模组通过配置决定使用哪些接口。

**计划时长**：4 个阶段，预计 2-3 周  
**当前阶段**：阶段 1 - 接口抽象设计（纠正范式：后端必须实现全部控制面）  
**相关团队**：physics 物理 crate、ext/sim GDExtension、project.godot 配置

---

## 1. 统一 trait 分组（v3）

### 1.1 分层总览

```
世界层 world/   WorldBackend: Send          多体：赛道 / 车辆 / 碎片 / 触发区 / 冲击事件
                 ├─ JoltWorldBackend        = 现有 world::World 提炼（无行为变化）
                 └─ RapierWorldBackend      = 未来可选实现
                        │ 拥有并驱动各车辆刚体
车辆层 physics/ VehicleBackend: Send        单车辆动力学，签名不变
                 ├─ SimpleBackend
                 ├─ ChronoBackend（feature chrono，默认关）
                 └─ JoltBackend（world/src/backend.rs 单车辆适配，内部持有 World）
可选查询         BackendExtension          纯技术能力查询，带默认实现
纯数据           Controls / DamageState    控制面唯一入口 / 损伤状态，不进 trait 签名
```

### 1.2 车辆层：`VehicleBackend`（现有签名，不变）

```rust
pub trait VehicleBackend: Send {
    fn spec(&self) -> &VehicleSpec;
    fn state(&self) -> &VehicleState;
    fn reset(&mut self, pose: Pose);
    fn step(&mut self, dt: f32, controls: &Controls);
}
```

`Simulation` 以 600 Hz 固定步长驱动 `Box<dyn VehicleBackend>`，不改。
**控制面覆盖要求**（取代早期 `VehicleControlInterface` 的 7 个 setter）：
每个后端都必须通过 `Controls` 处理全部字段——`throttle / brake / clutch / steering /
handbrake / shift_up / shift_down / target_gear / drs / abs / tc / ers`。硬件缺省由 `VehicleSpec`
的 `drs` / `ers` / `gearbox` 等子规格判定后降级（如无 DRS 的车忽略 `drs`），
不得静默吞非法值；换挡统一按 `set_gear(target)` 语义实现（`Up/Down` 是输入层 `current±1` 的糖），
序列挡拒绝跨档、H 挡按失败检查表挂入，并输出结构化 `ShiftEvent`（见
[`physics-events-design.md`](physics-events-design.md) §4）。

### 1.3 可选技术查询：`BackendExtension`

仅放与车辆控制无关的引擎技术能力，全部带默认实现，不作为 `VehicleBackend` 的 supertrait：

```rust
pub trait BackendExtension: Send + Sync {
    fn extra_features(&self) -> u32 { 0 }          // 位掩码：关节/形状/查询加速等
    fn max_collider_vertices(&self) -> usize { 0 }
    fn supports_joint_type(&self, _: JointType) -> bool { false }
}
```

### 1.4 世界层：`WorldBackend`（新增，从 `world::World` 提炼）

碰撞、宽相、多车调度与冲击事件归世界层，契约见
[`physics-collision-design.md`](physics-collision-design.md)：
`add_static_mesh` / `add_vehicle` / `add_debris` / `add_sensor` /
`set_controls` / `step_exact(1/600)` / `drain_events() -> Vec<PhysicsEvent>` /
`drain_impacts()`（兼容包装）/ `vehicle_state`；事件目录见
[`physics-events-design.md`](physics-events-design.md)。
损伤状态 `DamageState` 是 `world/` 内的纯数据，由 `ImpactEvent` 与发动机/换挡等事件派生，
作为有效参数乘子参与每步施力，不新增 trait（见 [`physics-damage-design.md`](physics-damage-design.md)）。

### 1.5 已废弃的提案命名（统一停用）

早期草稿中的 `VehicleControlInterface`（7 setter）、`PhysicsBackend` 组合 trait、
`VehicleDataAccess`、`PhysicsStepper` 均**未落地且与现有代码冲突**，统一停用；
相关文档已按本节对齐。

---

## 2. 迁移计划 4 个阶段

### 阶段 1：接口抽象设计（当前阶段）
**时间**：本次会议完成  
**内容**：
- [x] 统一为 v3 双层 trait 组（`VehicleBackend` + `WorldBackend` + 可选 `BackendExtension`）
- [x] 停用与 `Controls` 重复的 7 setter 控制 trait
- [x] 编写 `VehicleSpec` 与关节映射表（当前实现归属）
- [x] **不动代码**（仅在文档/设计层面重组思考）

**交付物**：`docs/physics/physics-backend-abstraction.md`

### 阶段 2：后端实现更新
**时间**：第 2-4 周  
**内容**：
- [ ] 核对各后端对 `Controls` 全部字段的覆盖与降级行为（`SimpleBackend` / `JoltBackend` / `ChronoBackend`）
- [ ] 把现有 `world::World` 提炼为 `WorldBackend`（`JoltWorldBackend`，无行为变化）
- [ ] 如推进 Rapier3D，先实现 `RapierWorldBackend` 并跑同一测试矩阵

**交付物**：可运行的 `physics` crate 补丁

### 阶段 3：Chrono 移除与备选方案
**时间**：第 4-5 周  
**内容**：
- [ ] 移除 `ChronoBackend` 的使用，标记为 `@deprecated`
- [ ] `physics/Cargo.toml` feature 矩阵调整（当前仅有 `chrono`；`jolt-backend` 等名字为草稿示意）
- [ ] `project.godot` 移除 Chrono 配置
- [ ] 文档更新：说明如何在两者间切换

**交付物**：`docs/physics/physics-chrono-removal.md`（已更新）

### 阶段 4：渐进式验收
**时间**：第 5-6 周  
**内容**：
- [ ] 编写 `Controls` 全字段覆盖测试（TC-001～TC-005，走 `Simulation + VehicleBackend`）
- [ ] 编写碰撞与多体世界测试（TC-006～TC-010，见 `physics-collision-design.md`）
- [ ] 配置驱动的行为验收（drs/ers/clutch 等由配置开关控制）
- [ ] 回退测试：确保默认 Jolt 世界（`world/`）始终可用
- [ ] 文档最终确认

**交付物**：通过验收的 `physics` crate 与完整文档

---

## 3. 关键映射设计（理论设计，无代码改动）

### 3.1 VehicleSpec 到后端控制面的映射

| VehicleSpec 域 | 类型 | 后端实现要求 | 备注 |
|----------------|------|-------------|------|
| `mass_kg: f32` | 质量 | 所有后端必须实现 | 直接兼容 |
| `wheelbase_m: f32` | 轴距 | 所有后端必须实现 | 直接兼容 |
| `cg_height_m: f32` | CG 高度 | 所有后端必须实现 | 直接兼容 |
| `frontal_area_m2: f32` | 前向面积 | 所有后端必须实现 | 相同公式，不同实现 |
| `drag_coefficient: f32` | 气动系数 | 所有后端必须实现 | 直接兼容 |
| `max_steer_angle_deg: f32` | 最大转向角 | 所有后端必须实现 | 单位相同，语法不同 |
| `gearbox: GearboxSpec` | 变速箱与挡位比 | 所有后端必须实现 | 实际字段（无顶层 `gear_ratios`） |
| `inertia: Vec3` | 惯性张量 | 所有后端必须实现 | 相同物理含义 |

### 3.2 Joint (关节) 映射设计

| Jolt 关节类型 | Rapier3D 等价物 | 参数映射策略 |
|---------------|----------------|------------|
| `HingeJoint` (悬架) | `HingeJoint` | `stiffness` → `joint stiffness`，`damping` → `joint damping`，`limit min/max` → 相同参数名 |
| `WheelJoint` (车轮) | `CylindricalJoint` | `motor velocity` → `target_velocity`，`motor force` → `max_force`，` suspension stiffness` → `spring stiffness` |
| `FixedJoint` | `FixedJoint` | 直接映射，无额外参数 |
| `SliderJoint` | `SliderJoint` | 直接映射，位置限制相同 |

### 3.3 编译时的行为选择机制

**不再有“可选接口”**，而是配置驱动的行为：

```toml
# 项目配置示例
[physics]
drs_enabled = true
ers_enabled = false
clutch_enabled = true

# 引擎读取配置并在编译/链接时确定行为
```

### 3.4 并行测试规格

| 测试编号 | 场景描述 | 后端实现要求 | 容差 |
|----------|----------|-------------|------|
| TC-001 | 静止状态油门输出 | 所有后端必须实现 | < 0.001 |
| TC-002 | 直线加速 10 秒 | 所有后端必须实现 | 同上 |
| TC-003 | 右转圆弧 (半径 20m) | 所有后端必须实现 | 同上 |
| TC-004 | 刹车从 30m/s 至停止 | 所有后端必须实现 | 同上 |
| TC-005 | 悬架压陷 (载荷 500kg) | 所有后端必须实现 | 同上 |

---

## 4. 风险评估与缓解

| 风险 | 可能性 | 影响 | 缓解措施 |
| --- | --- | --- | --- |
| 多后端对 `Controls` 覆盖不一致 | 中 | 某后端忽略 DRS/ERS/换挡边沿，手感分歧 | 按 §1.2 逐字段做覆盖测试；缺硬件按 `VehicleSpec` 子规格降级并留 warning |
| `WorldBackend` 提炼时行为漂移 | 中 | 碰撞/冲击事件变化影响回放 | 阶段 A 只提炼 trait、不改 Jolt 行为，并以 TC-006～TC-010 锁住 |
| Rapier3D API 差异与 0.2.x churn | 高 | 适配层返工 | 先锁版本、隔一层 `WorldBackend`；§4 骨架仅示意，不照搬 |
| 确定性回放漂移 | 中 | golden hash 失稳 | 固定 1/600 s、禁用车辆 sleep、碰撞冲量纳入回放校验 |

## 5. 迁移路径（v3）

```
当前代码（唯一落地）
  physics::VehicleBackend { spec/state/reset/step(&Controls) }  ← Simulation 600 Hz
  world::World（Jolt 碰撞/多车/冲击事件） + world::JoltBackend（单车辆适配）
        │
        ├─ 阶段 A：把 world::World 提炼为 WorldBackend（行为不变），补 TC-006～010
        ├─ 阶段 B：DamageState 纯数据接入（外观与性能同源，不改 trait 签名）
        └─ 阶段 C（可选）：实现 RapierWorldBackend，跑同一矩阵后再决定是否切默认
```

## 6. 立即执行的下一步

- [ ] 统一各文档停用 `VehicleControlInterface` / `PhysicsBackend` / `VehicleDataAccess` / `PhysicsStepper`
- [ ] 确认 `Controls` 全字段覆盖与缺硬件降级规则（§1.2）
- [ ] 提炼 `WorldBackend` trait 并补碰撞测试矩阵（见 `physics-collision-design.md` §7）

---

**文档版本**：v3.0（与现有代码连续的双层 trait 组）  
**状态**：设计口径已统一，尚未落地代码
