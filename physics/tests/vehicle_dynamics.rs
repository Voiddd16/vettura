//! 共享车辆动力学核心的黑盒验收测试（t2 / t1 契约 §6）。
//!
//! 只经 `vettura_physics` 的公开 API 调用；期望值在测试内按 t1 冻结的公式与分支独立
//! 计算，不把核心实现复制进测试来自证。

// 测试为了直观，常从默认规格逐字段改写，并按轮号同时索引多组平行数组；这两条风格
// lint 只在测试代码中显式豁免（共享核心的生产代码不豁免任何 clippy lint）。
#![allow(clippy::field_reassign_with_default, clippy::needless_range_loop)]

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use vettura_physics::aerodynamics::{AeroInput, AeroOutput, AeroWheelInput, solve_aero};
use vettura_physics::spec::{Pose, VehicleSpec, WingSpec, series_spring_rate};
use vettura_physics::state::{VehicleState, WheelState};
use vettura_physics::{
    AIR_DENSITY_KG_M3, AeroEnvironment, AppliedForce, ChassisSnapshot, Controls, DynamicsError,
    DynamicsInput, DynamicsOutput, ErsMode, GRAVITY, VehicleDynamics, WheelDynamicsState,
    WheelGeometry, WheelRayHit, WheelRayQuery, gear_ratio, tire_curve, validate_vehicle_spec,
    wheel_rpm,
};

const DT: f32 = 1.0 / 600.0;

// ---------------------------------------------------------------------------
// 断言与通用辅助
// ---------------------------------------------------------------------------

fn assert_close(actual: f32, expected: f32, tolerance: f32, label: &str) {
    let difference = (actual - expected).abs();
    assert!(
        difference <= tolerance,
        "{label}: actual {actual}, expected {expected}, |diff| {difference} > {tolerance}"
    );
}

fn assert_vec_close(actual: Vec3, expected: Vec3, tolerance: f32, label: &str) {
    assert!(
        actual.is_finite(),
        "{label}: actual vector must be finite, got {actual:?}"
    );
    for axis in 0..3 {
        let a = actual[axis];
        let e = expected[axis];
        assert!(
            (a - e).abs() <= tolerance,
            "{label} axis {axis}: actual {a}, expected {e}, |diff| {} > {tolerance}",
            (a - e).abs()
        );
    }
}

fn wheel_all_finite(wheel: &WheelDynamicsState) -> bool {
    wheel.spin_rad_s.is_finite()
        && wheel.rotation_rad.is_finite()
        && wheel.steer_angle_rad.is_finite()
        && wheel.load_n.is_finite()
        && wheel.slip_ratio.is_finite()
        && wheel.slip_angle.is_finite()
        && wheel.suspension_length_m.is_finite()
}

fn aero_output_all_finite(output: &AeroOutput) -> bool {
    output.total_force_world_n.is_finite()
        && output.total_torque_about_com_world_nm.is_finite()
        && output.loads.iter().all(|load| {
            load.point_world_m.is_finite()
                && load.point_offset_from_com_m.is_finite()
                && load.force_world_n.is_finite()
                && load.torque_about_com_world_nm.is_finite()
        })
}

fn output_all_finite(output: &DynamicsOutput) -> bool {
    output
        .forces
        .iter()
        .all(|applied| applied.force_world_n.is_finite() && applied.point_world_m.is_finite())
        && aero_output_all_finite(&output.aero)
}

fn state_all_finite(state: &VehicleState) -> bool {
    state.position.is_finite()
        && state.orientation.is_finite()
        && state.linear_velocity.is_finite()
        && state.angular_velocity.is_finite()
        && state.speed_mps.is_finite()
        && state.engine_rpm.is_finite()
        && state.wheels.iter().all(|wheel| {
            wheel.rotation.is_finite()
                && wheel.steer_angle.is_finite()
                && wheel.angular_velocity.is_finite()
                && wheel.slip_ratio.is_finite()
                && wheel.slip_angle.is_finite()
                && wheel.load_n.is_finite()
        })
}

fn assert_core_finite(core: &VehicleDynamics, output: &DynamicsOutput, label: &str) {
    assert!(output_all_finite(output), "{label}: output must be finite");
    assert!(
        core.wheels().iter().all(wheel_all_finite),
        "{label}: wheel state must be finite: {:?}",
        core.wheels()
    );
    assert!(core.engine_rpm().is_finite(), "{label}: rpm must be finite");
    assert!(
        core.last_aero_force_world_n().is_finite(),
        "{label}: last aero force must be finite"
    );
}

/// 核心状态指纹：用于断言 `Err` 后状态逐位不变。
#[derive(Debug, Clone, PartialEq, Eq)]
struct CoreFingerprint {
    wheels_debug: String,
    wheels_bits: Vec<u32>,
    gear: i32,
    rpm_bits: u32,
    aero_bits: [u32; 3],
}

fn fingerprint(core: &VehicleDynamics) -> CoreFingerprint {
    let mut wheels_bits = Vec::with_capacity(32);
    for wheel in core.wheels() {
        wheels_bits.extend([
            wheel.spin_rad_s.to_bits(),
            wheel.rotation_rad.to_bits(),
            wheel.steer_angle_rad.to_bits(),
            u32::from(wheel.contact),
            wheel.load_n.to_bits(),
            wheel.slip_ratio.to_bits(),
            wheel.slip_angle.to_bits(),
            wheel.suspension_length_m.to_bits(),
        ]);
    }
    CoreFingerprint {
        wheels_debug: format!("{:?}", core.wheels()),
        wheels_bits,
        gear: core.gear(),
        rpm_bits: core.engine_rpm().to_bits(),
        aero_bits: core.last_aero_force_world_n().to_array().map(f32::to_bits),
    }
}

/// 只把气动关掉（阻力/下压力/侧力/翼全为零），保留其余默认车辆参数。
fn no_aero_spec() -> VehicleSpec {
    let mut spec = VehicleSpec::default();
    spec.drag_coefficient = 0.0;
    spec.aero.downforce_coeff = 0.0;
    spec.aero.side_force_coeff = 0.0;
    spec.aero.wings.clear();
    spec
}

/// 平地静止姿势：参考点在原点地面，质心在 `cg_height_m`，车体局部与物理帧对齐。
fn flat_chassis(spec: &VehicleSpec, forward_speed_mps: f32) -> ChassisSnapshot {
    ChassisSnapshot {
        com_world_m: Vec3::new(0.0, spec.cg_height_m, 0.0),
        orientation: Quat::IDENTITY,
        linear_velocity_world_mps: Vec3::new(0.0, 0.0, -forward_speed_mps),
        angular_velocity_world_radps: Vec3::ZERO,
    }
}

/// 用核心给出的查询与解析平面 `y = 0` 求交，模拟后端对平地做了射线查询。
fn plane_hits(core: &VehicleDynamics, chassis: &ChassisSnapshot) -> [Option<WheelRayHit>; 4] {
    let queries: [WheelRayQuery; 4] = core.wheel_ray_queries(chassis).expect("wheel ray queries");
    std::array::from_fn(|index| {
        let query = queries[index];
        if query.direction_world.y >= -1.0e-6 {
            return None;
        }
        let toi = -query.origin_world_m.y / query.direction_world.y;
        (toi >= 0.0 && toi <= query.max_toi_m).then_some(WheelRayHit {
            toi_m: toi,
            normal_world: Vec3::Y,
        })
    })
}

fn default_input(chassis: ChassisSnapshot, controls: Controls) -> DynamicsInput {
    DynamicsInput {
        chassis,
        controls,
        dt_s: DT,
        aero: AeroEnvironment::default(),
    }
}

fn step_on_flat(
    core: &mut VehicleDynamics,
    chassis: &ChassisSnapshot,
    controls: Controls,
) -> DynamicsOutput {
    let hits = plane_hits(core, chassis);
    core.solve(&default_input(*chassis, controls), &hits)
        .expect("vehicle dynamics solve must succeed")
}

// ---------------------------------------------------------------------------
// 几何与静态悬架
// ---------------------------------------------------------------------------

fn expected_geometry(spec: &VehicleSpec, index: usize) -> WheelGeometry {
    let tyre_vertical_rate = spec
        .tyres
        .vertical_rate_n_per_m(spec.tyres.pressure_at(spec.brakes.ambient_c))
        .max(0.0);
    let wheel = &spec.wheels[index];
    let radius_m = wheel.radius_m.clamp(0.05, 2.0);
    let travel = wheel.suspension.travel_m.clamp(0.02, 0.35);
    let spring_rate = series_spring_rate(
        wheel.suspension.spring_rate_n_per_m.max(1_000.0),
        tyre_vertical_rate,
    );
    let static_compression = (spec.mass_kg * 9.81 * 0.25 / spring_rate).clamp(0.002, 0.15);
    let bump_room = wheel
        .suspension
        .bump_stop_travel_m
        .max(travel * 0.5)
        .clamp(0.01, 0.20);
    let rest_length_m = bump_room + 0.005;
    WheelGeometry {
        radius_m,
        rest_length_m,
        max_length_m: rest_length_m + static_compression,
        mount_local_m: Vec3::new(
            wheel.position.x,
            radius_m + rest_length_m - spec.cg_height_m,
            wheel.position.z,
        ),
    }
}

#[test]
fn geometry_matches_frozen_formula_and_clamps() {
    let default_spec = VehicleSpec::default();
    let default_core = VehicleDynamics::new(default_spec.clone()).expect("default spec compiles");
    for index in 0..4 {
        assert_eq!(
            default_core.geometry()[index],
            expected_geometry(&default_spec, index),
            "default geometry wheel {index}"
        );
    }
    assert_eq!(default_core.spec().name, default_spec.name);
    assert_eq!(
        default_core.spec().mass_kg.to_bits(),
        default_spec.mass_kg.to_bits()
    );

    let mut custom = VehicleSpec::default();
    custom.mass_kg = 1_450.0;
    custom.cg_height_m = 0.42;
    custom.tyres.spring_rate_n_per_m = 210_000.0;
    custom.tyres.pressure_spring_gain_n_per_m = 9_000.0;
    custom.wheels[0].radius_m = 0.01;
    custom.wheels[0].suspension.travel_m = 0.001;
    custom.wheels[0].suspension.bump_stop_travel_m = 0.0;
    custom.wheels[0].suspension.spring_rate_n_per_m = 50.0;
    custom.wheels[1].radius_m = 5.0;
    custom.wheels[1].suspension.travel_m = 5.0;
    custom.wheels[1].suspension.bump_stop_travel_m = 5.0;
    custom.wheels[2].suspension.bump_stop_travel_m = -1.0;
    custom.wheels[3].suspension.bump_stop_travel_m = 0.09;
    let custom_core = VehicleDynamics::new(custom.clone()).expect("custom spec compiles");
    for index in 0..4 {
        assert_eq!(
            custom_core.geometry()[index],
            expected_geometry(&custom, index),
            "custom geometry wheel {index}"
        );
    }
    let geometry = custom_core.geometry();

    // 半径夹到 [0.05, 2.0]。
    assert_eq!(geometry[0].radius_m, 0.05);
    assert_eq!(geometry[1].radius_m, 2.0);
    // 行程夹到 [0.02, 0.35] 后 bump_room 取 max(bump_stop, travel/2) 再夹到 [0.01, 0.20]。
    assert_eq!(geometry[0].rest_length_m, 0.01 + 0.005);
    assert_eq!(geometry[1].rest_length_m, 0.20 + 0.005);
    assert_eq!(geometry[2].rest_length_m, 0.04 + 0.005);
    assert_eq!(geometry[3].rest_length_m, 0.09 + 0.005);
    // 弹簧率下限 max(1_000) 与静载压缩上下夹：
    // wheel 0 用约 1_000 N/m 系列率，压缩触顶 0.15 m。
    assert_close(
        geometry[0].max_length_m - geometry[0].rest_length_m,
        0.15,
        1.0e-7,
        "soft spring saturates static compression at 0.15 m",
    );
    // wheel 3 用 80_000 与胎体串联，压缩落在中间区间。
    let expected_compression =
        expected_geometry(&custom, 3).max_length_m - expected_geometry(&custom, 3).rest_length_m;
    assert!(expected_compression > 0.002 && expected_compression < 0.15);
    assert_eq!(
        geometry[3].max_length_m - geometry[3].rest_length_m,
        expected_compression
    );
    // 安装点高度 = radius + rest - cg，x/z 直接取轮位。
    assert_eq!(
        geometry[0].mount_local_m,
        Vec3::new(
            custom.wheels[0].position.x,
            0.05 + geometry[0].rest_length_m - custom.cg_height_m,
            custom.wheels[0].position.z
        )
    );
}

#[test]
fn flat_ground_first_step_gives_static_wheel_loads() {
    let mut spec = VehicleSpec::default();
    for wheel in &mut spec.wheels {
        wheel.suspension.damper_bump_ns_per_m = 0.0;
        wheel.suspension.damper_rebound_ns_per_m = 0.0;
    }
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    assert_eq!(core.wheels(), &[WheelDynamicsState::default(); 4]);
    assert_eq!(core.gear(), 1);
    assert_eq!(core.engine_rpm(), spec.engine.idle_rpm);
    assert_eq!(core.last_aero_force_world_n(), Vec3::ZERO);

    let chassis = flat_chassis(&spec, 0.0);
    let hits = plane_hits(&core, &chassis);
    assert!(
        hits.iter().all(Option::is_some),
        "a car resting on flat ground must hit all four wheels"
    );
    let output = core
        .solve(&default_input(chassis, Controls::default()), &hits)
        .expect("solve");
    assert_core_finite(&core, &output, "static load");

    // 四轮各自重量 = 原始弹簧率 * 静载压缩（series 率给出压缩，力用 spec 原始弹簧率）。
    let mut total_load = 0.0_f32;
    for index in 0..4 {
        let geometry = core.geometry()[index];
        let compression = geometry.max_length_m - geometry.rest_length_m;
        let expected_load = spec.wheels[index].suspension.spring_rate_n_per_m * compression;
        let wheel = &core.wheels()[index];
        assert!(wheel.contact, "wheel {index} must be in contact");
        assert_close(
            wheel.suspension_length_m,
            geometry.rest_length_m,
            1.0e-6,
            "static suspension length",
        );
        assert_close(wheel.load_n, expected_load, 1.0e-3, "static load");
        assert_eq!(wheel.slip_ratio, 0.0);
        assert_eq!(wheel.slip_angle, 0.0);
        total_load += wheel.load_n;

        let normal = output.forces[2 * index];
        let tyre = output.forces[2 * index + 1];
        assert_eq!(normal.force_world_n.x.to_bits(), 0.0_f32.to_bits());
        assert_close(
            normal.force_world_n.y,
            expected_load,
            1.0e-3,
            "normal force",
        );
        assert_eq!(normal.force_world_n.z.to_bits(), 0.0_f32.to_bits());
        assert_close(
            normal.point_world_m.x,
            spec.wheels[index].position.x,
            1.0e-5,
            "contact x",
        );
        assert_close(normal.point_world_m.y, 0.0, 1.0e-5, "contact y");
        assert_close(
            normal.point_world_m.z,
            spec.wheels[index].position.z,
            1.0e-5,
            "contact z",
        );
        assert_eq!(tyre.force_world_n, Vec3::ZERO);
        assert_eq!(tyre.point_world_m, normal.point_world_m);
    }
    // 总载荷 ≈ m*g（静载压缩用冻结字面量 9.81 得出）。
    assert_close(total_load, spec.mass_kg * 9.81, 0.05, "total static load");
    assert_eq!(
        output.forces.len(),
        8,
        "no rolling resistance and no aero at rest"
    );
    assert!(output.aero.loads.is_empty());
}

#[test]
fn no_hits_leave_wheels_airborne_with_rest_length() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 0.0);
    let controls = Controls {
        throttle: 1.0,
        steering: 0.5,
        ..Controls::default()
    };
    let output = core
        .solve(&default_input(chassis, controls), &[None; 4])
        .expect("airborne solve");
    assert_core_finite(&core, &output, "airborne");
    assert!(
        output.forces.is_empty(),
        "no contact, no speed, no aero => no forces"
    );
    assert!(output.aero.loads.is_empty());
    let steer_rad = 0.5 * spec.max_steer_angle_deg.to_radians();
    for index in 0..4 {
        let wheel = &core.wheels()[index];
        assert!(!wheel.contact);
        assert_eq!(wheel.load_n, 0.0);
        assert_eq!(
            wheel.suspension_length_m,
            core.geometry()[index].rest_length_m
        );
        assert_eq!(wheel.slip_ratio, 0.0);
        assert_eq!(wheel.slip_angle, 0.0);
        let expected_steer = if spec.wheels[index].steerable {
            steer_rad
        } else {
            0.0
        };
        assert_close(
            wheel.steer_angle_rad,
            expected_steer,
            1.0e-7,
            "airborne steer",
        );
    }
    // 离地时传动仍按驱动力矩给驱动轮加速，非驱动轮不动。
    assert!(core.wheels()[2].spin_rad_s > 0.0);
    assert!(core.wheels()[3].spin_rad_s > 0.0);
    assert_eq!(core.wheels()[0].spin_rad_s, 0.0);
    assert_eq!(core.wheels()[1].spin_rad_s, 0.0);
    assert!(core.wheels()[2].rotation_rad > 0.0);
}

