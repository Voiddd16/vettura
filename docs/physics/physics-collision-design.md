# 物理后端迁移补充：车辆碰撞与多体世界契约

> 未实现提案（契约设计），非当前代码；用于补齐
> [`physics-backend-abstraction.md`](physics-backend-abstraction.md)、
> [`physics-rapier3d-adapter.md`](physics-rapier3d-adapter.md) 与
> [`physics-chrono-removal.md`](physics-chrono-removal.md) 中缺失的碰撞维度。

> 本文管「接触与冲击事件」；撞击后的外观损毁与性能衰减见
> [`physics-damage-design.md`](physics-damage-design.md)。
> `ImpactEvent` 在全车事件目录里是 [`physics-events-design.md`](physics-events-design.md)
> 的 `PhysicsEvent::Impact` 一支。

## 1. 问题诊断

现有后端提案把「后端」等同于**单车辆控制面**（`VehicleControlInterface` 的 7 个 setter、
`BackendExtension` 的技术位、单车辆 `Simulation` 驱动），测试也只覆盖单车直线/转弯/刹车/悬架
（TC-001～TC-005）。但**碰撞天然是多体、世界级的问题**，无法塞进单车辆的 `step(dt, controls)`：

- 车撞护栏、车撞车、车撞碎片、传感器触发区都至少涉及两个刚体与一个共同的世界；
- 接触判定、宽相、约束求解、接触事件必须由同一世界在同一固定步长内统一推进；
- 单车辆 `VehicleBackend::step` 拿不到其他车辆/赛道几何的句柄，也无权修改对方刚体。

**关键事实**：当前代码其实已经有完整的 Jolt 世界碰撞实现，只是**没有抽象成后端契约**：

| 现有位置 | 已有能力 |
| --- | --- |
| `world/src/world.rs:83` | `ContactEntity`（Vehicle / Debris / TrackObject / Ground / Other） |
| `world/src/world.rs:120` | `ImpactEvent`（位置、法线、法向/摩擦冲量、`impact_speed_mps`、`severity`） |
| `world/src/world.rs:573` | `add_static_mesh()`：静态三角网按 2000 m 确定性分块，共用同一 `TrackObjectId` |
| `world/src/world.rs:1289` | `impacts()` / `drain_impacts()`；`World::step_exact(1/600)` 统一推进 |
| `world/src/vehicle/mod.rs:133,140` | `collision_friction = 0.6`、`collision_restitution = 0.0` |
| `world/src/vehicle/constraint.rs:444` | `VehicleCollisionTester::cast_sphere(ObjectLayer::MOVING, ...)`（车轮射线过滤） |
| `world/src/backend.rs` | `JoltBackend` 是把单个 `World` 包装成 `VehicleBackend` 的**单车辆便捷适配**，文档注明多车应直接用 `World` |

因此正确方向不是给单车辆 trait 加碰撞方法，而是**把 `World` 提炼为世界级后端契约**，
让 `JoltBackend` / 未来的 `RapierWorldBackend` 在同一契约下可替换。

## 2. 双层后端架构

```
┌─────────────────────────────────────────────────────────────┐
│ 世界层：WorldBackend（多体：赛道 / 车辆 / 碎片 / 触发器）      │
│   add_static_mesh / add_vehicle / add_debris / step(dt)      │
│   drain_impacts() -> Vec<ImpactEvent>                        │
│   ├─ JoltWorldBackend   = 现有 world::World（可直接提炼）      │
│   └─ RapierWorldBackend = 未来可选实现                        │
└───────────────────────────┬─────────────────────────────────┘
                            │ 拥有并驱动每个车辆的刚体 + 悬架约束
┌───────────────────────────▼─────────────────────────────────┐
│ 车辆层：VehicleBackend（单车辆动力学，physics crate）          │
│   spec / state / reset / step(dt, controls)                  │
│   SimpleBackend / ChronoBackend(废弃) / JoltBackend(单车辆壳)  │
└─────────────────────────────────────────────────────────────┘
```

- **世界层**归 `world/`（Jolt）与未来的对应适配层，**车辆层**归 `physics/`；
  两者边界与 `AGENTS.md` 的 crate 约束一致：`physics` 继续不碰碰撞几何、不依赖 godot-rust，
  保持 headless 可测。
