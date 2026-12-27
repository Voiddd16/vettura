# Rapier3D 适配层设计文档

> 未实现提案，非当前代码。

> 下文骨架代码为伪代码（多处 API 非 Rapier3D 真实签名）；碰撞世界映射与真实契约见
> [`physics-collision-design.md`](physics-collision-design.md)。

## 1. Rapier3D API 分析

### 1.1 核心结构体

| Rapier3D 结构体 | 对应物理概念 | 备注 |
|----------------|-------------|------|
| `rapier3d::RigidBody` | 车体主体 | 保存位置、速度、角度、角速度 |
| `rapier3d::Collider` | 碰撞体 | Box、Sphere、ConvexHull 等形状 |
| `rapier3d::HingeJoint` | 悬架/转向关节 | 限角、弹性、电机控制 |
| `rapier3d::CylindricalJoint` | 轮子关节 | 线性滑动 + 旋转 |
| `rapier3d::RigidBodySet` | 碰撞体集合 | 所有刚体的容器 |
| `rapier3d::BodyHandle` | 刚体句柄 | 通过 ID 访问特定刚体 |
| `rapier3d::CollisionGroup` | 碰撞组 | 分组过滤 |

### 1.2 方法签名

```rust
// 创建刚体
fn rigify() -> RigidBody;

// 设置质量
fn set_mass(&mut self, mass: f32);

// 设置位置
fn set_position(&mut self, pos: &Vector<f32>);

// 步进模拟
fn step(&mut self, dt: f32);

// 关节创建
fn hingejoint(
    &mut self,
    body_handle_a: Handle,
    local_anchor_a: &Vector<f32>,
    body_handle_b: Handle,
    local_anchor_b: &Vector<f32>,
    axis: &Vector<f32>,
) -> Handle;
```

---

## 2. 适配器分层（v3 统一口径）

按 [`physics-backend-abstraction.md`](physics-backend-abstraction.md) §1：
单车辆动力学仍是 `physics::VehicleBackend`（`spec/state/reset/step(dt, &Controls)`），
多体碰撞归 `WorldBackend`。若未来推进 Rapier3D，实现的是 `RapierWorldBackend: WorldBackend`
（以及可选的 `BackendExtension`），**不需要**另立 `PhysicsBackend` /
`VehicleDataAccess` / `PhysicsStepper` 等未落地 trait。

```mermaid
classDiagram
    class WorldBackend {
        <<trait>>
        +add_static_mesh()
        +add_vehicle()
        +add_debris()
        +add_sensor()
        +set_controls()
        +step_exact(dt)
        +drain_impacts()
        +vehicle_state()
    }
    class RapierWorldBackend {
        +rapier_world: rapier3d::World
        +bodies: RigidBodySet
        +colliders: ColliderSet
    }
    class BackendExtension {
        <<trait, optional>>
        +extra_features() ~u32~
        +max_collider_vertices() ~usize~
        +supports_joint_type() ~bool~
    }
    WorldBackend <|-- RapierWorldBackend
    BackendExtension <|.. RapierWorldBackend
```

---

## 3. 参数映射表

### 3.1 VehicleSpec 域映射

| VehicleSpec 域 | 类型 | Jolt 映射方法 | Rapier3D 映射方法 | 备注 |
|----------------|------|---------------|-------------------|------|
| `mass_kg` | Float | `body.set_mass(mass)` | `body.set_mass(mass)` | 1:1 直接兼容 |
| `wheelbase_m` | Float | `collider.set_size()` | `collider.set_size()` | 1:1 直接兼容 |
| `cg_height_m` | Float | `body.set_pos()` | `body.set_pos()` | 1:1 直接兼容 |
| `frontal_area_m2` | Float | drag 计算中使用 | drag 计算中使用 | 相同公式 |
| `drag_coefficient` | Float | `body.set_drag()` | `body.set_drag()` | 1:1 直接兼容 |
| `max_steer_angle_deg` | Float | `joint.set_angle_limit()` | `joint.set_angle_limit()` | 1:1 直接兼容 (度) |
| `gearbox: GearboxSpec` | Struct | 挡位比映射 | 挡位比映射 | 实际字段（无顶层 `gear_ratios`） |
| `inertia` | Vec3 | half_extents 计算 | half_extents 计算 | 相同物理含义 |

### 3.2 Joint (关节) 映射

| Jolt 关节类型 | Rapier3D 等价物 | 参数映射策略 | 备注 |
|---------------|----------------|-------------|------|
| `HingeJoint` (悬架) | `HingeJoint` | `stiffness` → `joint stiffness`，`damping` → `joint damping`，`limit min/max` → 相同参数名 | 结构相同，数值直接映射 |
| `WheelJoint` (车轮) | `CylindricalJoint` | `motor velocity` → `target_velocity`，`motor force` → `max_force`，` suspension stiffness` → `spring stiffness` | 电机参数重命名，悬架参数直接映射 |
| `FixedJoint` | `FixedJoint` | 直接映射 | 无额外参数 |
| `SliderJoint` | `SliderJoint` | 直接映射 | 位置限制相同 |