#[test]
fn normal_acceptance_gate_and_suspension_length_clamps() {
    let mut spec = VehicleSpec::default();
    for wheel in &mut spec.wheels {
        wheel.suspension.damper_bump_ns_per_m = 0.0;
        wheel.suspension.damper_rebound_ns_per_m = 0.0;
    }
    let run = |hit: WheelRayHit| -> (VehicleDynamics, DynamicsOutput) {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let chassis = flat_chassis(&spec, 0.0);
        let output = core
            .solve(
                &default_input(chassis, Controls::default()),
                &[Some(hit); 4],
            )
            .expect("hit is valid finite input");
        (core, output)
    };

    // 反法线与低于 0.25 门限的斜法线都不接触。
    for normal in [
        Vec3::new(0.0, -1.0, 0.0),
        Vec3::new(0.0, 0.2, 0.979_795_9),
        Vec3::new(0.0, 0.24, (1.0_f32 - 0.24 * 0.24).sqrt()),
    ] {
        let (core, output) = run(WheelRayHit {
            toi_m: 0.3,
            normal_world: normal,
        });
        assert_core_finite(&core, &output, "rejected normal");
        for index in 0..4 {
            let wheel = &core.wheels()[index];
            assert!(!wheel.contact, "normal {normal:?} must be rejected");
            assert_eq!(wheel.load_n, 0.0);
            assert_eq!(
                wheel.suspension_length_m,
                core.geometry()[index].rest_length_m
            );
        }
        assert!(output.forces.is_empty());
    }

    // 未归一化的合法法线被核心归一化后接受，法向力沿归一化法线。
    let geometry = expected_geometry(&spec, 0);
    let tilted = Vec3::new(0.0, 3.0, 0.0);
    let (core, output) = run(WheelRayHit {
        toi_m: geometry.radius_m + geometry.rest_length_m,
        normal_world: tilted,
    });
    for index in 0..4 {
        let wheel = &core.wheels()[index];
        assert!(wheel.contact);
        let compression = geometry.max_length_m - geometry.rest_length_m;
        let expected_load = spec.wheels[index].suspension.spring_rate_n_per_m * compression;
        assert_close(wheel.load_n, expected_load, 1.0e-3, "tilted normal load");
        assert_close(
            wheel.suspension_length_m,
            geometry.rest_length_m,
            1.0e-6,
            "tilted normal suspension length",
        );
        assert_close(
            output.forces[2 * index].force_world_n.y,
            expected_load,
            1.0e-3,
            "normal y",
        );
        assert_eq!(output.forces[2 * index].force_world_n.x, 0.0);
        assert_eq!(output.forces[2 * index].force_world_n.z, 0.0);
    }

    // 短 toi：悬架长度夹到下限 0.005 m，压缩触顶。
    let short_toi = 0.05;
    let (core, output) = run(WheelRayHit {
        toi_m: short_toi,
        normal_world: Vec3::Y,
    });
    for index in 0..4 {
        let wheel = &core.wheels()[index];
        assert!(wheel.contact);
        assert_eq!(wheel.suspension_length_m, 0.005);
        let compression = geometry.max_length_m - 0.005;
        let expected_load = spec.wheels[index].suspension.spring_rate_n_per_m * compression;
        assert_close(wheel.load_n, expected_load, 1.0e-2, "short toi load");
    }
    assert_vec_close(
        output.forces[0].point_world_m,
        Vec3::new(
            spec.wheels[0].position.x,
            spec.cg_height_m + geometry.mount_local_m.y - short_toi,
            spec.wheels[0].position.z,
        ),
        1.0e-5,
        "short toi contact point",
    );

    // 过长 toi：悬架长度夹到 max_length，压缩为 0，接触但法向/轮胎力为零。
    let long_toi = geometry.radius_m + geometry.max_length_m + 0.5;
    let (core, output) = run(WheelRayHit {
        toi_m: long_toi,
        normal_world: Vec3::Y,
    });
    for index in 0..4 {
        let wheel = &core.wheels()[index];
        assert!(wheel.contact);
        assert_eq!(wheel.suspension_length_m, geometry.max_length_m);
        assert_eq!(wheel.load_n, 0.0);
        assert_eq!(output.forces[2 * index].force_world_n, Vec3::ZERO);
        assert_eq!(output.forces[2 * index + 1].force_world_n, Vec3::ZERO);
    }
}

#[test]
fn damper_selects_bump_and_rebound_with_zero_load_floor() {
    let spec = VehicleSpec::default();
    let bump_rate = spec.wheels[0].suspension.damper_bump_ns_per_m;
    let rebound_rate = spec.wheels[0].suspension.damper_rebound_ns_per_m;
    assert!(bump_rate > 0.0 && rebound_rate > 0.0 && bump_rate != rebound_rate);

    let run = |vertical_velocity_mps: f32| -> f32 {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let geometry = core.geometry()[0];
        let compression = 0.01_f32;
        let toi = geometry.radius_m + geometry.max_length_m - compression;
        let mut chassis = flat_chassis(&spec, 0.0);
        chassis.linear_velocity_world_mps = Vec3::new(0.0, vertical_velocity_mps, 0.0);
        let output = core
            .solve(
                &default_input(chassis, Controls::default()),
                &[Some(WheelRayHit {
                    toi_m: toi,
                    normal_world: Vec3::Y,
                }); 4],
            )
            .expect("solve");
        assert_core_finite(&core, &output, "damper");
        core.wheels()[0].load_n
    };

    let spring_force = spec.wheels[0].suspension.spring_rate_n_per_m * 0.01;
    // 零垂向速度：只有弹簧。
    assert_close(run(0.0), spring_force, 0.02, "zero velocity");
    // 向下运动（compression_rate = -v·down > 0）用 bump 阻尼。
    assert_close(
        run(-0.0001),
        spring_force + bump_rate * 0.0001,
        0.02,
        "bump damper",
    );
    // 向上运动（compression_rate < 0）用 rebound 阻尼；两种阻尼率不同可区分。
    assert_close(
        run(0.0001),
        spring_force - rebound_rate * 0.0001,
        0.02,
        "rebound damper",
    );
    // 大幅回弹时力被下限 0 截断，不能拉车向下。
    assert_eq!(run(1.0), 0.0, "rebound force is floored at zero");
    // 大幅压缩时弹簧加 bump 阻尼全部保留。
    assert_close(
        run(-1.0),
        spring_force + bump_rate,
        0.1,
        "bump force is not clipped",
    );
}

// ---------------------------------------------------------------------------
// 射线查询
// ---------------------------------------------------------------------------

#[test]
fn wheel_ray_queries_follow_rotated_pose_without_mutating_state() {
    let spec = VehicleSpec::default();
    let core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let rotation = Quat::from_axis_angle(Vec3::new(0.3, 1.0, -0.2).normalize(), 0.8);
    let scaled = Quat::from_xyzw(
        rotation.x * 2.5,
        rotation.y * 2.5,
        rotation.z * 2.5,
        rotation.w * 2.5,
    );
    let chassis = ChassisSnapshot {
        com_world_m: Vec3::new(4.0, -2.0, 9.0),
        orientation: scaled,
        linear_velocity_world_mps: Vec3::new(1.0, 2.0, -3.0),
        angular_velocity_world_radps: Vec3::new(0.1, -0.2, 0.3),
    };
    let before = fingerprint(&core);
    let queries = core.wheel_ray_queries(&chassis).expect("valid snapshot");
    assert_eq!(
        fingerprint(&core),
        before,
        "queries must not mutate the core"
    );

    let normalized = scaled.normalize();
    let expected_up = normalized * Vec3::Y;
    let expected_down = -expected_up;
    for index in 0..4 {
        let geometry = core.geometry()[index];
        let expected_origin = chassis.com_world_m + normalized * geometry.mount_local_m;
        assert_vec_close(
            queries[index].origin_world_m,
            expected_origin,
            1.0e-4,
            "query origin",
        );
        assert_vec_close(
            queries[index].direction_world,
            expected_down,
            1.0e-6,
            "query direction",
        );
        assert_close(
            queries[index].direction_world.length(),
            1.0,
            1.0e-6,
            "query direction is unit",
        );
        assert_close(
            queries[index].max_toi_m,
            geometry.max_length_m + geometry.radius_m,
            1.0e-6,
            "query max_toi",
        );
    }
}

// ---------------------------------------------------------------------------
// 冷胎窗口与轮胎曲线 / 摩擦圆
// ---------------------------------------------------------------------------

fn throttle_steps_on_flat(
    spec: &VehicleSpec,
    speed_mps: f32,
    steps: usize,
) -> (VehicleDynamics, DynamicsOutput) {
    assert!(steps >= 1, "the helper returns the last step's output");
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(spec, speed_mps);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let controls = Controls {
        throttle: 1.0,
        ..Controls::default()
    };
    let mut last: Option<DynamicsOutput> = None;
    for _ in 0..steps {
        last = Some(step_on_flat(&mut core, &chassis, controls));
    }
    (core, last.expect("at least one step ran"))
}

#[test]
fn cold_tyre_window_scales_grip_and_matches_derived_mu() {
    let mut cold_spec = no_aero_spec();
    cold_spec.tyres.spring_rate_n_per_m = 0.0;
    let ambient = cold_spec.brakes.ambient_c;
    let cold_grip =
        cold_spec
            .tyres
            .grip_multiplier(ambient, cold_spec.tyres.pressure_at(ambient), 0.0);
    assert!(
        cold_grip < 1.0,
        "default ambient must sit below the optimum"
    );
    let cold_mu = (cold_spec.tyres.peak_friction * cold_grip).clamp(0.0, 10.0);

    let mut warm_spec = cold_spec.clone();
    warm_spec.brakes.ambient_c = warm_spec.tyres.thermal.optimal_c;
    let warm_ambient = warm_spec.brakes.ambient_c;
    let warm_grip = warm_spec.tyres.grip_multiplier(
        warm_ambient,
        warm_spec.tyres.pressure_at(warm_ambient),
        0.0,
    );
    let warm_mu = (warm_spec.tyres.peak_friction * warm_grip).clamp(0.0, 10.0);
    assert!(warm_mu > cold_mu, "optimal ambient must restore grip");

    let kappa_peak = cold_spec.tyres.longitudinal_peak_slip;
    let falloff = cold_spec.tyres.falloff_level.clamp(0.0, 1.0);
    let derive_mu = |core: &VehicleDynamics, output: &DynamicsOutput, index: usize| -> f32 {
        let wheel = &core.wheels()[index];
        assert!(wheel.contact, "wheel {index} must be grounded");
        assert!(
            wheel.slip_ratio > 0.0,
            "driven wheel must spin faster than the road"
        );
        assert_close(wheel.slip_angle, 0.0, 1.0e-6, "straight-running slip angle");
        let tyre_force = output.forces[2 * index + 1].force_world_n;
        let fx = tyre_force.dot(Vec3::NEG_Z);
        assert!(fx > 0.0, "positive slip ratio must drive the car forward");
        assert_close(
            tyre_force.x,
            0.0,
            1.0e-4,
            "no lateral force at zero slip angle",
        );
        let curve = tire_curve(wheel.slip_ratio, kappa_peak, falloff);
        assert!(curve > 0.0);
        fx / (wheel.load_n * curve)
    };

    let (cold_core, cold_output) = throttle_steps_on_flat(&cold_spec, 10.0, 2);
    for index in [2usize, 3] {
        let derived = derive_mu(&cold_core, &cold_output, index);
        assert_close(derived, cold_mu, 1.0e-4, "cold derived mu");
    }

    let (warm_core, warm_output) = throttle_steps_on_flat(&warm_spec, 10.0, 2);
    for index in [2usize, 3] {
        let derived = derive_mu(&warm_core, &warm_output, index);
        assert_close(derived, warm_mu, 1.0e-4, "warm derived mu");
        assert!(derived > cold_mu);
    }
    // 胎压/温度窗口不能改变静态悬架几何与静载（默认胎体弹簧率为 0）。
    assert_eq!(cold_core.geometry(), warm_core.geometry());

    // 同 slip、同载荷下冷/暖力按 mu 系数严格缩放。第一步积分前是纯滚动（滑移近零），
    // 只减去制动步长；第二步才在负滑移率上产生向后的轮胎力。冷/暖第一步的轮速逐位
    // 相同，因此第二步的滑移率与载荷也相同，力只按 mu 系数缩放。
    let run_light_brake = |spec: &VehicleSpec| -> (VehicleDynamics, DynamicsOutput) {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let chassis = flat_chassis(spec, 10.0);
        core.sync_wheel_spin_to_rolling(&chassis)
            .expect("rolling sync");
        let controls = Controls {
            brake: 0.2,
            ..Controls::default()
        };
        let _ = step_on_flat(&mut core, &chassis, controls);
        let output = step_on_flat(&mut core, &chassis, controls);
        (core, output)
    };
    let (cold_brake_core, cold_brake_output) = run_light_brake(&cold_spec);
    let (warm_brake_core, warm_brake_output) = run_light_brake(&warm_spec);
    assert_eq!(cold_brake_core.geometry(), warm_brake_core.geometry());
    for index in 0..4 {
        let cold_wheel = &cold_brake_core.wheels()[index];
        let warm_wheel = &warm_brake_core.wheels()[index];
        assert_eq!(
            cold_wheel.load_n.to_bits(),
            warm_wheel.load_n.to_bits(),
            "same static load"
        );
        assert_close(
            cold_wheel.slip_ratio,
            warm_wheel.slip_ratio,
            1.0e-6,
            "same slip",
        );
        assert!(
            cold_wheel.slip_ratio < 0.0,
            "light braking must produce negative slip"
        );
        let fx_cold = cold_brake_output.forces[2 * index + 1]
            .force_world_n
            .dot(Vec3::NEG_Z);
        let fx_warm = warm_brake_output.forces[2 * index + 1]
            .force_world_n
            .dot(Vec3::NEG_Z);
        assert!(
            fx_cold < 0.0 && fx_warm < 0.0,
            "braking force must point backwards"
        );
        assert_close(
            fx_warm,
            fx_cold * (warm_mu / cold_mu),
            0.02,
            "warm brake force scales by mu ratio",
        );
        let curve = tire_curve(cold_wheel.slip_ratio, kappa_peak, falloff);
        assert_close(
            fx_cold,
            cold_mu * cold_wheel.load_n * -curve,
            0.05,
            "cold brake force equals derived mu formula",
        );
    }
}

#[test]
fn tire_curve_is_piecewise_and_sanitizes_non_finite() {
    let peak = 0.1_f32;
    let falloff = 0.8_f32;
    // 线性上升段与峰值。
    assert_eq!(tire_curve(0.0, peak, falloff), 0.0);
    assert_close(tire_curve(0.05, peak, falloff), 0.5, 1.0e-6, "half peak");
    assert_close(tire_curve(0.02, peak, falloff), 0.2, 1.0e-6, "rising");
    assert_close(tire_curve(peak, peak, falloff), 1.0, 1.0e-6, "peak");
    assert_close(
        tire_curve(-peak, peak, falloff),
        1.0,
        1.0e-6,
        "negative uses abs",
    );
    // 下降段：peak→3peak 线性降到 falloff。
    assert_close(
        tire_curve(2.0 * peak, peak, falloff),
        0.9,
        1.0e-5,
        "two peak",
    );
    assert_close(
        tire_curve(1.5 * peak, peak, falloff),
        0.95,
        1.0e-5,
        "one and half peak",
    );
    // 3peak 之后恒为 clamp 后的 falloff。
    assert_close(
        tire_curve(3.0 * peak, peak, falloff),
        0.8,
        1.0e-6,
        "three peak",
    );
    assert_close(
        tire_curve(4.0 * peak, peak, falloff),
        0.8,
        1.0e-6,
        "beyond three peak",
    );
    assert_close(
        tire_curve(-50.0 * peak, peak, falloff),
        0.8,
        1.0e-6,
        "negative beyond",
    );
    // falloff 越界先夹到 [0, 1]。
    assert_close(
        tire_curve(3.0 * peak, peak, 2.0),
        1.0,
        1.0e-6,
        "falloff high clamp",
    );
    assert_close(
        tire_curve(2.0 * peak, peak, 2.0),
        1.0,
        1.0e-6,
        "falloff high clamp in ramp",
    );
    assert_close(
        tire_curve(3.0 * peak, peak, -1.0),
        0.0,
        1.0e-6,
        "falloff low clamp",
    );
    assert_close(
        tire_curve(2.0 * peak, peak, -1.0),
        0.5,
        1.0e-6,
        "falloff low clamp in ramp",
    );
    // 非有限 falloff 视为 0。
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(tire_curve(3.0 * peak, peak, bad), 0.0);
        assert_close(
            tire_curve(2.0 * peak, peak, bad),
            0.5,
            1.0e-6,
            "non-finite falloff ramp",
        );
    }
    // 非有限 slip 与非法 peak 一律为 0。
    for bad_slip in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(tire_curve(bad_slip, peak, falloff), 0.0);
    }
    for bad_peak in [0.0, -0.1, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert_eq!(tire_curve(0.05, bad_peak, falloff), 0.0);
    }
    // 极小 peak 下 3*peak 仍有效，曲线不产生 NaN。
    assert!(tire_curve(0.05, 1.0e-30, falloff).is_finite());
    assert_close(
        tire_curve(0.05, 1.0e-30, falloff),
        0.8,
        1.0e-6,
        "tiny peak falls to falloff",
    );
}

