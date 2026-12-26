//! Experimental Rapier3D world backend (feature `rapier`, off by default).
//!
//! This is a deliberately self-contained vertical slice: it implements the
//! frozen [`WorldBackend`] contract on top of a real `rapier3d` world instead
//! of Jolt. Jolt stays the shipping backend and nothing in the existing
//! `World` path calls into this module unless the `rapier` feature is enabled.
//!
//! # What the slice models
//!
//! - 1/600 s fixed steps driven by the caller through [`WorldBackend::step_exact`].
//! - A fixed ground slab, arbitrary static triangle meshes, dynamic chassis and
//!   debris bodies (all dynamic bodies have sleep disabled and CCD enabled).
//! - A raycast suspension + simplified slip-curve tyre model on the chassis
//!   rigid body: linear spring/damper, longitudinal/lateral friction circle,
//!   wheel spin inertia, engine torque curve, service brakes, handbrake,
//!   manual gear changes, steering and the shared `vettura_physics::aerodynamics`
//!   solver for drag/downforce/DRS.
//! - Jolt-aligned static suspension geometry and preload, the cold-static tyre
//!   grip window (temperature/pressure/wear at ambient), dry-asphalt rolling
//!   resistance and the measured lateral-curve margin are applied so the two
//!   backends stay within the budgets enforced by
//!   `tests/backend_parity.rs`.
//! - Rigid-body impacts between vehicles, track objects, the ground and debris,
//!   reported as backend-neutral [`ImpactEvent`]s and drained once.
//!
//! # Explicit non-goals / approximations
//!
//! Not modelled in this slice: the full Jolt drivetrain (clutch engagement,
//! shift timing, automatic shifting, rev-match, engine braking, turbo, rev
//! limiter, altitude, thermal derates), differentials, ABS/TC, ERS/hybrid,
//! active or heave suspension, anti-roll/progressive springs/end stops/fast
//! dampers, wishbone geometry (camber/toe/caster/kingpin/roll centre/anti-dive),
//! tyre thermal evolution/wear/pressure variation/load sensitivity/relaxation/
//! pneumatic trail, brake thermal fade, fuel, surface-map weather/grooves,
//! dirty air/wakes, static-mesh chunking, wheel colliders (wheel-ground ray
//! contacts do not emit [`ImpactEvent`]s), and Rapier's parallel feature.
//! [`VehicleTuning`](crate::VehicleTuning) has no setter here, so tuning is the
//! default (scales = 1, no downforce override, collision friction 0.6).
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
use vettura_physics::aerodynamics::{AeroInput, AeroWheelInput, solve_aero};
use vettura_physics::{
    AIR_DENSITY_KG_M3, Controls, ErsMode, Pose, VehicleSpec, VehicleState, WheelState,
    series_spring_rate,
};

use crate::debris::{DebrisHandle, DebrisShape, DebrisSnapshot, DebrisSpec};
use crate::vehicle::VehicleHandle;
use crate::world::{ContactEntity, ImpactEvent, TrackObjectId};
use crate::world_backend::{WorldBackend, WorldBackendError, WorldBackendResult};

const GRAVITY_MPS2: f32 = 9.80665;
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
const WHEEL_MIN_LENGTH_M: f32 = 0.005;
const WHEEL_REST_EXTRA_M: f32 = 0.005;
/// Default dry-asphalt rolling resistance coefficient from `track`.
const ROLLING_RESISTANCE_COEFFICIENT: f32 = 0.012;
/// Lateral grip calibration against Jolt's fitted Magic Formula side curve.
/// The vertical/longitudinal force balance already matches the cold-tyre
/// window; Jolt's lateral curve falls off slightly earlier in a sustained
/// corner, so the raycast model uses the same measured 5% margin.
const LATERAL_GRIP_SCALE: f32 = 0.95;
const WHEEL_RADIUS_MIN_M: f32 = 0.05;
const WHEEL_RADIUS_MAX_M: f32 = 2.0;
const SUSPENSION_TRAVEL_MIN_M: f32 = 0.02;
const SUSPENSION_TRAVEL_MAX_M: f32 = 0.35;
const NORMAL_ACCEPTANCE_DOT: f32 = 0.25;
const WHEEL_SPIN_LIMIT_RAD_S: f32 = 1000.0;
const SLIP_RATIO_LIMIT: f32 = 4.0;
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

