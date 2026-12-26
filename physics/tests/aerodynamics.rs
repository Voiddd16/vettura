//! 共享气动求解器与标准大气的黑盒验收测试（t8 契约 T01–T15）。
//!
//! 期望值按冻结契约的公式独立计算；测试只经 `vettura_physics::aerodynamics`
//! 公开 API，不访问实现内部，也不修改 Jolt/world。

use glam::{Quat, Vec3};
use vettura_physics::aerodynamics::atmosphere::{
    air_density_kg_m3, legacy_exponential_density_kg_m3, standard_atmosphere,
};
use vettura_physics::aerodynamics::{
    AeroInput, AeroLoadKind, AeroOutput, AeroPointForce, AeroWheelInput,
    DRAG_APPLICATION_HEIGHT_ABOVE_COM_M, solve_aero,
};
use vettura_physics::spec::{AeroSpec, DrsSpec, VehicleSpec, WingSpec};

const FORCE_ABS: f64 = 2.0e-4;
const FORCE_REL: f64 = 1.0e-4;
const TORQUE_ABS: f64 = 2.0e-4;
const TORQUE_REL: f64 = 1.0e-4;
const DENSITY_ABS: f64 = 1.0e-6;
const DENSITY_REL: f64 = 1.0e-5;
const LOAD_FORCE_LIMIT_N: f64 = 1.0e9;
const TOTAL_FORCE_LIMIT_N: f64 = 1.0e12;
const TOTAL_TORQUE_LIMIT_NM: f64 = 1.0e15;

fn assert_close(actual: f32, expected: f64, abs_tol: f64, rel_tol: f64, label: &str) {
    let actual = f64::from(actual);
    let allowed = abs_tol + rel_tol * expected.abs();
    assert!(
        (actual - expected).abs() <= allowed,
        "{label}: actual {actual:.10e}, expected {expected:.10e}, allowed {allowed:.3e}"
    );
}

fn assert_force_vec(actual: Vec3, expected: [f64; 3], label: &str) {
    let components = actual.to_array();
    for axis in 0..3 {
        assert_close(
            components[axis],
            expected[axis],
            FORCE_ABS,
            FORCE_REL,
            &format!("{label} axis {axis}"),
        );
    }
}

fn assert_torque_vec(actual: Vec3, expected: [f64; 3], label: &str) {
    let components = actual.to_array();
    for axis in 0..3 {
        assert_close(
            components[axis],
            expected[axis],
            TORQUE_ABS,
            TORQUE_REL,
            &format!("{label} axis {axis}"),
        );
    }
}

fn assert_density(actual: f32, expected: f64, label: &str) {
    assert_close(actual, expected, DENSITY_ABS, DENSITY_REL, label);
}

fn is_finite_vec(vector: Vec3) -> bool {
    vector
        .to_array()
        .iter()
        .all(|component| component.is_finite())
}

fn force_magnitude(force: Vec3) -> f64 {
    let [x, y, z] = force.to_array().map(f64::from);
    (x * x + y * y + z * z).sqrt()
}

/// 对正常物理载荷检查 r×F、作用点关系与总和恒等（容差内）。
fn assert_consistent(out: &AeroOutput, com: Vec3, label: &str) {
    let mut summed_force = [0.0_f64; 3];
    let mut summed_torque = [0.0_f64; 3];
    for (index, load) in out.loads.iter().enumerate() {
        let name = format!("{label} load {index}");
        let r = load.point_offset_from_com_m.to_array().map(f64::from);
        let force = load.force_world_n.to_array().map(f64::from);
        let torque = [
            r[1] * force[2] - r[2] * force[1],
            r[2] * force[0] - r[0] * force[2],
            r[0] * force[1] - r[1] * force[0],
        ];
        assert_torque_vec(load.torque_about_com_world_nm, torque, &name);
        let point = load.point_world_m.to_array();
        for axis in 0..3 {
            assert_close(
                point[axis],
                f64::from(com.to_array()[axis]) + r[axis],
                FORCE_ABS,
                FORCE_REL,
                &format!("{name} point axis {axis}"),
            );
            summed_force[axis] += force[axis];
            summed_torque[axis] += f64::from(load.torque_about_com_world_nm.to_array()[axis]);
        }
    }
    assert_force_vec(
        out.total_force_world_n,
        summed_force,
        &format!("{label} total force"),
    );
    assert_torque_vec(
        out.total_torque_about_com_world_nm,
        summed_torque,
        &format!("{label} total torque"),
    );
}

fn assert_all_finite(out: &AeroOutput, label: &str) {
    assert!(
        is_finite_vec(out.total_force_world_n),
        "{label}: total force not finite: {:?}",
        out.total_force_world_n
    );
    assert!(
        is_finite_vec(out.total_torque_about_com_world_nm),
        "{label}: total torque not finite: {:?}",
        out.total_torque_about_com_world_nm
    );
    for component in out.total_force_world_n.to_array() {
        assert!(
            f64::from(component).abs() <= TOTAL_FORCE_LIMIT_N,
            "{label}: total force component {component} exceeds contract limit"
        );
    }
    for component in out.total_torque_about_com_world_nm.to_array() {
        assert!(
            f64::from(component).abs() <= TOTAL_TORQUE_LIMIT_NM,
            "{label}: total torque component {component} exceeds contract limit"
        );
    }
    for (index, load) in out.loads.iter().enumerate() {
        let name = format!("{label} load {index}");
        assert!(
            is_finite_vec(load.point_world_m),
            "{name}: point not finite"
        );
        assert!(
            is_finite_vec(load.point_offset_from_com_m),
            "{name}: offset not finite"
        );
        assert!(
            is_finite_vec(load.force_world_n),
            "{name}: force not finite"
        );
        assert!(
            is_finite_vec(load.torque_about_com_world_nm),
            "{name}: torque not finite"
        );
        let magnitude = force_magnitude(load.force_world_n);
        assert!(
            magnitude <= LOAD_FORCE_LIMIT_N * (1.0 + 1.0e-5),
            "{name}: force magnitude {magnitude} exceeds contract limit"
        );
    }
}

fn wheel(rest_length_m: f32, suspension_length_m: f32, mount_local_m: Vec3) -> AeroWheelInput {
    AeroWheelInput {
        suspension_length_m,
        rest_length_m,
        mount_local_m,
    }
}

fn mount_fl() -> Vec3 {
    Vec3::new(-0.75, 0.1, -1.3)
}

fn mount_fr() -> Vec3 {
    Vec3::new(0.75, 0.1, -1.3)
}

fn mount_rl() -> Vec3 {
    Vec3::new(-0.75, 0.1, 1.3)
}

fn mount_rr() -> Vec3 {
    Vec3::new(0.75, 0.1, 1.3)
}

fn neutral_wheels() -> [AeroWheelInput; 4] {
    [
        wheel(0.2, 0.2, mount_fl()),
        wheel(0.2, 0.2, mount_fr()),
        wheel(0.2, 0.2, mount_rl()),
        wheel(0.2, 0.2, mount_rr()),
    ]
}

/// 测试默认夹具：body Cd/FrA 与气动侧/downforce 皆为零，identity、无风、COM=(0,1,0)。
/// 各测试只覆写自己需要的字段；默认车 T01、阻力 T09 等显式设置 body Cd/A。
fn base_input<'a>(aero: &'a AeroSpec, drs: &'a DrsSpec) -> AeroInput<'a> {
    AeroInput {
        aero,
        drs,
        position_world_m: Vec3::new(0.0, 1.0, 0.0),
        orientation: Quat::IDENTITY,
        velocity_world_mps: Vec3::ZERO,
        wind_world_mps: Vec3::ZERO,
        air_density_kg_m3: 1.225,
        wheels: neutral_wheels(),
        drs_requested: false,
        drag_scale: 1.0,
        downforce_coefficient_override: 0.0,
        body_drag_coefficient: 0.0,
        frontal_area_m2: 0.0,
        dirty_air_exposure: 0.0,
    }
}

fn w1() -> WingSpec {
    WingSpec {
        chord_m: 0.5,
        span_m: 1.0,
        cl_gain: 0.25,
        cd_gain: 0.1,
        position: Vec3::new(0.0, -0.95, 0.0),
        angle_deg: 0.0,
        aoa_cl: vec![(0.0, 0.5), (5.0, 0.9), (10.0, 0.3)],
        gh_cl: vec![(0.0, 1.2), (0.05, 1.0), (0.20, 0.5)],
        aoa_cd: vec![(0.0, 0.2), (10.0, 0.6)],
        gh_cd: vec![(0.0, 0.9), (0.10, 1.0)],
    }
}

fn w2() -> WingSpec {
    WingSpec {
        chord_m: 0.5,
        span_m: 1.0,
        cl_gain: 0.25,
        cd_gain: 0.0,
        position: Vec3::ZERO,
        angle_deg: 0.0,
        aoa_cl: vec![(-10.0, -0.5), (0.0, 0.5), (10.0, 0.9)],
        gh_cl: vec![(0.0, 1.0), (10.0, 1.0)],
        aoa_cd: Vec::new(),
        gh_cd: Vec::new(),
    }
}

fn single_wing_aero(wing: WingSpec) -> AeroSpec {
    AeroSpec {
        downforce_coeff: 0.0,
        side_force_coeff: 0.0,
        dirty_air_loss: 0.0,
        wings: vec![wing],
        ..AeroSpec::default()
    }
}

fn w1_aero() -> AeroSpec {
    single_wing_aero(w1())
}

/// 仅下压力测试：保留 W1 的 Cl 表，去掉 Cd 表/gain，避免 Drag 干扰通道计数。
fn w1_downforce_aero() -> AeroSpec {
    let mut wing = w1();
    wing.aoa_cd.clear();
    wing.gh_cd.clear();
    wing.cd_gain = 0.0;
    single_wing_aero(wing)
}

fn w2_aero() -> AeroSpec {
    single_wing_aero(w2())
}

fn aggregate_aero(cl_area: f32) -> AeroSpec {
    AeroSpec {
        downforce_coeff: cl_area,
        front_bias: 0.4,
        ride_height_fade: 0.0,
        side_force_coeff: 0.0,
        dirty_air_loss: 0.0,
        wings: Vec::new(),
        ..AeroSpec::default()
    }
}