#[test]
fn friction_circle_with_steering_lateral_scale_and_handbrake() {
    let spec = no_aero_spec();
    let ambient = spec.brakes.ambient_c;
    let cold_grip = spec
        .tyres
        .grip_multiplier(ambient, spec.tyres.pressure_at(ambient), 0.0);
    let mu = (spec.tyres.peak_friction * cold_grip).clamp(0.0, 10.0);
    let mu_lateral = mu * 0.95;
    let kappa_peak = spec.tyres.longitudinal_peak_slip;
    let alpha_peak = spec.tyres.lateral_peak_slip_deg.to_radians();
    let falloff = spec.tyres.falloff_level.clamp(0.0, 1.0);
    let max_steer_rad = spec.max_steer_angle_deg.to_radians();

    let make_chassis = || -> ChassisSnapshot {
        let mut chassis = flat_chassis(&spec, 20.0);
        chassis.linear_velocity_world_mps = Vec3::new(3.0, 0.0, -20.0);
        chassis
    };
    let chassis = make_chassis();
    let controls_for = |handbrake: bool| Controls {
        throttle: 0.5,
        steering: 0.5,
        handbrake,
        ..Controls::default()
    };

    // 返回 (输出, 每轮是否触发摩擦圆缩放, 每轮期望的 (fx, fy), 核心)。
    let run = |handbrake: bool| -> (DynamicsOutput, [bool; 4], [(f32, f32); 4], VehicleDynamics) {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        core.sync_wheel_spin_to_rolling(&chassis)
            .expect("rolling sync");
        let output = step_on_flat(&mut core, &chassis, controls_for(handbrake));
        assert_core_finite(&core, &output, "friction circle");
        assert_eq!(
            output.forces.len(),
            9,
            "4 contact wheels + rolling resistance"
        );
        let mut saturated = [false; 4];
        let mut expected = [(0.0_f32, 0.0_f32); 4];
        let up = Vec3::Y;
        let front = Vec3::NEG_Z;
        let right = Vec3::X;
        for index in 0..4 {
            let wheel = core.wheels()[index];
            assert!(wheel.contact, "wheel {index} must be grounded");
            assert!(wheel.load_n > 0.0);
            let expected_steer = if spec.wheels[index].steerable {
                0.5 * max_steer_rad
            } else {
                0.0
            };
            assert_close(wheel.steer_angle_rad, expected_steer, 1.0e-6, "steer angle");

            let steer_rotation = Quat::from_axis_angle(up, wheel.steer_angle_rad);
            let heading = steer_rotation * front;
            let lateral_axis = steer_rotation * right;
            // 每轮恒定两条：悬架法向力后紧跟轮胎力（之后才是滚阻）。
            let normal_force = output.forces[2 * index];
            let tyre_force = output.forces[2 * index + 1];
            assert_vec_close(
                normal_force.force_world_n,
                Vec3::Y * wheel.load_n,
                1.0e-3,
                "normal force",
            );
            assert_vec_close(
                normal_force.point_world_m,
                tyre_force.point_world_m,
                1.0e-6,
                "shared point",
            );
            let fx_actual = tyre_force.force_world_n.dot(heading);
            let fy_actual = tyre_force.force_world_n.dot(lateral_axis);

            let fx_raw = mu
                * wheel.load_n
                * wheel.slip_ratio.signum()
                * tire_curve(wheel.slip_ratio, kappa_peak, falloff);
            let mut fy_raw = -mu_lateral
                * wheel.load_n
                * wheel.slip_angle.signum()
                * tire_curve(wheel.slip_angle, alpha_peak, falloff);
            if index >= 2 && handbrake {
                fy_raw *= 0.5;
            }
            let raw_magnitude = fx_raw.hypot(fy_raw);
            let limit = mu * wheel.load_n;
            let mut expected_fx = fx_raw;
            let mut expected_fy = fy_raw;
            if raw_magnitude > limit && raw_magnitude > 0.0 {
                saturated[index] = true;
                let scale = limit / raw_magnitude;
                expected_fx *= scale;
                expected_fy *= scale;
            }
            expected[index] = (expected_fx, expected_fy);
            assert_close(fx_actual, expected_fx, 0.05, "fx projection");
            assert_close(fy_actual, expected_fy, 0.05, "fy projection");
            let actual_magnitude = fx_actual.hypot(fy_actual);
            assert!(
                actual_magnitude <= limit + 0.05,
                "wheel {index}: combined force {actual_magnitude} exceeds friction circle {limit}"
            );
            if saturated[index] {
                assert_close(actual_magnitude, limit, 0.05, "saturation rides the circle");
            }
            // 符号：纵向力顺着滑移，侧向力抵抗滑移角。
            if wheel.slip_ratio > 0.0 {
                assert!(fx_actual > 0.0, "positive slip ratio drives forward");
            }
            if wheel.slip_angle > 0.0 {
                assert!(fy_actual < 0.0, "positive slip angle is opposed laterally");
            }
        }
        (output, saturated, expected, core)
    };

    let (output_no, saturated_no, expected_no, core_no) = run(false);
    // 前轴在转向 + 油门 + 侧向速度下进入摩擦圆饱和，后轴未饱和。
    assert!(
        saturated_no[0] && saturated_no[1],
        "front axle must saturate: {saturated_no:?}"
    );
    assert!(
        !saturated_no[2] && !saturated_no[3],
        "rear must stay inside the circle: {saturated_no:?}"
    );
    // 未饱和的后轮直接体现 0.95 侧向缩放：若用 mu 而非 mu*0.95，差异是上百牛。
    let rear_index = 2;
    let (rear_fx_no, rear_fy_no) = expected_no[rear_index];
    let rear_tyre_no = output_no.forces[2 * rear_index + 1].force_world_n;
    assert_eq!(core_no.wheels()[rear_index].steer_angle_rad, 0.0);
    assert_close(rear_tyre_no.dot(Vec3::NEG_Z), rear_fx_no, 0.05, "rear fx");
    assert_close(
        rear_tyre_no.dot(Vec3::X),
        rear_fy_no,
        0.05,
        "rear fy with 0.95",
    );
    assert!(rear_fy_no < 0.0);
    let fy_unscaled = rear_fy_no * (mu / mu_lateral);
    assert!(
        (fy_unscaled - rear_fy_no).abs() > 10.0,
        "lateral 0.95 margin must be observable on an unsaturated rear wheel"
    );

    let (output_hb, saturated_hb, expected_hb, core_hb) = run(true);
    // 手刹不改变前轴（作用点、载荷、滑移都一样）。
    for force_index in 0..4 {
        assert_eq!(
            output_no.forces[force_index], output_hb.forces[force_index],
            "handbrake must not change front wheel force {force_index}"
        );
    }
    assert_eq!(core_no.wheels()[0], core_hb.wheels()[0]);
    assert_eq!(core_no.wheels()[1], core_hb.wheels()[1]);
    // 后轴：手刹把侧向原始力乘 0.5；本例后轴两侧均未饱和，故 fy 正好减半、fx 不变。
    for index in [2usize, 3] {
        assert!(!saturated_no[index] && !saturated_hb[index]);
        assert_close(
            expected_hb[index].0,
            expected_no[index].0,
            1.0e-6,
            "rear fx unchanged",
        );
        assert_close(
            expected_hb[index].1,
            expected_no[index].1 * 0.5,
            1.0e-6,
            "rear fy raw is halved by handbrake",
        );
    }
    let rear_tyre_hb = output_hb.forces[2 * 2 + 1].force_world_n;
    assert_close(
        rear_tyre_hb.dot(Vec3::NEG_Z),
        rear_fx_no,
        0.05,
        "handbrake rear fx",
    );
    // steering=0 时 lateral_axis = +X，fy 为负，dot(+X) 即 fy。
    assert_close(
        rear_tyre_hb.dot(Vec3::X),
        rear_fy_no * 0.5,
        0.05,
        "handbrake rear fy halves",
    );
    assert_eq!(
        output_hb.forces[2 * 2].force_world_n,
        output_no.forces[2 * 2].force_world_n,
        "handbrake sets only the rear tyre force, not its normal force"
    );
}

// ---------------------------------------------------------------------------
// 驱动 / 制动 / 手刹 / 转向 / 轮速
// ---------------------------------------------------------------------------

#[test]
fn throttle_spins_driven_wheels_then_pushes_forward() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 0.0);
    let controls = Controls {
        throttle: 1.0,
        ..Controls::default()
    };
    let geometry = core.geometry()[0];
    let wheel_mass = (0.02 * spec.mass_kg).clamp(1.0, 100.0);
    let inertia = 0.5 * wheel_mass * geometry.radius_m * geometry.radius_m;
    let ratio = gear_ratio(&spec, 1, 6);
    assert_eq!(ratio, 3.2);
    let rpm = 0.0_f32.clamp(spec.engine.idle_rpm, spec.engine.redline_rpm);
    let engine_torque = controls.throttle * spec.engine.torque_at_rpm(rpm);
    let efficiency = spec.drivetrain.efficiency.clamp(0.0, 1.0);
    let drive_per_wheel =
        engine_torque * ratio * spec.engine.final_drive * efficiency / 2.0_f32.max(1.0);
    let expected_step1_spin = (DT * drive_per_wheel / inertia).clamp(-1000.0, 1000.0);
    assert!(expected_step1_spin > 0.0);

    let output1 = step_on_flat(&mut core, &chassis, controls);
    assert_core_finite(&core, &output1, "throttle step 1");
    for index in [2usize, 3] {
        let wheel = &core.wheels()[index];
        assert_close(
            wheel.spin_rad_s,
            expected_step1_spin,
            1.0e-4,
            "first-step driven spin",
        );
        assert_close(
            wheel.rotation_rad,
            expected_step1_spin * DT,
            1.0e-6,
            "first-step driven rotation",
        );
        // 第一步积分前轮速为 0 → 滑移率为 0 → 轮胎纵向力为 0。
        assert_eq!(wheel.slip_ratio, 0.0);
        assert_eq!(output1.forces[2 * index + 1].force_world_n, Vec3::ZERO);
    }
    for index in [0usize, 1] {
        let wheel = &core.wheels()[index];
        assert_eq!(
            wheel.spin_rad_s, 0.0,
            "non-driven front wheel must stay put"
        );
        assert_eq!(wheel.rotation_rad, 0.0);
        assert_eq!(wheel.slip_ratio, 0.0);
        assert!(wheel.contact);
    }

    // 第二步：已有轮速产生正滑移率，驱动轮继续加速并给出向前的轮胎力。
    let output2 = step_on_flat(&mut core, &chassis, controls);
    assert_core_finite(&core, &output2, "throttle step 2");
    let ambient = spec.brakes.ambient_c;
    let cold_grip = spec
        .tyres
        .grip_multiplier(ambient, spec.tyres.pressure_at(ambient), 0.0);
    let mu = (spec.tyres.peak_friction * cold_grip).clamp(0.0, 10.0);
    let kappa_peak = spec.tyres.longitudinal_peak_slip;
    let falloff = spec.tyres.falloff_level.clamp(0.0, 1.0);
    for index in [2usize, 3] {
        let wheel = &core.wheels()[index];
        assert!(
            wheel.spin_rad_s > expected_step1_spin,
            "drive torque keeps spinning the wheel up"
        );
        assert!(wheel.rotation_rad > expected_step1_spin * DT);
        assert!(
            wheel.slip_ratio > 0.0,
            "wheel spins faster than the stationary road"
        );
        let expected_fx = mu
            * wheel.load_n
            * wheel.slip_ratio.signum()
            * tire_curve(wheel.slip_ratio, kappa_peak, falloff);
        assert!(expected_fx > 0.0);
        let tyre_force = output2.forces[2 * index + 1].force_world_n;
        // identity 姿态、零转向：heading = -Z，lateral = +X，无侧向滑移。
        assert_close(tyre_force.z, -expected_fx, 0.05, "forward tyre force");
        assert_close(tyre_force.y, 0.0, 1.0e-3, "tyre force has no vertical part");
        assert_close(tyre_force.x, 0.0, 1.0e-3, "tyre force has no lateral part");
    }
    for index in [0usize, 1] {
        let wheel = &core.wheels()[index];
        assert_eq!(
            wheel.spin_rad_s, 0.0,
            "front wheels remain unpowered and stationary"
        );
        assert_eq!(wheel.rotation_rad, 0.0);
        assert_eq!(output2.forces[2 * index + 1].force_world_n, Vec3::ZERO);
    }
    assert_eq!(
        output2.forces.len(),
        8,
        "at rest no rolling resistance, aero disabled"
    );
}

#[test]
fn full_brake_stops_wheels_monotonically_without_reversing() {
    // 更强的制动器让前后轴每轮制动扭矩都超过轮胎可传递的峰值反力矩，从而两轴都能
    // 真正抱死；默认 4500 N·m 时后轴会停在“制动扭矩 = 峰值轮胎力”的非零滑移平衡点。
    let mut spec = no_aero_spec();
    spec.brakes.max_torque_nm = 12_000.0;
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 30.0);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let initial_spin = core.wheels()[0].spin_rad_s;
    assert!(initial_spin > 1.0);
    let geometry = core.geometry()[0];
    let wheel_mass = (0.02 * spec.mass_kg).clamp(1.0, 100.0);
    let inertia = 0.5 * wheel_mass * geometry.radius_m * geometry.radius_m;
    let brake_max = spec.brakes.max_torque_nm.clamp(0.0, 1_000_000.0);
    let front_share = spec.brakes.front_share.clamp(0.0, 1.0);
    let controls = Controls {
        brake: 1.0,
        ..Controls::default()
    };

    let mut previous = [initial_spin; 4];
    let mut first_zero = [None::<usize>; 4];
    let mut saw_backward_tyre_force = [false; 4];
    let total_steps = 300;
    for step in 0..total_steps {
        let output = step_on_flat(&mut core, &chassis, controls);
        assert_core_finite(&core, &output, "braking");
        for index in 0..4 {
            let wheel = core.wheels()[index];
            assert!(
                wheel.spin_rad_s >= 0.0,
                "brake torque must never reverse the wheel"
            );
            assert!(
                wheel.spin_rad_s <= previous[index],
                "wheel {index} spin must be non-increasing at step {step}: {} -> {}",
                previous[index],
                wheel.spin_rad_s
            );
            if wheel.spin_rad_s == 0.0 && first_zero[index].is_none() {
                first_zero[index] = Some(step);
            }
            // 制动第二步起轮速低于纯滚动 → 负滑移率 → 轮胎力向后（+Z）。
            if wheel.slip_ratio < 0.0 {
                let tyre_force = output.forces[2 * index + 1].force_world_n;
                assert!(
                    tyre_force.dot(Vec3::NEG_Z) < 0.0,
                    "wheel {index}: braking tyre force must oppose forward motion"
                );
                assert!(tyre_force.z > 0.0);
                saw_backward_tyre_force[index] = true;
            }
            previous[index] = wheel.spin_rad_s;
        }
        if step == 0 {
            // 第一步积分前轮速正好是纯滚动 → 纵向力约为 0 → 轮速只减制动步长。
            for index in 0..4 {
                let axle_share = if index < 2 {
                    front_share * 0.5
                } else {
                    (1.0 - front_share) * 0.5
                };
                let brake_step = brake_max * controls.brake * axle_share * DT / inertia;
                assert_close(
                    core.wheels()[index].spin_rad_s,
                    initial_spin - brake_step,
                    0.02,
                    "first-step brake spin",
                );
                assert!(
                    first_zero[index].is_none(),
                    "wheel must not lock on the first step"
                );
            }
        }
    }
    for index in 0..4 {
        assert_eq!(
            core.wheels()[index].spin_rad_s,
            0.0,
            "wheel {index} must be held at zero by the brakes"
        );
        assert!(
            first_zero[index].is_some(),
            "wheel {index} must reach zero within the window"
        );
        assert!(
            saw_backward_tyre_force[index],
            "wheel {index} must show backward tyre force"
        );
    }
    // 抱死后继续踩住踏板：轮速保持 0（不能反转），rotation 停在累计值。
    let rotation_at_stop: [f32; 4] = std::array::from_fn(|index| core.wheels()[index].rotation_rad);
    for _ in 0..20 {
        let output = step_on_flat(&mut core, &chassis, controls);
        assert_core_finite(&core, &output, "brake hold");
        for index in 0..4 {
            assert_eq!(core.wheels()[index].spin_rad_s, 0.0);
            assert_eq!(core.wheels()[index].rotation_rad, rotation_at_stop[index]);
        }
    }
}