### 3.3 物理学常数映射

| 常量 | Jolt 默认值 | Rapier3D 默认值 | 调整必要性 |
|------|-----------|----------------|----------|
| 重力 | 9.80665 m/s² | 9.80665 m/s² | 无需调整 |
| 时间步长 | 1/600 s (项目设置) | 1/600 s (与 `world::World::fixed_dt` 一致) | 两端必须固定 1/600 s，避免碰撞穿透与回放漂移 |
| 空气密度 | 1.225 kg/m³ | 1.225 kg/m³ | 无需调整 |
| 摩擦系数 | 材质相关 | 材质相关 | **需人工映射每个碰撞体** |
| 弹性系数 | 0.0 (默认) | 0.0 (默认) | 无需调整 (若有不同请检查 Godot 设置) |

---

## 4. 适配层实现骨架

> ⚠️ 以下为**概念示意伪代码**，多处方法名并非 Rapier3D 真实 API（如 `RigidBody::new`、
> `physics_set.step(dt)`、`body.set_drag()`、`rigify()`），**禁止照搬**；
> 实际实现须以选定 Rapier3D 版本的 docs.rs 为准，并按 v3 分层实现 `WorldBackend`。

```rust
// ============================
// Rapier3D 适配层骨架
// ============================

use rapier3d::{
    prelude::*,
    geometry::*,
    dynamics::*,
};

use crate::{
    specs::vehicle_spec::VehicleSpec,
    state::vehicle_state::VehicleState,
    controls::Controls,
};

// ============================
// Rapier3DAdapter：实现 PhysicsBackend
// ============================

pub struct Rapier3DAdapter {
    /// Rapier 物理世界
    physics_set: RigidBodySet,
    /// 主车刚体句柄
    main_body: Handle,
    /// 轮子句柄列表
    wheel_handles: Vec<Handle>,
    /// 车辆规格
    spec: VehicleSpec,
    /// 当前状态
    state: VehicleState,
    /// 是否已初始化
    initialized: bool,
}

impl Rapier3DAdapter {
    /// 创建新适配器
    pub fn new(spec: VehicleSpec) -> Result<Self, String> {
        let mut physics_set = RigidBodySet::new();
        physics_set broadphase_mut().set_sap_threshold(10.0);
        
        let mut adapter = Self {
            physics_set,
            main_body: Handle::undefined(),
            wheel_handles: Vec::new(),
            spec,
            state: VehicleState::default(),
            initialized: false,
        };
        
        // 创建主车身体
        let main_handle = adapter.create_main_body()?;
        adapter.main_body = main_handle;
        
        // 创建轮子
        for (i, wheel_spec) in spec.wheels.iter().enumerate() {
            let wheel_handle = adapter.create_wheel(i, wheel_spec)?;
            adapter.wheel_handles.push(wheel_handle);
        }
        
        adapter.initialized = true;
        Ok(adapter)
    }
    
    /// 创建主车身体
    fn create_main_body(&mut self) -> Result<Handle, String> {
        let mass = self.spec.mass_kg;
        let position = self.state.position;
        let half_extents = self.calc_half_extents();
        
        let handle = self.physics_set.insert(
            RigidBody::new(mass, position, Default::default()),
            Collider::cuboid(half_extents.x, half_extents.y, half_extents.z),
        ).map_err(|e| format!("Failed to insert main body: {}", e))?;
        
        Ok(handle)
    }
    
    /// 创建轮子
    fn create_wheel(&mut self, index: usize, wheel_spec: &WheelSpec) -> Result<Handle, String> {
        let wheel_pos = self.calc_wheel_position(index);
        let radius = wheel_spec.radius_m.max(0.01);
        let width = wheel_spec.width_m.max(0.01);
        
        let handle = self.physics_set.insert(
            RigidBody::mass_properties(
                self.spec.mass_kg * 0.25, // 每个轮子质量占总质量 25%
                Position::new(wheel_pos.x, wheel_pos.y, wheel_pos.z),
                Default::default(),
            ),
            Collider::cylinder(radius, width),
        ).map_err(|e| format!("Failed to insert wheel collider: {}", e))?;
        
        Ok(handle)
    }
    
    /// 计算半径 extents（用于主体碰撞体）
    fn calc_half_extents(&self) -> Vector<f32> {
        let half_w = self.spec.wheels.iter()
            .map(|w| w.position.x.abs() + w.width_m.max(0.0) * 0.5)
            .fold(0.0f32, f32::max)
            .max(0.2) + 0.02;
        
        let half_l = self.spec.wheels.iter()
            .map(|w| w.position.z.abs() + w.radius_m.max(0.0))
            .fold(0.0f32, f32::max)
            .max(0.3) + 0.05;
        
        let half_h = (self.spec.cg_height_m - 0.12).clamp(0.10, 0.55);
        
        Vector::new(half_w, half_l, half_h)
    }
    
    /// 计算轮子位置
    fn calc_wheel_position(&self, index: usize) -> Vector3 {
        let wheel_spec = &self.spec.wheels[index];
        Vector3::new(
            wheel_spec.position.x,
            wheel_spec.position.y,
            wheel_spec.position.z,
        )
    }
    
    /// 实现：数据访问
    fn data_access(&self) -> &dyn VehicleDataAccess {
        // 从 Rapier 状态更新 VehicleState
        // ... (省略具体实现)
        &self.state as &dyn VehicleDataAccess
    }
    
    /// 实现：步进驱动
    fn step(&mut self, dt: f32, controls: &Controls) -> u32 {
        if dt <= 0.0 || !dt.is_finite() {
            return 0;
        }
        
        // 1. 更新控制输入到物理状态
        self.update_controls(controls);
        
        // 2. 固定步长模拟
        self.physics_set.step(dt);
        
        // 3. 读取状态回 VehicleState
        self.read_state();
        
        // 4. 返回运行的子步数 (模拟 Jolt 的行为)
        1 // simplified: 1 step per call
    }
    
    /// 实现：控制接口
    fn update_controls(&mut self, controls: &Controls) {
        // 设置转向角 (映射 max_steer_angle_deg)
        let steer = controls.steering.clamp(-1.0, 1.0) * self.spec.max_steer_angle_deg.to_radians();
        // 通过关节设置转向目标
        if let Some(joint) = self.joints.get("suspension_front_left") {
            // joint.set_target_rotation(steer);
        }
        
        // 设置油门/刹车
        // ... (省略具体实现)
    }
    
    /// 实现：读取状态
    fn read_state(&mut self) {
        // 从 Rapier 读取主体状态
        if let Some(body) = self.physics_set.body(self.main_body) {
            self.state.position = body.translation();
            self.state.linear_velocity = body.linear_velocity();
            self.state.angular_velocity = body.angular_velocity();
            // ... (读取其他状态)
        }
        
        // 读取轮子状态
        for (i, handle) in self.wheel_handles.iter().enumerate() {
            if let Some(body) = self.physics_set.body(*handle) {
                // 更新第 i 个轮子的状态
                // ...
            }
        }
    }
    
    /// 实现：额外功能
    fn extra_features(&self) -> u32 {
        // Rapier3D 特有的功能位
        let mut flags: u32 = 0;
        // ... 设置 bit 对应的标志
        flags
    }
    
    fn max_collider_vertices(&self) -> usize {
        // Rapier3D 的限制
        256 // 或其他具体数值
    }
    
    fn supports_jointer_type(&self, jt: JointerType) -> bool {
        // Rapier3D 对特定关节的支持情况
        match jt {
            JointerType::Hinge => true,
            JointerType::Slider => true,
            JointerType::Fixed => true,
            JointerType::Cylindrical => true,
        }
    }
}

// ============================
// 旧草稿 trait 实现（v3 应改为 impl WorldBackend for RapierWorldBackend）
// ============================

impl PhysicsBackend for Rapier3DAdapter {
    fn data_access(&self) -> &dyn VehicleDataAccess {
        self.data_access()
    }
    
    fn step(&mut self, dt: f32, controls: &Controls) -> u32 {
        self.step(dt, controls)
    }
    
    fn control_interface(&self) -> &dyn VehicleControlInterface {
        self as &dyn VehicleControlInterface
    }
    
    fn extra_features(&self) -> u32 {
        self.extra_features()
    }
}
```