#[derive(Clone, Copy, Debug)]
struct WheelGeometry {
    radius_m: f32,
    /// Design (static-load) suspension length.
    rest_length_m: f32,
    /// Unloaded suspension length; `rest_length_m + static_compression`.
    max_length_m: f32,
    mount_local_m: Vec3,
}

#[derive(Clone, Copy, Debug)]
struct RapierWheel {
    spin_rad_s: f32,
    rotation_rad: f32,
    steer_angle_rad: f32,
    contact: bool,
    load_n: f32,
    slip_ratio: f32,
    slip_angle: f32,
    suspension_length_m: f32,
}

impl Default for RapierWheel {
    fn default() -> Self {
        Self {
            spin_rad_s: 0.0,
            rotation_rad: 0.0,
            steer_angle_rad: 0.0,
            contact: false,
            load_n: 0.0,
            slip_ratio: 0.0,
            slip_angle: 0.0,
            suspension_length_m: 0.0,
        }
    }
}

struct RapierVehicle {
    handle: VehicleHandle,
    spec: VehicleSpec,
    body: RigidBodyHandle,
    geometry: [WheelGeometry; 4],
    wheels: [RapierWheel; 4],
    controls: Controls,
    gear: i32,
    engine_rpm: f32,
    prev_shift_up: bool,
    prev_shift_down: bool,
    state: VehicleState,
    last_aero_force_world_n: Vec3,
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
// Model helpers.
// ---------------------------------------------------------------------------

fn wheel_geometry(spec: &VehicleSpec) -> [WheelGeometry; 4] {
    let cg = spec.cg_height_m;
    let tyre_vertical_rate = spec
        .tyres
        .vertical_rate_n_per_m(spec.tyres.pressure_at(spec.brakes.ambient_c))
        .max(0.0);
    std::array::from_fn(|index| {
        let wheel = &spec.wheels[index];
        let radius_m = wheel.radius_m.clamp(WHEEL_RADIUS_MIN_M, WHEEL_RADIUS_MAX_M);
        let travel = wheel
            .suspension
            .travel_m
            .clamp(SUSPENSION_TRAVEL_MIN_M, SUSPENSION_TRAVEL_MAX_M);
        let spring_rate = series_spring_rate(
            wheel.suspension.spring_rate_n_per_m.max(1_000.0),
            tyre_vertical_rate,
        );
        // Match Jolt's wheel geometry: the unloaded length is the design
        // length plus the static-load compression, so a car placed on the
        // ground starts at equilibrium instead of dropping onto its springs.
        let static_compression = (spec.mass_kg * 9.81 * 0.25 / spring_rate).clamp(0.002, 0.15);
        let bump_room = wheel
            .suspension
            .bump_stop_travel_m
            .max(travel * 0.5)
            .clamp(0.01, 0.20);
        let rest_length_m = bump_room + WHEEL_REST_EXTRA_M;
        let max_length_m = rest_length_m + static_compression;
        WheelGeometry {
            radius_m,
            rest_length_m,
            max_length_m,
            mount_local_m: Vec3::new(
                wheel.position.x,
                radius_m + rest_length_m - cg,
                wheel.position.z,
            ),
        }
    })
}

fn validate_vehicle_spec(spec: &VehicleSpec) -> Result<(), String> {
    if !(spec.mass_kg.is_finite() && spec.mass_kg > 0.0) {
        return Err("mass_kg must be finite and positive".to_owned());
    }
    if !(spec.cg_height_m.is_finite() && spec.cg_height_m > 0.05) {
        return Err("cg_height_m must be finite and above 0.05 m".to_owned());
    }
    if !(spec.max_steer_angle_deg.is_finite() && spec.max_steer_angle_deg >= 0.0) {
        return Err("max_steer_angle_deg must be finite and non-negative".to_owned());
    }
    for (index, wheel) in spec.wheels.iter().enumerate() {
        if !wheel.position.is_finite() {
            return Err(format!("wheel {index} position must be finite"));
        }
        if !(wheel.radius_m.is_finite() && wheel.radius_m > 0.0) {
            return Err(format!(
                "wheel {index} radius_m must be finite and positive"
            ));
        }
        let suspension = &wheel.suspension;
        if !(suspension.spring_rate_n_per_m.is_finite() && suspension.spring_rate_n_per_m > 0.0) {
            return Err(format!(
                "wheel {index} spring_rate_n_per_m must be finite and positive"
            ));
        }
        if !(suspension.damper_bump_ns_per_m.is_finite() && suspension.damper_bump_ns_per_m >= 0.0)
        {
            return Err(format!(
                "wheel {index} damper_bump_ns_per_m must be finite and non-negative"
            ));
        }
        if !(suspension.damper_rebound_ns_per_m.is_finite()
            && suspension.damper_rebound_ns_per_m >= 0.0)
        {
            return Err(format!(
                "wheel {index} damper_rebound_ns_per_m must be finite and non-negative"
            ));
        }
        if !(suspension.travel_m.is_finite() && suspension.travel_m > 0.0) {
            return Err(format!(
                "wheel {index} travel_m must be finite and positive"
            ));
        }
    }
    let tyres = &spec.tyres;
    if !(tyres.peak_friction.is_finite() && tyres.peak_friction >= 0.0) {
        return Err("tyres.peak_friction must be finite and non-negative".to_owned());
    }
    if !(tyres.lateral_peak_slip_deg.is_finite() && tyres.lateral_peak_slip_deg > 0.0) {
        return Err("tyres.lateral_peak_slip_deg must be finite and positive".to_owned());
    }
    if !(tyres.longitudinal_peak_slip.is_finite() && tyres.longitudinal_peak_slip > 0.0) {
        return Err("tyres.longitudinal_peak_slip must be finite and positive".to_owned());
    }
    if !tyres.falloff_level.is_finite() {
        return Err("tyres.falloff_level must be finite".to_owned());
    }
    let engine = &spec.engine;
    if !(engine.idle_rpm.is_finite()
        && engine.redline_rpm.is_finite()
        && engine.redline_rpm > engine.idle_rpm
        && engine.idle_rpm > 0.0)
    {
        return Err(
            "engine idle_rpm/redline_rpm must be finite with redline > idle > 0".to_owned(),
        );
    }
    if !(engine.peak_torque_nm.is_finite() && engine.peak_torque_nm >= 0.0) {
        return Err("engine.peak_torque_nm must be finite and non-negative".to_owned());
    }
    if engine
        .gear_ratios
        .iter()
        .any(|ratio| !(ratio.is_finite() && *ratio > 0.0))
    {
        return Err("engine.gear_ratios must all be finite and positive".to_owned());
    }
    if !(engine.final_drive.is_finite() && engine.final_drive > 0.0) {
        return Err("engine.final_drive must be finite and positive".to_owned());
    }
    if !(spec.brakes.max_torque_nm.is_finite() && spec.brakes.max_torque_nm >= 0.0) {
        return Err("brakes.max_torque_nm must be finite and non-negative".to_owned());
    }
    if !spec.brakes.front_share.is_finite() {
        return Err("brakes.front_share must be finite".to_owned());
    }
    if !spec.drivetrain.efficiency.is_finite() {
        return Err("drivetrain.efficiency must be finite".to_owned());
    }
    Ok(())
}

fn gear_ratio(spec: &VehicleSpec, gear: i32, gear_count: i32) -> f32 {
    if gear_count == 0 {
        return if gear == 0 { 0.0 } else { 1.0 };
    }
    if gear > 0 {
        spec.engine
            .gear_ratios
            .get((gear - 1) as usize)
            .copied()
            .unwrap_or(1.0)
    } else if gear < 0 {
        let authored_reverse = spec.gearbox.reverse_ratio;
        let reverse = if authored_reverse.is_finite() && authored_reverse > 0.0 {
            authored_reverse
        } else {
            spec.engine
                .gear_ratios
                .first()
                .copied()
                .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
                .unwrap_or(1.0)
        };
        -reverse
    } else {
        0.0
    }
}

fn wheel_rpm(spin_sum: f32, driven_count: usize, ratio: f32, final_drive: f32) -> f32 {
    if driven_count == 0 || ratio == 0.0 {
        return 0.0;
    }
    let average_spin = spin_sum / driven_count as f32;
    average_spin.abs() * ratio.abs() * final_drive * 60.0 / std::f32::consts::TAU
}

fn tire_curve(slip: f32, peak: f32, falloff: f32) -> f32 {
    let slip = slip.abs();
    if !slip.is_finite() || !(peak.is_finite() && peak > 0.0) {
        return 0.0;
    }
    if slip <= peak {
        (slip / peak).clamp(0.0, 1.0)
    } else if slip < 3.0 * peak {
        let t = ((slip - peak) / (2.0 * peak)).clamp(0.0, 1.0);
        1.0 + (falloff.clamp(0.0, 1.0) - 1.0) * t
    } else {
        falloff.clamp(0.0, 1.0)
    }
}

fn solve_vehicle_forces(
    world: &PhysicsWorld,
    vehicle: &mut RapierVehicle,
    body_pose: &RapierPose,
    body_linvel: RapierVector,
    body_angvel: RapierVector,
    dt: f32,
) -> Vec<(Vec3, Vec3)> {
    let controls = vehicle.controls;
    let spec = &vehicle.spec;
    let geometry = vehicle.geometry;
    let com = gv(body_pose.translation);
    let orientation = gq(&body_pose.rotation);
    let linear = gv(body_linvel);
    let angular = gv(body_angvel);
    let up_world = orientation * Vec3::Y;
    let down_world = -up_world;
    let front_world = orientation * Vec3::NEG_Z;
    let right_world = orientation * Vec3::X;

    // --- Gear selection: rising edges only, manual even if automatic is set. ---
    let up_edge = controls.shift_up && !vehicle.prev_shift_up;
    let down_edge = controls.shift_down && !vehicle.prev_shift_down;
    vehicle.prev_shift_up = controls.shift_up;
    vehicle.prev_shift_down = controls.shift_down;
    let gear_count = spec.engine.gear_ratios.len() as i32;
    if gear_count > 0 && up_edge != down_edge {
        if up_edge {
            vehicle.gear = match vehicle.gear {
                -1 => 0,
                0 => 1,
                gear if gear > 0 && gear < gear_count => gear + 1,
                gear => gear,
            };
        } else {
            vehicle.gear = match vehicle.gear {
                1 => 0,
                0 => -1,
                gear if gear > 1 => gear - 1,
                gear => gear,
            };
        }
    }

    // --- Engine torque from the current (pre-integration) wheel spin. ---
    let idle_rpm = spec.engine.idle_rpm;
    let redline_rpm = spec.engine.redline_rpm;
    let ratio = gear_ratio(spec, vehicle.gear, gear_count);
    let mut driven_count = 0usize;
    let mut driven_spin_sum = 0.0f32;
    for index in 0..4 {
        if spec.wheels[index].driven {
            driven_count += 1;
            driven_spin_sum += vehicle.wheels[index].spin_rad_s;
        }
    }
    let raw_rpm = wheel_rpm(
        driven_spin_sum,
        driven_count,
        ratio,
        spec.engine.final_drive,
    );
    let engine_torque =
        if driven_count == 0 || vehicle.gear == 0 || ratio == 0.0 || raw_rpm >= redline_rpm {
            0.0
        } else {
            let rpm = raw_rpm.clamp(idle_rpm, redline_rpm);
            controls.throttle * spec.engine.torque_at_rpm(rpm)
        };
    let efficiency = spec.drivetrain.efficiency.clamp(0.0, 1.0);
    let total_drive_torque = engine_torque * ratio * spec.engine.final_drive * efficiency;
    let drive_torque_per_wheel = total_drive_torque / driven_count.max(1) as f32;

    let brake_max = spec.brakes.max_torque_nm.clamp(0.0, 1_000_000.0);
    let front_share = spec.brakes.front_share.clamp(0.0, 1.0);
    let handbrake_fallback = brake_max * (1.0 - front_share) * 0.5;
    let handbrake_per_rear =
        if spec.gearbox.handbrake_torque_nm.is_finite() && spec.gearbox.handbrake_torque_nm > 0.0 {
            spec.gearbox.handbrake_torque_nm * 0.5
        } else {
            handbrake_fallback
        };
    let max_steer_rad = spec.max_steer_angle_deg.to_radians();
    // Jolt's tyre callback multiplies peak friction by the grip window
    // (temperature, pressure, wear). Rapier's slice has no thermal state yet,
    // so use the cold-static window at the car's ambient temperature; this
    // keeps cold-tyre grip honest instead of silently using the full peak.
    let ambient_c = spec.brakes.ambient_c;
    let cold_grip = spec
        .tyres
        .grip_multiplier(ambient_c, spec.tyres.pressure_at(ambient_c), 0.0);
    let mu = (spec.tyres.peak_friction * cold_grip).clamp(0.0, 10.0);
    let mu_lateral = mu * LATERAL_GRIP_SCALE;
    let falloff = spec.tyres.falloff_level.clamp(0.0, 1.0);
    let kappa_peak = spec.tyres.longitudinal_peak_slip;
    let alpha_peak = spec.tyres.lateral_peak_slip_deg.to_radians();
    let wheel_mass = (0.02 * spec.mass_kg).clamp(1.0, 100.0);

    let mut applied_forces: Vec<(Vec3, Vec3)> = Vec::new();

    // --- Wheels: raycast suspension, tyre forces, wheel spin. ---
    for index in 0..4 {
        let geom = geometry[index];
        let wheel_spec = &spec.wheels[index];
        let steer_angle_rad = if wheel_spec.steerable {
            controls.steering * max_steer_rad
        } else {
            0.0
        };
        let mount_world = com + orientation * geom.mount_local_m;
        let ray = Ray {
            origin: rv(mount_world),
            dir: rv(down_world),
        };
        let max_toi = geom.max_length_m + geom.radius_m;
        let filter = QueryFilter::default()
            .groups(ray_groups())
            .exclude_rigid_body(vehicle.body);
        let hit = world
            .cast_ray_and_get_normal(&ray, max_toi, true, filter)
            .map(|(_, intersection)| (intersection.time_of_impact, gv(intersection.normal)));
        let wheel = &mut vehicle.wheels[index];
        wheel.steer_angle_rad = steer_angle_rad;
        let (contact, normal, contact_point, suspension_length, compression) =
            if let Some((toi, raw_normal)) = hit {
                let normal_length = raw_normal.length();
                if normal_length > 1.0e-6
                    && raw_normal.dot(up_world) / normal_length >= NORMAL_ACCEPTANCE_DOT
                {
                    let normal = raw_normal / normal_length;
                    let contact_point = mount_world + down_world * toi;
                    let suspension_length =
                        (toi - geom.radius_m).clamp(WHEEL_MIN_LENGTH_M, geom.max_length_m);
                    let compression = (geom.max_length_m - suspension_length).max(0.0);
                    (true, normal, contact_point, suspension_length, compression)
                } else {
                    (false, Vec3::ZERO, Vec3::ZERO, geom.rest_length_m, 0.0)
                }
            } else {
                (false, Vec3::ZERO, Vec3::ZERO, geom.rest_length_m, 0.0)
            };

        wheel.contact = contact;
        wheel.suspension_length_m = suspension_length;

        let mut longitudinal_force = 0.0f32;
        let mut slip_ratio = 0.0f32;
        let mut slip_angle = 0.0f32;

        if contact {
            let mount_velocity = linear + angular.cross(mount_world - com);
            let compression_rate = mount_velocity.dot(down_world);
            let damper_rate = if compression_rate >= 0.0 {
                wheel_spec.suspension.damper_bump_ns_per_m
            } else {
                wheel_spec.suspension.damper_rebound_ns_per_m
            };
            let damper_force = damper_rate * compression_rate;
            let suspension_force =
                (wheel_spec.suspension.spring_rate_n_per_m * compression + damper_force).max(0.0);
            wheel.load_n = suspension_force;

            let steer_rotation = Quat::from_axis_angle(up_world, steer_angle_rad);
            let heading = steer_rotation * front_world;
            let lateral_axis = steer_rotation * right_world;
            let contact_velocity = linear + angular.cross(contact_point - com);
            let velocity_longitudinal = contact_velocity.dot(heading);
            let velocity_lateral = contact_velocity.dot(lateral_axis);

            slip_ratio = ((wheel.spin_rad_s * geom.radius_m - velocity_longitudinal)
                / velocity_longitudinal.abs().max(1.0))
            .clamp(-SLIP_RATIO_LIMIT, SLIP_RATIO_LIMIT);
            slip_angle = velocity_lateral.atan2(velocity_longitudinal.abs().max(0.5));

            let load = suspension_force;
            let mut fx_raw =
                mu * load * slip_ratio.signum() * tire_curve(slip_ratio, kappa_peak, falloff);
            let mut fy_raw = -mu_lateral
                * load
                * slip_angle.signum()
                * tire_curve(slip_angle, alpha_peak, falloff);
            if index >= 2 && controls.handbrake {
                fy_raw *= 0.5;
            }
            let raw_magnitude = fx_raw.hypot(fy_raw);
            let limit = mu * load;
            if raw_magnitude > limit && raw_magnitude > 0.0 {
                let scale = limit / raw_magnitude;
                fx_raw *= scale;
                fy_raw *= scale;
            }
            longitudinal_force = fx_raw;
            let lateral_force = fy_raw;

            applied_forces.push((normal * suspension_force, contact_point));
            applied_forces.push((
                heading * longitudinal_force + lateral_axis * lateral_force,
                contact_point,
            ));
        } else {
            wheel.load_n = 0.0;
        }

        wheel.slip_ratio = slip_ratio;
        wheel.slip_angle = slip_angle;

        // Spin integration: drive torque, tyre reaction, brake torque limited
        // so it can stop the wheel but never reverse it inside one step.
        let drive_torque = if wheel_spec.driven {
            drive_torque_per_wheel
        } else {
            0.0
        };
        let axle_share = if index < 2 {
            front_share * 0.5
        } else {
            (1.0 - front_share) * 0.5
        };
        let mut brake_torque = brake_max * controls.brake * axle_share;
        if index >= 2 && controls.handbrake {
            brake_torque += handbrake_per_rear;
        }
        let wheel_inertia = 0.5 * wheel_mass * geom.radius_m * geom.radius_m;
        let omega_star = wheel.spin_rad_s
            + dt * (drive_torque - longitudinal_force * geom.radius_m) / wheel_inertia;
        let brake_step = brake_torque * dt / wheel_inertia;
        let omega_new = if omega_star.abs() <= brake_step {
            0.0
        } else {
            omega_star - omega_star.signum() * brake_step
        }
        .clamp(-WHEEL_SPIN_LIMIT_RAD_S, WHEEL_SPIN_LIMIT_RAD_S);
        wheel.spin_rad_s = omega_new;
        wheel.rotation_rad += omega_new * dt;
    }

    // Default dry-asphalt rolling resistance, applied at the centre of mass
    // exactly like Jolt's external-force pass.
    let horizontal = Vec3::new(linear.x, 0.0, linear.z);
    if horizontal.length() > 0.1 {
        let rolling_force =
            -horizontal.normalize() * ROLLING_RESISTANCE_COEFFICIENT * spec.mass_kg * GRAVITY_MPS2;
        applied_forces.push((rolling_force, com));
    }

    // --- Shared aerodynamics, evaluated on the same pre-step snapshot. ---
    let aero_wheels: [AeroWheelInput; 4] = std::array::from_fn(|index| AeroWheelInput {
        suspension_length_m: if vehicle.wheels[index].contact {
            vehicle.wheels[index].suspension_length_m
        } else {
            geometry[index].rest_length_m
        },
        rest_length_m: geometry[index].rest_length_m,
        mount_local_m: geometry[index].mount_local_m,
    });
    let aero_output = solve_aero(&AeroInput {
        aero: &spec.aero,
        drs: &spec.drs,
        position_world_m: com,
        orientation,
        velocity_world_mps: linear,
        wind_world_mps: Vec3::ZERO,
        air_density_kg_m3: AIR_DENSITY_KG_M3,
        wheels: aero_wheels,
        drs_requested: controls.drs,
        drag_scale: 1.0,
        downforce_coefficient_override: 0.0,
        body_drag_coefficient: spec.drag_coefficient,
        frontal_area_m2: spec.frontal_area_m2,
        dirty_air_exposure: 0.0,
    });
    for load in &aero_output.loads {
        applied_forces.push((load.force_world_n, load.point_world_m));
    }
    vehicle.last_aero_force_world_n = aero_output.total_force_world_n;

    // Final rpm state uses the freshly integrated wheel spin.
    let mut final_spin_sum = 0.0f32;
    for index in 0..4 {
        if spec.wheels[index].driven {
            final_spin_sum += vehicle.wheels[index].spin_rad_s;
        }
    }
    let final_raw_rpm = wheel_rpm(final_spin_sum, driven_count, ratio, spec.engine.final_drive);
    vehicle.engine_rpm = if driven_count == 0 || vehicle.gear == 0 || ratio == 0.0 {
        idle_rpm
    } else if final_raw_rpm >= redline_rpm {
        redline_rpm
    } else {
        final_raw_rpm.clamp(idle_rpm, redline_rpm)
    };

    applied_forces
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
    let forces = solve_vehicle_forces(world, vehicle, &pose, linvel, angvel, dt);
    let body = world
        .bodies
        .get_mut(vehicle.body)
        .ok_or_else(|| WorldBackendError::Backend("vehicle body is missing".to_owned()))?;
    // Rapier accumulates user forces until they are explicitly reset; each
    // fixed step re-applies its own suspension, tyre and aero loads.
    body.reset_forces(true);
    body.reset_torques(true);
    for (force, point) in forces {
        if force.is_finite() && point.is_finite() {
            body.add_force_at_point(rv(force), rv(point), true);
        }
    }
    Ok(())
}

fn update_vehicle_state(
    world: &PhysicsWorld,
    vehicle: &mut RapierVehicle,
) -> WorldBackendResult<()> {
    let body = world
        .bodies
        .get(vehicle.body)
        .ok_or_else(|| WorldBackendError::Backend("vehicle body is missing".to_owned()))?;
    let orientation = gq(body.rotation());
    let position = gv(body.translation());
    let linear_velocity = gv(body.linvel());
    let angular_velocity = gv(body.angvel());
    let reference_position = position - orientation * Vec3::new(0.0, vehicle.spec.cg_height_m, 0.0);
    let forward = orientation * Vec3::NEG_Z;
    let wheels: [WheelState; 4] = std::array::from_fn(|index| {
        let wheel = &vehicle.wheels[index];
        WheelState {
            rotation: wheel.rotation_rad,
            steer_angle: wheel.steer_angle_rad,
            angular_velocity: wheel.spin_rad_s,
            slip_ratio: wheel.slip_ratio,
            slip_angle: wheel.slip_angle,
            load_n: wheel.load_n,
            contact: wheel.contact,
        }
    });
    vehicle.state = VehicleState {
        position: reference_position,
        orientation,
        linear_velocity,
        angular_velocity,
        speed_mps: linear_velocity.dot(forward),
        wheels,
        engine_rpm: vehicle.engine_rpm,
        gear: vehicle.gear,
    };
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
    /// Create an empty Rapier world with fixed gravity `9.80665 m/s²` and a
    /// ground slab whose top surface is at `y = 0`.
    pub fn new() -> Self {
        let mut world = PhysicsWorld {
            gravity: RapierVector::new(0.0, -GRAVITY_MPS2, 0.0),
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

    /// Set the chassis linear/angular velocity and wake it. Each wheel's spin
    /// is synchronised to pure rolling at that velocity so collision and
    /// aerodynamics tests start without artificial wheel lock.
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
        let forward = {
            let body =
                self.world.bodies.get(vehicle.body).ok_or_else(|| {
                    WorldBackendError::Backend("vehicle body is missing".to_owned())
                })?;
            gq(body.rotation()) * Vec3::NEG_Z
        };
        {
            let body =
                self.world.bodies.get_mut(vehicle.body).ok_or_else(|| {
                    WorldBackendError::Backend("vehicle body is missing".to_owned())
                })?;
            body.set_linvel(rv(linear_velocity), true);
            body.set_angvel(rv(angular_velocity), true);
        }
        let rolling_forward_speed = linear_velocity.dot(forward);
        for (wheel, geom) in vehicle.wheels.iter_mut().zip(vehicle.geometry.iter()) {
            wheel.spin_rad_s = rolling_forward_speed / geom.radius_m.max(WHEEL_RADIUS_MIN_M);
        }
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

    /// Total aerodynamic force (world frame, newtons) applied to the vehicle
    /// during its most recent `step_exact`; `Some(ZERO)` before the first step.
    pub fn last_aero_force_world_n(&self, handle: VehicleHandle) -> Option<Vec3> {
        self.vehicles
            .iter()
            .find(|v| v.handle == handle)
            .map(|v| v.last_aero_force_world_n)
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
        validate_vehicle_spec(&spec).map_err(WorldBackendError::InvalidVehicle)?;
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
        let geometry = wheel_geometry(&spec);
        let initial_state = VehicleState {
            position: pose.position,
            orientation,
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            speed_mps: 0.0,
            wheels: [WheelState::default(); 4],
            engine_rpm: spec.engine.idle_rpm,
            gear: 1,
        };
        let idle_rpm = initial_state.engine_rpm;
        self.vehicles.push(RapierVehicle {
            handle,
            spec,
            body: body_handle,
            geometry,
            wheels: [RapierWheel::default(); 4],
            controls: Controls::default(),
            gear: 1,
            engine_rpm: idle_rpm,
            prev_shift_up: false,
            prev_shift_down: false,
            state: initial_state,
            last_aero_force_world_n: Vec3::ZERO,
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