#[test]
fn handbrake_brakes_rear_axle_only_and_locks_it_first() {
    // 默认手刹扭矩回退值 = brake_max*(1-front_share)*0.5；把峰值摩擦降到 1.0，使
    // 回退手刹扭矩大于后轮可传递的峰值轮胎反力矩，后轴因此能真正抱死。
    let mut spec = no_aero_spec();
    spec.tyres.peak_friction = 1.0;
    let mut handbrake_core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let mut baseline_core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 8.0);
    handbrake_core
        .sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    baseline_core
        .sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let initial_spin = handbrake_core.wheels()[0].spin_rad_s;
    let handbrake = Controls {
        handbrake: true,
        ..Controls::default()
    };
    let coast = Controls::default();

    let geometry = handbrake_core.geometry()[0];
    let wheel_mass = (0.02 * spec.mass_kg).clamp(1.0, 100.0);
    let inertia = 0.5 * wheel_mass * geometry.radius_m * geometry.radius_m;
    let brake_max = spec.brakes.max_torque_nm.clamp(0.0, 1_000_000.0);
    let front_share = spec.brakes.front_share.clamp(0.0, 1.0);
    let handbrake_torque = brake_max * (1.0 - front_share) * 0.5;
    let expected_first_rear_spin = initial_spin - handbrake_torque * DT / inertia;

    let mut rear_locked_at: Option<usize> = None;
    let mut previous_rear = [initial_spin; 2];
    for step in 0..400 {
        let hb_output = step_on_flat(&mut handbrake_core, &chassis, handbrake);
        let base_output = step_on_flat(&mut baseline_core, &chassis, coast);
        assert_core_finite(&handbrake_core, &hb_output, "handbrake");
        assert_core_finite(&baseline_core, &base_output, "baseline");
        // 前轴完全不受手刹影响：轮态与输出跟前轴 4 条力与无手刹基线逐位相同。
        for index in [0usize, 1] {
            let hb_wheel = handbrake_core.wheels()[index];
            let base_wheel = baseline_core.wheels()[index];
            assert_eq!(
                hb_wheel.spin_rad_s.to_bits(),
                base_wheel.spin_rad_s.to_bits(),
                "front spin must match the unbraked baseline"
            );
            assert_eq!(
                hb_wheel.rotation_rad.to_bits(),
                base_wheel.rotation_rad.to_bits()
            );
            assert_eq!(hb_wheel.load_n.to_bits(), base_wheel.load_n.to_bits());
            assert_eq!(
                hb_wheel.slip_ratio.to_bits(),
                base_wheel.slip_ratio.to_bits()
            );
            assert_eq!(
                hb_wheel.slip_angle.to_bits(),
                base_wheel.slip_angle.to_bits()
            );
            assert_eq!(
                hb_wheel.steer_angle_rad.to_bits(),
                base_wheel.steer_angle_rad.to_bits()
            );
        }
        for force_index in 0..4 {
            assert_eq!(
                hb_output.forces[force_index], base_output.forces[force_index],
                "front force entry {force_index} must be unaffected by the handbrake"
            );
        }
        if step == 0 {
            for rear in [2usize, 3] {
                assert_close(
                    handbrake_core.wheels()[rear].spin_rad_s,
                    expected_first_rear_spin,
                    0.02,
                    "first-step handbrake rear spin uses half the torque",
                );
            }
        }
        for rear_index in 0..2 {
            let index = 2 + rear_index;
            let wheel = handbrake_core.wheels()[index];
            assert!(wheel.spin_rad_s >= 0.0);
            assert!(
                wheel.spin_rad_s <= previous_rear[rear_index],
                "rear spin must be non-increasing at step {step}"
            );
            previous_rear[rear_index] = wheel.spin_rad_s;
            assert_close(
                baseline_core.wheels()[index].spin_rad_s,
                initial_spin,
                0.05,
                "unbraked baseline rear keeps rolling",
            );
        }
        if rear_locked_at.is_none()
            && handbrake_core.wheels()[2].spin_rad_s == 0.0
            && handbrake_core.wheels()[3].spin_rad_s == 0.0
        {
            rear_locked_at = Some(step);
            assert_close(
                baseline_core.wheels()[2].spin_rad_s,
                initial_spin,
                0.05,
                "baseline rear still rolling when the handbrake locks",
            );
            assert!(
                handbrake_core.wheels()[0].spin_rad_s > 1.0,
                "front wheels still rolling when the rear locks"
            );
            assert!(handbrake_core.wheels()[1].spin_rad_s > 1.0);
        }
    }
    let lock_step = rear_locked_at.expect("handbrake must lock the rear axle within 400 steps");
    assert!(
        lock_step < 300,
        "rear lock should happen well within the window, got {lock_step}"
    );
    assert_eq!(handbrake_core.wheels()[2].spin_rad_s, 0.0);
    assert_eq!(handbrake_core.wheels()[3].spin_rad_s, 0.0);
    assert!(
        handbrake_core.wheels()[0].spin_rad_s > 1.0,
        "fronts must stay free under the handbrake"
    );
    assert_close(
        handbrake_core.wheels()[0].spin_rad_s,
        initial_spin,
        0.1,
        "front rolling speed unchanged",
    );

    // 自定义 handbrake_torque_nm：后轮每轮恰好用其一半。
    let mut custom_spec = no_aero_spec();
    custom_spec.gearbox.handbrake_torque_nm = 2_000.0;
    let mut custom_core = VehicleDynamics::new(custom_spec.clone()).expect("spec compiles");
    custom_core
        .sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let custom_initial = custom_core.wheels()[0].spin_rad_s;
    let output = step_on_flat(&mut custom_core, &chassis, handbrake);
    assert_core_finite(&custom_core, &output, "custom handbrake torque");
    let expected_rear = custom_initial - (2_000.0 * 0.5) * DT / inertia;
    for index in [2usize, 3] {
        assert_close(
            custom_core.wheels()[index].spin_rad_s,
            expected_rear,
            0.02,
            "custom handbrake torque uses half per rear wheel",
        );
    }
    for index in [0usize, 1] {
        assert_close(
            custom_core.wheels()[index].spin_rad_s,
            custom_initial,
            0.02,
            "custom handbrake leaves the front free",
        );
    }
}

#[test]
fn steering_turns_only_steerable_wheels() {
    let spec = no_aero_spec();
    let max_steer_rad = spec.max_steer_angle_deg.to_radians();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 0.0);
    // 确认默认布局前两轮可转向、后两轮不可转向。
    assert!(spec.wheels[0].steerable && spec.wheels[1].steerable);
    assert!(!spec.wheels[2].steerable && !spec.wheels[3].steerable);
    let output = step_on_flat(
        &mut core,
        &chassis,
        Controls {
            steering: 0.5,
            ..Controls::default()
        },
    );
    assert_core_finite(&core, &output, "steering");
    assert_close(
        core.wheels()[0].steer_angle_rad,
        0.5 * max_steer_rad,
        1.0e-7,
        "front left steer",
    );
    assert_close(
        core.wheels()[1].steer_angle_rad,
        0.5 * max_steer_rad,
        1.0e-7,
        "front right steer",
    );
    assert_eq!(core.wheels()[2].steer_angle_rad, 0.0);
    assert_eq!(core.wheels()[3].steer_angle_rad, 0.0);

    // 反方向转向；不可转向轮即使输入拉满也保持 0。
    let mut left_core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let output = step_on_flat(
        &mut left_core,
        &chassis,
        Controls {
            steering: -0.25,
            ..Controls::default()
        },
    );
    assert_core_finite(&left_core, &output, "negative steering");
    for index in [0usize, 1] {
        assert_close(
            left_core.wheels()[index].steer_angle_rad,
            -0.25 * max_steer_rad,
            1.0e-7,
            "negative steer",
        );
    }
    for index in [2usize, 3] {
        assert_eq!(left_core.wheels()[index].steer_angle_rad, 0.0);
    }
}

// ---------------------------------------------------------------------------
// 换挡 / 传动 / 转速
// ---------------------------------------------------------------------------

#[test]
fn shift_edges_change_gear_once() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 0.0);
    assert_eq!(core.gear(), 1);
    let mut step = |controls: Controls| -> i32 {
        let output = step_on_flat(&mut core, &chassis, controls);
        assert_core_finite(&core, &output, "shift");
        core.gear()
    };
    let down = Controls {
        shift_down: true,
        ..Controls::default()
    };
    let up = Controls {
        shift_up: true,
        ..Controls::default()
    };
    let idle = Controls::default();
    let both = Controls {
        shift_up: true,
        shift_down: true,
        ..Controls::default()
    };

    // 降挡沿：1 → 空挡 0 → 倒挡 -1，夹在 -1；按住不重复。
    assert_eq!(step(down), 0);
    assert_eq!(step(idle), 0);
    assert_eq!(step(down), -1);
    assert_eq!(step(idle), -1);
    assert_eq!(step(down), -1);
    assert_eq!(step(idle), -1);
    // 从倒挡升挡：-1 → 0 → 1 → 2 → 3。
    assert_eq!(step(up), 0);
    assert_eq!(step(idle), 0);
    assert_eq!(step(up), 1);
    assert_eq!(step(idle), 1);
    assert_eq!(step(up), 2);
    assert_eq!(step(idle), 2);
    assert_eq!(step(up), 3);
    assert_eq!(step(idle), 3);
    // 3 降回 2；同时按两键不动作。
    assert_eq!(step(down), 2);
    assert_eq!(step(idle), 2);
    assert_eq!(step(both), 2);
    assert_eq!(step(idle), 2);
    // 一直按住 up 也只升一挡。
    assert_eq!(step(up), 3);
    assert_eq!(step(up), 3);
    assert_eq!(step(up), 3);
    assert_eq!(step(idle), 3);

    // 没有挡位表（gear_count == 0）时换挡边沿完全不改挡。
    let mut no_gears = no_aero_spec();
    no_gears.engine.gear_ratios.clear();
    let mut no_gear_core =
        VehicleDynamics::new(no_gears.clone()).expect("empty gear table is legal");
    let output = step_on_flat(&mut no_gear_core, &chassis, up);
    assert_core_finite(&no_gear_core, &output, "no gears up");
    assert_eq!(no_gear_core.gear(), 1);
    let output = step_on_flat(&mut no_gear_core, &chassis, down);
    assert_core_finite(&no_gear_core, &output, "no gears down");
    assert_eq!(no_gear_core.gear(), 1);
}

#[test]
fn gear_ratio_branches_and_reverse_fallback() {
    let default_spec = VehicleSpec::default();
    assert_eq!(
        default_spec.engine.gear_ratios,
        vec![3.2, 2.1, 1.6, 1.3, 1.1, 0.95]
    );
    let gear_count = default_spec.engine.gear_ratios.len() as i32;
    assert_eq!(gear_count, 6);
    // 正挡逐位取表。
    assert_eq!(gear_ratio(&default_spec, 1, gear_count), 3.2);
    assert_eq!(gear_ratio(&default_spec, 2, gear_count), 2.1);
    assert_eq!(gear_ratio(&default_spec, 6, gear_count), 0.95);
    // 越界正挡回退 1.0。
    assert_eq!(gear_ratio(&default_spec, 7, gear_count), 1.0);
    assert_eq!(gear_ratio(&default_spec, 99, gear_count), 1.0);
    // 空挡恒为 0。
    assert_eq!(gear_ratio(&default_spec, 0, gear_count), 0.0);
    // 倒挡：未写 reverse_ratio 时回退到首个有限正一挡比并取负。
    assert_eq!(default_spec.gearbox.reverse_ratio, 0.0);
    assert_eq!(gear_ratio(&default_spec, -1, gear_count), -3.2);
    assert_eq!(gear_ratio(&default_spec, -2, gear_count), -3.2);

    // 写了有效 reverse_ratio（有限且 >0）则所有倒挡都用它取负。
    let mut authored = VehicleSpec::default();
    authored.gearbox.reverse_ratio = 2.5;
    assert_eq!(gear_ratio(&authored, -1, gear_count), -2.5);
    assert_eq!(gear_ratio(&authored, -3, gear_count), -2.5);
    // 无效 reverse_ratio 回退到首个有限正比。
    for bad_reverse in [0.0, -2.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let mut spec = VehicleSpec::default();
        spec.gearbox.reverse_ratio = bad_reverse;
        assert_eq!(gear_ratio(&spec, -1, gear_count), -3.2);
    }
    // 回退只看表的第一项：首项非法时直接回到 1.0，不扫描后续元素。
    let mut skipped = VehicleSpec::default();
    skipped.engine.gear_ratios = vec![f32::NAN, 2.0, 1.5];
    assert_eq!(gear_ratio(&skipped, -1, 3), -1.0);
    assert!(gear_ratio(&skipped, 1, 3).is_nan());
    assert_eq!(gear_ratio(&skipped, 2, 3), 2.0);
    assert_eq!(gear_ratio(&skipped, 4, 3), 1.0);
    let mut valid_first = VehicleSpec::default();
    valid_first.engine.gear_ratios = vec![2.0, f32::NAN, 1.5];
    assert_eq!(gear_ratio(&valid_first, -1, 3), -2.0);
    // 没有任何合法一挡比且 reverse_ratio 无效时回退 -1.0。
    let mut empty = VehicleSpec::default();
    empty.engine.gear_ratios.clear();
    assert_eq!(gear_ratio(&empty, -1, 3), -1.0);
    assert_eq!(gear_ratio(&empty, 1, 3), 1.0);
    assert_eq!(gear_ratio(&empty, 0, 3), 0.0);
    let mut authored_empty = VehicleSpec::default();
    authored_empty.engine.gear_ratios.clear();
    authored_empty.gearbox.reverse_ratio = 2.5;
    assert_eq!(gear_ratio(&authored_empty, -1, 3), -2.5);

    // gear_count == 0 的最前分支：倒挡也给 1.0，空挡仍为 0。
    assert_eq!(gear_ratio(&default_spec, 0, 0), 0.0);
    assert_eq!(gear_ratio(&default_spec, 1, 0), 1.0);
    assert_eq!(gear_ratio(&default_spec, 5, 0), 1.0);
    assert_eq!(gear_ratio(&default_spec, -1, 0), 1.0);
    assert_eq!(gear_ratio(&authored, -1, 0), 1.0);
}

#[test]
fn wheel_rpm_branches_and_value() {
    // 无驱动轮或传动比为 0 时为 0。
    assert_eq!(wheel_rpm(0.0, 0, 3.0, 4.0), 0.0);
    assert_eq!(wheel_rpm(123.4, 0, 3.0, 4.0), 0.0);
    assert_eq!(wheel_rpm(100.0, 2, 0.0, 4.0), 0.0);
    assert_eq!(wheel_rpm(-100.0, 4, -0.0, 4.0), 0.0);
    assert_eq!(wheel_rpm(0.0, 2, 3.0, 4.0), 0.0);
    // 平均轮速取绝对值，传动比与主减取绝对值，rpm = |avg|*|ratio|*final*60/TAU。
    let expected = 50.0_f64 * 3.0 * 4.0 * 60.0 / std::f64::consts::TAU;
    assert_close(
        wheel_rpm(100.0, 2, 3.0, 4.0),
        expected as f32,
        0.5,
        "wheel rpm value",
    );
    assert_close(
        wheel_rpm(-100.0, 2, 3.0, 4.0),
        expected as f32,
        0.5,
        "negative spin uses abs",
    );
    assert_close(
        wheel_rpm(100.0, 2, -3.0, 4.0),
        expected as f32,
        0.5,
        "negative ratio uses abs",
    );
    assert_close(
        wheel_rpm(-200.0, 4, 3.0, 4.0),
        expected as f32,
        0.5,
        "average over driven wheels",
    );
    assert_close(
        wheel_rpm(200.0, 4, 3.0, 4.0),
        expected as f32,
        0.5,
        "sum divided by count",
    );
}

fn expected_engine_rpm(spec: &VehicleSpec, core: &VehicleDynamics) -> f32 {
    let driven_count = spec.wheels.iter().filter(|wheel| wheel.driven).count();
    let gear_count = spec.engine.gear_ratios.len() as i32;
    let ratio = gear_ratio(spec, core.gear(), gear_count);
    let mut spin_sum = 0.0_f32;
    for (index, wheel_spec) in spec.wheels.iter().enumerate() {
        if wheel_spec.driven {
            spin_sum += core.wheels()[index].spin_rad_s;
        }
    }
    let raw_rpm = wheel_rpm(spin_sum, driven_count, ratio, spec.engine.final_drive);
    if driven_count == 0 || core.gear() == 0 || ratio == 0.0 {
        spec.engine.idle_rpm
    } else if raw_rpm >= spec.engine.redline_rpm {
        spec.engine.redline_rpm
    } else {
        raw_rpm.clamp(spec.engine.idle_rpm, spec.engine.redline_rpm)
    }
}