fn side_aero(coefficient: f32) -> AeroSpec {
    AeroSpec {
        downforce_coeff: 0.0,
        side_force_coeff: coefficient,
        center_of_pressure_m: 1.2,
        dirty_air_loss: 0.0,
        wings: Vec::new(),
        ..AeroSpec::default()
    }
}

fn load_by_kind(out: &AeroOutput, kind: AeroLoadKind) -> &AeroPointForce {
    out.loads
        .iter()
        .find(|load| load.kind == kind)
        .unwrap_or_else(|| panic!("missing load {kind:?}; found {:?}", out.loads))
}

#[derive(Debug, PartialEq, Eq)]
struct LoadBits {
    kind: AeroLoadKind,
    point_world_m: [u32; 3],
    point_offset_from_com_m: [u32; 3],
    force_world_n: [u32; 3],
    torque_about_com_world_nm: [u32; 3],
}

fn bits_of(out: &AeroOutput) -> Vec<LoadBits> {
    out.loads
        .iter()
        .map(|load| LoadBits {
            kind: load.kind,
            point_world_m: load.point_world_m.to_array().map(f32::to_bits),
            point_offset_from_com_m: load.point_offset_from_com_m.to_array().map(f32::to_bits),
            force_world_n: load.force_world_n.to_array().map(f32::to_bits),
            torque_about_com_world_nm: load.torque_about_com_world_nm.to_array().map(f32::to_bits),
        })
        .collect()
}

fn assert_bit_equal(left: &AeroOutput, right: &AeroOutput, label: &str) {
    assert_eq!(bits_of(left), bits_of(right), "{label}: load bits differ");
    assert_eq!(
        left.total_force_world_n.to_array().map(f32::to_bits),
        right.total_force_world_n.to_array().map(f32::to_bits),
        "{label}: total force bits differ"
    );
    assert_eq!(
        left.total_torque_about_com_world_nm
            .to_array()
            .map(f32::to_bits),
        right
            .total_torque_about_com_world_nm
            .to_array()
            .map(f32::to_bits),
        "{label}: total torque bits differ"
    );
}

#[test]
fn t01_default_vehicle_parity_only_body_drag() {
    let vehicle = VehicleSpec::default();
    assert_eq!(vehicle.aero.downforce_coeff, 0.0);
    assert!(vehicle.aero.wings.is_empty());
    assert_eq!(vehicle.aero.side_force_coeff, 0.0);
    assert!(!vehicle.drs.available);
    assert_eq!(vehicle.drag_coefficient, 0.35);
    assert_eq!(vehicle.frontal_area_m2, 1.8);

    let mut input = base_input(&vehicle.aero, &vehicle.drs);
    input.position_world_m = Vec3::new(1.5, 0.7, -2.0);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    input.body_drag_coefficient = vehicle.drag_coefficient;
    input.frontal_area_m2 = vehicle.frontal_area_m2;
    let out = solve_aero(&input);

    assert_eq!(out.loads.len(), 1);
    let drag = &out.loads[0];
    assert_eq!(drag.kind, AeroLoadKind::Drag);
    // CdA=.35*1.8=.63；.5*1.225*.63*30²=347.2875 N，方向与前进相反（+Z）。
    assert_force_vec(drag.force_world_n, [0.0, 0.0, 347.2875], "T01 drag");
    assert_force_vec(
        drag.point_offset_from_com_m,
        [0.0, f64::from(DRAG_APPLICATION_HEIGHT_ABOVE_COM_M), 0.0],
        "T01 drag r",
    );
    assert_force_vec(drag.point_world_m, [1.5, 0.9, -2.0], "T01 drag point");
    assert_torque_vec(
        drag.torque_about_com_world_nm,
        [69.4575, 0.0, 0.0],
        "T01 drag torque",
    );
    assert_consistent(&out, input.position_world_m, "T01");
}

#[test]
fn t02_low_and_high_speed_reference_smoothing() {
    // ClA=2；无 body drag / 侧力 / 尾流；轮无 fade。
    let aero = aggregate_aero(2.0);
    let drs = DrsSpec::default();
    // v, base = .5*rho*ClA*v²*S(v)，手工/独立脚本核算的参考值。
    let cases: [(f32, f64); 4] = [
        (1.0, 0.003_054_862_842_892_768_4),
        (5.0, 1.801_470_588_235_294_2),
        (30.0, 763.269_230_769_230_7),
        (80.0, 7_378.823_529_411_765),
    ];
    let mut actual_bases = Vec::new();
    for (speed, expected_base) in cases {
        let mut input = base_input(&aero, &drs);
        input.position_world_m = Vec3::new(0.0, 0.5, 0.0);
        input.velocity_world_mps = Vec3::new(0.0, 0.0, -speed);
        let out = solve_aero(&input);
        assert_eq!(
            out.loads.iter().map(|load| load.kind).collect::<Vec<_>>(),
            vec![
                AeroLoadKind::FrontAxleDownforce,
                AeroLoadKind::RearAxleDownforce
            ],
            "T02 v={speed}: 聚合轴载荷顺序/数量"
        );
        let front = &out.loads[0];
        let rear = &out.loads[1];
        assert_force_vec(
            front.force_world_n,
            [0.0, -expected_base * 0.4, 0.0],
            &format!("T02 v={speed} front"),
        );
        assert_force_vec(
            rear.force_world_n,
            [0.0, -expected_base * 0.6, 0.0],
            &format!("T02 v={speed} rear"),
        );
        assert_force_vec(
            out.total_force_world_n,
            [0.0, -expected_base, 0.0],
            &format!("T02 v={speed} total"),
        );
        let torque_x = expected_base * (0.6 * 1.3 - 0.4 * 1.3);
        assert_torque_vec(
            out.total_torque_about_com_world_nm,
            [torque_x, 0.0, 0.0],
            &format!("T02 v={speed} torque"),
        );
        assert_consistent(&out, input.position_world_m, "T02");
        actual_bases.push(-f64::from(out.total_force_world_n.y));
    }
    // v80/v5 的理论比远大于无平滑的 v² 比 256：平滑让高速段趋于饱和。
    let expected_ratio = 7_378.823_529_411_765_f64 / 1.801_470_588_235_294_2_f64;
    let raw_square_ratio = (80.0_f64 / 5.0_f64).powi(2);
    assert!(expected_ratio > raw_square_ratio * 15.0);
    let actual_ratio = actual_bases[3] / actual_bases[1];
    assert_close(
        actual_ratio as f32,
        expected_ratio,
        FORCE_REL,
        FORCE_REL,
        "T02 high/low ratio",
    );

    // 完全停车且无风：u=0，没有任何载荷，也没有 0/0。
    let mut parked = base_input(&aero, &drs);
    parked.velocity_world_mps = Vec3::ZERO;
    parked.wind_world_mps = Vec3::ZERO;
    let parked_out = solve_aero(&parked);
    assert!(parked_out.loads.is_empty());
    assert_eq!(parked_out.total_force_world_n, Vec3::ZERO);
    assert_eq!(parked_out.total_torque_about_com_world_nm, Vec3::ZERO);
}

#[test]
fn t03_per_wing_lut_ground_effect_and_stall() {
    let drs = DrsSpec::default();
    // ground_cases: (COM y, 期望下压力标量 N)。local y=-.95 → clearance=y_com-.95。
    let ground_cases: [(f32, f64); 4] = [
        (0.95, 396.012_931_034_482_73),
        (1.0, 330.010_775_862_069),
        (1.15, 165.005_387_931_034_48),
        (1.95, 165.005_387_931_034_48),
    ];
    let clearances: [f64; 4] = [0.0, 0.05, 0.20, 1.0];
    for ((com_y, expected_force), clearance) in ground_cases.into_iter().zip(clearances) {
        let aero = w1_downforce_aero();
        let mut input = base_input(&aero, &drs);
        input.position_world_m = Vec3::new(0.0, com_y, 0.0);
        input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
        let out = solve_aero(&input);
        assert_eq!(out.loads.len(), 1);
        assert_eq!(out.loads[0].kind, AeroLoadKind::Wing(0));
        assert_force_vec(
            out.loads[0].force_world_n,
            [0.0, -expected_force, 0.0],
            &format!("T03 clearance {clearance}"),
        );
        assert_force_vec(
            out.loads[0].point_world_m,
            [0.0, clearance, 0.0],
            &format!("T03 clearance {clearance} point"),
        );
        assert_force_vec(
            out.loads[0].point_offset_from_com_m,
            [0.0, -0.95, 0.0],
            "T03 wing r",
        );
        assert_torque_vec(
            out.loads[0].torque_about_com_world_nm,
            [0.0, 0.0, 0.0],
            "T03 pm",
        );
        assert_consistent(&out, input.position_world_m, "T03 ground");
    }

    // 固定 clearance=.05 m，仅改变安装角：0°→5° 增载，10° 落入失速段明显掉载。
    let stall_cases: [(f32, f64); 3] = [
        (0.0, 330.010_775_862_069),
        (5.0, 594.019_396_551_724_1),
        (10.0, 198.006_465_517_241_37),
    ];
    let mut actual: Vec<f64> = Vec::new();
    for (angle, expected_force) in stall_cases {
        let mut wing = w1();
        wing.angle_deg = angle;
        let aero = {
            let mut wing = wing;
            wing.aoa_cd.clear();
            wing.gh_cd.clear();
            wing.cd_gain = 0.0;
            single_wing_aero(wing)
        };
        let mut input = base_input(&aero, &drs);
        input.position_world_m = Vec3::new(0.0, 1.0, 0.0);
        input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
        let out = solve_aero(&input);
        assert_eq!(out.loads.len(), 1);
        let load = &out.loads[0];
        assert_eq!(load.kind, AeroLoadKind::Wing(0));
        assert_force_vec(
            load.force_world_n,
            [0.0, -expected_force, 0.0],
            &format!("T03 angle {angle}"),
        );
        actual.push(-f64::from(load.force_world_n.y));
        assert_consistent(&out, input.position_world_m, "T03 stall");
    }
    assert!(actual[1] > actual[0], "5° 应比 0° 产生更大下压力");
    assert!(actual[2] < actual[1], "10° 失速后应低于 5° 峰值");
    assert!(actual[2] < actual[0], "10° 失速后应低于 0°");
}

