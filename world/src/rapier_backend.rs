//! **不稳定实验后端**：Rapier3D 世界后端（`unstable-rapier` feature，默认关闭）。
//!
//! 这不是稳定的可选物理后端：API、行为、功能和测试都可能无预告变化，
//! 不参与竞技公平性，也不承诺与 Jolt 的结果一致；仅用于本地实验与开发诊断。
//! Jolt 是唯一发货/竞技后端。
//!
//! 本模块在真实 `rapier3d` 世界上实现冻结的 [`WorldBackend`] 契约，替代 Jolt。
//! Jolt 仍是默认发货后端；除非显式启用 `unstable-rapier` feature，现有
//! `World` 路径不会编译、链接或调用本模块。
//!
//! # 职责边界（共享车辆动力学核心）
//!
//! 全部车辆动力学由 `vettura_physics::VehicleDynamics` 独占：静态悬架几何与预载、
//! 冷胎抓取窗口、射线悬架、轮胎滑移曲线与摩擦圆、驱动/制动/手刹/手动换挡、轮速与
//! 转速、滚阻，以及共享 `vettura_physics::aerodynamics` 求解器的调用。本适配层只保留
//! 引擎职责：
//!
//! - 1/600 s 固定步长（由调用方经 [`WorldBackend::step_exact`] 驱动）与积分参数；
//! - 固定地面板、任意静态三角网、动态底盘与碎片刚体的碰撞形状、质量惯量、阻尼、
//!   CCD 与禁 sleep；
//! - 每步把刚体原始位姿/速度逐分量转换并作为 `ChassisSnapshot` 交给核心；按核心给出的
//!   `WheelRayQuery` 做 Rapier 宽相射线查询，再把 `WheelRayHit` 交回核心；
//! - 把核心输出的 `AppliedForce` 逐项施加到刚体，并缓存核心组装的 `VehicleState`；
//! - 车辆之间、与赛道物体/地面/碎片之间的刚体冲击，映射为后端无关的 [`ImpactEvent`]
//!   并只被取走一次；
//! - `WorldBackend` trait 实现、增量控制面校验与错误映射。
//!
//! # 显式非目标 / 近似
//!
//! 本切片不建模：完整 Jolt 传动系（离合接合、换挡时间、自动换挡、rev-match、发动机制动、
//! 涡轮、断油转速限制、海拔、热衰减）、差速器、ABS/TC、ERS/hybrid、主动或 heave 悬架、
//! 防倾杆/渐进弹簧/限位块/高速阻尼、双叉臂几何（camber/toe/caster/kingpin/侧倾中心/
//! 抗俯仰）、轮胎热演化/磨损/胎压变化/载荷敏感/松弛/回正力矩、制动热衰减、燃油、
//! 逐面天气/沟槽、尾流、静态网格分块、车轮碰撞体（轮地射线接触不产生 [`ImpactEvent`]），
//! 以及 Rapier 的 parallel feature。[`VehicleTuning`](crate::VehicleTuning) 在这里没有
//! setter，所以调校恒为默认值（scales = 1、无下压力覆盖、碰撞摩擦 0.6）。
//!
//! # Controls: never silently swallowed
//!
//! `throttle`, `brake`, `steering`, `handbrake`, `shift_up`, `shift_down` and
//! `drs` are honoured. `clutch > 0`, `abs`, `tc` and any non-`Off` `ers` mode
//! are rejected by `set_controls` with [`WorldBackendError::InvalidInput`] and
//! leave the previously stored controls untouched. `drs = true` on a car
//! without DRS is accepted and has no effect, matching the shared solver's
//! `available` gate.
//!
//! # Rapier 0.36.1 API notes
//!
//! Rapier 0.36 uses `glamx`/`glam 0.33` math types, while this crate uses
//! `glam 0.34`: every boundary converts component-wise. `RigidBodyBuilder`
//! takes a quaternion through `.pose(Pose::from_parts(..))` (its `.rotation`
//! method is axis-angle). The chassis collider carries the authored mass and
//! principal inertia via `ColliderBuilder::mass_properties(..)`. Scene queries
//! only see the broad phase after a step, so structural changes trigger a
//! zero-`dt` warm-up step (never `detect_collisions`, which would keep the
//! body positions from integrating on later real steps).