- 单车辆回归测试仍走 `Simulation + VehicleBackend`；涉及碰撞的测试一律走 `WorldBackend`。

## 3. 世界级契约草案

只定义引擎无关的最小接口；具体类型优先复用 `world/src/world.rs` 已有的纯数据结构
（必要时上提到 `track` 或一个不依赖引擎的 `collision` 模块）。

```rust
/// 碰撞层位掩码：赛道、车辆底盘、车轮射线、碎片、触发区。
bitflags! { struct CollisionLayer: u32 { /* TRACK, VEHICLE, WHEEL_RAY, DEBRIS, SENSOR */ } }

/// 与刚体关联的碰撞体描述（形状/变换/摩擦/弹性/所属层与过滤掩码）。
pub struct ColliderDesc { /* shape, local_pose, friction, restitution, layers, filter */ }

/// 接触事件：复用 world::ImpactEvent，新增开始/结束语义与接触点法向。
pub enum CollisionEvent { Started(ImpactEvent), Persisted(ImpactEvent), Ended(ContactEntity, ContactEntity) }

pub trait WorldBackend: Send {
    fn add_static_mesh(&mut self, vertices: &[Vec3], triangles: &[[u32; 3]],
                       friction: f32, restitution: f32) -> WorldResult<TrackObjectId>;
    fn add_vehicle(&mut self, spec: VehicleSpec, pose: Pose) -> WorldResult<VehicleHandle>;
    fn add_debris(&mut self, desc: ColliderDesc, pose: Pose) -> WorldResult<DebrisHandle>;
    fn add_sensor(&mut self, desc: ColliderDesc, pose: Pose) -> WorldResult<SensorHandle>;
    fn set_controls(&mut self, handle: VehicleHandle, controls: Controls) -> WorldResult<()>;
    fn step_exact(&mut self, dt: f32) -> WorldResult<()>;
    fn drain_impacts(&mut self) -> Vec<ImpactEvent>;
    fn vehicle_state(&self, handle: VehicleHandle) -> Option<VehicleState>;
}
```

`WorldBackend` 的操作在当前 `world::World` 中几乎全部存在，属于**提炼契约而非重写**；
新增的只有 `add_sensor`（非实体触发区）与 `CollisionEvent` 的开始/结束边界（按需）。

## 4. 碰撞分层、过滤与稳定性

| 组合 | 期望行为 | 关键细节 |
| --- | --- | --- |
| 车轮 ↔ 赛道/路肩 | 射线/球体探测，驱动悬架与轮胎载荷 | 用 `VehicleCollisionTester::cast_sphere(ObjectLayer::MOVING, ...)`；**必须排除自身底盘与其他车轮**，避免双接触把车顶飞 |
| 底盘 ↔ 赛道/护栏 | 刚体接触，撞击/擦墙响应 | 悬挂承担承重，底盘碰撞体只处理冲击；否则出现「悬架 + 底盘」两套支撑互相打架 |
| 底盘 ↔ 底盘 | 车撞车（追尾、侧面刮蹭、并排挤位） | 默认 `restitution = 0.0`、`friction = 0.6`，避免弹跳；冲量经 `ImpactEvent` 上报 |
| 底盘/车轮 ↔ 碎片 | 撞击碎片 | 质量比过大时限制碎片对车的反作用，避免单粒碎片把车弹飞 |
| 触发区 ↔ 车辆 | 非实体检测（维修区、计时线、检查点） | 只生成事件、不产生冲量，与 `race-control`/计时解耦 |

数值与确定性约束：

- 固定步长 **1/600 s**（`world/src/world.rs:261`），提案中 Rapier 表格写的 `1/60 s` 是错误，须更正；
- 90 m/s 下每步位移约 0.15 m，薄护栏与高速追尾需 **CCD**（连续碰撞检测）或保证墙厚 ≥ 0.3 m；
- 车辆刚体禁用 sleep，避免静止后碰撞唤醒不一致；
- 碰撞求解的接触顺序、宽相与冲量要进入确定性回放（golden replay hash）的输入/输出校验，
  不能只哈希单车辆 `VehicleState`；