#[test]
fn t04_pitch_changes_aoa_and_down_axis_roll_does_not() {
    let aero = w2_aero();
    let drs = DrsSpec::default();
    let cases: [(f32, [f64; 3]); 3] = [
        (0.0, [0.0, -330.010_775_862_069, 0.0]),
        (10.0, [0.0, -584.994_907_163_771_1, -103.150_385_710_016_52]),
        (-10.0, [0.0, 324.997_170_646_539_6, -57.305_769_838_898_09]),
    ];
    for (degrees, expected_force) in cases {
        let mut input = base_input(&aero, &drs);
        input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
        input.orientation = Quat::from_rotation_x(degrees.to_radians());
        let out = solve_aero(&input);
        assert_eq!(out.loads.len(), 1);
        let load = &out.loads[0];
        assert_eq!(load.kind, AeroLoadKind::Wing(0));
        assert_force_vec(
            load.force_world_n,
            expected_force,
            &format!("T04 pitch {degrees}°"),
        );
        assert_force_vec(load.point_offset_from_com_m, [0.0, 0.0, 0.0], "T04 r=0");
        assert_torque_vec(load.torque_about_com_world_nm, [0.0, 0.0, 0.0], "T04 pm");
        assert_consistent(&out, input.position_world_m, "T04 pitch");
    }

    // 绕车体纵轴的滚转不改变 AoA；这里仅检查标量幅值仍为 0° 参考值。
    let mut rolled = base_input(&aero, &drs);
    rolled.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    rolled.orientation = Quat::from_rotation_z(15.0_f32.to_radians());
    let out = solve_aero(&rolled);
    assert_eq!(out.loads.len(), 1);
    assert_eq!(out.loads[0].kind, AeroLoadKind::Wing(0));
    assert_close(
        out.loads[0].force_world_n.length(),
        330.010_775_862_069,
        FORCE_ABS,
        FORCE_REL,
        "T04 roll invariant magnitude",
    );
    assert_consistent(&out, rolled.position_world_m, "T04 roll");
}

#[test]
fn t05_wing_action_point_torque_and_existing_axis_transform() {
    let drs = DrsSpec::default();
    let mut wing = w1();
    // AC 正向 +Z 为前；兼容变换只翻 Z → 物理局部 (0,-.95,-1.5)。
    wing.position = Vec3::new(0.0, -0.95, 1.5);
    wing.aoa_cd.clear();
    wing.gh_cd.clear();
    wing.cd_gain = 0.0;
    let aero = single_wing_aero(wing);
    let mut input = base_input(&aero, &drs);
    input.position_world_m = Vec3::new(0.0, 1.0, 0.0);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    let out = solve_aero(&input);

    assert_eq!(out.loads.len(), 1);
    let load = &out.loads[0];
    assert_eq!(load.kind, AeroLoadKind::Wing(0));
    assert_force_vec(load.point_offset_from_com_m, [0.0, -0.95, -1.5], "T05 r");
    assert_force_vec(load.point_world_m, [0.0, 0.05, -1.5], "T05 point");
    assert_force_vec(
        load.force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T05 force",
    );
    // r×F: r=(0,-.95,-1.5), F=(0,-330.01078,0) →
    // τx = r_y F_z - r_z F_y = -(-1.5)(-330.01078) = -495.01616 N·m。
    assert_torque_vec(
        load.torque_about_com_world_nm,
        [-495.016_163_793_103_5, 0.0, 0.0],
        "T05 torque",
    );
    assert_consistent(&out, input.position_world_m, "T05");
}

#[test]
fn t06_aggregate_axles_and_ride_height_fade() {
    let mut aero = aggregate_aero(2.0);
    aero.ride_height_fade = 0.5;
    let drs = DrsSpec::default();
    let mut input = base_input(&aero, &drs);
    input.position_world_m = Vec3::new(0.0, 0.5, 0.0);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    input.wheels = [
        wheel(0.2, 0.24, mount_fl()),
        wheel(0.2, 0.24, mount_fr()),
        wheel(0.2, 0.20, mount_rl()),
        wheel(0.2, 0.20, mount_rr()),
    ];
    let base = 763.269_230_769_230_7_f64;
    let front_clean = base * 0.4;
    let rear_expected = base * 0.6;
    let front_faded = front_clean * 0.9;
    let out = solve_aero(&input);

    assert_eq!(out.loads.len(), 2);
    assert_eq!(out.loads[0].kind, AeroLoadKind::FrontAxleDownforce);
    assert_eq!(out.loads[1].kind, AeroLoadKind::RearAxleDownforce);
    let front = &out.loads[0];
    let rear = &out.loads[1];
    assert_force_vec(front.force_world_n, [0.0, -front_faded, 0.0], "T06 front");
    assert_force_vec(rear.force_world_n, [0.0, -rear_expected, 0.0], "T06 rear");
    assert_force_vec(front.point_offset_from_com_m, [0.0, 0.1, -1.3], "T06 rF");
    assert_force_vec(rear.point_offset_from_com_m, [0.0, 0.1, 1.3], "T06 rR");
    assert_torque_vec(
        front.torque_about_com_world_nm,
        [-1.3 * front_faded, 0.0, 0.0],
        "T06 front torque",
    );
    assert_torque_vec(
        rear.torque_about_com_world_nm,
        [1.3 * rear_expected, 0.0, 0.0],
        "T06 rear torque",
    );
    assert_force_vec(
        out.total_force_world_n,
        [0.0, -(front_faded + rear_expected), 0.0],
        "T06 total force",
    );
    assert_torque_vec(
        out.total_torque_about_com_world_nm,
        [1.3 * (rear_expected - front_faded), 0.0, 0.0],
        "T06 total torque",
    );
    assert_consistent(&out, input.position_world_m, "T06 base");

    // 仅前轴向外伸展：FL=.24、FR=.20 → 平均 ext=.1 → fade=1-.5*.1=.95。
    let mut asymmetric = input;
    asymmetric.wheels[1] = wheel(0.2, 0.20, mount_fr());
    let out = solve_aero(&asymmetric);
    assert_eq!(out.loads.len(), 2);
    assert_force_vec(
        out.loads[0].force_world_n,
        [0.0, -(front_clean * 0.95), 0.0],
        "T06 asymmetric front",
    );
    assert_force_vec(
        out.loads[1].force_world_n,
        [0.0, -rear_expected, 0.0],
        "T06 asymmetric rear",
    );

    // 当前长度读到 0（无 snapshot）：ratio=1，无 fade，前轴回到 clean 值。
    let mut zero_length = input;
    zero_length.wheels[0] = wheel(0.2, 0.0, mount_fl());
    zero_length.wheels[1] = wheel(0.2, 0.0, mount_fr());
    let out = solve_aero(&zero_length);
    assert_force_vec(
        out.loads[0].force_world_n,
        [0.0, -front_clean, 0.0],
        "T06 zero length no fade",
    );

    // 压缩（当前长度小于 rest）不增加下压力：ratio<1 → ext=0 → fade=1。
    let mut compressed = input;
    compressed.wheels[0] = wheel(0.2, 0.18, mount_fl());
    compressed.wheels[1] = wheel(0.2, 0.18, mount_fr());
    let out = solve_aero(&compressed);
    assert_force_vec(
        out.loads[0].force_world_n,
        [0.0, -front_clean, 0.0],
        "T06 compression cannot add downforce",
    );

    // 大幅拉伸：ratio=4 → ext=3 → fade=1-.5*3=-.5 → 夹到 0。条目仍在、力为零。
    let mut over_extended = input;
    over_extended.wheels[0] = wheel(0.2, 0.80, mount_fl());
    over_extended.wheels[1] = wheel(0.2, 0.80, mount_fr());
    let out = solve_aero(&over_extended);
    assert_eq!(out.loads.len(), 2);
    assert_eq!(out.loads[0].kind, AeroLoadKind::FrontAxleDownforce);
    assert_force_vec(out.loads[0].force_world_n, [0.0, 0.0, 0.0], "T06 zero fade");
    assert_eq!(out.loads[1].kind, AeroLoadKind::RearAxleDownforce);
    assert_consistent(&out, over_extended.position_world_m, "T06 zero fade");

    // front_bias 越界被夹：负→0 全后轴（且不发射 Front）；>1→1 全前轴。
    let mut low_bias = aero.clone();
    low_bias.front_bias = -0.3;
    let mut bias_input = base_input(&low_bias, &drs);
    bias_input.position_world_m = Vec3::new(0.0, 0.5, 0.0);
    bias_input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    let out = solve_aero(&bias_input);
    assert_eq!(out.loads.len(), 1);
    assert_eq!(out.loads[0].kind, AeroLoadKind::RearAxleDownforce);
    assert_force_vec(out.loads[0].force_world_n, [0.0, -base, 0.0], "T06 bias<0");

    let mut high_bias = aero.clone();
    high_bias.front_bias = 2.0;
    let out = {
        let mut biased = base_input(&high_bias, &drs);
        biased.position_world_m = Vec3::new(0.0, 0.5, 0.0);
        biased.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
        solve_aero(&biased)
    };
    assert_eq!(out.loads.len(), 1);
    assert_eq!(out.loads[0].kind, AeroLoadKind::FrontAxleDownforce);
    assert_force_vec(out.loads[0].force_world_n, [0.0, -base, 0.0], "T06 bias>1");
}