#![allow(clippy::too_many_arguments)]

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use glam::{Quat, Vec3};
use rapier3d::prelude::{
    ActiveEvents, ColliderBuilder, ColliderHandle, ColliderSet, ContactPair, EventHandler, Group,
    InteractionGroups, InteractionTestMode, MassProperties, PhysicsWorld, Pose as RapierPose,
    QueryFilter, Ray, Real, RigidBodyBuilder, RigidBodyHandle, RigidBodySet,
    Rotation as RapierRotation, SoftBodySet, SoftBodyTearEvent, Vector as RapierVector,
};
use vettura_physics::{
    AeroEnvironment, ChassisSnapshot, Controls, DynamicsError, DynamicsInput, ErsMode, GRAVITY,
    Pose, VehicleDynamics, VehicleSpec, VehicleState, WheelRayHit,
};

use crate::debris::{DebrisHandle, DebrisShape, DebrisSnapshot, DebrisSpec};
use crate::vehicle::VehicleHandle;
use crate::world::{ContactEntity, ImpactEvent, TrackObjectId};
use crate::world_backend::{WorldBackend, WorldBackendError, WorldBackendResult};

// Match Jolt's `step_exact` validation bounds (`PhysicsWorld::MIN_DELTA_TIME`
// and `MAX_DELTA_TIME`) so the two backends accept and reject the same dt.
const MIN_STEP_DT: f32 = 1.0e-6;
const MAX_STEP_DT: f32 = 1.0;
const MAX_CCD_SUBSTEPS: usize = 4;
const MIN_CCD_DT: f32 = 1.0 / 6000.0;
const IMPACT_FORCE_EVENT_THRESHOLD: f32 = 1.0e-3;
const GROUND_HALF_EXTENT_M: f32 = 2000.0;
const GROUND_FRICTION: f32 = 0.9;
const CHASSIS_FRICTION: f32 = 0.6;
const IMPACT_MIN_IMPULSE: f32 = 0.5;
const SEVERITY_SPEED_OFFSET_MPS: f32 = 0.5;
const SEVERITY_SPEED_RANGE_MPS: f32 = 12.0;

type PairKey = ((u32, u32), (u32, u32));

// ---------------------------------------------------------------------------
// Math boundary conversions (glam 0.34 in this crate, glam 0.33 inside Rapier).
// ---------------------------------------------------------------------------

fn rv(value: Vec3) -> RapierVector {
    RapierVector::new(value.x, value.y, value.z)
}

fn gv(value: RapierVector) -> Vec3 {
    Vec3::new(value.x, value.y, value.z)
}

fn rq(value: Quat) -> RapierRotation {
    RapierRotation::from_xyzw(value.x, value.y, value.z, value.w)
}