#[test]
fn engine_rpm_tracks_final_wheel_spin_neutral_and_redline() {
    let spec = no_aero_spec();
    let idle_rpm = spec.engine.idle_rpm;
    let redline_rpm = spec.engine.redline_rpm;
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 25.0);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");

    let mut saw_mid = false;
    let mut saw_idle_neutral = false;
    let mut saw_redline = false;
    let mut saw_idle_in_gear = false;
    for step in 0..150 {
        let controls = match step {
            0 => Controls {
                throttle: 1.0,
                ..Controls::default()
            },
            1 => Controls {
                throttle: 1.0,
                shift_down: true,
                ..Controls::default()
            },
            2 => Controls {
                throttle: 1.0,
                ..Controls::default()
            },
            3 => Controls {
                throttle: 1.0,
                shift_up: true,
                ..Controls::default()
            },
            4..=30 => Controls {
                throttle: 1.0,
                steering: 0.2,
                ..Controls::default()
            },
            31 => Controls {
                throttle: 1.0,
                shift_up: true,
                ..Controls::default()
            },
            32..=60 => Controls {
                throttle: 1.0,
                brake: if step % 5 == 0 { 0.2 } else { 0.0 },
                ..Controls::default()
            },
            61..=125 => Controls {
                brake: 1.0,
                handbrake: true,
                ..Controls::default()
            },
            _ => Controls {
                throttle: 0.5,
                steering: 0.1,
                ..Controls::default()
            },
        };
        let output = step_on_flat(&mut core, &chassis, controls);
        assert_core_finite(&core, &output, "rpm schedule");
        let expected = expected_engine_rpm(&spec, &core);
        assert_close(
            core.engine_rpm(),
            expected,
            0.01,
            "rpm must equal the branch computed from post-step wheel spin",
        );
        match core.gear() {
            0 => {
                assert_eq!(core.engine_rpm(), idle_rpm, "neutral must report idle");
                saw_idle_neutral = true;
            }
            gear if gear > 0 && core.engine_rpm() == idle_rpm => {
                saw_idle_in_gear = true;
            }
            _ => {}
        }
        if core.engine_rpm() > idle_rpm && core.engine_rpm() < redline_rpm {
            saw_mid = true;
        }
        if core.engine_rpm() == redline_rpm {
            saw_redline = true;
        }
    }
    assert!(saw_idle_neutral, "neutral branch must be exercised");
    assert!(saw_idle_in_gear, "in-gear clamp to idle must be exercised");
    assert!(saw_mid, "mid-range rpm must be exercised");
    assert!(saw_redline, "redline clamp must be exercised");

    // 终态 raw >= redline 时扭矩被切断（0）：高转速下全油门与零油门逐位相同，rpm=redline。
    let mut coast_core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let high_speed_chassis = flat_chassis(&spec, 60.0);
    coast_core
        .sync_wheel_spin_to_rolling(&high_speed_chassis)
        .expect("rolling sync");
    assert!(
        expected_engine_rpm(&spec, &coast_core) == redline_rpm,
        "60 m/s in first gear must be beyond redline"
    );
    let mut full_throttle_core = coast_core.clone();
    let full_throttle = Controls {
        throttle: 1.0,
        ..Controls::default()
    };
    for _ in 0..2 {
        let coast_output = step_on_flat(&mut coast_core, &high_speed_chassis, Controls::default());
        let throttle_output =
            step_on_flat(&mut full_throttle_core, &high_speed_chassis, full_throttle);
        assert_core_finite(&coast_core, &coast_output, "redline coast");
        assert_core_finite(
            &full_throttle_core,
            &throttle_output,
            "redline full throttle",
        );
        assert_eq!(
            format!("{coast_output:?}"),
            format!("{throttle_output:?}"),
            "above redline the engine torque must be cut to zero"
        );
        assert_eq!(
            fingerprint(&coast_core),
            fingerprint(&full_throttle_core),
            "redline torque cut leaves identical wheel state"
        );
        assert_eq!(full_throttle_core.engine_rpm(), redline_rpm);
        assert_eq!(expected_engine_rpm(&spec, &full_throttle_core), redline_rpm);
    }

    // 积分前 raw < redline（有扭矩、轮速上升），积分后 raw >= redline：终态分支取 redline。
    let geometry = core.geometry()[0];
    let ratio = gear_ratio(&spec, 1, 6);
    let rpm_per_rad_s = f64::from(ratio) * f64::from(spec.engine.final_drive) * 60.0
        / f64::from(std::f32::consts::TAU);
    let target_pre_rpm = 7_970.0_f64;
    let target_speed = target_pre_rpm / rpm_per_rad_s * f64::from(geometry.radius_m);
    let mut crossing_core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let crossing_chassis = flat_chassis(&spec, target_speed as f32);
    crossing_core
        .sync_wheel_spin_to_rolling(&crossing_chassis)
        .expect("rolling sync");
    let pre_spin = crossing_core.wheels()[2].spin_rad_s;
    let pre_raw_rpm = wheel_rpm(
        crossing_core.wheels()[2].spin_rad_s + crossing_core.wheels()[3].spin_rad_s,
        2,
        ratio,
        spec.engine.final_drive,
    );
    assert!(
        pre_raw_rpm > idle_rpm && pre_raw_rpm < redline_rpm,
        "pre-step rpm {pre_raw_rpm} must sit below redline"
    );
    let crossing_output = step_on_flat(&mut crossing_core, &crossing_chassis, full_throttle);
    assert_core_finite(&crossing_core, &crossing_output, "redline crossing");
    let post_raw_rpm = wheel_rpm(
        crossing_core.wheels()[2].spin_rad_s + crossing_core.wheels()[3].spin_rad_s,
        2,
        ratio,
        spec.engine.final_drive,
    );
    assert!(
        post_raw_rpm >= redline_rpm,
        "post-step raw rpm {post_raw_rpm} must cross redline"
    );
    assert!(
        crossing_core.wheels()[2].spin_rad_s > pre_spin,
        "below redline the engine torque must still spin the wheels up"
    );
    assert_eq!(
        crossing_core.engine_rpm(),
        redline_rpm,
        "final rpm branch must clamp a post-integration crossing to redline"
    );

    // 无驱动轮时 rpm 恒为 idle，也没有任何驱动扭矩。
    let mut no_drive_spec = no_aero_spec();
    for wheel in &mut no_drive_spec.wheels {
        wheel.driven = false;
    }
    let mut no_drive_core = VehicleDynamics::new(no_drive_spec.clone()).expect("spec compiles");
    let no_drive_chassis = flat_chassis(&no_drive_spec, 15.0);
    no_drive_core
        .sync_wheel_spin_to_rolling(&no_drive_chassis)
        .expect("rolling sync");
    let initial_spins: [f32; 4] =
        std::array::from_fn(|index| no_drive_core.wheels()[index].spin_rad_s);
    let output = step_on_flat(&mut no_drive_core, &no_drive_chassis, full_throttle);
    assert_core_finite(&no_drive_core, &output, "no driven wheels");
    assert_eq!(no_drive_core.engine_rpm(), idle_rpm);
    for index in 0..4 {
        assert_close(
            no_drive_core.wheels()[index].spin_rad_s,
            initial_spins[index],
            1.0e-3,
            "no drive torque without driven wheels",
        );
    }
}

// ---------------------------------------------------------------------------
// 滚阻与气动
// ---------------------------------------------------------------------------

#[test]
fn rolling_resistance_only_above_threshold_and_airborne() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let mut chassis = flat_chassis(&spec, 0.0);
    chassis.com_world_m = Vec3::new(1.0, 5.0, -2.0);
    // 水平速度 (3, -4) = 5 m/s > 0.1；垂向速度不参与。
    chassis.linear_velocity_world_mps = Vec3::new(3.0, 7.0, -4.0);
    let output = core
        .solve(&default_input(chassis, Controls::default()), &[None; 4])
        .expect("airborne rolling resistance");
    assert_core_finite(&core, &output, "rolling resistance");
    assert!(
        core.wheels().iter().all(|wheel| !wheel.contact),
        "no hits => all wheels airborne"
    );
    let expected = -Vec3::new(3.0, 0.0, -4.0).normalize() * 0.012 * spec.mass_kg * GRAVITY;
    assert_eq!(output.forces.len(), 1, "only rolling resistance is applied");
    assert_eq!(output.forces[0].force_world_n, expected);
    assert_eq!(output.forces[0].point_world_m, chassis.com_world_m);
    assert!(expected.length() > 0.0);
    assert!(output.aero.loads.is_empty());

    // 水平速度 <= 0.1 m/s（0.05 m/s）时没有滚阻，即使有明显垂向速度。
    for linear in [
        Vec3::new(0.03, 5.0, -0.04),
        Vec3::new(0.0, 0.0, 0.1),
        Vec3::ZERO,
    ] {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let mut slow = flat_chassis(&spec, 0.0);
        slow.com_world_m = Vec3::new(1.0, 5.0, -2.0);
        slow.linear_velocity_world_mps = linear;
        let output = core
            .solve(&default_input(slow, Controls::default()), &[None; 4])
            .expect("slow solve");
        assert_core_finite(&core, &output, "slow rolling");
        assert!(
            output.forces.is_empty(),
            "horizontal speed {:?} must not produce rolling resistance",
            linear.length()
        );
    }
}

fn aero_rich_spec(with_wings: bool) -> VehicleSpec {
    let mut spec = VehicleSpec::default();
    spec.drag_coefficient = 0.82;
    spec.frontal_area_m2 = 1.95;
    spec.aero.downforce_coeff = 2.4;
    spec.aero.front_bias = 0.43;
    spec.aero.ride_height_fade = 0.0;
    spec.aero.side_force_coeff = 1.6;
    spec.aero.center_of_pressure_m = 0.6;
    spec.aero.dirty_air_loss = 0.35;
    spec.aero.dirty_air_distance_m = 25.0;
    spec.drs.available = true;
    spec.drs.drag_reduction = 0.18;
    spec.drs.downforce_multiplier_open = 0.85;
    if with_wings {
        spec.aero.wings = vec![
            WingSpec {
                chord_m: 0.28,
                span_m: 1.7,
                cl_gain: 2.6,
                cd_gain: 0.35,
                position: Vec3::new(0.0, -0.15, 1.9),
                angle_deg: -3.0,
                ..WingSpec::default()
            },
            WingSpec {
                chord_m: 0.24,
                span_m: 1.6,
                cl_gain: 2.2,
                cd_gain: 0.30,
                position: Vec3::new(0.0, 0.55, -1.85),
                angle_deg: -8.0,
                ..WingSpec::default()
            },
        ];
    }
    spec
}

/// 测试侧按 t1 §3 第 7 步独立组装 `AeroInput` 并直接调用公开 `solve_aero`。
fn expected_aero_output(
    spec: &VehicleSpec,
    core: &VehicleDynamics,
    chassis: &ChassisSnapshot,
    controls: Controls,
    env: AeroEnvironment,
) -> AeroOutput {
    let orientation = chassis.orientation.normalize();
    let geometry = core.geometry();
    let wheels: [AeroWheelInput; 4] = std::array::from_fn(|index| AeroWheelInput {
        suspension_length_m: if core.wheels()[index].contact {
            core.wheels()[index].suspension_length_m
        } else {
            geometry[index].rest_length_m
        },
        rest_length_m: geometry[index].rest_length_m,
        mount_local_m: geometry[index].mount_local_m,
    });
    solve_aero(&AeroInput {
        aero: &spec.aero,
        drs: &spec.drs,
        position_world_m: chassis.com_world_m,
        orientation,
        velocity_world_mps: chassis.linear_velocity_world_mps,
        wind_world_mps: env.wind_world_mps,
        air_density_kg_m3: env.air_density_kg_m3,
        wheels,
        drs_requested: controls.drs,
        drag_scale: env.drag_scale,
        downforce_coefficient_override: env.downforce_coefficient_override,
        body_drag_coefficient: spec.drag_coefficient,
        frontal_area_m2: spec.frontal_area_m2,
        dirty_air_exposure: env.dirty_air_exposure,
    })
}

fn aero_tail_offset(core: &VehicleDynamics, linear_velocity_world: Vec3) -> usize {
    let wheel_forces = core.wheels().iter().filter(|wheel| wheel.contact).count() * 2;
    let horizontal = Vec3::new(linear_velocity_world.x, 0.0, linear_velocity_world.z);
    wheel_forces + usize::from(horizontal.length() > 0.1)
}

fn assert_aero_tail_matches(
    output: &DynamicsOutput,
    expected: &AeroOutput,
    offset: usize,
    label: &str,
) {
    assert_eq!(
        output.forces.len(),
        offset + expected.loads.len(),
        "{label}: rolling/tyre prefix followed by exactly the aero loads"
    );
    for (slot, load) in output.forces[offset..].iter().zip(&expected.loads) {
        assert_eq!(
            slot,
            &AppliedForce {
                force_world_n: load.force_world_n,
                point_world_m: load.point_world_m,
            },
            "{label}: aero load must be appended verbatim in order"
        );
    }
}

#[test]
fn aero_output_matches_solve_aero_and_passes_environment_fields() {
    let default_env = AeroEnvironment::default();
    assert_eq!(
        default_env,
        AeroEnvironment {
            wind_world_mps: Vec3::ZERO,
            air_density_kg_m3: AIR_DENSITY_KG_M3,
            drag_scale: 1.0,
            downforce_coefficient_override: 0.0,
            dirty_air_exposure: 0.0,
        },
        "default environment must equal the old Rapier literal arguments"
    );

    // 聚合下压力与逐翼两种气动配置；平地四轮接触，非单位姿态归一化，DRS 请求透传。
    for with_wings in [false, true] {
        let spec = aero_rich_spec(with_wings);
        let mut chassis = flat_chassis(&spec, 35.0);
        chassis.com_world_m = Vec3::new(1.25, spec.cg_height_m, -2.5);
        chassis.linear_velocity_world_mps = Vec3::new(2.0, 0.0, -35.0);
        let controls = Controls {
            drs: with_wings,
            ..Controls::default()
        };
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let hits = plane_hits(&core, &chassis);
        assert!(hits.iter().all(Option::is_some), "flat ground contact");
        let output = core
            .solve(&default_input(chassis, controls), &hits)
            .expect("aero solve");
        assert_core_finite(&core, &output, "aero");
        let expected = expected_aero_output(&spec, &core, &chassis, controls, default_env);
        assert!(
            !expected.loads.is_empty(),
            "the rich aero spec must actually emit loads"
        );
        assert_eq!(
            output.aero, expected,
            "core must return the raw solve_aero output"
        );
        assert_eq!(
            core.last_aero_force_world_n().to_array().map(f32::to_bits),
            output.aero.total_force_world_n.to_array().map(f32::to_bits),
            "last_aero_force_world_n must be the solved total force"
        );
        let offset = aero_tail_offset(&core, chassis.linear_velocity_world_mps);
        assert_eq!(offset, 9, "4 contact wheels + rolling resistance");
        assert_aero_tail_matches(&output, &expected, offset, "aero tail");
        if with_wings {
            assert!(
                core.wheels().iter().all(|wheel| wheel.contact),
                "contact wheels should drive per-wheel aero suspension lengths"
            );
            let mut no_drs = controls;
            no_drs.drs = false;
            let expected_no_drs = expected_aero_output(&spec, &core, &chassis, no_drs, default_env);
            assert_ne!(
                expected_no_drs, expected,
                "controls.drs must actually reach the solver when DRS is available"
            );
        }
    }

    // 五个环境字段分别单独改变：输出必须等于把该字段透传后的直接 solve_aero 结果，且确有变化。
    let spec = aero_rich_spec(false);
    let mut base_chassis = flat_chassis(&spec, 35.0);
    base_chassis.linear_velocity_world_mps = Vec3::new(2.0, 0.0, -35.0);
    let controls = Controls::default();
    let baseline_aero = {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let hits = plane_hits(&core, &base_chassis);
        core.solve(&default_input(base_chassis, controls), &hits)
            .expect("baseline aero solve")
            .aero
    };
    let variants = [
        (
            "wind",
            AeroEnvironment {
                wind_world_mps: Vec3::new(3.0, 0.4, -2.5),
                ..AeroEnvironment::default()
            },
        ),
        (
            "air_density",
            AeroEnvironment {
                air_density_kg_m3: 1.05,
                ..AeroEnvironment::default()
            },
        ),
        (
            "drag_scale",
            AeroEnvironment {
                drag_scale: 1.3,
                ..AeroEnvironment::default()
            },
        ),
        (
            "downforce_coefficient_override",
            AeroEnvironment {
                downforce_coefficient_override: 3.0,
                ..AeroEnvironment::default()
            },
        ),
        (
            "dirty_air_exposure",
            AeroEnvironment {
                dirty_air_exposure: 0.7,
                ..AeroEnvironment::default()
            },
        ),
    ];
    for (name, env) in variants {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let hits = plane_hits(&core, &base_chassis);
        let input = DynamicsInput {
            chassis: base_chassis,
            controls,
            dt_s: DT,
            aero: env,
        };
        let output = core.solve(&input, &hits).expect("aero env solve");
        assert_core_finite(&core, &output, name);
        let expected = expected_aero_output(&spec, &core, &base_chassis, controls, env);
        assert_eq!(
            output.aero, expected,
            "{name} must pass through unchanged into AeroInput"
        );
        assert_ne!(
            format!("{:?}", output.aero.total_force_world_n),
            format!("{:?}", baseline_aero.total_force_world_n),
            "{name} must actually change the aerodynamic total force"
        );
        assert_eq!(
            core.last_aero_force_world_n().to_array().map(f32::to_bits),
            expected.total_force_world_n.to_array().map(f32::to_bits),
            "{name}: last_aero_force_world_n must follow the solved total"
        );
        let offset = aero_tail_offset(&core, base_chassis.linear_velocity_world_mps);
        assert_aero_tail_matches(&output, &expected, offset, name);
    }

    // 旋转的非单位姿态 + 离地：姿态归一化一次，aero 使用 rest_length；滚阻后追加气动载荷。
    let rotation = Quat::from_axis_angle(Vec3::new(0.2, 1.0, -0.15).normalize(), 0.35);
    let chassis = ChassisSnapshot {
        com_world_m: Vec3::new(3.0, 1.5, -4.0),
        orientation: Quat::from_xyzw(
            rotation.x * 1.8,
            rotation.y * 1.8,
            rotation.z * 1.8,
            rotation.w * 1.8,
        ),
        linear_velocity_world_mps: Vec3::new(-1.0, 0.5, -30.0),
        angular_velocity_world_radps: Vec3::new(0.02, 0.03, -0.01),
    };
    let env = AeroEnvironment {
        wind_world_mps: Vec3::new(2.0, -0.3, 1.5),
        air_density_kg_m3: 1.1,
        drag_scale: 0.9,
        downforce_coefficient_override: 0.0,
        dirty_air_exposure: 0.25,
    };
    let controls = Controls {
        drs: true,
        ..Controls::default()
    };
    let spec = aero_rich_spec(true);
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let output = core
        .solve(
            &DynamicsInput {
                chassis,
                controls,
                dt_s: DT,
                aero: env,
            },
            &[None; 4],
        )
        .expect("airborne rotated aero solve");
    assert_core_finite(&core, &output, "airborne rotated aero");
    let expected = expected_aero_output(&spec, &core, &chassis, controls, env);
    assert!(!expected.loads.is_empty());
    assert_eq!(output.aero, expected);
    let offset = aero_tail_offset(&core, chassis.linear_velocity_world_mps);
    assert_eq!(
        offset, 1,
        "airborne rotation: only rolling resistance precedes aero"
    );
    assert_aero_tail_matches(&output, &expected, offset, "rotated airborne aero");
}