#[test]
fn t07_aggregate_override_and_drag_branch_are_independent() {
    let aero = w1_aero();
    let drs = DrsSpec::default();
    let mut input = base_input(&aero, &drs);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    input.downforce_coefficient_override = 3.0;

    let out = solve_aero(&input);
    assert_eq!(
        out.loads.iter().map(|load| load.kind).collect::<Vec<_>>(),
        vec![
            AeroLoadKind::FrontAxleDownforce,
            AeroLoadKind::RearAxleDownforce,
            AeroLoadKind::Drag,
        ],
        "T07 override 走聚合下压力，但阻力仍是翼 CdA"
    );
    let total_down: f64 = out
        .loads
        .iter()
        .filter(|load| {
            matches!(
                load.kind,
                AeroLoadKind::FrontAxleDownforce | AeroLoadKind::RearAxleDownforce
            )
        })
        .map(|load| -f64::from(load.force_world_n.y))
        .sum();
    let expected_down = 3_960.129_310_344_827_4_f64;
    assert_close(
        total_down as f32,
        expected_down,
        FORCE_ABS,
        FORCE_REL,
        "T07 aggregate override downforce",
    );
    // 阻力仍来自 W1 的 CdA=.095，而非 body Cd·A。
    let drag = load_by_kind(&out, AeroLoadKind::Drag);
    assert_force_vec(
        drag.force_world_n,
        [0.0, 0.0, 145.46875],
        "T07 drag from wings",
    );
    assert_torque_vec(
        drag.torque_about_com_world_nm,
        [29.09375, 0.0, 0.0],
        "T07 drag torque",
    );
    assert_consistent(&out, input.position_world_m, "T07 override");

    // override=0 且 wings 非空 → 回到逐翼，仅 Wing(0)+Drag。
    input.downforce_coefficient_override = 0.0;
    let out = solve_aero(&input);
    assert_eq!(
        out.loads.iter().map(|load| load.kind).collect::<Vec<_>>(),
        vec![AeroLoadKind::Wing(0), AeroLoadKind::Drag]
    );
    assert_force_vec(
        out.loads[0].force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T07 per-wing restored",
    );
    assert_consistent(&out, input.position_world_m, "T07 restored");
}