---

## 5. 并行测试规格

### 5.1 测试用例设计

| 测试编号 | 场景描述 | Jolt 输出 | Rapier3D 输出 | 容差 |
|----------|----------|-----------|------------|------|
| TC-001 | 静止状态油门输出 | position: (0,0,0), speed: 0.0 | position: (0,0,0), speed: 0.0 | < 0.001 |
| TC-002 | 直线加速 10 秒 | position: (50,0,0) ± 2m, speed: 10.0 ± 1.0 m/s | 同上 | 同上 |
| TC-003 | 右转圆弧 (半径 20m) | path curvature: 0.05 ± 0.01 | 同上 | 同上 |
| TC-004 | 刹车从 30m/s 至停止 | stopping_distance: 45 ± 5m | 同上 | 同上 |
| TC-005 | 悬架压陷 (载荷 500kg) | suspension_compression: 0.1m ± 0.02 | 同上 | 同上 |

### 5.2 测试运行流程

```mermaid
flowchart TD
    A[输入相同控制序列] --> B[并行运行 Jolt 测试]
    A --> C[并行运行 Rapier3D 测试]
    B --> D[记录输出: position, velocity, angles]
    C --> D
    D --> E[计算偏差]
    E --> F{偏差 < 容差?}
    F -- 是 --> G[通过]
    F -- 否 --> H[记录最大偏差, 进行参数微调]
```