fn gq(value: &RapierRotation) -> Quat {
    let q = Quat::from_xyzw(value.x, value.y, value.z, value.w);
    if q.is_finite() && q.length_squared() > 1.0e-12 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// 车辆路径专用：只做逐分量转换，不预归一化、不回退；归一化与非法输入判定归共享核心。
fn gq_raw(value: &RapierRotation) -> Quat {
    Quat::from_xyzw(value.x, value.y, value.z, value.w)
}

fn sanitize_orientation(value: Quat) -> Option<Quat> {
    if value.is_finite() && value.length_squared() > 1.0e-8 {
        Some(value.normalize())
    } else {
        None
    }
}

fn static_groups() -> InteractionGroups {
    InteractionGroups::new(Group::GROUP_1, Group::ALL, InteractionTestMode::And)
}

fn vehicle_groups() -> InteractionGroups {
    InteractionGroups::new(
        Group::GROUP_2,
        Group::GROUP_1 | Group::GROUP_2 | Group::GROUP_3,
        InteractionTestMode::And,
    )
}

fn debris_groups() -> InteractionGroups {
    InteractionGroups::new(
        Group::GROUP_3,
        Group::GROUP_1 | Group::GROUP_2 | Group::GROUP_3,
        InteractionTestMode::And,
    )
}

fn ray_groups() -> InteractionGroups {
    InteractionGroups::new(Group::GROUP_1, Group::GROUP_1, InteractionTestMode::And)
}

// ---------------------------------------------------------------------------
// Private runtime data.
// ---------------------------------------------------------------------------

struct RapierVehicle {
    handle: VehicleHandle,
    body: RigidBodyHandle,
    /// 共享车辆动力学核心：几何、四轮状态、挡位、转速、换挡沿记忆与最近气动合力。
    core: VehicleDynamics,
    /// 最近一次被接受（已 `clamped()`）的控制输入。
    controls: Controls,
    /// 最近一次 `step_exact` 后由核心组装的车辆状态缓存。
    state: VehicleState,
}

struct RapierDebris {
    handle: DebrisHandle,
    body: RigidBodyHandle,
    mass_kg: f32,
}

#[derive(Clone, Copy)]
struct RawImpact {
    collider1: ColliderHandle,
    collider2: ColliderHandle,
    normal_impulse_ns: f32,
    friction_impulse_ns: f32,
    position: Vec3,
    normal: Vec3,
}

/// Custom event handler: reads per-contact solver impulses from the contact
/// pair inside Rapier's post-solve contact-force callback.
#[derive(Default)]
struct ImpactCollector {
    events: Mutex<Vec<RawImpact>>,
}

impl ImpactCollector {
    fn take(&self) -> Vec<RawImpact> {
        self.events
            .lock()
            .map(|mut guard| std::mem::take(&mut *guard))
            .unwrap_or_default()
    }
}

impl EventHandler for ImpactCollector {
    fn handle_collision_event(
        &self,
        _bodies: &RigidBodySet,
        _colliders: &ColliderSet,
        _event: rapier3d::prelude::CollisionEvent,
        _contact_pair: Option<&ContactPair>,
    ) {
    }

    fn handle_contact_force_event(
        &self,
        _dt: Real,
        _bodies: &RigidBodySet,
        colliders: &ColliderSet,
        contact_pair: &ContactPair,
        _total_force_magnitude: Real,
    ) {
        let h1 = contact_pair.collider1;
        let h2 = contact_pair.collider2;
        let (Some(c1), Some(c2)) = (colliders.get(h1), colliders.get(h2)) else {
            return;
        };

        let mut normal_impulse = 0.0f32;
        let mut friction_impulse = 0.0f32;
        let mut position_sum = Vec3::ZERO;
        let mut position_count = 0usize;
        let mut strongest_normal = 0.0f32;
        let mut strongest_direction = Vec3::ZERO;

        for manifold in contact_pair.solver_manifolds() {
            let mut manifold_normal = 0.0f32;
            for point in &manifold.points {
                let impulse = point.data.impulse;
                if impulse.is_finite() && impulse > 0.0 {
                    normal_impulse += impulse;
                    manifold_normal += impulse;
                }
                let tx = point.data.tangent_impulse.x;
                let ty = point.data.tangent_impulse.y;
                if tx.is_finite() && ty.is_finite() {
                    friction_impulse += tx.hypot(ty);
                }
                let p1 = c1.position().transform_point(point.local_p1);
                let p2 = c2.position().transform_point(point.local_p2);
                let midpoint = Vec3::new(
                    0.5 * (p1.x + p2.x),
                    0.5 * (p1.y + p2.y),
                    0.5 * (p1.z + p2.z),
                );
                if midpoint.is_finite() {
                    position_sum += midpoint;
                    position_count += 1;
                }
            }
            if manifold_normal > strongest_normal {
                let normal = gv(manifold.data.normal);
                let length = normal.length();
                if normal.is_finite() && length > 1.0e-6 {
                    strongest_normal = manifold_normal;
                    strongest_direction = normal / length;
                }
            }
        }

        let position = if position_count > 0 {
            position_sum / position_count as f32
        } else {
            gv(c1.translation())
        };
        let normal = if strongest_direction.length_squared() > 0.0 {
            strongest_direction
        } else {
            Vec3::ZERO
        };

        if let Ok(mut guard) = self.events.lock() {
            guard.push(RawImpact {
                collider1: h1,
                collider2: h2,
                normal_impulse_ns: normal_impulse,
                friction_impulse_ns: friction_impulse,
                position,
                normal,
            });
        }
    }

    fn handle_soft_body_tear_event(&self, _soft_bodies: &SoftBodySet, _event: &SoftBodyTearEvent) {}
}

fn pair_key(a: ColliderHandle, b: ColliderHandle) -> PairKey {
    let a = a.into_raw_parts();
    let b = b.into_raw_parts();
    if a <= b { (a, b) } else { (b, a) }
}

// ---------------------------------------------------------------------------
// 共享核心适配（Rapier 只做读数/查询/施力/状态缓存）。
// ---------------------------------------------------------------------------

/// 把共享核心的运行期错误映射为后端错误：`solve`、射线查询、状态组装与轮速同步
/// 的失败都发生在后端步骤内。
fn dynamics_error(error: DynamicsError) -> WorldBackendError {
    WorldBackendError::Backend(format!("vehicle dynamics: {error}"))
}

/// 从 Rapier 刚体原始读数构造核心快照：逐分量转换，不预归一化姿态。
fn chassis_snapshot(
    pose: &RapierPose,
    linvel: RapierVector,
    angvel: RapierVector,
) -> ChassisSnapshot {
    ChassisSnapshot {
        com_world_m: gv(pose.translation),
        orientation: gq_raw(&pose.rotation),
        linear_velocity_world_mps: gv(linvel),
        angular_velocity_world_radps: gv(angvel),
    }
}

fn integrate_vehicle(
    world: &mut PhysicsWorld,
    vehicle: &mut RapierVehicle,
    dt: f32,
) -> WorldBackendResult<()> {
    let (pose, linvel, angvel) = {
        let body = world
            .bodies
            .get(vehicle.body)
            .ok_or_else(|| WorldBackendError::Backend("vehicle body is missing".to_owned()))?;
        (*body.position(), body.linvel(), body.angvel())
    };
    let chassis = chassis_snapshot(&pose, linvel, angvel);
    let queries = vehicle
        .core
        .wheel_ray_queries(&chassis)
        .map_err(dynamics_error)?;

    let body_handle = vehicle.body;
    let hits: [Option<WheelRayHit>; 4] = std::array::from_fn(|index| {
        let query = queries[index];
        let ray = Ray {
            origin: rv(query.origin_world_m),
            dir: rv(query.direction_world),
        };
        let filter = QueryFilter::default()
            .groups(ray_groups())
            .exclude_rigid_body(body_handle);
        world
            .cast_ray_and_get_normal(&ray, query.max_toi_m, true, filter)
            .map(|(_, intersection)| WheelRayHit {
                toi_m: intersection.time_of_impact,
                normal_world: gv(intersection.normal),
            })
    });

    let input = DynamicsInput {
        chassis,
        controls: vehicle.controls,
        dt_s: dt,
        aero: AeroEnvironment::default(),
    };
    let output = vehicle.core.solve(&input, &hits).map_err(dynamics_error)?;

    let body = world
        .bodies
        .get_mut(vehicle.body)
        .ok_or_else(|| WorldBackendError::Backend("vehicle body is missing".to_owned()))?;
    // Rapier 会一直累积用户力直到显式重置；每个固定步重新施加本步的悬架、轮胎与
    // 气动载荷。
    body.reset_forces(true);
    body.reset_torques(true);
    for applied in output.forces {
        let force = applied.force_world_n;
        let point = applied.point_world_m;
        // 核心已保证有限；这里只保留防御性守卫。
        if force.is_finite() && point.is_finite() {
            body.add_force_at_point(rv(force), rv(point), true);
        }
    }
    Ok(())
}

/// 刚体 step 之后由核心按同一份原始刚体读数组装并缓存 `VehicleState`。
fn update_vehicle_state(
    world: &PhysicsWorld,
    vehicle: &mut RapierVehicle,
) -> WorldBackendResult<()> {
    let body = world
        .bodies
        .get(vehicle.body)
        .ok_or_else(|| WorldBackendError::Backend("vehicle body is missing".to_owned()))?;
    let chassis = chassis_snapshot(body.position(), body.linvel(), body.angvel());
    vehicle.state = vehicle
        .core
        .vehicle_state(&chassis)
        .map_err(dynamics_error)?;
    Ok(())
}

fn dynamic_collider_mass(world: &PhysicsWorld, handle: ColliderHandle) -> Option<f32> {
    let collider = world.colliders.get(handle)?;
    let parent = collider.parent()?;
    let body = world.bodies.get(parent)?;
    if body.is_dynamic() {
        let mass = body.mass();
        (mass.is_finite() && mass > 0.0).then_some(mass)
    } else {
        None
    }
}

// ---------------------------------------------------------------------------
// Public backend.
// ---------------------------------------------------------------------------

/// Optional Rapier3D implementation of the frozen [`WorldBackend`] contract.
///
/// Construct with [`RapierWorldBackend::new`] (the backend owns a fixed ground
/// slab whose top is `y = 0` and spans ±2000 m) and use it through
/// `&mut dyn WorldBackend` or `Box<dyn WorldBackend>`. Vehicle and debris
/// handles are world-local, start at raw value 0 and never get reused.
pub struct RapierWorldBackend {
    world: PhysicsWorld,
    vehicles: Vec<RapierVehicle>,
    debris: Vec<RapierDebris>,
    colliders: HashMap<ColliderHandle, ContactEntity>,
    next_vehicle: u64,
    next_debris: u64,
    next_track_object: u64,
    impacts: Vec<ImpactEvent>,
    active_contact_pairs: HashSet<PairKey>,
    queries_dirty: bool,
}

impl Default for RapierWorldBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl RapierWorldBackend {
    /// 创建空的 Rapier 世界：重力取共享 `vettura_physics::GRAVITY`（9.80665 m/s²），
    /// 固定地面板顶面位于 `y = 0`。
    pub fn new() -> Self {
        let mut world = PhysicsWorld {
            gravity: RapierVector::new(0.0, -GRAVITY, 0.0),
            ..PhysicsWorld::default()
        };
        world.integration_parameters.dt = 1.0 / 600.0;
        world.integration_parameters.max_ccd_substeps = MAX_CCD_SUBSTEPS;
        world.integration_parameters.min_ccd_dt = MIN_CCD_DT;

        let ground_body = world.insert_body(RigidBodyBuilder::fixed().build());
        let ground_collider = world.insert_collider(
            ColliderBuilder::cuboid(GROUND_HALF_EXTENT_M, 1.0, GROUND_HALF_EXTENT_M)
                .translation(RapierVector::new(0.0, -1.0, 0.0))
                .friction(GROUND_FRICTION)
                .restitution(0.0)
                .collision_groups(static_groups())
                .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
                .contact_force_event_threshold(IMPACT_FORCE_EVENT_THRESHOLD)
                .build(),
            Some(ground_body),
        );

        let mut colliders = HashMap::new();
        colliders.insert(ground_collider, ContactEntity::Ground);
        let mut backend = Self {
            world,
            vehicles: Vec::new(),
            debris: Vec::new(),
            colliders,
            next_vehicle: 0,
            next_debris: 0,
            next_track_object: 0,
            impacts: Vec::new(),
            active_contact_pairs: HashSet::new(),
            queries_dirty: true,
        };
        backend.refresh_queries();
        backend
    }

    /// 设置底盘线速度/角速度并唤醒刚体；随后由共享核心把各轮自转角速度同步到该
    /// 速度下的纯滚动，避免碰撞与气动测试一开始就带有人为抱死。
    pub fn set_vehicle_velocity(
        &mut self,
        handle: VehicleHandle,
        linear_velocity: Vec3,
        angular_velocity: Vec3,
    ) -> WorldBackendResult<()> {
        if !linear_velocity.is_finite() || !angular_velocity.is_finite() {
            return Err(WorldBackendError::InvalidInput(
                "vehicle velocity must be finite".to_owned(),
            ));
        }
        let Some(vehicle) = self.vehicles.iter_mut().find(|v| v.handle == handle) else {
            return Err(WorldBackendError::UnknownVehicle);
        };
        {
            let body =
                self.world.bodies.get_mut(vehicle.body).ok_or_else(|| {
                    WorldBackendError::Backend("vehicle body is missing".to_owned())
                })?;
            body.set_linvel(rv(linear_velocity), true);
            body.set_angvel(rv(angular_velocity), true);
        }
        // 用写入后的刚体原始旋转与线速度构造快照；轮速公式全部在共享核心内。
        let chassis = {
            let body =
                self.world.bodies.get(vehicle.body).ok_or_else(|| {
                    WorldBackendError::Backend("vehicle body is missing".to_owned())
                })?;
            chassis_snapshot(body.position(), body.linvel(), body.angvel())
        };
        vehicle
            .core
            .sync_wheel_spin_to_rolling(&chassis)
            .map_err(dynamics_error)?;
        Ok(())
    }

    /// Read-only snapshot of one debris rigid body.
    pub fn debris_snapshot(&self, handle: DebrisHandle) -> Option<DebrisSnapshot> {
        let entry = self.debris.iter().find(|d| d.handle == handle)?;
        let body = self.world.bodies.get(entry.body)?;
        Some(DebrisSnapshot {
            position: gv(body.translation()),
            orientation: gq(body.rotation()),
            linear_velocity: gv(body.linvel()),
            angular_velocity: gv(body.angvel()),
            mass_kg: entry.mass_kg,
            sleeping: body.is_sleeping(),
        })
    }

    /// 最近一次 `step_exact` 中作用于车辆的总气动力（世界系，N）；首次步进前为
    /// `Some(ZERO)`。数值由共享核心维护。
    pub fn last_aero_force_world_n(&self, handle: VehicleHandle) -> Option<Vec3> {
        self.vehicles
            .iter()
            .find(|v| v.handle == handle)
            .map(|v| v.core.last_aero_force_world_n())
    }

    fn refresh_queries(&mut self) {
        // A zero-dt step updates broad-phase/narrow-phase state without
        // advancing time or integrating bodies. `detect_collisions` is not
        // used here: in 0.36.1 it leaves subsequent real-step positions frozen.
        let saved_dt = self.world.integration_parameters.dt;
        self.world.integration_parameters.dt = 0.0;
        self.world.step();
        self.world.integration_parameters.dt = saved_dt;
        self.queries_dirty = false;
    }

    fn ensure_queries_fresh(&mut self) {
        if self.queries_dirty {
            self.refresh_queries();
        }
    }

    fn process_impacts(&mut self, raw_events: Vec<RawImpact>) {
        let mut raw_events = raw_events;
        raw_events.sort_by_key(|event| pair_key(event.collider1, event.collider2));
        raw_events.dedup_by_key(|event| pair_key(event.collider1, event.collider2));

        let mut current_pairs = HashSet::with_capacity(raw_events.len());
        for raw in raw_events {
            let key = pair_key(raw.collider1, raw.collider2);
            current_pairs.insert(key);
            let Some(a) = self.colliders.get(&raw.collider1).copied() else {
                continue;
            };
            let Some(b) = self.colliders.get(&raw.collider2).copied() else {
                continue;
            };
            if a.vehicle().is_none() && b.vehicle().is_none() {
                continue;
            }
            if self.active_contact_pairs.contains(&key) {
                continue;
            }
            if raw.normal_impulse_ns < IMPACT_MIN_IMPULSE
                && raw.friction_impulse_ns < IMPACT_MIN_IMPULSE
            {
                continue;
            }
            let mass_a = dynamic_collider_mass(&self.world, raw.collider1);
            let mass_b = dynamic_collider_mass(&self.world, raw.collider2);
            let reduced_mass = match (mass_a, mass_b) {
                (Some(a), Some(b)) if a + b > 0.0 => a * b / (a + b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                _ => 0.0,
            };
            let impact_speed_mps = if reduced_mass > 0.0 {
                raw.normal_impulse_ns / reduced_mass
            } else {
                0.0
            };
            let severity = ((impact_speed_mps - SEVERITY_SPEED_OFFSET_MPS)
                / SEVERITY_SPEED_RANGE_MPS)
                .clamp(0.0, 1.0);
            self.impacts.push(ImpactEvent {
                a,
                b,
                position: raw.position,
                normal: raw.normal,
                normal_impulse_ns: raw.normal_impulse_ns,
                friction_impulse_ns: raw.friction_impulse_ns,
                impact_speed_mps,
                severity,
            });
        }
        self.active_contact_pairs = current_pairs;
    }
}

impl WorldBackend for RapierWorldBackend {
    fn add_static_mesh(
        &mut self,
        vertices: &[Vec3],
        triangles: &[[u32; 3]],
        friction: f32,
        restitution: f32,
    ) -> WorldBackendResult<TrackObjectId> {
        if vertices.is_empty() || triangles.is_empty() {
            return Err(WorldBackendError::InvalidInput(
                "a static mesh needs vertices and triangles".to_owned(),
            ));
        }
        if vertices.iter().any(|vertex| !vertex.is_finite()) {
            return Err(WorldBackendError::InvalidInput(
                "static mesh vertices must be finite".to_owned(),
            ));
        }
        if triangles
            .iter()
            .flatten()
            .any(|&index| index as usize >= vertices.len())
        {
            return Err(WorldBackendError::InvalidInput(
                "static mesh triangle index is out of range".to_owned(),
            ));
        }
        let friction = if friction.is_finite() {
            friction.clamp(0.0, 10.0)
        } else {
            0.9
        };
        let restitution = if restitution.is_finite() {
            restitution.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vertices: Vec<RapierVector> = vertices.iter().map(|v| rv(*v)).collect();
        let triangles = triangles.to_vec();
        let builder = ColliderBuilder::trimesh(vertices, triangles)
            .map_err(|error| WorldBackendError::Backend(format!("rapier trimesh: {error}")))?
            .friction(friction)
            .restitution(restitution)
            .collision_groups(static_groups())
            .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
            .contact_force_event_threshold(IMPACT_FORCE_EVENT_THRESHOLD);
        let body = self.world.insert_body(RigidBodyBuilder::fixed().build());
        let collider = self.world.insert_collider(builder.build(), Some(body));
        let id = TrackObjectId(self.next_track_object);
        self.next_track_object += 1;
        self.colliders
            .insert(collider, ContactEntity::TrackObject(id));
        self.queries_dirty = true;
        Ok(id)
    }

    fn add_vehicle(&mut self, spec: VehicleSpec, pose: Pose) -> WorldBackendResult<VehicleHandle> {
        // 规格校验与四轮几何编译由共享核心完成。
        let core = VehicleDynamics::new(spec).map_err(|error| match error {
            DynamicsError::InvalidVehicleSpec(message) => {
                WorldBackendError::InvalidVehicle(message)
            }
            other => WorldBackendError::Backend(format!("vehicle dynamics: {other}")),
        })?;
        if !pose.position.is_finite() {
            return Err(WorldBackendError::InvalidInput(
                "vehicle pose position must be finite".to_owned(),
            ));
        }
        let Some(orientation) = sanitize_orientation(pose.orientation) else {
            return Err(WorldBackendError::InvalidInput(
                "vehicle pose orientation must be finite and non-zero".to_owned(),
            ));
        };
        // 初始状态（位置原值、归一化姿态、零速度、默认轮态、idle、1 挡）由核心组装。
        let initial_state = core
            .initial_vehicle_state(pose)
            .map_err(|error| match error {
                DynamicsError::InvalidInput(message) => WorldBackendError::InvalidInput(message),
                other => dynamics_error(other),
            })?;
        let spec = core.spec();
        let cg_height = spec.cg_height_m;
        let com_world = pose.position + orientation * Vec3::new(0.0, cg_height, 0.0);
        let inertia = if spec.inertia.is_finite()
            && spec.inertia.x > 0.0
            && spec.inertia.y > 0.0
            && spec.inertia.z > 0.0
        {
            spec.inertia
        } else {
            spec.collider_inertia()
        };
        let (half_width, half_length, half_height) = spec.chassis_half_extents();
        let mass_properties = MassProperties::new(RapierVector::ZERO, spec.mass_kg, rv(inertia));
        let collider = ColliderBuilder::cuboid(half_width, half_height, half_length)
            .mass_properties(mass_properties)
            .friction(CHASSIS_FRICTION)
            .restitution(0.0)
            .collision_groups(vehicle_groups())
            .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
            .contact_force_event_threshold(IMPACT_FORCE_EVENT_THRESHOLD)
            .build();
        let body = RigidBodyBuilder::dynamic()
            .pose(RapierPose::from_parts(rv(com_world), rq(orientation)))
            .linear_damping(0.0)
            .angular_damping(0.02)
            .can_sleep(false)
            .ccd_enabled(true)
            .build();
        let (body_handle, collider_handle) = self.world.insert(body, collider);
        let handle = VehicleHandle(self.next_vehicle);
        self.next_vehicle += 1;
        self.colliders
            .insert(collider_handle, ContactEntity::Vehicle(handle));
        self.vehicles.push(RapierVehicle {
            handle,
            body: body_handle,
            core,
            controls: Controls::default(),
            state: initial_state,
        });
        self.queries_dirty = true;
        Ok(handle)
    }

    fn add_debris(&mut self, spec: DebrisSpec) -> WorldBackendResult<DebrisHandle> {
        if !spec.position.is_finite() {
            return Err(WorldBackendError::InvalidInput(
                "debris position must be finite".to_owned(),
            ));
        }
        let spec = spec.clamped();
        let orientation =
            if spec.orientation.is_finite() && spec.orientation.length_squared() > 1.0e-8 {
                spec.orientation.normalize()
            } else {
                Quat::IDENTITY
            };
        let shape_builder = match spec.shape {
            DebrisShape::Box { half_extents } => {
                let half = half_extents.abs();
                ColliderBuilder::cuboid(half.x, half.y, half.z)
            }
            DebrisShape::Sphere { radius } => ColliderBuilder::ball(radius),
            DebrisShape::Cylinder {
                radius,
                half_height,
            } => ColliderBuilder::cylinder(half_height, radius),
        };
        let collider = shape_builder
            .mass(spec.mass_kg)
            .friction(spec.friction)
            .restitution(spec.restitution)
            .collision_groups(debris_groups())
            .active_events(ActiveEvents::CONTACT_FORCE_EVENTS)
            .contact_force_event_threshold(IMPACT_FORCE_EVENT_THRESHOLD)
            .build();
        let body = RigidBodyBuilder::dynamic()
            .pose(RapierPose::from_parts(rv(spec.position), rq(orientation)))
            .linvel(rv(spec.linear_velocity))
            .angvel(rv(spec.angular_velocity))
            .linear_damping(spec.linear_damping)
            .angular_damping(spec.angular_damping)
            .can_sleep(false)
            .ccd_enabled(true)
            .build();
        let (body_handle, collider_handle) = self.world.insert(body, collider);
        let handle = DebrisHandle(self.next_debris);
        self.next_debris += 1;
        self.colliders
            .insert(collider_handle, ContactEntity::Debris(handle));
        self.debris.push(RapierDebris {
            handle,
            body: body_handle,
            mass_kg: spec.mass_kg,
        });
        self.queries_dirty = true;
        Ok(handle)
    }

    fn set_controls(
        &mut self,
        handle: VehicleHandle,
        controls: Controls,
    ) -> WorldBackendResult<()> {
        let controls = controls.clamped();
        let mut unsupported = Vec::new();
        if controls.clutch > 0.0 {
            unsupported.push("clutch");
        }
        if controls.abs {
            unsupported.push("abs");
        }
        if controls.tc {
            unsupported.push("tc");
        }
        if controls.ers != ErsMode::Off {
            unsupported.push("ers");
        }
        let vehicle = self
            .vehicles
            .iter_mut()
            .find(|vehicle| vehicle.handle == handle)
            .ok_or(WorldBackendError::UnknownVehicle)?;
        if !unsupported.is_empty() {
            return Err(WorldBackendError::InvalidInput(format!(
                "unsupported control field(s): {}",
                unsupported.join(", ")
            )));
        }
        vehicle.controls = controls;
        Ok(())
    }

    fn step_exact(&mut self, dt: f32) -> WorldBackendResult<()> {
        if !dt.is_finite() || !(MIN_STEP_DT..=MAX_STEP_DT).contains(&dt) {
            return Err(WorldBackendError::InvalidInput(
                "dt must be finite and within [0.000001, 1]".to_owned(),
            ));
        }
        self.ensure_queries_fresh();
        self.world.integration_parameters.dt = dt;

        {
            let Self {
                world, vehicles, ..
            } = self;
            for vehicle in vehicles.iter_mut() {
                integrate_vehicle(world, vehicle, dt)?;
            }
        }

        let collector = ImpactCollector::default();
        self.world.step_with_events(&(), &collector);
        self.process_impacts(collector.take());

        {
            let Self {
                world, vehicles, ..
            } = self;
            for vehicle in vehicles.iter_mut() {
                update_vehicle_state(world, vehicle)?;
            }
        }
        Ok(())
    }

    fn drain_impacts(&mut self) -> Vec<ImpactEvent> {
        std::mem::take(&mut self.impacts)
    }

    fn vehicle_state(&self, handle: VehicleHandle) -> Option<VehicleState> {
        self.vehicles
            .iter()
            .find(|vehicle| vehicle.handle == handle)
            .map(|vehicle| vehicle.state)
    }
}
