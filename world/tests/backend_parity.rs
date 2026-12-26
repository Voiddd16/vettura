#![cfg(feature = "unstable-rapier")]
//! Jolt / Rapier 跨后端一致性诊断门（仅 `unstable-rapier` 实验特性）。
//!
//! 同一份 `VehicleSpec`、同一初始 `Pose`、同一套 `Controls` 和同一个 1/600 s
//! 固定步长，分别驱动 Jolt 的 `World` 与 `RapierWorldBackend`，再对两边读回的
//! 观测量做断言。两边是不同求解器，不追求浮点逐位相等；数值项使用明确的绝对/
//! 相对容差，失败信息同时打印 Jolt 与 Rapier 的值和允许误差。
//!
//! **本文件是开发期回归诊断，不是发货/竞技公平性门禁。** Rapier 后端不稳定、
//! 默认关闭，竞技与线上对局只使用 Jolt；跨后端容差一致不能作为公平对战保证。
//!
//! 仅比较两后端共同支持的驾驶控制面（油门、制动、转向）与动力学/碰撞语义。
//! 变速箱内部状态、以及 Rapier 当前显式拒绝的 clutch/abs/tc/ers 不在本文件
//! 的数值一致性范围内。容差来自 Rapier 按 Jolt 模型对齐后的实测基线，并留出
//! 余量：直道速度与位移 10%、制动速度变化与距离 10%、转向偏航角 5°、
//! 撞墙首帧时刻 5%、撞墙冲击速度 10%、严重度 0.10、位置 0.5 m。

use glam::Vec3;
use vettura_physics::{Controls, Pose, VehicleSpec, VehicleState};
use vettura_world::{
    ContactEntity, RapierWorldBackend, SurfaceMap, TrackObjectId, VehicleHandle, World,
    WorldBackend, WorldBackendError,
};

const DT: f32 = 1.0 / 600.0;

const THROTTLE_SPEED_REL_TOL: f32 = 0.10;
const THROTTLE_DISTANCE_REL_TOL: f32 = 0.10;
const BRAKE_SPEED_DELTA_REL_TOL: f32 = 0.10;
const BRAKE_DISTANCE_REL_TOL: f32 = 0.10;
const TURN_YAW_ABS_TOL_DEG: f32 = 5.0;
const TURN_DISPLACEMENT_REL_TOL: f32 = 0.10;
const TURN_SPEED_REL_TOL: f32 = 0.08;
const WALL_HIT_TIME_REL_TOL: f32 = 0.05;
const WALL_IMPACT_SPEED_REL_TOL: f32 = 0.10;
const WALL_SEVERITY_ABS_TOL: f32 = 0.10;
const WALL_HIT_Z_ABS_TOL_M: f32 = 0.5;
const SETTLE_POSITION_ABS_TOL_M: f32 = 0.01;
const SETTLE_SPEED_ABS_TOL_MPS: f32 = 0.02;
const SETTLE_LOAD_SUM_REL_TOL: f32 = 0.01;

/// 同一套输入分别启动 Jolt 与 Rapier。两者只通过公共 `WorldBackend` 接口驱动。
fn backends() -> [Box<dyn WorldBackend>; 2] {
    [
        Box::new(World::new(SurfaceMap::new()).expect("Jolt world")),
        Box::new(RapierWorldBackend::new()),
    ]
}

fn run<B: WorldBackend + ?Sized>(backend: &mut B, steps: usize) {
    for _ in 0..steps {
        backend
            .step_exact(DT)
            .expect("1/600 s step must be accepted");
    }
}

fn settled_car(
    backend: &mut dyn WorldBackend,
    spec: &VehicleSpec,
    settle_steps: usize,
) -> VehicleHandle {
    let handle = backend
        .add_vehicle(spec.clone(), Pose::default())
        .expect("add default vehicle at origin");
    run(backend, settle_steps);
    handle
}

fn assert_abs_close(label: &str, jolt: f32, rapier: f32, abs_tol: f32) {
    let diff = (jolt - rapier).abs();
    assert!(
        diff <= abs_tol,
        "{label}: Jolt={jolt:.6}, Rapier={rapier:.6}, |diff|={diff:.6} > tolerance {abs_tol:.6}"
    );
}

fn assert_rel_close(label: &str, jolt: f32, rapier: f32, rel_tol: f32) {
    let diff = (jolt - rapier).abs();
    let tolerance = rel_tol * jolt.abs().max(1.0e-3);
    assert!(
        diff <= tolerance,
        "{label}: Jolt={jolt:.6}, Rapier={rapier:.6}, |diff|={diff:.6} > tolerance {tolerance:.6} ({:.2}%)",
        rel_tol * 100.0
    );
}