#[test]
fn t08_wing_drag_drs_drag_scale_and_application_height() {
    let aero = w1_aero();
    let drs = DrsSpec {
        available: true,
        drag_reduction: 0.2,
        downforce_multiplier_open: 0.85,
    };
    let mut input = base_input(&aero, &drs);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    // body Cd·A 故意非零：有正翼 CdA 时必须完全由翼 CdA 替换，而非相加。
    input.body_drag_coefficient = 0.35;
    input.frontal_area_m2 = 1.8;

    let closed = solve_aero(&input);
    assert_eq!(
        closed
            .loads
            .iter()
            .map(|load| load.kind)
            .collect::<Vec<_>>(),
        vec![AeroLoadKind::Wing(0), AeroLoadKind::Drag]
    );
    let wing_closed = &closed.loads[0];
    let drag_closed = &closed.loads[1];
    assert_force_vec(
        wing_closed.force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T08 closed downforce",
    );
    assert_eq!(drag_closed.kind, AeroLoadKind::Drag);
    assert_force_vec(
        drag_closed.force_world_n,
        [0.0, 0.0, 145.46875],
        "T08 closed drag",
    );
    assert_force_vec(
        drag_closed.point_offset_from_com_m,
        [0.0, 0.2, 0.0],
        "T08 drag r",
    );
    assert_force_vec(drag_closed.point_world_m, [0.0, 1.2, 0.0], "T08 drag point");
    assert_torque_vec(
        drag_closed.torque_about_com_world_nm,
        [29.09375, 0.0, 0.0],
        "T08 closed drag torque",
    );
    assert_consistent(&closed, input.position_world_m, "T08 closed");

    // DRS 开：阻力 ×.8；downforce_multiplier_open=.85 不得被消费（下压力不变）。
    input.drs_requested = true;
    let open = solve_aero(&input);
    assert_force_vec(
        load_by_kind(&open, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T08 DRS must not alter downforce",
    );
    let drag_open = load_by_kind(&open, AeroLoadKind::Drag);
    assert_force_vec(drag_open.force_world_n, [0.0, 0.0, 116.375], "T08 DRS drag");
    assert_torque_vec(
        drag_open.torque_about_com_world_nm,
        [23.275, 0.0, 0.0],
        "T08 DRS drag torque",
    );
    assert_eq!(
        open.total_force_world_n.z, drag_open.force_world_n.z,
        "T08 DRS total z equals drag"
    );
    assert_consistent(&open, input.position_world_m, "T08 open");

    // drag_scale 2×（DRS 关），阻力精确加倍；原本的 downforce 不变。
    input.drs_requested = false;
    input.drag_scale = 2.0;
    let scaled = solve_aero(&input);
    assert_force_vec(
        load_by_kind(&scaled, AeroLoadKind::Drag).force_world_n,
        [0.0, 0.0, 290.9375],
        "T08 drag_scale 2",
    );
    assert_torque_vec(
        load_by_kind(&scaled, AeroLoadKind::Drag).torque_about_com_world_nm,
        [58.1875, 0.0, 0.0],
        "T08 drag_scale torque",
    );

    // drag_scale=0 直接关闭阻力；仍只有 Wing(0)，没有 Drag 条目。
    input.drag_scale = 0.0;
    let disabled = solve_aero(&input);
    assert_eq!(disabled.loads.len(), 1);
    assert_eq!(disabled.loads[0].kind, AeroLoadKind::Wing(0));
    assert_force_vec(
        load_by_kind(&disabled, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T08 scale0 keeps wing downforce",
    );
    assert_consistent(&disabled, input.position_world_m, "T08 scale0");
}

#[test]
fn t09_drag_fallback_and_relative_wind_vector() {
    let default_drs = DrsSpec::default();

    // (a) 无翼：聚合默认无下压，只有 body Cd·A=.5*1.0=.5 的阻力。
    let plain = AeroSpec::default();
    let mut plain_input = base_input(&plain, &default_drs);
    plain_input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    plain_input.body_drag_coefficient = 0.5;
    plain_input.frontal_area_m2 = 1.0;
    let out = solve_aero(&plain_input);
    assert_eq!(out.loads.len(), 1);
    assert_eq!(out.loads[0].kind, AeroLoadKind::Drag);
    assert_force_vec(out.loads[0].force_world_n, [0.0, 0.0, 275.625], "T09a drag");
    assert_torque_vec(
        out.loads[0].torque_about_com_world_nm,
        [55.125, 0.0, 0.0],
        "T09a torque",
    );
    assert_consistent(&out, plain_input.position_world_m, "T09a");

    // (b) wings 非空，但所有有效翼 CdA≤0 → 回退 body Cd=.35*1.8=.63。
    let mut zero_drag_wing = w1();
    zero_drag_wing.aoa_cd.clear();
    zero_drag_wing.gh_cd.clear();
    zero_drag_wing.cd_gain = 0.0;
    let zero_drag_aero = single_wing_aero(zero_drag_wing);
    let mut fallback = base_input(&zero_drag_aero, &default_drs);
    fallback.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    fallback.body_drag_coefficient = 0.35;
    fallback.frontal_area_m2 = 1.8;
    let out = solve_aero(&fallback);
    assert_eq!(
        out.loads.iter().map(|load| load.kind).collect::<Vec<_>>(),
        vec![AeroLoadKind::Wing(0), AeroLoadKind::Drag]
    );
    // 下压仍是逐翼 LUT 的值；只替换阻力来源。
    assert_force_vec(
        load_by_kind(&out, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T09b downforce unchanged",
    );
    let drag = load_by_kind(&out, AeroLoadKind::Drag);
    assert_force_vec(
        drag.force_world_n,
        [0.0, 0.0, 964.6875],
        "T09b fallback drag",
    );
    assert_torque_vec(
        drag.torque_about_com_world_nm,
        [192.9375, 0.0, 0.0],
        "T09b fallback torque",
    );
    assert_consistent(&out, fallback.position_world_m, "T09b");

    // (c) 合成相对风 (7,0,-25)：阻力沿完整相对风矢量反向，而不是只沿车头轴。
    let mut crosswind = base_input(&plain, &default_drs);
    crosswind.velocity_world_mps = Vec3::new(10.0, 0.0, -30.0);
    crosswind.wind_world_mps = Vec3::new(3.0, 0.0, -5.0);
    crosswind.body_drag_coefficient = 0.5;
    crosswind.frontal_area_m2 = 1.0;
    let out = solve_aero(&crosswind);
    assert_eq!(out.loads.len(), 1);
    let drag = &out.loads[0];
    assert_eq!(drag.kind, AeroLoadKind::Drag);
    assert_force_vec(
        drag.force_world_n,
        [-55.654_987_001_391, 0.0, 198.767_810_719_253_56],
        "T09c relative wind drag",
    );
    assert_close(
        drag.force_world_n.length(),
        206.4125,
        FORCE_ABS,
        FORCE_REL,
        "T09c drag magnitude .5 rho CdA u²",
    );
    assert_torque_vec(
        drag.torque_about_com_world_nm,
        [39.753_562_143_850_715, 0.0, 11.130_997_400_278_2],
        "T09c crosswind drag torque",
    );
    assert_consistent(&out, crosswind.position_world_m, "T09c");

    // 风以矢量差进入。静止 + 迎面风 (0,0,+30) 等价于无风、前进 (0,0,-30)；
    // 静止 + 同向风 (0,0,-30) 的相对风反向，阻力也反向；等速顺风时相对风为零。
    let mut stationary_headwind = base_input(&plain, &default_drs);
    stationary_headwind.wind_world_mps = Vec3::new(0.0, 0.0, 30.0);
    stationary_headwind.body_drag_coefficient = 0.5;
    stationary_headwind.frontal_area_m2 = 1.0;
    let equivalent = solve_aero(&stationary_headwind);
    assert_force_vec(
        equivalent.total_force_world_n,
        [0.0, 0.0, 275.625],
        "T09 v=0 wind=+30Z equals v=-30Z no wind",
    );
    let moving_no_wind =
        out_with_speed(&plain, &default_drs, Vec3::new(0.0, 0.0, -30.0), Vec3::ZERO);
    assert_bit_equal(&moving_no_wind, &equivalent, "T09 relative equivalence");

    let mut stationary_tailwind = stationary_headwind;
    stationary_tailwind.wind_world_mps = Vec3::new(0.0, 0.0, -30.0);
    let tail = solve_aero(&stationary_tailwind);
    assert_force_vec(
        tail.total_force_world_n,
        [0.0, 0.0, -275.625],
        "T09 v=0 wind=-30Z opposite relative wind",
    );

    let mut carried = stationary_headwind;
    carried.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    carried.wind_world_mps = Vec3::new(0.0, 0.0, -30.0);
    let no_relative_flow = solve_aero(&carried);
    assert!(no_relative_flow.loads.is_empty());
    assert_eq!(no_relative_flow.total_force_world_n, Vec3::ZERO);
}

fn out_with_speed(aero: &AeroSpec, drs: &DrsSpec, velocity: Vec3, wind: Vec3) -> AeroOutput {
    let mut input = base_input(aero, drs);
    input.velocity_world_mps = velocity;
    input.wind_world_mps = wind;
    input.body_drag_coefficient = 0.5;
    input.frontal_area_m2 = 1.0;
    solve_aero(&input)
}

#[test]
fn t10_side_force_restoring_moment_and_clamp() {
    let aero = side_aero(8.0);
    let drs = DrsSpec::default();
    let mut input = base_input(&aero, &drs);
    input.position_world_m = Vec3::new(2.0, 1.0, -3.0);
    input.velocity_world_mps = Vec3::new(3.0, 0.0, -30.0);

    let out = solve_aero(&input);
    assert_eq!(out.loads.len(), 1);
    let side = &out.loads[0];
    assert_eq!(side.kind, AeroLoadKind::SideForce);
    // side_forward=30，lateral=+3；小侧滑 |slip|<.5 用弧度本身。
    // magnitude=.5*1.225*8*30²*(30²/(30²+20²))=3053.076923 N。
    // Fside=-magnitude*.09966865249=-304.29606 N，方向 -X 对抗 +X 滑移。
    assert_force_vec(
        side.force_world_n,
        [-304.296_062_874_940_05, 0.0, 0.0],
        "T10 Fside",
    );
    assert_force_vec(
        side.point_offset_from_com_m,
        [0.0, 0.0, 1.2],
        "T10 r=past COM +Z",
    );
    assert_force_vec(side.point_world_m, [2.0, 1.0, -1.8], "T10 point");
    assert_torque_vec(
        side.torque_about_com_world_nm,
        [0.0, -365.155_275_449_928_07, 0.0],
        "T10 restoring yaw",
    );
    assert_consistent(&out, input.position_world_m, "T10 right slide");

    // 镜像向 -X 滑：侧力反向，横摆力矩反号 → 始终回正。
    input.velocity_world_mps = Vec3::new(-3.0, 0.0, -30.0);
    let mirrored = solve_aero(&input);
    assert_eq!(mirrored.loads.len(), 1);
    let side = &mirrored.loads[0];
    assert_eq!(side.kind, AeroLoadKind::SideForce);
    assert_force_vec(
        side.force_world_n,
        [304.296_062_874_940_05, 0.0, 0.0],
        "T10 mirrored Fside",
    );
    assert_torque_vec(
        side.torque_about_com_world_nm,
        [0.0, 365.155_275_449_928_07, 0.0],
        "T10 mirrored yaw",
    );
    assert_consistent(&mirrored, input.position_world_m, "T10 mirrored");

    // 低速同一 rho/coeff：smoothing 让侧力极小（用自身前进速度，非相对风）。
    input.velocity_world_mps = Vec3::new(0.2, 0.0, -5.0);
    let slow = solve_aero(&input);
    assert_eq!(slow.loads.len(), 1);
    let side = &slow.loads[0];
    assert_eq!(side.kind, AeroLoadKind::SideForce);
    assert_force_vec(
        side.force_world_n,
        [-0.288_081_716_035_472_4, 0.0, 0.0],
        "T10 slow Fside",
    );
    assert_torque_vec(
        side.torque_about_com_world_nm,
        [0.0, -0.345_698_059_242_566_86, 0.0],
        "T10 slow yaw",
    );
    assert_consistent(&slow, input.position_world_m, "T10 slow");

    // 纯横风静止：风向只通过阻力和密度进入，不直接产生侧力或偏航。
    input.velocity_world_mps = Vec3::ZERO;
    input.wind_world_mps = Vec3::new(20.0, 0.0, 0.0);
    let parked_crosswind = solve_aero(&input);
    assert!(parked_crosswind.loads.is_empty());
    assert_eq!(parked_crosswind.total_force_world_n, Vec3::ZERO);
    assert_eq!(parked_crosswind.total_torque_about_com_world_nm, Vec3::ZERO);

    // 倒车：side_forward=max(dot(v,f),0)=0，无侧力（保留原 max(0) 语义）。
    input.wind_world_mps = Vec3::ZERO;
    input.velocity_world_mps = Vec3::new(3.0, 0.0, 5.0);
    let reversing = solve_aero(&input);
    assert!(reversing.loads.is_empty());

    // 大侧滑：|slip|>=.5 走 sin(clamp±1.5)，不是线性弧度。
    input.velocity_world_mps = Vec3::new(30.0, 0.0, -30.0);
    let slipping = solve_aero(&input);
    let side = &slipping.loads[0];
    let slip = 30.0_f64.atan2(30.0);
    assert!(slip.abs() >= 0.5);
    let expected = -3_053.076_923_076_923_f64 * slip.sin();
    assert_force_vec(
        side.force_world_n,
        [expected, 0.0, 0.0],
        "T10 large slip uses sin",
    );
    assert_consistent(&slipping, input.position_world_m, "T10 large slip");

    // ±50 kN 硬限：coeff=100、前进100、横向20。raw≈-116254.6 N → -50000 N。
    let clamped_aero = side_aero(100.0);
    let mut clamped_input = base_input(&clamped_aero, &drs);
    clamped_input.position_world_m = Vec3::new(2.0, 1.0, -3.0);
    clamped_input.velocity_world_mps = Vec3::new(20.0, 0.0, -100.0);
    let clamped = solve_aero(&clamped_input);
    assert_eq!(clamped.loads.len(), 1);
    let side = &clamped.loads[0];
    assert_force_vec(
        side.force_world_n,
        [-50_000.0, 0.0, 0.0],
        "T10 clamp negative",
    );
    assert_torque_vec(
        side.torque_about_com_world_nm,
        [0.0, -60_000.0, 0.0],
        "T10 clamp torque",
    );
    clamped_input.velocity_world_mps = Vec3::new(-20.0, 0.0, -100.0);
    let clamped_mirror = solve_aero(&clamped_input);
    let side = &clamped_mirror.loads[0];
    assert_force_vec(
        side.force_world_n,
        [50_000.0, 0.0, 0.0],
        "T10 clamp positive",
    );
    assert_torque_vec(
        side.torque_about_com_world_nm,
        [0.0, 60_000.0, 0.0],
        "T10 clamp mirrored torque",
    );

    // dirty air、DRS、drag_scale 都不改变侧力。
    let mut dirty_aero = side_aero(8.0);
    dirty_aero.dirty_air_loss = 0.35;
    let drs_active = DrsSpec {
        available: true,
        drag_reduction: 0.5,
        downforce_multiplier_open: 0.85,
    };
    let mut dirty_input = base_input(&dirty_aero, &drs_active);
    dirty_input.position_world_m = Vec3::new(2.0, 1.0, -3.0);
    dirty_input.velocity_world_mps = Vec3::new(3.0, 0.0, -30.0);
    dirty_input.dirty_air_exposure = 1.0;
    dirty_input.drs_requested = true;
    dirty_input.drag_scale = 0.2;
    let unaffected = solve_aero(&dirty_input);
    assert_eq!(unaffected.loads.len(), 1);
    assert_eq!(unaffected.loads[0].kind, AeroLoadKind::SideForce);
    assert_force_vec(
        unaffected.loads[0].force_world_n,
        [-304.296_062_874_940_05, 0.0, 0.0],
        "T10 side unaffected by dirty/DRS/scale",
    );
}

#[test]
fn t11_dirty_air_reduces_downforce_only() {
    let mut aero = w1_aero();
    aero.dirty_air_loss = 0.35;
    aero.dirty_air_distance_m = 20.0;
    let drs = DrsSpec::default();
    let mut input = base_input(&aero, &drs);
    input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);

    // (exposure, 期望乘子)。NaN/越界按契约为清洁/夹紧。
    let cases: [(f32, f64); 6] = [
        (0.0, 1.0),
        (0.5, 0.825),
        (1.0, 0.65),
        (f32::NAN, 1.0),
        (2.0, 0.65),
        (-1.0, 1.0),
    ];
    let clean_force = 330.010_775_862_069_f64;
    let clean_drag = 145.46875_f64;
    for (exposure, expected_multiplier) in cases {
        input.dirty_air_exposure = exposure;
        let out = solve_aero(&input);
        let multiplier = f64::from(aero.dirty_air_multiplier(exposure));
        assert!(
            (multiplier - expected_multiplier).abs() <= 1.0e-6,
            "T11 fixture multiplier {multiplier} vs {expected_multiplier}"
        );
        let wing = load_by_kind(&out, AeroLoadKind::Wing(0));
        assert_force_vec(
            wing.force_world_n,
            [0.0, -clean_force * expected_multiplier, 0.0],
            &format!("T11 wing dirty exposure={exposure}"),
        );
        let drag = load_by_kind(&out, AeroLoadKind::Drag);
        assert_force_vec(
            drag.force_world_n,
            [0.0, 0.0, clean_drag],
            &format!("T11 drag unaffected exposure={exposure}"),
        );
        assert_consistent(&out, input.position_world_m, "T11 wing");
    }

    // 不同 dirty_air_distance_m 不影响纯求解器（距离在 world 计算 exposure 时使用）。
    input.dirty_air_exposure = 1.0;
    let mut far_reach = aero.clone();
    far_reach.dirty_air_distance_m = 500.0;
    let out_near = solve_aero(&input);
    let mut far_input = input;
    far_input.aero = &far_reach;
    let out_far = solve_aero(&far_input);
    assert_bit_equal(
        &out_near,
        &out_far,
        "T11 distance field must be inert in solver",
    );

    // 100% 损失且完全暴露：下压力标量变零，因此不发射 Wing；阻力仍在。
    let mut total_loss = aero.clone();
    total_loss.dirty_air_loss = 1.0;
    input.dirty_air_exposure = 1.0;
    input.aero = &total_loss;
    let out = solve_aero(&input);
    assert_eq!(
        out.loads.iter().map(|load| load.kind).collect::<Vec<_>>(),
        vec![AeroLoadKind::Drag]
    );
    assert_force_vec(
        out.loads[0].force_world_n,
        [0.0, 0.0, clean_drag],
        "T11 full loss drag",
    );

    // 聚合路径同样乘 dirty：clean total 763.26923 N，exposure=1 → .65×=496.125 N。
    let mut aggregate = aggregate_aero(2.0);
    aggregate.dirty_air_loss = 0.35;
    let mut aggregate_input = base_input(&aggregate, &drs);
    aggregate_input.position_world_m = Vec3::new(0.0, 0.5, 0.0);
    aggregate_input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    let clean = solve_aero(&aggregate_input);
    assert_close(
        -clean.total_force_world_n.y,
        763.269_230_769_230_7,
        FORCE_ABS,
        FORCE_REL,
        "T11 aggregate clean",
    );
    aggregate_input.dirty_air_exposure = 1.0;
    let dirty = solve_aero(&aggregate_input);
    assert_close(
        -dirty.total_force_world_n.y,
        496.125,
        FORCE_ABS,
        FORCE_REL,
        "T11 aggregate dirty",
    );
    aggregate_input.dirty_air_exposure = 0.5;
    let half = solve_aero(&aggregate_input);
    assert_close(
        -half.total_force_world_n.y,
        763.269_230_769_230_7 * 0.825,
        FORCE_ABS,
        FORCE_REL,
        "T11 aggregate half",
    );
}

#[test]
fn t12_standard_atmosphere_reference_values() {
    // (h m, T K, p Pa, rho kg/m³)。独立按 T0/p0/L/R/g 与等温平流层公式计算。
    let cases: [(f32, f64, f64, f64); 9] = [
        (0.0, 288.15, 101_325.0, 1.225),
        (1_000.0, 281.65, 89_874.562_9, 1.111_642_5),
        (2_000.0, 275.15, 79_495.201_9, 1.006_490_1),
        (4_500.0, 258.9, 57_728.300_1, 0.776_774_3),
        (5_000.0, 255.65, 54_019.888_2, 0.736_115_55),
        (10_000.0, 223.15, 26_436.242_6, 0.412_706_2),
        (11_000.0, 216.65, 22_632.040_1, 0.363_917_65),
        (12_000.0, 216.65, 19_330.382_5, 0.310_827_8),
        (20_000.0, 216.65, 5_474.877_4, 0.088_034_68),
    ];
    for (altitude, temperature, pressure, density) in cases {
        let sample = standard_atmosphere(altitude);
        assert_close(
            sample.temperature_k,
            temperature,
            0.01,
            1.0e-5,
            &format!("T12 T @ {altitude} m"),
        );
        assert_close(
            sample.pressure_pa,
            pressure,
            0.1,
            1.0e-5,
            &format!("T12 p @ {altitude} m"),
        );
        assert_density(
            sample.density_kg_m3,
            density,
            &format!("T12 rho @ {altitude} m"),
        );
    }
    // 等温层必须有随高度下降的气压/密度，而不是把 Tropopause 的值保持不变。
    let at_11k = standard_atmosphere(11_000.0);
    let at_12k = standard_atmosphere(12_000.0);
    assert_eq!(at_11k.temperature_k, at_12k.temperature_k);
    assert!(at_12k.pressure_pa < at_11k.pressure_pa);
    assert!(at_12k.density_kg_m3 < at_11k.density_kg_m3);

    // (h m, 实际气温 °C, QNH Pa, rho kg/m³)。
    let air_cases: [(f32, f32, f32, f64); 8] = [
        (0.0, 15.0, 101_325.0, 1.225),
        (0.0, 32.0, 101_325.0, 1.156_754_9),
        (0.0, -10.0, 101_325.0, 1.341_378_5),
        (0.0, 15.0, 100_000.0, 1.208_981_0),
        (2_000.0, 17.0, 101_325.0, 0.954_457_2),
        (4_500.0, -14.25, 101_325.0, 0.776_774_3),
        (4_500.0, -30.0, 101_325.0, 0.827_089_7),
        (4_500.0, 32.0, 101_325.0, 0.659_042_6),
    ];
    for (altitude, temperature_c, qnh_pa, density) in air_cases {
        let actual = air_density_kg_m3(altitude, temperature_c, qnh_pa);
        assert_density(
            actual,
            density,
            &format!("T12 air h={altitude} T={temperature_c} qnh={qnh_pa}"),
        );
    }

    // 同输入重复调用 bitwise 稳定。
    for altitude in [0.0_f32, 1_234.0, 11_000.0, 16_000.0] {
        let first = standard_atmosphere(altitude);
        let second = standard_atmosphere(altitude);
        assert_eq!(
            first.temperature_k.to_bits(),
            second.temperature_k.to_bits()
        );
        assert_eq!(first.pressure_pa.to_bits(), second.pressure_pa.to_bits());
        assert_eq!(
            first.density_kg_m3.to_bits(),
            second.density_kg_m3.to_bits()
        );
    }
    let first = air_density_kg_m3(2_000.0, 17.0, 99_000.0);
    let second = air_density_kg_m3(2_000.0, 17.0, 99_000.0);
    assert_eq!(first.to_bits(), second.to_bits());

    // 大气入口的非法/越界防护：全部有限、为正；回退/夹紧确定。
    assert_eq!(
        standard_atmosphere(f32::NAN).density_kg_m3.to_bits(),
        standard_atmosphere(0.0).density_kg_m3.to_bits()
    );
    assert_eq!(
        standard_atmosphere(f32::INFINITY).density_kg_m3.to_bits(),
        standard_atmosphere(0.0).density_kg_m3.to_bits()
    );
    assert_eq!(
        standard_atmosphere(-500.0).density_kg_m3.to_bits(),
        standard_atmosphere(0.0).density_kg_m3.to_bits()
    );
    assert_eq!(
        standard_atmosphere(50_000.0).density_kg_m3.to_bits(),
        standard_atmosphere(20_000.0).density_kg_m3.to_bits()
    );
    // 实际温度非有限回退 ISA 温度。
    assert_close(
        air_density_kg_m3(2_000.0, f32::NAN, 101_325.0),
        1.006_490_1,
        DENSITY_ABS,
        DENSITY_REL,
        "T12 nonfinite temperature falls back to ISA",
    );
    // QNH 非有限回退标准 101325 Pa。
    assert_eq!(
        air_density_kg_m3(2_000.0, 17.0, f32::INFINITY).to_bits(),
        air_density_kg_m3(2_000.0, 17.0, 101_325.0).to_bits()
    );
    // 有限极端温度/QNH 被夹紧而不是溢出；仍为正且有限。
    for (altitude, temperature, qnh) in [
        (f32::INFINITY, f32::NAN, f32::NEG_INFINITY),
        (-1.0e9, 1.0e9, 1.0e9),
        (1.0e9, -1.0e9, -1.0e9),
        (20_000.0, -273.15, 50_000.0),
        (0.0, 1_000.0, 120_000.0),
    ] {
        let density = air_density_kg_m3(altitude, temperature, qnh);
        assert!(
            density.is_finite() && density > 0.0,
            "T12 invalid atmosphere must stay finite positive: {density}"
        );
        let sample = standard_atmosphere(altitude);
        assert!(sample.temperature_k.is_finite() && sample.temperature_k > 0.0);
        assert!(sample.pressure_pa.is_finite() && sample.pressure_pa > 0.0);
        assert!(sample.density_kg_m3.is_finite() && sample.density_kg_m3 > 0.0);
    }
}

#[test]
fn t13_legacy_density_relationship_and_load_scaling() {
    let legacy_cases: [(f32, f64); 5] = [
        (0.0, 1.225),
        (1_000.0, 1.089_037_0),
        (2_000.0, 0.968_164_49),
        (4_500.0, 0.721_465_35),
        (10_000.0, 0.377_747_33),
    ];
    for (altitude, density) in legacy_cases {
        assert_density(
            legacy_exponential_density_kg_m3(1.225, altitude),
            density,
            &format!("T13 legacy @ {altitude} m"),
        );
    }
    // 新标准大气不是旧模型的别名：4500 m 相差 +7.666%，默认优化不能静默切换。
    let old_4500 = f64::from(legacy_exponential_density_kg_m3(1.225, 4_500.0));
    let isa_4500 = f64::from(standard_atmosphere(4_500.0).density_kg_m3);
    let ratio = isa_4500 / old_4500;
    assert_close(
        ratio as f32,
        1.076_66,
        1.0e-5,
        1.0e-5,
        "T13 ISA/legacy 4500m ratio",
    );
    assert_close(
        (ratio - 1.0) as f32,
        0.076_66,
        1.0e-5,
        1.0e-5,
        "T13 ISA 4500m uplift",
    );
    let sea_32 = f64::from(air_density_kg_m3(0.0, 32.0, 101_325.0));
    assert_close(
        (sea_32 / 1.225) as f32,
        0.944_29,
        1.0e-5,
        1.0e-5,
        "T13 hot sea-level ratio",
    );

    // legacy 自己的非法/越界回退：非有限 base→0（下限 .02），alt 非法→0，上限夹紧。
    assert_density(
        legacy_exponential_density_kg_m3(f32::NAN, 4_500.0),
        0.02,
        "T13 NaN base",
    );
    assert_eq!(
        legacy_exponential_density_kg_m3(1.225, f32::NAN).to_bits(),
        legacy_exponential_density_kg_m3(1.225, 0.0).to_bits()
    );
    assert_density(
        legacy_exponential_density_kg_m3(1.225, 1.0e9),
        0.377_747_33,
        "T13 alt clamp 10km",
    );
    assert_density(
        legacy_exponential_density_kg_m3(100.0, 0.0),
        5.0,
        "T13 base/density max clamp",
    );
    assert_density(
        legacy_exponential_density_kg_m3(0.0, 0.0),
        0.02,
        "T13 density min clamp",
    );

    // 求解器对输入 rho 线性：W1 v50 clean 在 rho=1.225 → 330.01078 N。
    let aero = w1_aero();
    let drs = DrsSpec::default();
    let cases: [(f32, f64); 3] = [
        (0.721_465_35, 194.360_28),
        (0.776_774_3, 209.260_31),
        (1.156_754_9, 311.625_78),
    ];
    for (density, expected_force) in cases {
        let mut input = base_input(&aero, &drs);
        input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
        input.air_density_kg_m3 = density;
        let out = solve_aero(&input);
        let wing = load_by_kind(&out, AeroLoadKind::Wing(0));
        assert_force_vec(
            wing.force_world_n,
            [0.0, -expected_force, 0.0],
            &format!("T13 load scales with rho={density}"),
        );
        // 阻力也随同一 ρ 线性。
        let drag = load_by_kind(&out, AeroLoadKind::Drag);
        assert_close(
            drag.force_world_n.z,
            145.46875 * f64::from(density) / 1.225,
            FORCE_ABS,
            FORCE_REL,
            "T13 drag density scaling",
        );
        assert_consistent(&out, input.position_world_m, "T13 density");
    }
}

fn all_channel_aero() -> AeroSpec {
    let mut aero = w1_aero();
    aero.side_force_coeff = 8.0;
    aero.center_of_pressure_m = 1.2;
    aero.dirty_air_loss = 0.35;
    aero
}

fn all_channel_drs() -> DrsSpec {
    DrsSpec {
        available: true,
        drag_reduction: 0.2,
        downforce_multiplier_open: 0.85,
    }
}

fn all_channel_input<'a>(aero: &'a AeroSpec, drs: &'a DrsSpec) -> AeroInput<'a> {
    let mut input = base_input(aero, drs);
    input.position_world_m = Vec3::new(1.0, 1.0, 0.5);
    input.velocity_world_mps = Vec3::new(3.0, 0.0, -40.0);
    input.wind_world_mps = Vec3::new(1.0, 0.0, 2.0);
    input.body_drag_coefficient = 0.35;
    input.frontal_area_m2 = 1.8;
    input.drs_requested = true;
    input.dirty_air_exposure = 0.7;
    input
}

#[test]
fn t14_invalid_inputs_stay_finite_and_use_documented_fallbacks() {
    let aero = all_channel_aero();
    let drs = all_channel_drs();
    let normal = all_channel_input(&aero, &drs);
    let normal_out = solve_aero(&normal);
    assert_all_finite(&normal_out, "T14 normal");
    assert_eq!(
        normal_out
            .loads
            .iter()
            .map(|load| load.kind)
            .collect::<Vec<_>>(),
        vec![
            AeroLoadKind::Wing(0),
            AeroLoadKind::Drag,
            AeroLoadKind::SideForce
        ],
        "T14 fixture must exercise every channel"
    );

    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        // 逐个标量输入字段注入非法值。
        let mut input = normal;
        input.air_density_kg_m3 = bad;
        let out = solve_aero(&input);
        assert_all_finite(&out, "T14 bad density");
        assert!(out.loads.is_empty(), "rho={bad} 应安全降为 0 → 无载荷");
        assert_eq!(out.total_force_world_n, Vec3::ZERO);

        input = normal;
        input.drag_scale = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad drag_scale");
        input = normal;
        input.downforce_coefficient_override = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad override");
        input = normal;
        input.body_drag_coefficient = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad body Cd");
        input = normal;
        input.frontal_area_m2 = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad frontal area");
        input = normal;
        input.dirty_air_exposure = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad exposure");
        // rho 非法 -> 0；若 override 也是 0/非法走逐翼；所有通道均被 rho 关闭。
        input = normal;
        input.air_density_kg_m3 = bad;
        input.dirty_air_exposure = bad;
        assert_all_finite(&solve_aero(&input), "T14 bad density+exposure");

        // 向量的任一非有限分量使整向量安全回退 ZERO。
        for axis in 0..3 {
            let mut values = normal.position_world_m.to_array();
            values[axis] = bad;
            input = normal;
            input.position_world_m = Vec3::from_array(values);
            let out = solve_aero(&input);
            assert_all_finite(&out, "T14 bad position component");
            let mut fallback = normal;
            fallback.position_world_m = Vec3::ZERO;
            assert_bit_equal(&out, &solve_aero(&fallback), "T14 position fallback zero");

            let mut values = normal.velocity_world_mps.to_array();
            values[axis] = bad;
            input = normal;
            input.velocity_world_mps = Vec3::from_array(values);
            let out = solve_aero(&input);
            assert_all_finite(&out, "T14 bad velocity component");
            let mut fallback = normal;
            fallback.velocity_world_mps = Vec3::ZERO;
            assert_bit_equal(&out, &solve_aero(&fallback), "T14 velocity fallback zero");

            let mut values = normal.wind_world_mps.to_array();
            values[axis] = bad;
            input = normal;
            input.wind_world_mps = Vec3::from_array(values);
            let out = solve_aero(&input);
            assert_all_finite(&out, "T14 bad wind component");
            let mut fallback = normal;
            fallback.wind_world_mps = Vec3::ZERO;
            assert_bit_equal(&out, &solve_aero(&fallback), "T14 wind fallback zero");
        }
        // 非法姿态回退 identity（normal 姿态即 identity）。
        for component in 0..4 {
            let mut components = [
                normal.orientation.x,
                normal.orientation.y,
                normal.orientation.z,
                normal.orientation.w,
            ];
            components[component] = bad;
            input = normal;
            input.orientation =
                Quat::from_xyzw(components[0], components[1], components[2], components[3]);
            let out = solve_aero(&input);
            assert_all_finite(&out, "T14 bad orientation component");
            assert_bit_equal(&out, &normal_out, "T14 orientation fallback identity");
        }
        // 零四元数（长度²≤1e-12）同样 identity。
        input = normal;
        input.orientation = Quat::from_xyzw(0.0, 0.0, 0.0, 0.0);
        assert_bit_equal(&solve_aero(&input), &normal_out, "T14 zero quat identity");

        // 每个轮的长度、rest、局部安装点非法：结果有限且不得产生 NaN/Inf。
        for index in 0..4 {
            for field in 0..3 {
                input = normal;
                match field {
                    0 => input.wheels[index].suspension_length_m = bad,
                    1 => input.wheels[index].rest_length_m = bad,
                    _ => input.wheels[index].mount_local_m.x = bad,
                }
                assert_all_finite(&solve_aero(&input), "T14 bad wheel field");
                input = normal;
                match field {
                    0 => input.wheels[index].suspension_length_m = bad,
                    1 => input.wheels[index].rest_length_m = bad,
                    _ => input.wheels[index].mount_local_m.z = bad,
                }
                assert_all_finite(&solve_aero(&input), "T14 bad wheel field z");
            }
        }

        // DRS：非有限 drag_reduction 按 0（不减阻）。与显式 reduction=0 输出位相同。
        let mut bad_drs = drs.clone();
        bad_drs.drag_reduction = bad;
        let bad_drs_input = all_channel_input(&aero, &bad_drs);
        let out = solve_aero(&bad_drs_input);
        assert_all_finite(&out, "T14 bad DRS reduction");
        let zero_drs = DrsSpec {
            available: true,
            drag_reduction: 0.0,
            downforce_multiplier_open: 0.85,
        };
        let zero_input = all_channel_input(&aero, &zero_drs);
        assert_bit_equal(
            &out,
            &solve_aero(&zero_input),
            "T14 DRS nonfinite reduction -> 0",
        );

        // 气动规格标量：逐翼路径上实际使用的字段 + 聚合路径字段。
        let mut bad_aero = aero.clone();
        bad_aero.side_force_coeff = bad;
        assert_all_finite(
            &solve_aero(&all_channel_input(&bad_aero, &drs)),
            "T14 bad side coeff",
        );
        let mut bad_aero = aero.clone();
        bad_aero.center_of_pressure_m = bad;
        assert_all_finite(
            &solve_aero(&all_channel_input(&bad_aero, &drs)),
            "T14 bad COP",
        );
        let mut bad_aero = aero.clone();
        bad_aero.dirty_air_loss = bad;
        assert_all_finite(
            &solve_aero(&all_channel_input(&bad_aero, &drs)),
            "T14 bad dirty loss",
        );
        let mut bad_aero = aero.clone();
        bad_aero.downforce_coeff = bad;
        assert_all_finite(
            &solve_aero(&all_channel_input(&bad_aero, &drs)),
            "T14 bad ClA",
        );
        let mut bad_aero = aero.clone();
        bad_aero.front_bias = bad;
        bad_aero.ride_height_fade = bad;
        bad_aero.downforce_coeff = 2.0;
        bad_aero.wings.clear();
        let bad_aggregate_input = all_channel_input(&bad_aero, &drs);
        assert_all_finite(
            &solve_aero(&bad_aggregate_input),
            "T14 bad aggregate scalars",
        );

        // 逐翼规格与四张表：任一坏值/非单调表整表无效并走 gain/gh=1 回退；仍旧有限。
        for field in 0..11 {
            let mut bad_aero = aero.clone();
            let wing = bad_aero.wings.first_mut().expect("fixture wing");
            match field {
                0 => wing.chord_m = bad,
                1 => wing.span_m = bad,
                2 => wing.cl_gain = bad,
                3 => wing.cd_gain = bad,
                4 => wing.angle_deg = bad,
                5 => wing.position.x = bad,
                6 => wing.position.y = bad,
                7 => wing.position.z = bad,
                8 => wing.aoa_cl[1].1 = bad,
                9 => wing.aoa_cd[1].1 = bad,
                _ => wing.gh_cd[1].1 = bad,
            }
            assert_all_finite(
                &solve_aero(&all_channel_input(&bad_aero, &drs)),
                &format!("T14 bad wing field {field}"),
            );
        }
        let mut bad_gh = aero.clone();
        bad_gh.wings[0].gh_cl[1].0 = bad;
        assert_all_finite(
            &solve_aero(&all_channel_input(&bad_gh, &drs)),
            "T14 bad gh_cl x",
        );
    }

    // 具体回退参考：AoA LUT 含 NaN → 使用 cl_gain=.25；clearance=.05 gh=1，A=.5 →
    // ClA=.125，v50 → 165.00539 N（正常有效 LUT 为 330.01078 N）。
    let mut broken_cl = w1_aero();
    broken_cl.wings[0].aoa_cl[1].1 = f32::NAN;
    let drs_default = DrsSpec::default();
    let mut broken_input = base_input(&broken_cl, &drs_default);
    broken_input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    let out = solve_aero(&broken_input);
    assert_all_finite(&out, "T14 broken aoa_cl");
    assert_force_vec(
        load_by_kind(&out, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -165.005_387_931_034_48, 0.0],
        "T14 gain fallback on broken aoa_cl",
    );

    // 非单调（有限但乱序）表同样整表无效。
    let mut unsorted_cl = w1_aero();
    unsorted_cl.wings[0].aoa_cl = vec![(0.0, 0.5), (10.0, 0.3), (5.0, 0.9)];
    let out = solve_aero(&{
        let mut i = broken_input;
        i.aero = &unsorted_cl;
        i
    });
    assert_all_finite(&out, "T14 nonmonotonic aoa_cl");
    assert_force_vec(
        load_by_kind(&out, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -165.005_387_931_034_48, 0.0],
        "T14 nonmonotonic table invalid",
    );

    // gh_cl 无效 → 乘子回退 1.0：clearance=.20 时原有效表乘 .5（165.00539 N），
    // 坏表则 Cl=.5 × 1 × A=.5 →ClA=.25 →330.01078 N。
    let mut broken_gh = w1_aero();
    broken_gh.wings[0].gh_cl = vec![(0.0, 1.0), (0.2, -1.0)]; // 负乘子有限，非“坏”但会反向
    let mut neg_gh = base_input(&broken_gh, &drs_default);
    neg_gh.position_world_m = Vec3::new(0.0, 1.15, 0.0);
    neg_gh.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    let out = solve_aero(&neg_gh);
    assert_all_finite(&out, "T14 negative gh multiplier remains finite");
    assert_force_vec(
        load_by_kind(&out, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, 330.010_775_862_069, 0.0],
        "T14 negative gh may produce upward load",
    );
    let mut malformed_gh = w1_aero();
    malformed_gh.wings[0].gh_cl[1].1 = f32::NAN;
    let mut gh_input = base_input(&malformed_gh, &drs_default);
    gh_input.position_world_m = Vec3::new(0.0, 1.15, 0.0);
    gh_input.velocity_world_mps = Vec3::new(0.0, 0.0, -50.0);
    let out = solve_aero(&gh_input);
    assert_all_finite(&out, "T14 broken gh_cl");
    assert_force_vec(
        load_by_kind(&out, AeroLoadKind::Wing(0)).force_world_n,
        [0.0, -330.010_775_862_069, 0.0],
        "T14 broken gh_cl falls back to multiplier 1",
    );

    // 聚合 fade：非有限 length/rest 不产生 NaN，按无 fade。
    let mut agg = aggregate_aero(2.0);
    agg.ride_height_fade = 0.5;
    let mut agg_input = base_input(&agg, &drs_default);
    agg_input.position_world_m = Vec3::new(0.0, 0.5, 0.0);
    agg_input.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    agg_input.wheels[0] = wheel(0.2, 0.24, mount_fl());
    agg_input.wheels[1] = wheel(0.2, 0.24, mount_fr());
    let faded = solve_aero(&agg_input);
    agg_input.wheels[0].suspension_length_m = f32::NAN;
    agg_input.wheels[1].suspension_length_m = f32::INFINITY;
    let bad_lengths = solve_aero(&agg_input);
    assert_all_finite(&bad_lengths, "T14 nonfinite lengths");
    assert_close(
        -bad_lengths.total_force_world_n.y,
        763.269_230_769_230_7,
        FORCE_ABS,
        FORCE_REL,
        "T14 nonfinite lengths treated as rest/no fade",
    );
    agg_input.wheels[0] = wheel(0.2, 0.24, mount_fl());
    agg_input.wheels[1] = wheel(f32::NAN, 0.24, mount_fr());
    let bad_rest = solve_aero(&agg_input);
    assert_all_finite(&bad_rest, "T14 nonfinite rest");
    assert!(bad_rest.total_force_world_n.is_finite());
    assert!(faded.total_force_world_n.is_finite());

    // 极大但有限的病态输入：夹紧后仍有限，且每载荷/总和不超过契约饱和上界。
    let mut extreme_aero = aggregate_aero(f32::MAX);
    extreme_aero.front_bias = f32::MAX;
    extreme_aero.ride_height_fade = 1.0;
    extreme_aero.side_force_coeff = f32::MAX;
    extreme_aero.center_of_pressure_m = f32::MAX;
    extreme_aero.dirty_air_loss = 0.0;
    let mut extreme = base_input(&extreme_aero, &drs_default);
    extreme.position_world_m = Vec3::new(f32::MAX, f32::MAX, f32::MIN);
    extreme.velocity_world_mps = Vec3::new(f32::MAX, f32::MAX, f32::MIN);
    extreme.wind_world_mps = Vec3::new(-1_000.0, -1_000.0, -1_000.0);
    extreme.air_density_kg_m3 = f32::MAX;
    extreme.drag_scale = f32::MAX;
    extreme.body_drag_coefficient = f32::MAX;
    extreme.frontal_area_m2 = f32::MAX;
    extreme.dirty_air_exposure = f32::MAX;
    extreme.drs_requested = true;
    extreme.wheels[0] = wheel(-f32::MAX, f32::MAX, Vec3::new(f32::MAX, f32::NAN, f32::MIN));
    extreme.wheels[1] = wheel(f32::MAX, f32::MAX, Vec3::new(f32::MAX, f32::MAX, f32::MAX));
    extreme.wheels[2] = wheel(f32::MAX, f32::MAX, Vec3::new(f32::MAX, f32::MAX, f32::MAX));
    extreme.wheels[3] = wheel(f32::MAX, f32::MAX, Vec3::new(f32::MAX, f32::MAX, f32::MAX));
    let out = solve_aero(&extreme);
    assert_all_finite(&out, "T14 extreme aggregate");
    assert!(out.total_force_world_n.is_finite());
    assert!(out.total_torque_about_com_world_nm.is_finite());
    let again = solve_aero(&extreme);
    assert_bit_equal(&out, &again, "T14 extreme deterministic");

    // 逐翼极大表值/速度：force/moment 饱和不溢出。
    let mut extreme_wing = w2_aero();
    extreme_wing.wings[0].aoa_cl[2].1 = f32::MAX;
    extreme_wing.wings[0].cd_gain = f32::MAX;
    extreme_wing.wings[0].aoa_cd.clear();
    extreme_wing.side_force_coeff = f32::MAX;
    extreme_wing.center_of_pressure_m = f32::MAX;
    let mut extreme_input = base_input(&extreme_wing, &drs_default);
    extreme_input.position_world_m = Vec3::new(0.0, 1.0, 0.0);
    extreme_input.orientation = Quat::from_rotation_x(10.0_f32.to_radians());
    extreme_input.velocity_world_mps = Vec3::new(1_000.0, 1_000.0, -1_000.0);
    extreme_input.wind_world_mps = Vec3::new(-1_000.0, -1_000.0, -1_000.0);
    extreme_input.air_density_kg_m3 = f32::MAX;
    extreme_input.drag_scale = f32::MAX;
    extreme_input.frontal_area_m2 = f32::MAX;
    extreme_input.body_drag_coefficient = f32::MAX;
    let out = solve_aero(&extreme_input);
    assert_all_finite(&out, "T14 extreme wing");
    assert!(out.total_force_world_n.is_finite());
    assert!(out.total_torque_about_com_world_nm.is_finite());
}

#[test]
fn t15_repeated_runs_are_bit_identical() {
    let aero = all_channel_aero();
    let drs = all_channel_drs();
    let normal = all_channel_input(&aero, &drs);
    let baseline = solve_aero(&normal);
    let baseline_bits = bits_of(&baseline);
    assert_eq!(baseline.loads.len(), 3);
    assert_all_finite(&baseline, "T15 baseline");
    assert_consistent(&baseline, normal.position_world_m, "T15 baseline");

    // 另一辆车的输入用于穿插调用，证明无跨调用残留状态。
    let default_vehicle = VehicleSpec::default();
    let mut other = base_input(&default_vehicle.aero, &default_vehicle.drs);
    other.velocity_world_mps = Vec3::new(0.0, 0.0, -30.0);
    other.body_drag_coefficient = default_vehicle.drag_coefficient;
    other.frontal_area_m2 = default_vehicle.frontal_area_m2;
    let other_out = solve_aero(&other);

    for iteration in 0..1_000 {
        let _ = solve_aero(&other);
        let out = solve_aero(&normal);
        assert_eq!(
            bits_of(&out),
            baseline_bits,
            "T15 normal iteration {iteration}"
        );
        assert_bit_equal(&out, &baseline, "T15 bit equality");
    }
    for _ in 0..100 {
        let out_other = solve_aero(&other);
        assert_bit_equal(&out_other, &other_out, "T15 other input");
    }

    // 非法输入的重复调用也完全确定（NaN/Inf 只出现在输入，不出现在输出位型）。
    let mut invalid = normal;
    invalid.air_density_kg_m3 = f32::NAN;
    invalid.position_world_m = Vec3::new(f32::NAN, f32::INFINITY, f32::NEG_INFINITY);
    invalid.orientation = Quat::from_xyzw(f32::NAN, 0.0, f32::INFINITY, 1.0);
    invalid.wheels[0].suspension_length_m = f32::NAN;
    invalid.wheels[1].rest_length_m = f32::INFINITY;
    invalid.dirty_air_exposure = f32::NAN;
    let invalid_baseline = solve_aero(&invalid);
    assert_all_finite(&invalid_baseline, "T15 invalid baseline");
    for _ in 0..1_000 {
        let out = solve_aero(&invalid);
        assert_bit_equal(&out, &invalid_baseline, "T15 invalid repeat");
    }

    // 风序列确定性：同一脚本化输入列表逐次求解得到相同序列（求解器无内部时间）。
    let wind_sequence = [
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(3.0, 0.0, -2.0),
        Vec3::new(-5.0, 0.5, 1.0),
        Vec3::new(0.0, 0.0, 0.0),
    ];
    let run_script = || -> Vec<AeroOutput> {
        wind_sequence
            .iter()
            .map(|&wind| {
                let mut input = normal;
                input.wind_world_mps = wind;
                solve_aero(&input)
            })
            .collect()
    };
    let first = run_script();
    let second = run_script();
    assert_eq!(first.len(), second.len());
    for (left, right) in first.iter().zip(second.iter()) {
        assert_bit_equal(left, right, "T15 scripted wind");
    }
}