- `ImpactEvent.severity`（按法向速度变化归一化到 `0..=1`，约 12 m/s 饱和）作为统一的
  严重度信号，后续给遥测、赛会事故判定与音效使用，不直接绑定具体系统。

## 5. 后端对等的碰撞测试矩阵

在 TC-001～TC-005 单车用例之后追加：

| 编号 | 场景 | 验收点 |
| --- | --- | --- |
| TC-006 | 90 m/s 撞静止护栏 | 不穿透；`ImpactEvent` 含 `TrackObject`；法向速度变化与 `severity` 合理 |
| TC-007 | 双车低速追尾 | 两车动量守恒（容差内）；无弹跳；双方都收到 `Vehicle` 事件 |
| TC-008 | 并排侧向刮蹭 | 位置/朝向连续，无抖动或弹开；摩擦冲量非零 |
| TC-009 | 车撞碎片 + 传感器穿过 | 碎片被推开而车不弹飞；传感器只发事件不施加冲量 |
| TC-010 | 同一碰撞输入在 Jolt / Rapier 各自重复 1000 步 | 各自逐位可复现；两套后端间对比事件与位置在容差内 |

## 6. 与 Rapier3D 提案的映射原则

[`physics-rapier3d-adapter.md`](physics-rapier3d-adapter.md) 中的骨架代码目前是伪代码
（如 `RigidBody::new`、`physics_set.step(dt)`、`body.set_drag()`、`rigify()` 并非 Rapier3D 真实 API），
因此本补充只约定**契约与行为**，不沿用那些签名。真正实现 `RapierWorldBackend` 时按下表核对实际 crate API：

| 契约能力 | Jolt（现有） | Rapier3D（待核对实际版本 API） |
| --- | --- | --- |
| 静态三角网 | `add_static_mesh` 分块 | `ColliderBuilder::trimesh`，同样需大场景分块 |
| 车辆动态刚体 + 碰撞体 | `BodyInterface` + `BoxShape` | `RigidBodyBuilder::dynamic` + `ColliderBuilder::cuboid` |
| 碰撞层过滤 | `ObjectLayer` / `BroadPhaseLayer` | `CollisionGroups` / `SolverGroups` |
| 撞击事件与冲量 | 接触流形 + `normal_impulse_ns` | `ActiveEvents::COLLISION_EVENTS` + 接触力事件 |
| 高速防穿透 | CCD / 厚墙 | `RigidBodyBuilder::ccd_enabled(true)` |

## 7. 分阶段引入

1. **A. 提炼契约（无行为变化）**：把 `world::World` 已实现的能力上提为 `WorldBackend` trait，
   `JoltBackend` 单车辆壳保持不变；`physics::VehicleBackend` 不改签名。
2. **B. 补测试与事件通道**：实现 TC-006～TC-010；把 `drain_impacts()` 的输出接到遥测
   `WeatherFrame` 之外的碰撞帧、赛会事故检测（只消费纯数据 `ImpactEvent`，不引入
   `race-control → world` 依赖）与后续表现层。
3. **C. 参数与手感调校**：按 `collision_friction` / `collision_restitution` 建调参基线，
   明确触发区、碎片质量比与 CCD 阈值。
4. **D. 后端可替换**：若推进 Rapier3D，先实现 `RapierWorldBackend` 并跑同一测试矩阵，
   再决定是否替换默认 Jolt；`VehicleBackend` 层无需随碰撞改动。

## 8. 与其他提案文档的一致性

三份后端提案已按 v3 统一口径对齐（见 `physics-backend-abstraction.md` §1）：
- 单车辆层沿用 `physics::VehicleBackend` + `Controls`，停用 7 setter 的
  `VehicleControlInterface` 与未定义的 `PhysicsBackend` / `VehicleDataAccess` / `PhysicsStepper`；
- 世界层新增本文的 `WorldBackend`（`JoltWorldBackend` / 未来 `RapierWorldBackend`）；
- 损伤层是纯数据 `DamageState`，不进 trait 签名（见 `physics-damage-design.md`）；
- `physics-rapier3d-adapter.md` 已更正 1/600 s、标注 §4 为伪代码、成功标准改用 v3 命名；
  `physics-migration-checklist.md` 已加第八阶段碰撞与多体世界检查项。
