# Chrono 移除计划文档

> 未实现提案，非当前代码。 文中 `docs/physics/api.md` 为提案中规划的文件名，尚未创建；`physics-migration-checklist.md` 对应本系列已落盘的迁移检查清单。

> **v3 口径校准**：本文中的 `VehicleControlInterface`、`PhysicsBackend` 及
> `jolt-backend` / `rapier3d-backend` feature 名均属早期草稿；当前
> `physics/Cargo.toml` 只有 `chrono` feature，Jolt 世界在 `world/` 而非 `physics` 的 feature。
> 统一后的 trait 组见 [`physics-backend-abstraction.md`](physics-backend-abstraction.md) §1：
> `VehicleBackend` + `Controls`（单车辆）与 `WorldBackend`（多体世界），
> 停用 7 setter 控制 trait。下文具体步骤仅作方向参考，落地前按 v3 重写。

## 计划概述

**目标**：移除 `ChronoBackend`，引入 `Rapier3D` 作为主要物理后端，同时保留 `Jolt` 作为备选/回退方案。后端必须实现全部控制面接口，模组通过配置决定运行时行为。

**计划时长**：3 周  
**相关团队**：physics 物理 crate、ext/sim GDExtension、project.godot 配置

---

## 1. 移除 ChronoBackend 的具体步骤

### 1.1 Cargo.toml 修改

#### 1.1.1 移除 `chrono` feature 并添加 `rapier3d-backend`

**修前** `physics/Cargo.toml`：
```toml
[features]
default = ["jolt-backend", "chrono-backend"]
jolt-backend = []
chrono-backend = ["chrono-sys/v1"]
```

**修后** `physics/Cargo.toml`：
```toml
[features]
default = ["jolt-backend"]
jolt-backend = []
# chrono-backend 已废弃，保留仅作兼容性（不编译）
rapier3d-backend = ["rapier3d/derive"]
```

### 1.2 源码标记 Deprecated

#### 1.2.1 `physics/src/backends/chrono/mod.rs` 添加 `@deprecated`

**修前** `physics/src/backends/chrono/mod.rs`：
```rust
/// Chrono::Vehicle backend.
/// 
/// `try_new` 返回 [`ChronoError::NotLinked`] 时（Chrono 源码没就位，或链接到
/// 的是 stub），调用方应回退到 [`crate::backends::SimpleBackend`]。
pub struct ChronoBackend {
    /// Opaque handle owned by the bridge; null until `create` succeeds.
    handle: Option<*mut VetturaChronoVehicle>,
    spec: VehicleSpec,
    state: VehicleState,
    last_error_message: String,
}
```

**修后**：
```rust
/// @deprecated 已废弃：请改用配置驱动的 VehicleControlInterface 实现
/// 
/// 仅保留以支持老项目的迁移，新代码请勿实例化。
/// 
/// 迁移路径：
/// 1. 将 `ChronoBackend` 替换为实现 `VehicleControlInterface` 的后端
/// 2. 使用 `jolt-backend` feature (默认) 或 `rapier3d-backend` (可选)
/// 3. 通过模组配置（drs_enabled、ers_enabled、clutch_enabled）控制行为
#[deprecated(since = "v2.1.0", note = "请改用带配置驱动的 VehicleControlInterface")]
pub struct ChronoBackend {
    /// Opaque handle owned by the bridge; null until `create` succeeds.
    handle: Option<*mut VetturaChronoVehicle>,
    spec: VehicleSpec,
    state: VehicleState,
    last_error_message: String,
}
```

#### 1.2.2 `ext/sim/src/physics_adapter.rs` (或同等位置) 添加 `@deprecated`

**修前**：
```rust
// 前端物理适配器，使用 ChronoBackend
struct PhysicsAdapter {
    backend: ChronoBackend,
    // ...
}
```

**修后**：
```rust
/// @deprecated 请改用带配置驱动的 VehicleControlInterface
/// 保留仅作兼容旧项目版本，新项目请勿使用
struct PhysicsAdapter {
    /// @deprecated 改用 VehicleControlInterface + 配置驱动
    #[deprecated(note = "请改用 VehicleControlInterface + 配置驱动")]
    backend: ChronoBackend,
    
    /// 新的后端选择
    backend: BackendChoice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 后端选择枚举
pub enum BackendChoice {
    /// Jolt 物理引擎 (默认)
    Jolt,
    /// Rapier3D 物理引擎 (实验性)
    Rapier3D,
}
```