#[test]
fn aero_load_grows_with_speed_and_pushes_down() {
    let spec = aero_rich_spec(false);
    let force_at_speed = |speed_mps: f32| -> (Vec3, AeroOutput) {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        let chassis = ChassisSnapshot {
            com_world_m: Vec3::new(0.0, spec.cg_height_m, 0.0),
            orientation: Quat::IDENTITY,
            linear_velocity_world_mps: Vec3::new(0.0, 0.0, -speed_mps),
            angular_velocity_world_radps: Vec3::ZERO,
        };
        let output = core
            .solve(&default_input(chassis, Controls::default()), &[None; 4])
            .expect("high-speed aero solve");
        assert_core_finite(&core, &output, "speed sweep");
        (output.aero.total_force_world_n, output.aero)
    };
    let (force_10, aero_10) = force_at_speed(10.0);
    let (force_40, aero_40) = force_at_speed(40.0);
    assert!(!aero_10.loads.is_empty() && !aero_40.loads.is_empty());
    let magnitude_10 = force_10.length();
    let magnitude_40 = force_40.length();
    assert!(magnitude_10 > 0.0);
    assert!(
        magnitude_40 > 5.0 * magnitude_10,
        "total aero force at 40 m/s ({magnitude_40}) must be far above 10 m/s ({magnitude_10})"
    );
    assert!(
        force_40.y < -1_000.0,
        "high-speed downforce must press the car down, got {:?}",
        force_40
    );
    assert!(
        force_40.y < force_10.y,
        "downforce must grow in magnitude with speed"
    );
    assert!(
        force_40.z > 0.0,
        "drag must oppose forward (-Z) motion at +Z, got {:?}",
        force_40
    );
}

// ---------------------------------------------------------------------------
// 初始态 / 快照 / 纯滚动
// ---------------------------------------------------------------------------

#[test]
fn initial_vehicle_state_normalizes_pose_and_uses_defaults() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let before = fingerprint(&core);
    let rotation = Quat::from_axis_angle(Vec3::new(0.0, 1.0, 0.0), 0.7);
    let scaled = Quat::from_xyzw(
        rotation.x * 2.75,
        rotation.y * 2.75,
        rotation.z * 2.75,
        rotation.w * 2.75,
    );
    let pose = Pose {
        position: Vec3::new(3.0, -1.5, 7.25),
        orientation: scaled,
    };
    let state = core
        .initial_vehicle_state(pose)
        .expect("finite non-zero pose is valid");
    assert_eq!(
        fingerprint(&core),
        before,
        "initial_vehicle_state must not mutate the core"
    );
    assert_eq!(
        state.position.to_array().map(f32::to_bits),
        pose.position.to_array().map(f32::to_bits),
        "position must be the exact authored reference position"
    );
    assert_eq!(
        state.orientation,
        scaled.normalize(),
        "orientation must be normalized exactly once"
    );
    assert_eq!(state.linear_velocity, Vec3::ZERO);
    assert_eq!(state.angular_velocity, Vec3::ZERO);
    assert_eq!(state.speed_mps, 0.0);
    assert_eq!(state.engine_rpm, spec.engine.idle_rpm);
    assert_eq!(state.gear, 1);
    let default_wheel = WheelState::default();
    for wheel in &state.wheels {
        assert_eq!(wheel.rotation, default_wheel.rotation);
        assert_eq!(wheel.steer_angle, default_wheel.steer_angle);
        assert_eq!(wheel.angular_velocity, default_wheel.angular_velocity);
        assert_eq!(wheel.slip_ratio, default_wheel.slip_ratio);
        assert_eq!(wheel.slip_angle, default_wheel.slip_angle);
        assert_eq!(wheel.load_n, default_wheel.load_n);
        assert_eq!(wheel.contact, default_wheel.contact);
    }

    // 核心已行驶/换挡后，初始快照仍然是 pose + idle + gear 1 + 默认轮态。
    let chassis = flat_chassis(&spec, 12.0);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let _ = step_on_flat(
        &mut core,
        &chassis,
        Controls {
            throttle: 1.0,
            steering: 0.4,
            shift_up: true,
            ..Controls::default()
        },
    );
    assert_eq!(core.gear(), 2);
    assert_ne!(core.wheels()[2].rotation_rad, 0.0);
    let fresh_state = core
        .initial_vehicle_state(pose)
        .expect("initial state remains available after driving");
    assert_eq!(fresh_state.gear, 1);
    assert_eq!(fresh_state.engine_rpm, spec.engine.idle_rpm);
    assert_eq!(fresh_state.orientation, scaled.normalize());
    assert_eq!(
        fresh_state.position.to_array().map(f32::to_bits),
        pose.position.to_array().map(f32::to_bits)
    );
    for wheel in &fresh_state.wheels {
        assert_eq!(wheel.rotation, 0.0);
        assert_eq!(wheel.steer_angle, 0.0);
        assert_eq!(wheel.angular_velocity, 0.0);
        assert_eq!(wheel.slip_ratio, 0.0);
        assert_eq!(wheel.slip_angle, 0.0);
        assert_eq!(wheel.load_n, 0.0);
        assert!(!wheel.contact);
    }
    assert!(state_all_finite(&fresh_state));
}

#[test]
fn vehicle_state_maps_reference_position_and_wheel_state() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let yaw = Quat::from_rotation_y(0.35);
    let scaled = Quat::from_xyzw(yaw.x * 1.6, yaw.y * 1.6, yaw.z * 1.6, yaw.w * 1.6);
    let chassis = ChassisSnapshot {
        com_world_m: Vec3::new(1.0, spec.cg_height_m, -2.0),
        orientation: scaled,
        linear_velocity_world_mps: Vec3::new(1.5, 0.1, -18.0),
        angular_velocity_world_radps: Vec3::new(0.02, 0.05, -0.01),
    };
    let hits = plane_hits(&core, &chassis);
    assert!(hits.iter().all(Option::is_some), "all wheels on the plane");
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let output = core
        .solve(
            &default_input(
                chassis,
                Controls {
                    throttle: 0.7,
                    steering: 0.3,
                    ..Controls::default()
                },
            ),
            &hits,
        )
        .expect("drive step");
    assert_core_finite(&core, &output, "vehicle_state seed");
    let output = core
        .solve(
            &default_input(
                chassis,
                Controls {
                    brake: 0.2,
                    steering: 0.3,
                    ..Controls::default()
                },
            ),
            &hits,
        )
        .expect("brake step");
    assert_core_finite(&core, &output, "vehicle_state seed 2");
    assert!(
        core.wheels()
            .iter()
            .all(|wheel| wheel.contact && wheel.load_n > 0.0)
    );
    assert_ne!(core.wheels()[0].steer_angle_rad, 0.0);
    assert_ne!(core.wheels()[2].rotation_rad, 0.0);

    let before = fingerprint(&core);
    let state = core
        .vehicle_state(&chassis)
        .expect("finite snapshot yields a vehicle state");
    assert_eq!(
        fingerprint(&core),
        before,
        "vehicle_state must not mutate the core"
    );
    assert!(state_all_finite(&state));

    let normalized = scaled.normalize();
    let expected_reference =
        chassis.com_world_m - normalized * Vec3::new(0.0, spec.cg_height_m, 0.0);
    let forward = normalized * Vec3::NEG_Z;
    assert_vec_close(
        state.position,
        expected_reference,
        1.0e-5,
        "state reference position (ground reference below COM)",
    );
    assert_eq!(
        state.orientation, normalized,
        "state orientation is the normalized rigid-body rotation"
    );
    assert_eq!(state.linear_velocity, chassis.linear_velocity_world_mps);
    assert_eq!(state.angular_velocity, chassis.angular_velocity_world_radps);
    assert_close(
        state.speed_mps,
        chassis.linear_velocity_world_mps.dot(forward),
        1.0e-5,
        "forward speed projection",
    );
    assert_eq!(state.engine_rpm.to_bits(), core.engine_rpm().to_bits());
    assert_eq!(state.gear, core.gear());
    for index in 0..4 {
        let canonical = core.wheels()[index];
        let mapped = state.wheels[index];
        assert_eq!(mapped.rotation.to_bits(), canonical.rotation_rad.to_bits());
        assert_eq!(
            mapped.steer_angle.to_bits(),
            canonical.steer_angle_rad.to_bits()
        );
        assert_eq!(
            mapped.angular_velocity.to_bits(),
            canonical.spin_rad_s.to_bits()
        );
        assert_eq!(mapped.slip_ratio.to_bits(), canonical.slip_ratio.to_bits());
        assert_eq!(mapped.slip_angle.to_bits(), canonical.slip_angle.to_bits());
        assert_eq!(mapped.load_n.to_bits(), canonical.load_n.to_bits());
        assert_eq!(mapped.contact, canonical.contact);
    }
    // 前轮有转角，后轮保持 0；与直接读取车轮对应。
    assert_ne!(state.wheels[0].steer_angle, 0.0);
    assert_eq!(state.wheels[2].steer_angle, 0.0);
}

#[test]
fn sync_wheel_spin_sets_pure_rolling_and_keeps_other_state() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let flat = flat_chassis(&spec, 12.0);
    core.sync_wheel_spin_to_rolling(&flat)
        .expect("rolling sync");
    // 先行驶几步，让 rotation/steer/contact/load/slip/rpm/gear/last_aero 都非默认。
    let _ = step_on_flat(
        &mut core,
        &flat,
        Controls {
            throttle: 0.8,
            steering: 0.4,
            shift_up: true,
            ..Controls::default()
        },
    );
    let output = step_on_flat(
        &mut core,
        &flat,
        Controls {
            throttle: 0.8,
            steering: 0.4,
            brake: 0.1,
            ..Controls::default()
        },
    );
    assert_core_finite(&core, &output, "sync seed");
    assert_eq!(core.gear(), 2);
    assert!(core.wheels().iter().any(|wheel| wheel.rotation_rad != 0.0));
    let before = fingerprint(&core);
    let before_spins: [f32; 4] = std::array::from_fn(|index| core.wheels()[index].spin_rad_s);
    assert!(before_spins.iter().any(|spin| *spin != 0.0));

    let rotation = Quat::from_axis_angle(Vec3::new(0.1, 1.0, -0.05).normalize(), 0.6);
    let scaled = Quat::from_xyzw(
        rotation.x * 1.7,
        rotation.y * 1.7,
        rotation.z * 1.7,
        rotation.w * 1.7,
    );
    let chassis = ChassisSnapshot {
        com_world_m: Vec3::new(2.0, 1.0, -3.0),
        orientation: scaled,
        linear_velocity_world_mps: Vec3::new(-2.0, 0.5, -11.0),
        angular_velocity_world_radps: Vec3::new(0.03, -0.04, 0.05),
    };
    let normalized = scaled.normalize();
    let forward = normalized * Vec3::NEG_Z;
    let rolling_forward_speed = chassis.linear_velocity_world_mps.dot(forward);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("sync on rotated pose");
    for index in 0..4 {
        let expected_spin = rolling_forward_speed / core.geometry()[index].radius_m.max(0.05);
        assert_close(
            core.wheels()[index].spin_rad_s,
            expected_spin,
            1.0e-5,
            "pure rolling spin = forward speed / radius",
        );
    }
    let after = fingerprint(&core);
    assert_eq!(after.gear, before.gear);
    assert_eq!(after.rpm_bits, before.rpm_bits);
    assert_eq!(after.aero_bits, before.aero_bits);
    for index in 0..4 {
        let old = core.wheels()[index];
        let old_expected_from_before = &before.wheels_bits[index * 8..index * 8 + 8];
        let mut expected_bits = Vec::from(old_expected_from_before);
        expected_bits[0] = old.spin_rad_s.to_bits();
        assert_eq!(
            &after.wheels_bits[index * 8..index * 8 + 8],
            expected_bits.as_slice(),
            "wheel {index}: only spin bits may change"
        );
    }

    // 反方向行驶：前向速度为负 → spin 为负。
    let mut reverse_chassis = chassis;
    reverse_chassis.linear_velocity_world_mps = Vec3::new(0.5, -0.2, 9.0);
    let reverse_speed = reverse_chassis.linear_velocity_world_mps.dot(forward);
    assert!(reverse_speed < 0.0);
    core.sync_wheel_spin_to_rolling(&reverse_chassis)
        .expect("reverse sync");
    for index in 0..4 {
        let expected_spin = reverse_speed / core.geometry()[index].radius_m.max(0.05);
        assert!(expected_spin < 0.0);
        assert_close(
            core.wheels()[index].spin_rad_s,
            expected_spin,
            1.0e-5,
            "reverse rolling spin is signed",
        );
    }
}

// ---------------------------------------------------------------------------
// 规格 / 输入错误、有限值与事务性
// ---------------------------------------------------------------------------

fn assert_invalid_spec(spec: VehicleSpec, expected_message: &str) {
    let validation = validate_vehicle_spec(&spec);
    match validation {
        Err(DynamicsError::InvalidVehicleSpec(message)) => {
            assert_eq!(message, expected_message, "validate_vehicle_spec message");
        }
        other => panic!("expected InvalidVehicleSpec({expected_message:?}), got {other:?}"),
    }
    match VehicleDynamics::new(spec) {
        Err(DynamicsError::InvalidVehicleSpec(message)) => {
            assert_eq!(message, expected_message, "VehicleDynamics::new message");
        }
        Ok(_) => panic!("new must reject invalid spec: {expected_message}"),
        Err(other) => panic!("expected InvalidVehicleSpec({expected_message:?}), got {other:?}"),
    }
}

