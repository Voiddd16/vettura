//! 后端无关的世界层契约：多车 / 静态体 / 碎片 / 冲击事件。
//!
//! 本模块是 Phase A 的行为保持抽象：现有 [`World`]（Jolt 实现）通过
//! `impl WorldBackend for World` 提供统一入口，调用方可以持有
//! `&mut dyn WorldBackend` 或 `Box<dyn WorldBackend>`，也可以写
//! `fn f<B: WorldBackend + ?Sized>(backend: &mut B, ...)` 泛型助手。
//!
//! 首切片只包含 7 个已冻结的方法；`add_sensor`、`CollisionEvent` 生命周期、
//! 统一 `PhysicsEvent` 目录、Rapier 后端与共享气动求解器都不在这一层。
//! trait 不暴露 `World` 的构造器或任何 Jolt 专有施力接口：调用方先用具体后端
//! 构造（Jolt 仍是 `World::new(SurfaceMap::new())` /
//! `World::without_ground(...)`），再以 trait object 或泛型方式使用。

use glam::Vec3;
use vettura_physics::{Controls, Pose, VehicleSpec, VehicleState};

use crate::debris::{DebrisHandle, DebrisSpec};
use crate::vehicle::VehicleHandle;
use crate::world::{ImpactEvent, TrackObjectId, World, WorldError};

/// 世界后端错误（后端无关；不要求未来 Rapier 构造任何 Jolt 专有错误）。
///
/// Jolt 的 5 个结构化内部错误统一折叠为 [`Backend`](Self::Backend)，携带原始
/// 错误的显示文本；需要 Jolt 结构化细节的调用方仍可直接使用 `World` 与
/// `WorldError`。保留的语义变体与 `WorldError` 一一对应，消息文本不变。
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum WorldBackendError {
    /// 后端引擎内部错误。Jolt 的 5 个结构化变体与未来 Rapier 的原生错误都归入此类。
    #[error("backend error: {0}")]
    Backend(String),
    /// 车辆规格不合法（与 `WorldError::InvalidVehicle` 对应）。
    #[error("invalid vehicle specification: {0}")]
    InvalidVehicle(String),
    /// 世界输入不合法（非法步长、非法网格、非有限碎片位置等）。
    #[error("invalid world input: {0}")]
    InvalidInput(String),
    /// 引用了不存在或已被移除的车辆句柄。
    #[error("unknown vehicle handle")]
    UnknownVehicle,
    /// 引用了不存在或已被移除的碎片句柄。
    #[error("unknown debris handle")]
    UnknownDebris,
    /// 已有车辆后不能再追加表面；请先构建 `SurfaceMap`。
    #[error("surfaces cannot be added after a vehicle exists; build the SurfaceMap first")]
    SurfacesLocked,
}

/// 世界后端结果别名。
pub type WorldBackendResult<T> = std::result::Result<T, WorldBackendError>;

impl From<WorldError> for WorldBackendError {
    fn from(error: WorldError) -> Self {
        // 穷尽 match：以后 `WorldError` 增变体会在这里得到编译期提示。
        match error {
            WorldError::JoltWorld(e) => Self::Backend(e.to_string()),
            WorldError::JoltShape(e) => Self::Backend(e.to_string()),
            WorldError::JoltBody(e) => Self::Backend(e.to_string()),
            WorldError::JoltVehicle(e) => Self::Backend(e.to_string()),
            WorldError::JoltStep(e) => Self::Backend(e.to_string()),
            WorldError::InvalidVehicle(message) => Self::InvalidVehicle(message),
            WorldError::InvalidInput(message) => Self::InvalidInput(message),
            WorldError::UnknownVehicle => Self::UnknownVehicle,
            WorldError::UnknownDebris => Self::UnknownDebris,
            WorldError::SurfacesLocked => Self::SurfacesLocked,
        }
    }
}

/// 世界层后端契约。对象安全（`dyn WorldBackend` 可用）；只要求 `Send`，不要求 `Sync`。
///
/// 7 个方法均无泛型参数、无 `impl Trait`/`Self` 返回、无关联类型，因此
/// `&dyn WorldBackend`、`&mut dyn WorldBackend`、`Box<dyn WorldBackend>` 均可用，
/// 且 `Box<dyn WorldBackend>` 自身满足 `Send`。需要同时接具体后端与 trait object
/// 的泛型助手写 `B: WorldBackend + ?Sized`，trait object 侧传 `&mut dyn WorldBackend`
/// 或 `&mut *boxed`。
///
/// 各方法的语义与 [`World`] 上同名固有方法完全一致（`add_debris` 委托
/// `World::spawn_debris`）；错误经 [`WorldBackendError`] 中性化，不改变任何
/// 物理行为或状态。
pub trait WorldBackend: Send {
    /// 安装一块静态碰撞三角网（物理坐标系），返回标识整块静态物体的
    /// [`TrackObjectId`]，冲击事件用它指认该物体。
    fn add_static_mesh(
        &mut self,
        vertices: &[Vec3],
        triangles: &[[u32; 3]],
        friction: f32,
        restitution: f32,
    ) -> WorldBackendResult<TrackObjectId>;