### 1.3 特性标志矩阵

**修后** `physics/Cargo.toml`：
```toml
[features]
# 默认使用 Jolt (成熟、稳定)
default = ["jolt-backend"]

# Jolt 后端 (明确启用)
jolt-backend = []

# Rapier3D 后端 (可选，需单独依赖)
rapier3d-backend = ["rapier3d/derive"]

# 已废弃：Chrono 后端 (保留兼容性，不编译)
# chrono-backend = []  # 已移除
```

### 1.4 Godot 项目配置更新

#### 1.4.1 移除 Chrono 相关设置

**修前** `project.godot`：
```ini
[physics/3d]
physics_server/3d/use_3d_physics = true
physics_server/3d/physics_engine = "Jolt Physics"

# Chrono 配置 (已废弃)
# physics_server/3d/chrono_enabled = true
# physics_server/3d/chrono_config_path = "user://chrono_config.json"
```

**修后** `project.godot`：
```ini
[physics/3d]
physics_server/3d/use_3d_physics = true
physics_server/3d/physics_engine = "Jolt Physics"

# 已废弃的 Chrono 设置已移除
# 注：如需尝试 Rapier3D，请改为 "Rapier3D Physics" (需自行编译 GDExtension)
# 所有控制面在编译时必须全部实现，行为由模组配置驱动
```

### 1.5 文档更新

#### 1.5.1 API 文档

**修前** `docs/physics/api.md`：
```markdown
## 可用后端

| 后端 | Feature Flag | 状态 |
|------|-----------|------|
| Jolt | `jolt-backend` | ✅ 稳定 |
| Chrono | `chrono-backend` | ✅ 已废弃 |
| Rapier3D | `rapier3d-backend` | ⚠️ 实验性 |

**修后** `docs/physics/api.md`：
```markdown
## 可用后端

| 后端 | Feature Flag | 状态 |
|------|-----------|------|
| Jolt | `jolt-backend` | ✅ 稳定 (默认) |
| Chrono | - | ❌ 已废弃 (保留兼容性) |
| Rapier3D | `rapier3d-backend` | ⚠️ 实验性 (需手动启用) |
```

#### 1.5.2 迁移指南

**新增** `docs/physics/physics-migration-checklist.md` (新文件，见后文)：
```markdown
# 从 Chrono 迁移指南

## 步骤 1：更新 Cargo.toml
```toml
# 移除 chrono-backend feature
[features]
default = ["jolt-backend"]
jolt-backend = []
# chrono-backend 已移除
```

## 步骤 2：更新 Godot 项目设置
```ini
; 移除 Chrono 相关配置
[physics/3d]
physics_engine = "Jolt Physics"
```

## 步骤 3：重建项目
```bash
cargo clean --lib
cargo build --features jolt-backend
```

## 步骤 4 (可选)：启用 Rapier3D
```bash
# 如需尝试 Rapier3D
cargo build --features rapier3d-backend
```

## 步骤 5：验证

确认所有车辆正常运行，检查：
- 车辆运动是否符合预期
- 关节是否正常工作
- 性能指标是否在预期范围内
```

---

## 2. 兼容性保障措施

### 2.1 向后兼容性设计

#### 2.1.1 保持 API 表面基本不变

关键接口保持不变，仅内部实现切换：

```rust
// 对外接口完全不变，内部根据 feature flag 选择实现
pub struct PhysicsModule {
    /// 通过 feature flag 选择后端类型
    #[cfg(feature = "jolt-backend")]
    jolt_backend: JoltBackend,
    
    #[cfg(feature = "rapier3d-backend")]
    rapier_backend: Rapier3DBackend,
    
    /// 默认后端指针 (仅一个活跃)
    active_backend: BackendRef,
}

impl PhysicsModule {
    /// 对外完全不变的接口
    pub fn spec(&self) -> &VehicleSpec {
        self.active_backend.spec()
    }
    