#[test]
fn validate_spec_rejects_each_rule_with_original_message() {
    let valid = VehicleSpec::default();
    assert_eq!(validate_vehicle_spec(&valid), Ok(()));
    assert!(VehicleDynamics::new(valid.clone()).is_ok());
    let mut empty_gears = VehicleSpec::default();
    empty_gears.engine.gear_ratios.clear();
    assert_eq!(validate_vehicle_spec(&empty_gears), Ok(()));
    assert!(VehicleDynamics::new(empty_gears).is_ok());

    // mass_kg 有限且 >0。
    let mut spec = VehicleSpec::default();
    spec.mass_kg = 0.0;
    assert_invalid_spec(spec, "mass_kg must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.mass_kg = f32::NAN;
    assert_invalid_spec(spec, "mass_kg must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.mass_kg = f32::INFINITY;
    assert_invalid_spec(spec, "mass_kg must be finite and positive");
    // cg_height_m 有限且 >0.05（边界值 0.05 不合法）。
    let mut spec = VehicleSpec::default();
    spec.cg_height_m = 0.05;
    assert_invalid_spec(spec, "cg_height_m must be finite and above 0.05 m");
    let mut spec = VehicleSpec::default();
    spec.cg_height_m = f32::INFINITY;
    assert_invalid_spec(spec, "cg_height_m must be finite and above 0.05 m");
    // max_steer_angle_deg 有限且 >=0。
    let mut spec = VehicleSpec::default();
    spec.max_steer_angle_deg = -1.0;
    assert_invalid_spec(spec, "max_steer_angle_deg must be finite and non-negative");
    let mut spec = VehicleSpec::default();
    spec.max_steer_angle_deg = f32::NAN;
    assert_invalid_spec(spec, "max_steer_angle_deg must be finite and non-negative");

    // 逐轮规则。
    let mut spec = VehicleSpec::default();
    spec.wheels[2].position.z = f32::NAN;
    assert_invalid_spec(spec, "wheel 2 position must be finite");
    let mut spec = VehicleSpec::default();
    spec.wheels[1].radius_m = 0.0;
    assert_invalid_spec(spec, "wheel 1 radius_m must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.wheels[1].radius_m = f32::INFINITY;
    assert_invalid_spec(spec, "wheel 1 radius_m must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.wheels[0].suspension.spring_rate_n_per_m = 0.0;
    assert_invalid_spec(
        spec,
        "wheel 0 spring_rate_n_per_m must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[0].suspension.spring_rate_n_per_m = f32::NAN;
    assert_invalid_spec(
        spec,
        "wheel 0 spring_rate_n_per_m must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[3].suspension.damper_bump_ns_per_m = -0.1;
    assert_invalid_spec(
        spec,
        "wheel 3 damper_bump_ns_per_m must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[3].suspension.damper_bump_ns_per_m = f32::NAN;
    assert_invalid_spec(
        spec,
        "wheel 3 damper_bump_ns_per_m must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[3].suspension.damper_rebound_ns_per_m = -1.0;
    assert_invalid_spec(
        spec,
        "wheel 3 damper_rebound_ns_per_m must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[3].suspension.damper_rebound_ns_per_m = f32::INFINITY;
    assert_invalid_spec(
        spec,
        "wheel 3 damper_rebound_ns_per_m must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.wheels[0].suspension.travel_m = 0.0;
    assert_invalid_spec(spec, "wheel 0 travel_m must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.wheels[0].suspension.travel_m = f32::NAN;
    assert_invalid_spec(spec, "wheel 0 travel_m must be finite and positive");

    // 轮胎规则。
    let mut spec = VehicleSpec::default();
    spec.tyres.peak_friction = -0.1;
    assert_invalid_spec(spec, "tyres.peak_friction must be finite and non-negative");
    let mut spec = VehicleSpec::default();
    spec.tyres.peak_friction = f32::INFINITY;
    assert_invalid_spec(spec, "tyres.peak_friction must be finite and non-negative");
    let mut spec = VehicleSpec::default();
    spec.tyres.lateral_peak_slip_deg = 0.0;
    assert_invalid_spec(
        spec,
        "tyres.lateral_peak_slip_deg must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.tyres.lateral_peak_slip_deg = f32::NAN;
    assert_invalid_spec(
        spec,
        "tyres.lateral_peak_slip_deg must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.tyres.longitudinal_peak_slip = -0.1;
    assert_invalid_spec(
        spec,
        "tyres.longitudinal_peak_slip must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.tyres.longitudinal_peak_slip = f32::INFINITY;
    assert_invalid_spec(
        spec,
        "tyres.longitudinal_peak_slip must be finite and positive",
    );
    let mut spec = VehicleSpec::default();
    spec.tyres.falloff_level = f32::NAN;
    assert_invalid_spec(spec, "tyres.falloff_level must be finite");
    let mut spec = VehicleSpec::default();
    spec.tyres.falloff_level = f32::INFINITY;
    assert_invalid_spec(spec, "tyres.falloff_level must be finite");

    // 发动机与传动规则。
    let mut spec = VehicleSpec::default();
    spec.engine.idle_rpm = 0.0;
    assert_invalid_spec(
        spec,
        "engine idle_rpm/redline_rpm must be finite with redline > idle > 0",
    );
    let mut spec = VehicleSpec::default();
    spec.engine.redline_rpm = spec.engine.idle_rpm;
    assert_invalid_spec(
        spec,
        "engine idle_rpm/redline_rpm must be finite with redline > idle > 0",
    );
    let mut spec = VehicleSpec::default();
    spec.engine.redline_rpm = f32::NAN;
    assert_invalid_spec(
        spec,
        "engine idle_rpm/redline_rpm must be finite with redline > idle > 0",
    );
    let mut spec = VehicleSpec::default();
    spec.engine.peak_torque_nm = -1.0;
    assert_invalid_spec(
        spec,
        "engine.peak_torque_nm must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.engine.peak_torque_nm = f32::NAN;
    assert_invalid_spec(
        spec,
        "engine.peak_torque_nm must be finite and non-negative",
    );
    let mut spec = VehicleSpec::default();
    spec.engine.gear_ratios.push(-1.0);
    assert_invalid_spec(spec, "engine.gear_ratios must all be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.engine.gear_ratios = vec![3.0, f32::NAN];
    assert_invalid_spec(spec, "engine.gear_ratios must all be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.engine.gear_ratios = vec![3.0, f32::INFINITY];
    assert_invalid_spec(spec, "engine.gear_ratios must all be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.engine.final_drive = 0.0;
    assert_invalid_spec(spec, "engine.final_drive must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.engine.final_drive = f32::NAN;
    assert_invalid_spec(spec, "engine.final_drive must be finite and positive");
    let mut spec = VehicleSpec::default();
    spec.brakes.max_torque_nm = -1.0;
    assert_invalid_spec(spec, "brakes.max_torque_nm must be finite and non-negative");
    let mut spec = VehicleSpec::default();
    spec.brakes.max_torque_nm = f32::NAN;
    assert_invalid_spec(spec, "brakes.max_torque_nm must be finite and non-negative");
    let mut spec = VehicleSpec::default();
    spec.brakes.front_share = f32::NAN;
    assert_invalid_spec(spec, "brakes.front_share must be finite");
    let mut spec = VehicleSpec::default();
    spec.brakes.front_share = f32::INFINITY;
    assert_invalid_spec(spec, "brakes.front_share must be finite");
    let mut spec = VehicleSpec::default();
    spec.drivetrain.efficiency = f32::NAN;
    assert_invalid_spec(spec, "drivetrain.efficiency must be finite");
    let mut spec = VehicleSpec::default();
    spec.drivetrain.efficiency = f32::INFINITY;
    assert_invalid_spec(spec, "drivetrain.efficiency must be finite");
}

#[test]
fn new_rejects_non_finite_compiled_geometry() {
    // 合法有限值：巨大质量与巨大弹簧率各自通过逐字段校验，但串联弹簧率溢出为 inf，
    // 静载压缩变成 inf/inf = NaN，从而命中“编译后几何必须有限”的检查。
    let mut spec = VehicleSpec::default();
    spec.mass_kg = f32::MAX;
    spec.tyres.spring_rate_n_per_m = 100_000.0;
    for wheel in &mut spec.wheels {
        wheel.suspension.spring_rate_n_per_m = f32::MAX;
    }
    assert_eq!(
        validate_vehicle_spec(&spec),
        Ok(()),
        "the hostile spec is still valid under the frozen field rules"
    );
    match VehicleDynamics::new(spec) {
        Err(DynamicsError::InvalidVehicleSpec(message)) => {
            assert_eq!(message, "compiled wheel geometry must be finite");
        }
        Ok(_) => panic!("non-finite compiled geometry must be rejected"),
        Err(other) => panic!("expected InvalidVehicleSpec for geometry, got {other:?}"),
    }
}

fn assert_snapshot_rejected(
    core: &mut VehicleDynamics,
    baseline: &CoreFingerprint,
    valid_hits: &[Option<WheelRayHit>; 4],
    snapshot: ChassisSnapshot,
    expected_message: &str,
) {
    let expected_error = DynamicsError::InvalidInput(expected_message.to_owned());
    let queries_error = core
        .wheel_ray_queries(&snapshot)
        .expect_err("bad snapshot must be rejected by wheel_ray_queries");
    assert_eq!(queries_error, expected_error);
    assert_eq!(
        &fingerprint(core),
        baseline,
        "wheel_ray_queries must not mutate on Err"
    );

    let state_error = core
        .vehicle_state(&snapshot)
        .expect_err("bad snapshot must be rejected by vehicle_state");
    assert_eq!(state_error, expected_error);
    assert_eq!(
        &fingerprint(core),
        baseline,
        "vehicle_state must not mutate on Err"
    );

    let sync_error = core
        .sync_wheel_spin_to_rolling(&snapshot)
        .expect_err("bad snapshot must be rejected by sync");
    assert_eq!(sync_error, expected_error);
    assert_eq!(&fingerprint(core), baseline, "sync must not mutate on Err");

    let input = DynamicsInput {
        chassis: snapshot,
        controls: Controls {
            throttle: 1.0,
            shift_up: true,
            ..Controls::default()
        },
        dt_s: DT,
        aero: AeroEnvironment::default(),
    };
    let solve_error = core
        .solve(&input, valid_hits)
        .expect_err("bad snapshot must be rejected by solve");
    assert_eq!(solve_error, expected_error);
    assert_eq!(
        &fingerprint(core),
        baseline,
        "solve must leave state (including shift edges) untouched on Err"
    );
}

#[test]
fn invalid_snapshot_errors_are_exact_and_transactional() {
    let spec = VehicleSpec::default();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    // 先跑几步让轮态、转速、气动合力都非默认。
    let initial_chassis = flat_chassis(&spec, 12.0);
    core.sync_wheel_spin_to_rolling(&initial_chassis)
        .expect("rolling sync");
    let _ = step_on_flat(
        &mut core,
        &initial_chassis,
        Controls {
            throttle: 0.5,
            steering: 0.2,
            ..Controls::default()
        },
    );
    let valid_chassis = flat_chassis(&spec, 12.0);
    let valid_hits = plane_hits(&core, &valid_chassis);
    assert!(valid_hits.iter().all(Option::is_some));
    assert_ne!(core.last_aero_force_world_n(), Vec3::ZERO);
    let baseline = fingerprint(&core);

    // 合法但非单位的四元数可用，且查询/状态都不改核心。
    let rotation = Quat::from_rotation_y(0.4);
    let scaled = Quat::from_xyzw(
        rotation.x * 3.0,
        rotation.y * 3.0,
        rotation.z * 3.0,
        rotation.w * 3.0,
    );
    let valid_scaled = ChassisSnapshot {
        com_world_m: Vec3::new(1.0, 2.0, 3.0),
        orientation: scaled,
        linear_velocity_world_mps: Vec3::new(-1.0, 0.5, 4.0),
        angular_velocity_world_radps: Vec3::new(0.1, 0.0, -0.2),
    };
    assert!(core.wheel_ray_queries(&valid_scaled).is_ok());
    let scaled_state = core
        .vehicle_state(&valid_scaled)
        .expect("non-unit finite quat is normalized");
    assert_eq!(scaled_state.orientation, scaled.normalize());
    assert_eq!(fingerprint(&core), baseline);

    // 位置非有限。
    let mut bad = valid_chassis;
    bad.com_world_m.x = f32::NAN;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis com_world_m must be finite",
    );
    let mut bad = valid_chassis;
    bad.com_world_m.y = f32::INFINITY;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis com_world_m must be finite",
    );
    // 线速度非有限。
    let mut bad = valid_chassis;
    bad.linear_velocity_world_mps.z = f32::INFINITY;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis linear_velocity_world_mps must be finite",
    );
    let mut bad = valid_chassis;
    bad.linear_velocity_world_mps.y = f32::NAN;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis linear_velocity_world_mps must be finite",
    );
    // 角速度非有限。
    let mut bad = valid_chassis;
    bad.angular_velocity_world_radps.y = f32::NAN;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis angular_velocity_world_radps must be finite",
    );
    let mut bad = valid_chassis;
    bad.angular_velocity_world_radps.x = f32::NEG_INFINITY;
    assert_snapshot_rejected(
        &mut core,
        &baseline,
        &valid_hits,
        bad,
        "chassis angular_velocity_world_radps must be finite",
    );
    // 姿态非有限 / 零长度 / 极小长度 / 长度平方溢出。
    for bad_orientation in [
        Quat::from_xyzw(0.0, 0.0, 0.0, f32::NAN),
        Quat::from_xyzw(f32::INFINITY, 0.0, 0.0, 0.0),
        Quat::from_xyzw(0.0, 0.0, 0.0, 0.0),
        Quat::from_xyzw(1.0e-7, 0.0, 0.0, 0.0),
        Quat::from_xyzw(1.0e30, 0.0, 0.0, 0.0),
    ] {
        let mut bad = valid_chassis;
        bad.orientation = bad_orientation;
        assert_snapshot_rejected(
            &mut core,
            &baseline,
            &valid_hits,
            bad,
            "chassis orientation must be finite with a finite non-zero norm",
        );
    }
}

#[test]
fn invalid_dt_and_hit_errors_are_transactional_and_do_not_consume_shift_edges() {
    let spec = no_aero_spec();
    let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let chassis = flat_chassis(&spec, 10.0);
    core.sync_wheel_spin_to_rolling(&chassis)
        .expect("rolling sync");
    let _ = step_on_flat(
        &mut core,
        &chassis,
        Controls {
            throttle: 0.6,
            steering: 0.15,
            ..Controls::default()
        },
    );
    let valid_hits = plane_hits(&core, &chassis);
    assert!(valid_hits.iter().all(Option::is_some));
    let baseline = fingerprint(&core);
    assert_eq!(core.gear(), 1);

    // dt 非有限或非正。
    for dt in [0.0_f32, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        let input = DynamicsInput {
            chassis,
            controls: Controls {
                throttle: 1.0,
                shift_up: true,
                ..Controls::default()
            },
            dt_s: dt,
            aero: AeroEnvironment::default(),
        };
        let error = core
            .solve(&input, &valid_hits)
            .expect_err("bad dt must fail");
        assert_eq!(
            error,
            DynamicsError::InvalidInput("dt_s must be finite and positive".to_owned()),
            "dt {dt}"
        );
        assert_eq!(
            &fingerprint(&core),
            &baseline,
            "bad dt must not mutate or consume the shift edge"
        );
    }

    let failing_controls = Controls {
        throttle: 1.0,
        shift_up: true,
        ..Controls::default()
    };
    // 非法 toi：负、NaN、±Inf；错误消息点名具体轮号。
    for (wheel_index, bad_toi) in [
        (2usize, -0.001_f32),
        (0, f32::NAN),
        (3, f32::INFINITY),
        (1, f32::NEG_INFINITY),
    ] {
        let mut hits = valid_hits;
        let mut hit = hits[wheel_index].expect("valid baseline hit");
        hit.toi_m = bad_toi;
        hits[wheel_index] = Some(hit);
        let input = default_input(chassis, failing_controls);
        let error = core.solve(&input, &hits).expect_err("bad toi must fail");
        assert_eq!(
            error,
            DynamicsError::InvalidInput(format!(
                "wheel {wheel_index} raycast hit toi_m must be finite and non-negative"
            )),
            "toi {bad_toi} at wheel {wheel_index}"
        );
        assert_eq!(
            &fingerprint(&core),
            &baseline,
            "bad toi must not mutate the core"
        );
    }
    // 非法法线：零向量、NaN、Inf、极小长度；错误消息点名具体轮号。
    for (wheel_index, bad_normal) in [
        (1usize, Vec3::ZERO),
        (2, Vec3::new(f32::NAN, 0.0, 0.0)),
        (3, Vec3::new(0.0, f32::INFINITY, 0.0)),
        (0, Vec3::new(1.0e-7, 0.0, 0.0)),
    ] {
        let mut hits = valid_hits;
        let mut hit = hits[wheel_index].expect("valid baseline hit");
        hit.normal_world = bad_normal;
        hits[wheel_index] = Some(hit);
        let input = default_input(chassis, failing_controls);
        let error = core.solve(&input, &hits).expect_err("bad normal must fail");
        assert_eq!(
            error,
            DynamicsError::InvalidInput(format!(
                "wheel {wheel_index} raycast hit normal_world must be finite and non-zero"
            )),
            "normal {bad_normal:?} at wheel {wheel_index}"
        );
        assert_eq!(
            &fingerprint(&core),
            &baseline,
            "bad normal must not mutate the core"
        );
    }

    // 以上失败调用都带着 shift_up=true，却没有消耗换挡沿：下一次合法调用仍能升挡。
    let mut non_unit_hits = valid_hits;
    for hit in non_unit_hits.iter_mut().flatten() {
        hit.normal_world = Vec3::new(0.0, 5.0, 0.0);
    }
    let input = default_input(chassis, failing_controls);
    let output = core
        .solve(&input, &non_unit_hits)
        .expect("valid call succeeds after failed attempts");
    assert_core_finite(&core, &output, "post-error recovery");
    assert_eq!(
        core.gear(),
        2,
        "the shift edge must fire on the first successful call"
    );
    assert_eq!(core.engine_rpm(), expected_engine_rpm(&spec, &core));
}

#[test]
fn non_finite_solve_result_is_rejected_atomically_and_recovers() {
    // 每项都通过规格校验，但接触时 mu*load 溢出，轮胎力/轮速产生非有限值。
    let mut spec = VehicleSpec::default();
    spec.mass_kg = f32::MAX;
    spec.tyres.peak_friction = f32::MAX;
    spec.drag_coefficient = 0.0;
    for wheel in &mut spec.wheels {
        wheel.suspension.spring_rate_n_per_m = f32::MAX;
    }
    assert_eq!(validate_vehicle_spec(&spec), Ok(()));
    let mut core = VehicleDynamics::new(spec.clone()).expect("geometry still clamps finite");
    assert!(core.geometry().iter().all(|geometry| {
        geometry.radius_m.is_finite()
            && geometry.rest_length_m.is_finite()
            && geometry.max_length_m.is_finite()
            && geometry.mount_local_m.is_finite()
    }));

    let chassis = flat_chassis(&spec, 0.0);
    // 先做一次合法离地求解（无接触、静止：没有力，数值全有限）。
    let valid_input = default_input(chassis, Controls::default());
    let valid_output = core
        .solve(&valid_input, &[None; 4])
        .expect("airborne extreme spec still solves finitely");
    assert_core_finite(&core, &valid_output, "extreme spec seed");
    let baseline = fingerprint(&core);

    // 平地上的接触求解在事务内算出非有限值 → Err(NonFinite)，且状态一字不改。
    let contact_hits = plane_hits(&core, &chassis);
    assert!(contact_hits.iter().all(Option::is_some));
    let failing_input = default_input(
        chassis,
        Controls {
            shift_up: true,
            ..Controls::default()
        },
    );
    let error = core
        .solve(&failing_input, &contact_hits)
        .expect_err("non-finite forces must reject the transaction");
    assert_eq!(error, DynamicsError::NonFinite);
    assert_eq!(
        &fingerprint(&core),
        &baseline,
        "NonFinite must roll back wheels, rpm, gear and shift edges"
    );
    assert_eq!(core.gear(), 1);

    // 失败后同一核心用合法（离地）输入继续：Ok，且失败调用没有消耗换挡沿。
    let recovering_input = default_input(
        chassis,
        Controls {
            shift_up: true,
            ..Controls::default()
        },
    );
    let recovered = core
        .solve(&recovering_input, &[None; 4])
        .expect("core recovers after NonFinite");
    assert_core_finite(&core, &recovered, "recovered solve");
    assert_eq!(
        core.gear(),
        2,
        "shift edge was not consumed by the failed call"
    );
    assert_eq!(core.engine_rpm(), expected_engine_rpm(&spec, &core));
    let next = core
        .solve(&default_input(chassis, Controls::default()), &[None; 4])
        .expect("normal call after recovery");
    assert_core_finite(&core, &next, "post-recovery normal solve");
}

#[test]
fn hostile_controls_are_clamped_and_results_stay_finite() {
    let spec = no_aero_spec();
    let chassis = flat_chassis(&spec, 12.0);
    let run = |controls: Controls| -> (VehicleDynamics, DynamicsOutput) {
        let mut core = VehicleDynamics::new(spec.clone()).expect("spec compiles");
        core.sync_wheel_spin_to_rolling(&chassis)
            .expect("rolling sync");
        let output = step_on_flat(&mut core, &chassis, controls);
        assert_core_finite(&core, &output, "controls sanitization");
        (core, output)
    };
    let assert_same = |a: (VehicleDynamics, DynamicsOutput),
                       b: (VehicleDynamics, DynamicsOutput),
                       label: &str| {
        assert_eq!(
            format!("{:?}", a.1),
            format!("{:?}", b.1),
            "{label}: outputs"
        );
        assert_eq!(
            fingerprint(&a.0).wheels_bits,
            fingerprint(&b.0).wheels_bits,
            "{label}: wheels"
        );
        assert_eq!(
            fingerprint(&a.0).wheels_debug,
            fingerprint(&b.0).wheels_debug,
            "{label}: wheels debug"
        );
        assert_eq!(a.0.gear(), b.0.gear(), "{label}: gear");
        assert_eq!(
            a.0.engine_rpm().to_bits(),
            b.0.engine_rpm().to_bits(),
            "{label}: rpm"
        );
        assert_eq!(
            fingerprint(&a.0).aero_bits,
            fingerprint(&b.0).aero_bits,
            "{label}: aero"
        );
    };

    // 每根轴非有限 → 视为无输入（不是满油门/满刹车），结果与默认输入逐位相同。
    let all_garbage = Controls {
        throttle: f32::NAN,
        brake: f32::INFINITY,
        clutch: f32::NAN,
        steering: f32::NEG_INFINITY,
        abs: true,
        tc: true,
        ..Controls::default()
    };
    assert_same(
        run(all_garbage),
        run(Controls::default()),
        "NaN/Inf axes behave as no input",
    );
    let another_garbage = Controls {
        throttle: f32::INFINITY,
        brake: f32::NEG_INFINITY,
        clutch: f32::NEG_INFINITY,
        steering: f32::NAN,
        ..Controls::default()
    };
    assert_same(
        run(another_garbage),
        run(Controls::default()),
        "+Inf throttle and -Inf brake behave as no input",
    );

    // 有限越界值正常夹紧到 [0,1]/[-1,1]；clutch/abs/tc/ers 被核心忽略。
    let wild = Controls {
        throttle: 3.0,
        brake: -2.0,
        clutch: 0.5,
        steering: -3.0,
        handbrake: false,
        shift_up: false,
        shift_down: false,
        drs: false,
        abs: true,
        tc: true,
        ers: ErsMode::Attack,
    };
    let explicit = Controls {
        throttle: 1.0,
        steering: -1.0,
        ..Controls::default()
    };
    assert_same(run(wild), run(explicit), "finite out-of-range axes clamp");

    // 合法范围内的小输入产生物理上有意义且有限的结果。
    let gentle = run(Controls {
        throttle: 0.35,
        brake: 0.1,
        steering: 0.2,
        handbrake: true,
        ..Controls::default()
    });
    assert_core_finite(&gentle.0, &gentle.1, "gentle mixed controls");
}

fn next_random_unit(state: &mut u64) -> f32 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*state >> 40) as u32) as f32 / ((1_u32 << 24) as f32)
}

fn random_range(state: &mut u64, low: f32, high: f32) -> f32 {
    low + (high - low) * next_random_unit(state)
}

fn random_signed(state: &mut u64, amplitude: f32) -> f32 {
    random_range(state, -amplitude, amplitude)
}

#[test]
fn scanned_valid_inputs_always_produce_finite_outputs() {
    let mut state = 0x5EED_2026_1226_u64;
    let aggregate_spec = aero_rich_spec(false);
    let mut tuned_spec = aero_rich_spec(true);
    tuned_spec.tyres.spring_rate_n_per_m = 150_000.0;
    tuned_spec.tyres.pressure_spring_gain_n_per_m = 8_000.0;
    tuned_spec.tyres.peak_friction = 1.6;
    tuned_spec.tyres.lateral_peak_slip_deg = 7.0;
    tuned_spec.tyres.longitudinal_peak_slip = 0.08;
    tuned_spec.tyres.falloff_level = 0.8;

    for case in 0..80_u32 {
        let spec = if case % 2 == 0 {
            aggregate_spec.clone()
        } else {
            tuned_spec.clone()
        };
        let mut core = VehicleDynamics::new(spec.clone()).expect("generated spec must compile");
        let axis_raw = Vec3::new(
            random_signed(&mut state, 1.0),
            random_signed(&mut state, 1.0),
            random_signed(&mut state, 1.0),
        );
        let axis = if axis_raw.length_squared() > 1.0e-6 {
            axis_raw.normalize()
        } else {
            Vec3::Y
        };
        let rotation = Quat::from_axis_angle(axis, random_range(&mut state, 0.0, 3.0));
        let scale = random_range(&mut state, 0.5, 2.0);
        let orientation = Quat::from_xyzw(
            rotation.x * scale,
            rotation.y * scale,
            rotation.z * scale,
            rotation.w * scale,
        );
        let chassis = ChassisSnapshot {
            com_world_m: Vec3::new(
                random_range(&mut state, -50.0, 50.0),
                random_range(&mut state, 0.2, 1.2),
                random_range(&mut state, -50.0, 50.0),
            ),
            orientation,
            linear_velocity_world_mps: Vec3::new(
                random_signed(&mut state, 30.0),
                random_signed(&mut state, 5.0),
                random_signed(&mut state, 40.0),
            ),
            angular_velocity_world_radps: Vec3::new(
                random_signed(&mut state, 2.0),
                random_signed(&mut state, 2.0),
                random_signed(&mut state, 2.0),
            ),
        };
        let queries = core
            .wheel_ray_queries(&chassis)
            .expect("generated snapshot is finite");
        let hits: [Option<WheelRayHit>; 4] = std::array::from_fn(|index| {
            if next_random_unit(&mut state) < 0.35 {
                return None;
            }
            let normal_raw = Vec3::new(
                random_signed(&mut state, 1.0),
                random_signed(&mut state, 1.0),
                random_signed(&mut state, 1.0),
            );
            let normal_world = if normal_raw.length_squared() > 1.0e-4 {
                normal_raw * random_range(&mut state, 0.2, 4.0)
            } else {
                Vec3::Y
            };
            Some(WheelRayHit {
                toi_m: queries[index].max_toi_m * next_random_unit(&mut state),
                normal_world,
            })
        });
        let controls = Controls {
            throttle: random_range(&mut state, 0.0, 1.2),
            brake: random_range(&mut state, 0.0, 1.2),
            steering: random_signed(&mut state, 1.2),
            handbrake: next_random_unit(&mut state) < 0.25,
            shift_up: next_random_unit(&mut state) < 0.15,
            shift_down: next_random_unit(&mut state) < 0.15,
            drs: next_random_unit(&mut state) < 0.5,
            ..Controls::default()
        };
        let env = AeroEnvironment {
            wind_world_mps: Vec3::new(
                random_signed(&mut state, 10.0),
                random_signed(&mut state, 2.0),
                random_signed(&mut state, 10.0),
            ),
            air_density_kg_m3: random_range(&mut state, 0.5, 1.6),
            drag_scale: random_range(&mut state, 0.5, 1.5),
            downforce_coefficient_override: if next_random_unit(&mut state) < 0.5 {
                0.0
            } else {
                random_range(&mut state, 0.0, 4.0)
            },
            dirty_air_exposure: random_range(&mut state, 0.0, 1.0),
        };
        let dt = random_range(&mut state, 1.0e-4, 0.02);
        let input = DynamicsInput {
            chassis,
            controls,
            dt_s: dt,
            aero: env,
        };
        let output = core
            .solve(&input, &hits)
            .unwrap_or_else(|error| panic!("case {case} moderate finite input failed: {error:?}"));
        assert_core_finite(&core, &output, &format!("scanned case {case}"));
        let state = core
            .vehicle_state(&chassis)
            .unwrap_or_else(|error| panic!("case {case} state failed: {error:?}"));
        assert!(
            state_all_finite(&state),
            "case {case}: state must be finite"
        );
        assert_eq!(state.gear, core.gear());
        assert_eq!(state.engine_rpm.to_bits(), core.engine_rpm().to_bits());
    }
}

#[test]
fn deterministic_replay_over_ninety_steps_is_bit_identical() {
    let mut spec = aero_rich_spec(false);
    spec.tyres.spring_rate_n_per_m = 140_000.0;
    spec.tyres.peak_friction = 1.55;
    spec.tyres.lateral_peak_slip_deg = 7.0;
    spec.tyres.longitudinal_peak_slip = 0.08;
    spec.tyres.falloff_level = 0.8;
    spec.drs.drag_reduction = 0.15;
    spec.drs.downforce_multiplier_open = 0.9;

    let mut core_a = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let mut core_b = VehicleDynamics::new(spec.clone()).expect("spec compiles");
    let mut unrelated_spec = VehicleSpec::default();
    unrelated_spec.mass_kg = 900.0;
    unrelated_spec.cg_height_m = 0.45;
    unrelated_spec.engine.gear_ratios = vec![2.5, 1.8, 1.3];
    let mut unrelated = VehicleDynamics::new(unrelated_spec).expect("unrelated spec compiles");
    let unrelated_chassis = ChassisSnapshot {
        com_world_m: Vec3::new(-3.0, 0.45, 5.0),
        orientation: Quat::from_rotation_y(0.2),
        linear_velocity_world_mps: Vec3::new(0.3, 0.0, -10.0),
        angular_velocity_world_radps: Vec3::new(0.0, 0.02, 0.0),
    };

    let mut gears_seen = BTreeSet::new();
    gears_seen.insert(core_a.gear());
    let mut max_rotation = 0.0_f32;
    let mut saw_shift_or_brake_forces = false;
    for step in 0..90_usize {
        let angle = step as f32;
        let yaw = 0.004 * angle;
        let pitch = 0.0015 * (angle * 0.11).sin();
        let roll = 0.001 * (angle * 0.07).cos();
        let base =
            Quat::from_rotation_y(yaw) * Quat::from_rotation_x(pitch) * Quat::from_rotation_z(roll);
        let scale = 1.0 + 0.01 * (step % 5) as f32;
        let orientation = Quat::from_xyzw(
            base.x * scale,
            base.y * scale,
            base.z * scale,
            base.w * scale,
        );
        let speed = if step < 30 {
            8.0 + step as f32 * 0.6
        } else if step < 60 {
            35.0
        } else {
            22.0
        };
        let chassis = ChassisSnapshot {
            com_world_m: Vec3::new(
                0.02 * angle,
                spec.cg_height_m + 0.004 * (angle * 0.2).sin(),
                -0.1 * angle,
            ),
            orientation,
            linear_velocity_world_mps: Vec3::new(
                0.6 * (angle * 0.17).sin(),
                0.05 * (angle * 0.29).cos(),
                -speed,
            ),
            angular_velocity_world_radps: Vec3::new(
                0.02 * (angle * 0.31).sin(),
                0.05 * (angle * 0.23).cos(),
                0.03 * (angle * 0.19).sin(),
            ),
        };
        let hits = plane_hits(&core_a, &chassis);
        let shift_up = matches!(step, 5 | 12 | 20 | 50..=52 | 80);
        let shift_down = matches!(step, 28 | 36 | 44 | 70);
        let handbrake = (65..=72).contains(&step);
        let throttle = if step < 30 {
            0.9
        } else if step < 60 {
            0.6
        } else if step < 79 {
            0.3
        } else {
            0.7
        };
        let brake = if (70..=78).contains(&step) {
            0.8
        } else if (33..=35).contains(&step) {
            0.25
        } else {
            0.0
        };
        let controls = Controls {
            throttle,
            brake,
            steering: 0.35 * (angle * 0.11).sin(),
            handbrake,
            shift_up,
            shift_down,
            drs: step >= 40,
            ..Controls::default()
        };
        let env = AeroEnvironment {
            wind_world_mps: Vec3::new(0.8 * (angle * 0.07).sin(), 0.0, 1.2),
            air_density_kg_m3: 1.15,
            drag_scale: 0.95 + 0.05 * (angle * 0.05).sin(),
            downforce_coefficient_override: 0.0,
            dirty_air_exposure: if step >= 40 { 0.2 } else { 0.0 },
        };
        let input = DynamicsInput {
            chassis,
            controls,
            dt_s: DT,
            aero: env,
        };

        // 在 A 与 B 之间交叉驱动一个完全无关的核心实例，不影响确定性。
        let unrelated_hits = plane_hits(&unrelated, &unrelated_chassis);
        let unrelated_output = unrelated
            .solve(
                &DynamicsInput {
                    chassis: unrelated_chassis,
                    controls: Controls {
                        throttle: 0.5,
                        steering: -0.2,
                        shift_up: step == 3,
                        ..Controls::default()
                    },
                    dt_s: DT,
                    aero: AeroEnvironment::default(),
                },
                &unrelated_hits,
            )
            .expect("unrelated core solve");
        assert_core_finite(&unrelated, &unrelated_output, "unrelated core");

        let output_a = core_a.solve(&input, &hits).expect("core A solve");
        let output_b = core_b.solve(&input, &hits).expect("core B solve");
        assert_core_finite(&core_a, &output_a, "determinism A");
        assert_core_finite(&core_b, &output_b, "determinism B");
        assert_eq!(
            format!("{output_a:?}"),
            format!("{output_b:?}"),
            "step {step}: outputs (forces with points + aero) must match bit for bit"
        );
        assert_eq!(
            format!("{:?}", core_a.wheels()),
            format!("{:?}", core_b.wheels()),
            "step {step}: wheel states must match bit for bit"
        );
        assert_eq!(
            fingerprint(&core_a).wheels_bits,
            fingerprint(&core_b).wheels_bits,
            "step {step}: wheel bits"
        );
        assert_eq!(core_a.gear(), core_b.gear(), "step {step}: gear");
        assert_eq!(
            core_a.engine_rpm().to_bits(),
            core_b.engine_rpm().to_bits(),
            "step {step}: rpm bits"
        );
        assert_eq!(
            core_a
                .last_aero_force_world_n()
                .to_array()
                .map(f32::to_bits),
            core_b
                .last_aero_force_world_n()
                .to_array()
                .map(f32::to_bits),
            "step {step}: last aero force bits"
        );
        assert_eq!(
            core_a
                .last_aero_force_world_n()
                .to_array()
                .map(f32::to_bits),
            output_a
                .aero
                .total_force_world_n
                .to_array()
                .map(f32::to_bits),
            "step {step}: last_aero tracks the output total"
        );
        gears_seen.insert(core_a.gear());
        max_rotation = max_rotation.max(core_a.wheels()[2].rotation_rad.abs());
        if brake > 0.0 || handbrake {
            saw_shift_or_brake_forces = true;
        }
    }
    assert_eq!(
        fingerprint(&core_a),
        fingerprint(&core_b),
        "final state fingerprints must be identical after 90 interleaved steps"
    );
    assert!(
        gears_seen.len() >= 4,
        "the replay should exercise several gears, got {gears_seen:?}"
    );
    assert!(
        max_rotation > 1.0,
        "driven wheels should accumulate rotation"
    );
    assert!(
        saw_shift_or_brake_forces,
        "the replay must include braking/handbrake phases"
    );
}