### 5.3 容差标准

| 指标 | 容差 | 备注 |
|------|------|------|
| 位置 (x,y,z) | < 5 厘米 | 长时间模拟累积误差 |
| 速度 (m/s) | < 0.1 m/s | 短时间内应非常精确 |
| 关节角度 (度) | < 2 度 | 悬架压陷位移 |
| 轮子转速 (rad/s) | < 5% | 速度成比例误差 |

---

## 6. 迁移注意事项

### 6.1 已知限制

| 功能 | 状态 | 备注 |
|------|------|------|
| Compound Colliders | ⚠️ 有限制 | 大规模复合碰撞体性能不如简单形状；建议拆分为多个简单碰撞体 |
| Sleep States | ⚠️ 需验证 | 睡眠状态在某些配置下表现不稳定；项目中可能需要显式禁用睡眠 |
| Rope Joints | ✅ 支持 | 新特性，可用于拖车、绳索效果 |
| 查询性能 | ✅ 更快 | benchmarks 显示 4x 优于 Jolt |

### 6.2 从 Jolt 迁移的逐步方案

1. **第一阶段**：仅将 Single Box/Sphere Collider 迁移
2. **第二阶段**：迁移 HingeJoint (悬架)
3. **第三阶段**：迁移 WheelJoint (车轮)
4. **第四阶段**：迁移所有车模，完成回退测试

### 6.3 回退机制

```toml
# Cargo.toml features 示意（当前 physics/Cargo.toml 仅有 chrono feature）
[features]
default = ["jolt-backend"]  # 默认使用 Jolt
jolt-backend = []            # Jolt 后端
rapier3d-backend = ["rapier3d/derive"]  # Rapier3D 后端 (可选)
```

### 6.4 碰撞世界映射

静态三角网、车体/碎片刚体、碰撞层过滤、撞击冲量事件与高速 CCD 的映射原则见
[`physics-collision-design.md`](physics-collision-design.md) §6；实现时以实际 Rapier3D
版本的 API 为准，不要照搬 §4 的伪代码签名。

---

## 7. 风险评估（示意）

| 风险 | 可能性 | 影响 | 缓解措施 |
|------|--------|------|----------|
| **参数不兼容** | 高 | 车辆行为异常 | 完整的参数映射表，迁移前在测试场景验证 |
| **关节实现差异** | 中 | 悬架/车轮行为不同 | 从 FixedJoint → HingeJoint → WheelJoint 逐步递进 |
| **编译时间增加** | 低 | 开发效率轻微下降 | 仅在需要 Rapier3D 的 feature 开启时编译 |
| **社区/文档缺口** | 中 | 迁移困难 | 参考 Rapier 源码注释，建立项目内部知识库 |

---

## 8. 成功标准检查表（v3 口径）

### 8.1 架构成功标准
- [ ] `WorldBackend` 契约已定义，`JoltWorldBackend`（现有 `world::World`）无行为变化地满足它
- [ ] `RapierWorldBackend`（若推进）完整实现 `WorldBackend`
- [ ] `physics::VehicleBackend` 签名与 `Simulation` 均无需修改即可切换世界后端
- [ ] `BackendExtension` 仅含可选技术查询（带默认实现），不作为 `VehicleBackend` supertrait

### 8.2 测试成功标准
- [ ] TC-001～TC-005 单车基准在现有后端上通过
- [ ] TC-006～TC-010 碰撞/多体矩阵在 Jolt 与 Rapier（若实现）上运行
- [ ] 位置偏差 < 5 cm、速度偏差 < 0.1 m/s、关节角偏差 < 2°
- [ ] 回退：Jolt 世界始终可用，Rapier 失败不影响默认构建

### 8.3 文档成功标准
- [ ] `docs/physics/physics-collision-design.md` 覆盖碰撞分层、CCD、确定性与事件
- [ ] `docs/physics/physics-damage-design.md` 覆盖损伤分区与性能乘子
- [ ] `docs/physics/physics-migration-checklist.md` 描述切换步骤
- [ ] §4 骨架已明确标注伪代码，不与实际 API 混淆

---

**文档版本**：v3.0（与 `physics-backend-abstraction.md` 统一口径）  
**状态**：适配层设计示意，尚未落地代码