    pub fn state(&self) -> &VehicleState {
        self.active_backend.state()
    }
    
    pub fn step(&mut self, dt: f32, controls: &Controls) -> u32 {
        self.active_backend.step(dt, controls)
    }
}
```

#### 2.1.2 最小化改动策略

| 文件路径 | 改动性质 | 估计工时 |
|----------|----------|----------|
| `physics/Cargo.toml` | feature 矩阵调整 | 0.5 天 |
| `physics/src/backends/chrono/mod.rs` | 添加 `@deprecated` 注释 | 0.5 天 |
| `ext/sim/src/physics_adapter.rs` | 添加 `@deprecated` 标记 | 1 天 |
| `project.godot` | 移除 Chrono 配置 | 0.5 天 |
| `docs/physics/*.md` | 更新文档 | 1 天 |
| **总计** | | **≈ 4 天** |

#### 2.2.2 不改动的部分

- `VehicleSpec` 结构体：完全不变
- `Simulation` 结构体：完全不变 (仍然使用 600 Hz 固定步长)
- `VehicleControlInterface` trait：完全不变 **(注：现已重新定义为全部必实现)**
- `SimpleBackend`：完全不变 (作为Chrono的回退目标)

### 2.3 最小化改动策略详解

| 目标 | 实现方式 | 备注 |
|------|----------|--------|
| **保持 VehicleControlInterface 的向后兼容** | 在所有后端实现中提供全部 7 个方法的实现 | 无论模组配置如何，编译时必须有全部实现 |
| **配置驱动行为** | 通过 `PhysicsConfig` 结构体 + 方法内部判断 | `fn set_drs(&mut self, value: f32) { if self.config.drs_enabled { /* 真实逻辑 */ } }` |
| **最小化改动** | 逐个后端迁移，而非一次性重构 | 从 SimpleBackend 开始，逐步迁移其他后端 |

### 2.3 迁移验收标准

#### 3.1 编译成功
- [ ] `cargo build --features jolt-backend` 成功 (默认)
- [ ] `cargo build` 无警告 (关于废弃标记)
- [ ] Godot 项目导出无错误

#### 3.2 功能验收
- [ ] 所有现有车辆正常运行 (Jolt 后端)
- [ ] 轮子转动、悬架压陷、转向正常
- [ ] 性能指标未显著退化 (帧率 ±5%)
- [ ] 没有悬架关节剧烈抖动或解耦

#### 3.3 文档验收
- [ ] `physics-chrono-removal.md` 已创建并阅读
- [ ] `physics-migration-checklist.md` 已创建并阅读
- [ ] `api.md` 更新反映新的 feature 状态
- [ ] `project.godot` 移除 Chrono 配置

#### 3.4 回退验收
- [ ] `cargo clean && cargo build --features jolt-backend` 总是能成功构建
- [ ] 若 accidentally 启用了废弃的 `chrono-backend` (若仍在 features 中)，编译应给出清晰警告

---

## 3. 时间线

```
周 1：文档创建 + Cargo.toml feature 矩阵调整
周 2：源码 @deprecated 标记 + Godot project.godot 移除
周 3：验收测试 + 文档最终确认
```

---

## 4. 交付物清单

### 4.1 已创建文件
- `docs/physics/physics-chrono-removal.md` (当前文档)
- `docs/physics/physics-migration-checklist.md` (迁移指南，见上文第二部分)

### 4.2 待创建文件 (在阶段 1 完成后)
- `docs/physics/physics-backend-abstraction.md` (已在上一轮创建)
- `docs/physics/physics-rapier3d-adapter.md` (已在上一轮创建)

### 4.3 软件变更
- `physics/Cargo.toml` - feature 矩阵调整
- `physics/src/backends/chrono/mod.rs` - 添加 `@deprecated`
- `ext/sim/src/physics_adapter.rs` - 添加 `@deprecated` 标记
- `project.godot` - 移除 Chrono 配置

### 4.4 验收报告
- `test-results/` 目录下的编译和功能测试报告

---

## 5. 时间线

```
周 1：文档创建 + Cargo.toml feature 矩阵调整
周 2：源码 @deprecated 标记 + Godot project.godot 移除
周 3：验收测试 + 文档最终确认
```