fn yaw_deg(state: &VehicleState) -> f32 {
    let forward = state.orientation * Vec3::NEG_Z;
    (-forward.x).atan2(-forward.z).to_degrees()
}

fn wheel_load_sum(state: &VehicleState) -> f32 {
    state.wheels.iter().map(|wheel| wheel.load_n).sum()
}

fn forward_travel(before: &VehicleState, after: &VehicleState) -> f32 {
    // 物理帧前方为 -Z；倒车或回弹时为负。
    before.position.z - after.position.z
}

#[test]
fn settled_state_is_consistent_between_backends() {
    let spec = VehicleSpec::default();
    let states: Vec<VehicleState> = backends()
        .into_iter()
        .map(|mut backend| {
            let handle = settled_car(&mut *backend, &spec, 1800);
            backend.vehicle_state(handle).expect("settled state")
        })
        .collect();
    let (jolt, rapier) = (&states[0], &states[1]);

    assert_abs_close(
        "settled reference position",
        0.0,
        (jolt.position - rapier.position).length(),
        SETTLE_POSITION_ABS_TOL_M,
    );
    assert_abs_close(
        "settled speed magnitude",
        jolt.linear_velocity.length(),
        rapier.linear_velocity.length(),
        SETTLE_SPEED_ABS_TOL_MPS,
    );
    assert_rel_close(
        "settled total wheel load",
        wheel_load_sum(jolt),
        wheel_load_sum(rapier),
        SETTLE_LOAD_SUM_REL_TOL,
    );
    for (index, (j, r)) in jolt.wheels.iter().zip(&rapier.wheels).enumerate() {
        assert_eq!(
            j.contact, r.contact,
            "wheel {index} ground contact differs: Jolt={} Rapier={}",
            j.contact, r.contact
        );
        assert!(j.contact, "Jolt wheel {index} should be grounded");
        assert_rel_close(&format!("wheel {index} load"), j.load_n, r.load_n, 0.01);
    }
}

#[test]
fn full_throttle_outputs_are_consistent_between_backends() {
    let spec = VehicleSpec::default();
    let states: Vec<VehicleState> = backends()
        .into_iter()
        .map(|mut backend| {
            let handle = settled_car(&mut *backend, &spec, 300);
            backend
                .set_controls(
                    handle,
                    Controls {
                        throttle: 1.0,
                        ..Controls::default()
                    },
                )
                .expect("full throttle");
            run(&mut *backend, 1800);
            backend.vehicle_state(handle).expect("end state")
        })
        .collect();
    let (jolt, rapier) = (&states[0], &states[1]);

    assert!(
        jolt.speed_mps > 0.0 && rapier.speed_mps > 0.0,
        "both backends must accelerate forward: Jolt={} Rapier={}",
        jolt.speed_mps,
        rapier.speed_mps
    );
    assert_rel_close(
        "3 s full-throttle speed",
        jolt.speed_mps,
        rapier.speed_mps,
        THROTTLE_SPEED_REL_TOL,
    );
    assert_rel_close(
        "3 s full-throttle forward distance",
        -jolt.position.z,
        -rapier.position.z,
        THROTTLE_DISTANCE_REL_TOL,
    );
}

#[test]
fn braking_outputs_are_consistent_between_backends() {
    let spec = VehicleSpec::default();
    let pairs: Vec<(VehicleState, VehicleState)> = backends()
        .into_iter()
        .map(|mut backend| {
            let handle = settled_car(&mut *backend, &spec, 300);
            backend
                .set_controls(
                    handle,
                    Controls {
                        throttle: 1.0,
                        ..Controls::default()
                    },
                )
                .expect("full throttle");
            run(&mut *backend, 1800);
            let before = backend.vehicle_state(handle).expect("before brake");
            backend
                .set_controls(
                    handle,
                    Controls {
                        brake: 1.0,
                        ..Controls::default()
                    },
                )
                .expect("full brake");
            run(&mut *backend, 600);
            let after = backend.vehicle_state(handle).expect("after brake");
            (before, after)
        })
        .collect();
    let (jolt_before, jolt_after) = &pairs[0];
    let (rapier_before, rapier_after) = &pairs[1];

    let jolt_delta_v = jolt_after.speed_mps - jolt_before.speed_mps;
    let rapier_delta_v = rapier_after.speed_mps - rapier_before.speed_mps;
    assert!(
        jolt_delta_v < 0.0 && rapier_delta_v < 0.0,
        "full brake must reduce forward speed: Jolt={jolt_delta_v} Rapier={rapier_delta_v}"
    );
    assert_rel_close(
        "1 s braking speed change",
        jolt_delta_v,
        rapier_delta_v,
        BRAKE_SPEED_DELTA_REL_TOL,
    );
    assert_rel_close(
        "1 s braking distance",
        forward_travel(jolt_before, jolt_after),
        forward_travel(rapier_before, rapier_after),
        BRAKE_DISTANCE_REL_TOL,
    );
}