    /// 用默认调校添加一辆车；`pose.position` 是地面参考位置，不是质心。
    fn add_vehicle(
        &mut self,
        spec: VehicleSpec,
        pose: Pose,
    ) -> WorldBackendResult<VehicleHandle>;

    /// 添加一个动态碎片刚体（委托 `World::spawn_debris`）。
    fn add_debris(&mut self, spec: DebrisSpec) -> WorldBackendResult<DebrisHandle>;

    /// 设置一辆车的驾驶输入；未知或已移除句柄返回
    /// [`WorldBackendError::UnknownVehicle`]。
    fn set_controls(
        &mut self,
        handle: VehicleHandle,
        controls: Controls,
    ) -> WorldBackendResult<()>;

    /// 精确推进一个 `dt` 秒的固定步长；非法 `dt`（非有限、非正或越界）返回
    /// [`WorldBackendError::InvalidInput`]。
    fn step_exact(&mut self, dt: f32) -> WorldBackendResult<()>;

    /// 取出自上次 drain 后累积的冲击事件并清空缓冲区；紧接着再次调用必为空。
    fn drain_impacts(&mut self) -> Vec<ImpactEvent>;

    /// 只读读取车辆状态；未知或已移除句柄返回 `None`。
    fn vehicle_state(&self, handle: VehicleHandle) -> Option<VehicleState>;
}

/// 设计文档中的 Jolt 世界后端命名：就是现有 `World` 的零成本类型别名，不是新壳。
///
/// `World` 仍是唯一规范名；该别名不改变 `World` 的名字、布局或方法。
/// `JoltBackend`（`world/src/backend.rs`）是单车辆的 `VehicleBackend` 适配壳，
/// 与本别名是不同概念。
pub type JoltWorldBackend = World;

impl WorldBackend for World {
    fn add_static_mesh(
        &mut self,
        vertices: &[Vec3],
        triangles: &[[u32; 3]],
        friction: f32,
        restitution: f32,
    ) -> WorldBackendResult<TrackObjectId> {
        World::add_static_mesh(self, vertices, triangles, friction, restitution)
            .map_err(WorldBackendError::from)
    }

    fn add_vehicle(
        &mut self,
        spec: VehicleSpec,
        pose: Pose,
    ) -> WorldBackendResult<VehicleHandle> {
        World::add_vehicle(self, spec, pose).map_err(WorldBackendError::from)
    }

    fn add_debris(&mut self, spec: DebrisSpec) -> WorldBackendResult<DebrisHandle> {
        World::spawn_debris(self, spec).map_err(WorldBackendError::from)
    }

    fn set_controls(
        &mut self,
        handle: VehicleHandle,
        controls: Controls,
    ) -> WorldBackendResult<()> {
        World::set_controls(self, handle, controls).map_err(WorldBackendError::from)
    }

    fn step_exact(&mut self, dt: f32) -> WorldBackendResult<()> {
        World::step_exact(self, dt).map_err(WorldBackendError::from)
    }

    fn drain_impacts(&mut self) -> Vec<ImpactEvent> {
        World::drain_impacts(self)
    }

    fn vehicle_state(&self, handle: VehicleHandle) -> Option<VehicleState> {
        World::vehicle_state(self, handle)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T7：`WorldError` 的语义变体逐一保真映射到中性错误，消息不变。
    #[test]
    fn semantic_world_errors_map_one_to_one() {
        assert_eq!(
            WorldBackendError::from(WorldError::InvalidVehicle("x".into())),
            WorldBackendError::InvalidVehicle("x".into())
        );
        assert_eq!(
            WorldBackendError::from(WorldError::InvalidInput("y".into())),
            WorldBackendError::InvalidInput("y".into())
        );
        assert_eq!(
            WorldBackendError::from(WorldError::UnknownVehicle),
            WorldBackendError::UnknownVehicle
        );
        assert_eq!(
            WorldBackendError::from(WorldError::UnknownDebris),
            WorldBackendError::UnknownDebris
        );
        assert_eq!(
            WorldBackendError::from(WorldError::SurfacesLocked),
            WorldBackendError::SurfacesLocked
        );
    }

    /// 语义变体的显示文本与 `WorldError` 原文一致（折叠 Jolt 变体后仍保留消息）。
    #[test]
    fn semantic_error_messages_are_preserved() {
        assert_eq!(
            WorldBackendError::from(WorldError::InvalidInput("dt must be finite and positive".into()))
                .to_string(),
            WorldError::InvalidInput("dt must be finite and positive".into()).to_string()
        );
        assert_eq!(
            WorldBackendError::from(WorldError::InvalidVehicle("bad".into())).to_string(),
            WorldError::InvalidVehicle("bad".into()).to_string()
        );
    }

    /// `Backend(String)` 的显示前缀固定，便于调用方与日志区分后端内部错误。
    #[test]
    fn backend_error_displays_with_backend_prefix() {
        let error = WorldBackendError::Backend("engine failure".into());
        assert_eq!(error.to_string(), "backend error: engine failure");
    }
}