#[test]
fn steady_turn_outputs_are_consistent_between_backends() {
    let spec = VehicleSpec::default();
    let pairs: Vec<(VehicleState, VehicleState)> = backends()
        .into_iter()
        .map(|mut backend| {
            let handle = settled_car(&mut *backend, &spec, 300);
            backend
                .set_controls(
                    handle,
                    Controls {
                        throttle: 1.0,
                        ..Controls::default()
                    },
                )
                .expect("straight-line throttle");
            run(&mut *backend, 1200);
            let before = backend.vehicle_state(handle).expect("before turn");
            backend
                .set_controls(
                    handle,
                    Controls {
                        throttle: 0.25,
                        steering: 0.5,
                        ..Controls::default()
                    },
                )
                .expect("steady left turn");
            run(&mut *backend, 900);
            let after = backend.vehicle_state(handle).expect("after turn");
            (before, after)
        })
        .collect();
    let (jolt_before, jolt_after) = &pairs[0];
    let (rapier_before, rapier_after) = &pairs[1];

    let jolt_yaw = yaw_deg(jolt_after) - yaw_deg(jolt_before);
    let rapier_yaw = yaw_deg(rapier_after) - yaw_deg(rapier_before);
    assert!(
        jolt_yaw > 0.0 && rapier_yaw > 0.0,
        "positive steering must turn left: Jolt={jolt_yaw}° Rapier={rapier_yaw}°"
    );
    assert_abs_close(
        "1.5 s steady-turn yaw change (deg)",
        jolt_yaw,
        rapier_yaw,
        TURN_YAW_ABS_TOL_DEG,
    );
    assert_rel_close(
        "steady-turn lateral displacement X",
        jolt_after.position.x - jolt_before.position.x,
        rapier_after.position.x - rapier_before.position.x,
        TURN_DISPLACEMENT_REL_TOL,
    );
    assert_rel_close(
        "steady-turn forward displacement Z",
        jolt_after.position.z - jolt_before.position.z,
        rapier_after.position.z - rapier_before.position.z,
        TURN_DISPLACEMENT_REL_TOL,
    );
    assert_rel_close(
        "steady-turn final speed",
        jolt_after.speed_mps,
        rapier_after.speed_mps,
        TURN_SPEED_REL_TOL,
    );
}

#[derive(Debug)]
struct WallHit {
    step: usize,
    position_z: f32,
    wall_id: TrackObjectId,
    severity: f32,
    impact_speed_mps: f32,
}

fn run_into_wall(backend: &mut dyn WorldBackend) -> (WallHit, f32) {
    let spec = VehicleSpec::default();
    let handle = backend
        .add_vehicle(spec, Pose::default())
        .expect("add vehicle for wall scenario");
    let vertices = [
        Vec3::new(-6.0, 0.0, -15.0),
        Vec3::new(6.0, 0.0, -15.0),
        Vec3::new(6.0, 2.0, -15.0),
        Vec3::new(-6.0, 2.0, -15.0),
    ];
    // 双面墙，保证两种三角网碰撞实现都从同一几何得到接触。
    let triangles = [[0, 1, 2], [0, 2, 3], [2, 1, 0], [3, 2, 0]];
    let expected_wall = backend
        .add_static_mesh(&vertices, &triangles, 0.7, 0.0)
        .expect("wall mesh");
    run(backend, 300);
    backend
        .set_controls(
            handle,
            Controls {
                throttle: 1.0,
                ..Controls::default()
            },
        )
        .expect("throttle toward wall");

    let mut hit = None;
    let mut min_z = f32::INFINITY;
    for step in 1..=2400 {
        backend.step_exact(DT).expect("wall approach step");
        let state = backend.vehicle_state(handle).expect("wall approach state");
        min_z = min_z.min(state.position.z);
        let impacts = backend.drain_impacts();
        if hit.is_none()
            && let Some(event) = impacts.iter().find(|event| {
                matches!(event.a, ContactEntity::TrackObject(id) if id == expected_wall)
                    || matches!(event.b, ContactEntity::TrackObject(id) if id == expected_wall)
            })
        {
            assert!(
                backend.drain_impacts().is_empty(),
                "drain_impacts must leave the buffer empty"
            );
            hit = Some(WallHit {
                step,
                position_z: state.position.z,
                wall_id: expected_wall,
                severity: event.severity,
                impact_speed_mps: event.impact_speed_mps,
            });
        }
    }
    let hit = hit.expect("vehicle must report a TrackObject impact with the wall");
    assert!(
        hit.position_z > -15.0 && min_z > -15.0,
        "vehicle penetrated the wall: hit_z={} min_z={min_z}",
        hit.position_z
    );
    assert!(
        hit.severity > 0.0 && hit.severity <= 1.0,
        "severity out of range: {}",
        hit.severity
    );
    assert!(
        hit.impact_speed_mps > 0.0,
        "impact speed must be positive: {}",
        hit.impact_speed_mps
    );
    (hit, min_z)
}

#[test]
fn wall_collision_semantics_and_outputs_are_consistent_between_backends() {
    let results: Vec<(WallHit, f32)> = backends()
        .into_iter()
        .map(|mut backend| run_into_wall(&mut *backend))
        .collect();
    let (jolt, jolt_min_z) = &results[0];
    let (rapier, rapier_min_z) = &results[1];

    assert_eq!(
        jolt.wall_id, rapier.wall_id,
        "both engines must identify the same static wall handle"
    );
    assert!(
        *jolt_min_z > -15.0 && *rapier_min_z > -15.0,
        "neither engine may tunnel: Jolt min_z={jolt_min_z} Rapier min_z={rapier_min_z}"
    );
    assert_rel_close(
        "wall first-impact time (s)",
        jolt.step as f32 * DT,
        rapier.step as f32 * DT,
        WALL_HIT_TIME_REL_TOL,
    );
    assert_abs_close(
        "wall first-impact reference position z",
        jolt.position_z,
        rapier.position_z,
        WALL_HIT_Z_ABS_TOL_M,
    );
    assert_rel_close(
        "wall impact speed (m/s)",
        jolt.impact_speed_mps,
        rapier.impact_speed_mps,
        WALL_IMPACT_SPEED_REL_TOL,
    );
    assert_abs_close(
        "wall impact severity",
        jolt.severity,
        rapier.severity,
        WALL_SEVERITY_ABS_TOL,
    );
}

#[test]
fn invalid_step_contract_agrees_between_backends() {
    let spec = VehicleSpec::default();
    let mut jolt = World::new(SurfaceMap::new()).expect("Jolt world");
    let mut rapier = RapierWorldBackend::new();
    let jolt_car = jolt
        .add_vehicle(spec.clone(), Pose::default())
        .expect("Jolt car");
    let rapier_car = rapier
        .add_vehicle(spec, Pose::default())
        .expect("Rapier car");

    for dt in [0.0, -DT, f32::NAN, f32::INFINITY, 1.0e-7, 2.0] {
        let jolt_error = {
            let backend: &mut dyn WorldBackend = &mut jolt;
            backend
                .step_exact(dt)
                .expect_err("Jolt must reject invalid dt")
        };
        let rapier_error = {
            let backend: &mut dyn WorldBackend = &mut rapier;
            backend
                .step_exact(dt)
                .expect_err("Rapier must reject invalid dt")
        };
        assert!(
            matches!(
                (jolt_error, rapier_error),
                (
                    WorldBackendError::InvalidInput(_),
                    WorldBackendError::InvalidInput(_)
                )
            ),
            "dt={dt}: engines disagree on the error class"
        );
        assert!(jolt.vehicle_state(jolt_car).is_some());
        assert!(rapier.vehicle_state(rapier_car).is_some());
    }

    assert!(jolt.step_exact(DT).is_ok());
    assert!(rapier.step_exact(DT).is_ok());
    assert!(jolt.vehicle_state(jolt_car).is_some());
    assert!(rapier.vehicle_state(rapier_car).is_some());

    // Jolt accepts the full [1e-6, 1] s range; Rapier must agree on the edges
    // that previously differed too.
    let mut jolt_edge = World::new(SurfaceMap::new()).expect("Jolt world");
    let mut rapier_edge = RapierWorldBackend::new();
    jolt_edge
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .expect("Jolt car");
    rapier_edge
        .add_vehicle(VehicleSpec::default(), Pose::default())
        .expect("Rapier car");
    assert!(jolt_edge.step_exact(1.0e-5).is_ok());
    assert!(rapier_edge.step_exact(1.0e-5).is_ok());
    assert!(jolt_edge.step_exact(0.1).is_ok());
    assert!(rapier_edge.step_exact(0.1).is_ok());
}
