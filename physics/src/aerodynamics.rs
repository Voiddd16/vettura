//! 后端无关的共享气动求解器与标准大气接口。
//!
//! 本模块是纯 Rust：只依赖 `glam`、标准库和 `crate::spec`，不认识 Jolt、Rapier、
//! Godot、`world` 或 `track`。一次 [`solve_aero`] 接收刚体快照与环境输入，返回带
//! 世界作用点的逐项气动力以及绕质心的合力/合力矩；后端可以逐项在作用点施力，
//! 也可以只施加一次总力与总力矩。
//!
//! 第一版冻结的是 Jolt 路径现有的气动语义（相对风、逐翼 LUT 或聚合 fallback、
//! 单个总阻力、侧力与压力中心、dirty air），以便后续迁移时逐项回归。两处必须
//! 明确的边界是：
//!
//! - 侧力按 `AeroSpec::side_force_n` 的文档物理语义计算：传入的是空气密度与车
//!   自身前进速度。当前 Jolt 调用点的实参顺序问题不在本模块复制，也不在本轮
//!   修改；未来接线时必须当作显式行为变更处理。
//! - 标准大气只提供纯函数，求解器只接收调用方已经解析好的 `air_density_kg_m3`。
//!   现有 `Weather`/`World` 的指数密度模型保持不变，不被本模块默认替换。
//!
//! 所有坐标均为物理帧：右手系，`+X` 右、`+Y` 上、`-Z` 前。力用 N，长度用 m，
//! 力矩用 N·m，速度用 m/s，密度用 kg/m³，LUT 攻角用度。

use glam::{Quat, Vec3};

use crate::spec::{AERO_REFERENCE_SPEED_MPS, AeroSpec, DrsSpec, WingSpec};

/// 总阻力作用点相对质心的世界竖直高度差，m。
///
/// 保留 Jolt 现有行为：阻力是一个 resultant，加在世界坐标的 COM `+0.2 m·Y`，
/// 不随车体姿态旋转。
pub const DRAG_APPLICATION_HEIGHT_ABOVE_COM_M: f32 = 0.2;

const REFERENCE_SPEED_MPS: f64 = AERO_REFERENCE_SPEED_MPS as f64;
const LOAD_THRESHOLD_N: f64 = 1.0e-3;

// 以下上界只用于病态/非法输入，让清洗与饱和规则有确定、有限的结果。合法赛车
// 数据远低于这些界值，不参与正常物理计算。
const MAX_AIR_DENSITY_KG_M3: f64 = 5.0;
const MAX_SPEED_COMPONENT_MPS: f64 = 1_000.0;
const MAX_WORLD_COORDINATE_M: f64 = 1_000_000.0;
const MAX_LOCAL_OFFSET_M: f64 = 1_000.0;
const MAX_DRAG_SCALE: f64 = 8.0;
const MAX_DOWNFORCE_OVERRIDE_M2: f64 = 10.0;
const MAX_AREA_M2: f64 = 100.0;
const MAX_COEFFICIENT_M2: f64 = 100.0;
const MAX_WING_GAIN: f64 = 100.0;
const MAX_SUSPENSION_EXTENSION: f64 = 1_000.0;
const MAX_LOAD_FORCE_N: f64 = 1.0e9;
const MAX_TOTAL_FORCE_N: f64 = 1.0e12;
const MAX_TOTAL_TORQUE_NM: f64 = 1.0e15;
const SIDE_FORCE_LIMIT_N: f64 = 50_000.0;

/// 单只车轮对气动有用的快照/几何。
///
/// 数组顺序恒为 `Wheel::ALL`：`[FrontLeft, FrontRight, RearLeft, RearRight]`。
/// `mount_local_m` 是轮心安装点相对质心、车体局部物理帧；`rest_length_m` 是
/// 静态 rest length，`suspension_length_m` 是当前实测长度（没有快照时传 0）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AeroWheelInput {
    pub suspension_length_m: f32,
    pub rest_length_m: f32,
    pub mount_local_m: Vec3,
}

/// 一次气动求值所需的全部输入。
///
/// `AeroSpec` 自带逐翼 `WingSpec`（含四张 LUT）；`DrsSpec` 只使用 `available` 与
/// `drag_reduction`。`air_density_kg_m3` 是调用方解析后的有效密度，求解器不会
/// 自行从天气或海拔取默认。`wind_world_mps` 是空气相对地面的速度；相对气流为
/// `velocity_world_mps - wind_world_mps`。
#[derive(Debug, Clone, Copy)]
pub struct AeroInput<'a> {
    pub aero: &'a AeroSpec,
    pub drs: &'a DrsSpec,
    /// 世界系质心位置（COM），m。
    pub position_world_m: Vec3,
    /// 世界←车体局部的姿态；合法输入为单位四元数。
    pub orientation: Quat,
    /// 世界系质心线速度（车自身，不含风），m/s。
    pub velocity_world_mps: Vec3,
    /// 世界系空气相对地面的速度，m/s。
    pub wind_world_mps: Vec3,
    /// 已解析的有效空气密度，kg/m³。
    pub air_density_kg_m3: f32,
    /// 固定顺序 FL、FR、RL、RR。
    pub wheels: [AeroWheelInput; 4],
    /// 驾驶/规则层的 DRS 请求；只有 `drs.available` 时生效。
    pub drs_requested: bool,
    /// `VehicleTuning.drag_scale`。
    pub drag_scale: f32,
    /// `VehicleTuning.downforce_coefficient`；`<= 0` 表示使用 spec。
    pub downforce_coefficient_override: f32,
    /// `VehicleSpec.drag_coefficient`，仅在没有有效翼 CdA 时参与回退。
    pub body_drag_coefficient: f32,
    /// `VehicleSpec.frontal_area_m2`。
    pub frontal_area_m2: f32,
    /// 尾流曝光度，`0..=1`；多车几何由调用方计算。
    pub dirty_air_exposure: f32,
}

// `DrsSpec` 目前没有派生 `PartialEq`，而它在 inScope 之外不能修改；这里逐字段
// 比较 DRS 规格，其余字段照常比较，保持契约中的 `PartialEq` 能力。
impl PartialEq for AeroInput<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.aero == other.aero
            && self.drs.available == other.drs.available
            && self.drs.drag_reduction == other.drs.drag_reduction
            && self.drs.downforce_multiplier_open == other.drs.downforce_multiplier_open
            && self.position_world_m == other.position_world_m
            && self.orientation == other.orientation
            && self.velocity_world_mps == other.velocity_world_mps
            && self.wind_world_mps == other.wind_world_mps
            && self.air_density_kg_m3 == other.air_density_kg_m3
            && self.wheels == other.wheels
            && self.drs_requested == other.drs_requested
            && self.drag_scale == other.drag_scale
            && self.downforce_coefficient_override == other.downforce_coefficient_override
            && self.body_drag_coefficient == other.body_drag_coefficient
            && self.frontal_area_m2 == other.frontal_area_m2
            && self.dirty_air_exposure == other.dirty_air_exposure
    }
}

/// 气动载荷的通道标签。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AeroLoadKind {
    /// 逐翼模式下的 `aero.wings[index]`。
    Wing(usize),
    /// 聚合模式下按轴分配的前轴下压力。
    FrontAxleDownforce,
    /// 聚合模式下按轴分配的后轴下压力。
    RearAxleDownforce,
    /// 合并后的单个总阻力。
    Drag,
    /// 压力中心处的集中气动侧力。
    SideForce,
}

/// 一个作用点的气动力及其绕质心的力矩。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AeroPointForce {
    pub kind: AeroLoadKind,
    /// 世界作用点 = 清洗后的 COM + `point_offset_from_com_m`，m。
    pub point_world_m: Vec3,
    /// 作用点相对质心的世界向量 `r`，m。
    pub point_offset_from_com_m: Vec3,
    /// 世界系力，N。
    pub force_world_n: Vec3,
    /// `r × force_world_n`，绕质心，N·m。
    pub torque_about_com_world_nm: Vec3,
}

/// 一次气动求值的结果。
///
/// `loads` 顺序固定：下压力（逐翼按输入下标升序，或聚合 Front 后 Rear）→ Drag →
/// SideForce。只有超过发射阈值/非零的通道才出现；聚合下压力在整轴 fade 为 0 时
/// 仍可能带一个零力条目。`total_*` 是所有 `loads` 的和，使用内部 f64 累加。
#[derive(Debug, Clone, PartialEq)]
pub struct AeroOutput {
    pub loads: Vec<AeroPointForce>,
    pub total_force_world_n: Vec3,
    pub total_torque_about_com_world_nm: Vec3,
}

/// 标准大气与旧密度指数模型的纯函数集合。
///
/// 本版无第三方依赖：ISA 干空气解析式仅覆盖 0..=20 km（对流层+等温平流层），
/// 不考虑湿度、降水或风的垂直结构。阵风/风廓线由外部采样成确定性风矢量，
/// 再通过 [`AeroInput::wind_world_mps`] 传入求解器。
pub mod atmosphere {
    pub const ISA_SEA_LEVEL_TEMPERATURE_K: f32 = 288.15;
    pub const ISA_SEA_LEVEL_PRESSURE_PA: f32 = 101_325.0;
    pub const ISA_SEA_LEVEL_DENSITY_KG_M3: f32 = 1.225;
    pub const ISA_LAPSE_RATE_K_PER_M: f32 = 0.0065;
    pub const ISA_GRAVITY_MPS2: f32 = 9.80665;
    pub const DRY_AIR_GAS_CONSTANT_J_PER_KG_K: f32 = 287.052_87;
    pub const ISA_TROPOPAUSE_M: f32 = 11_000.0;
    pub const ISA_ISOTHERMAL_TOP_M: f32 = 20_000.0;
    pub const LEGACY_SCALE_HEIGHT_M: f32 = 8_500.0;
    pub const LEGACY_DENSITY_MIN_KG_M3: f32 = 0.02;
    pub const LEGACY_DENSITY_MAX_KG_M3: f32 = 5.0;

    const T0_K: f64 = 288.15;
    const P0_PA: f64 = 101_325.0;
    const LAPSE_K_PER_M: f64 = 0.0065;
    const GRAVITY_MPS2: f64 = 9.80665;
    const DRY_AIR_R: f64 = 287.052_87;
    const TROPOPAUSE_M: f64 = 11_000.0;
    const ISOTHERMAL_TOP_M: f64 = 20_000.0;
    // g0 / (R·L)，用于对流层压力比 (T/T0)^n。
    const PRESSURE_EXPONENT: f64 = GRAVITY_MPS2 / (DRY_AIR_R * LAPSE_K_PER_M);
    const MIN_ACTUAL_TEMPERATURE_K: f64 = 180.0;
    const MAX_ACTUAL_TEMPERATURE_K: f64 = 360.0;
    const MIN_QNH_PA: f64 = 50_000.0;
    const MAX_QNH_PA: f64 = 120_000.0;

    /// ISA 某高度剖面的温度、气压、密度。
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct StandardAtmosphere {
        /// K。
        pub temperature_k: f32,
        /// Pa。
        pub pressure_pa: f32,
        /// kg/m³。
        pub density_kg_m3: f32,
    }

    fn clean_altitude(altitude_m: f32) -> f64 {
        if altitude_m.is_finite() {
            f64::from(altitude_m).clamp(0.0, ISOTHERMAL_TOP_M)
        } else {
            0.0
        }
    }

    fn isa_temperature_pressure(altitude_m: f64) -> (f64, f64) {
        if altitude_m <= TROPOPAUSE_M {
            let temperature = T0_K - LAPSE_K_PER_M * altitude_m;
            let pressure = P0_PA * (temperature / T0_K).powf(PRESSURE_EXPONENT);
            (temperature, pressure)
        } else {
            let temperature = T0_K - LAPSE_K_PER_M * TROPOPAUSE_M;
            let tropopause_pressure = P0_PA * (temperature / T0_K).powf(PRESSURE_EXPONENT);
            let pressure = tropopause_pressure
                * (-GRAVITY_MPS2 * (altitude_m - TROPOPAUSE_M) / (DRY_AIR_R * temperature)).exp();
            (temperature, pressure)
        }
    }

    /// 只用海拔的 ISA 标准大气（干空气）。
    ///
    /// 非有限海拔回退海平面；负海拔夹到 0；高于 20 km 夹到 20 km。内部以 f64
    /// 计算后转 f32，输出始终有限且为正。
    pub fn standard_atmosphere(altitude_m: f32) -> StandardAtmosphere {
        let height = clean_altitude(altitude_m);
        let (temperature, pressure) = isa_temperature_pressure(height);
        let density = pressure / (DRY_AIR_R * temperature);
        StandardAtmosphere {
            temperature_k: temperature as f32,
            pressure_pa: pressure as f32,
            density_kg_m3: density as f32,
        }
    }

    /// 海拔 + 该高度实际气温 + 海平面基准气压（QNH）→ 空气密度。
    ///
    /// 气压剖面为 `p_isa(h) * (qnh / 101325)`；实际绝对温度只进入理想气体
    /// `rho = p / (R·T)`，不重新积分热空气柱，也不含湿度。`air_temperature_c`
    /// 是该海拔处的实际温度；非有限温度回退到 ISA 温度。QNH 非有限回退
    /// 101325 Pa；有限 QNH 夹到 50..120 kPa，实际温度夹到 180..360 K。
    /// 返回值在合法范围内始终有限且为正（约 0.0265..2.322 kg/m³）。
    pub fn air_density_kg_m3(
        altitude_m: f32,
        air_temperature_c: f32,
        sea_level_pressure_pa: f32,
    ) -> f32 {
        let height = clean_altitude(altitude_m);
        let (isa_temperature, isa_pressure) = isa_temperature_pressure(height);
        let qnh = if sea_level_pressure_pa.is_finite() {
            f64::from(sea_level_pressure_pa).clamp(MIN_QNH_PA, MAX_QNH_PA)
        } else {
            P0_PA
        };
        let pressure = isa_pressure * (qnh / P0_PA);
        let temperature = if air_temperature_c.is_finite() {
            (f64::from(air_temperature_c) + 273.15)
                .clamp(MIN_ACTUAL_TEMPERATURE_K, MAX_ACTUAL_TEMPERATURE_K)
        } else {
            isa_temperature
        };
        (pressure / (DRY_AIR_R * temperature)) as f32
    }

    /// 旧 `World::air_density_kg_m3()` 的纯函数参照：
    /// `clamp(base_density * exp(-altitude / 8500), 0.02, 5.0)`。
    ///
    /// `sea_level_density_kg_m3` 对应 `Weather::air_density_kg_m3`（已是海平面
    /// 基准密度，不是海拔修正后的值）。在现有合法域（base∈[0,5]、alt∈[0,10 km]）
    /// 与旧公式逐值一致。非有限 base→0、alt→0；有限值分别夹到该域。只为兼容
    /// 回归保留，求解器内部不调用它，也不会把标准大气偷偷套给现有 Jolt。
    pub fn legacy_exponential_density_kg_m3(sea_level_density_kg_m3: f32, altitude_m: f32) -> f32 {
        let base = if sea_level_density_kg_m3.is_finite() {
            f64::from(sea_level_density_kg_m3).clamp(0.0, f64::from(LEGACY_DENSITY_MAX_KG_M3))
        } else {
            0.0
        };
        let altitude = if altitude_m.is_finite() {
            f64::from(altitude_m).clamp(0.0, 10_000.0)
        } else {
            0.0
        };
        let scaled = (base * (-altitude / f64::from(LEGACY_SCALE_HEIGHT_M)).exp()).clamp(
            f64::from(LEGACY_DENSITY_MIN_KG_M3),
            f64::from(LEGACY_DENSITY_MAX_KG_M3),
        );
        scaled as f32
    }
}

/// 对一次快照求解全部气动载荷。
///
/// 输入先按模块契约逐项清洗；结果与 `loads`/总计均为有限 f32。函数不读时间、
/// 随机数或全局状态，同一位型输入重复调用得到逐位相同的输出。它不乘 dt，
/// 也不积分：逐点施力用 `(force_world_n, point_world_m)`；只施加合力时用
/// `add_force(total_force_world_n)` + `add_torque(total_torque_about_com_world_nm)`，
/// 两种方式不要同时使用。
pub fn solve_aero(input: &AeroInput<'_>) -> AeroOutput {
    let aero = input.aero;
    let orientation = sanitized_orientation(input.orientation);
    let com = sanitized_vector(input.position_world_m, MAX_WORLD_COORDINATE_M);
    let velocity = sanitized_vector(input.velocity_world_mps, MAX_SPEED_COMPONENT_MPS);
    let wind = sanitized_vector(input.wind_world_mps, MAX_SPEED_COMPONENT_MPS);
    let relative_air = velocity - wind;
    let air_speed = norm_f64(relative_air);
    let air_speed_sq = air_speed * air_speed;
    let smoothing = reference_smoothing(air_speed);
    let rho = clamped(input.air_density_kg_m3, 0.0, MAX_AIR_DENSITY_KG_M3, 0.0);
    let dirty = dirty_air_multiplier(aero.dirty_air_loss, input.dirty_air_exposure);
    let override_coefficient = clamped(
        input.downforce_coefficient_override,
        0.0,
        MAX_DOWNFORCE_OVERRIDE_M2,
        0.0,
    );

    let forward_signed = orientation * Vec3::NEG_Z;
    let right = orientation * Vec3::X;
    let down = orientation * Vec3::NEG_Y;
    let pitch_deg = f64::from(forward_signed.y.clamp(-1.0, 1.0))
        .asin()
        .to_degrees();
    let horizontal_forward = Vec3::new(forward_signed.x, 0.0, forward_signed.z).normalize_or_zero();
    let mounts: [Vec3; 4] = std::array::from_fn(|index| {
        sanitized_vector(input.wheels[index].mount_local_m, MAX_LOCAL_OFFSET_M)
    });

    let mut loads = Vec::new();
    let mut total_force = [0.0_f64; 3];
    let mut total_torque = [0.0_f64; 3];

    // 1) 下压力：逐翼 LUT 与聚合 fallback 互斥。overrides>0 或没有翼时走聚合。
    if override_coefficient <= 0.0 && !aero.wings.is_empty() {
        for (index, wing) in aero.wings.iter().enumerate() {
            let offset = wing_local_offset(wing);
            let r = orientation * offset;
            let wing_world = com + r;
            let clearance_m = f64::from(wing_world.y).max(0.0);
            let angle_deg = finite_f64(wing.angle_deg, 0.0);
            let cl_area = effective_cl_area(wing, pitch_deg + angle_deg, clearance_m);
            let downforce = 0.5 * rho * cl_area * air_speed_sq * smoothing * dirty;
            if downforce.abs() > LOAD_THRESHOLD_N {
                let magnitude = downforce.clamp(-MAX_LOAD_FORCE_N, MAX_LOAD_FORCE_N) as f32;
                push_load(
                    &mut loads,
                    &mut total_force,
                    &mut total_torque,
                    AeroLoadKind::Wing(index),
                    com,
                    r,
                    down * magnitude,
                );
            }
        }
    } else {
        let cl_area = if override_coefficient > 0.0 {
            override_coefficient
        } else {
            clamped(aero.downforce_coeff, 0.0, MAX_COEFFICIENT_M2, 0.0)
        };
        let base = 0.5 * rho * cl_area * air_speed_sq * smoothing * dirty;
        if base > LOAD_THRESHOLD_N {
            let front_bias = clamped(aero.front_bias, 0.0, 1.0, 0.0);
            let fade_coefficient = clamped(aero.ride_height_fade, 0.0, 1.0, 0.0);
            let front_scalar = base * front_bias;
            let rear_scalar = base - front_scalar;
            let front_fade =
                axle_ride_height_fade(input.wheels[0], input.wheels[1], fade_coefficient);
            let rear_fade =
                axle_ride_height_fade(input.wheels[2], input.wheels[3], fade_coefficient);

            if front_scalar > LOAD_THRESHOLD_N {
                let r = 0.5 * (orientation * mounts[0] + orientation * mounts[1]);
                let magnitude = (front_scalar * front_fade).clamp(0.0, MAX_LOAD_FORCE_N) as f32;
                push_load(
                    &mut loads,
                    &mut total_force,
                    &mut total_torque,
                    AeroLoadKind::FrontAxleDownforce,
                    com,
                    r,
                    down * magnitude,
                );
            }
            if rear_scalar > LOAD_THRESHOLD_N {
                let r = 0.5 * (orientation * mounts[2] + orientation * mounts[3]);
                let magnitude = (rear_scalar * rear_fade).clamp(0.0, MAX_LOAD_FORCE_N) as f32;
                push_load(
                    &mut loads,
                    &mut total_force,
                    &mut total_torque,
                    AeroLoadKind::RearAxleDownforce,
                    com,
                    r,
                    down * magnitude,
                );
            }
        }
    }

    // 2) 总阻力：有翼时逐翼 CdA 求和，否则（或总翼 CdA 非正）回退 body Cd·A。
    // 阻力不乘 dirty，也不做停车平滑；始终是 COM+0.2 m·Y 处的单个 resultant。
    let wing_drag_area = if aero.wings.is_empty() {
        0.0
    } else {
        let mut sum = 0.0_f64;
        for wing in &aero.wings {
            let offset = wing_local_offset(wing);
            let r = orientation * offset;
            let wing_world = com + r;
            let clearance_m = f64::from(wing_world.y).max(0.0);
            let angle_deg = finite_f64(wing.angle_deg, 0.0);
            let area = effective_cd_area(wing, pitch_deg + angle_deg, clearance_m);
            sum += area.max(0.0);
        }
        sum.clamp(0.0, MAX_AREA_M2)
    };
    let body_cd_a = (positive_finite(input.body_drag_coefficient)
        * positive_finite(input.frontal_area_m2))
    .clamp(0.0, MAX_AREA_M2);
    let drag_area = if wing_drag_area > 0.0 {
        wing_drag_area
    } else {
        body_cd_a
    };
    let drag_reduction = clamped(input.drs.drag_reduction, 0.0, 1.0, 0.0);
    let drs_multiplier = if input.drs.available && input.drs_requested {
        1.0 - drag_reduction
    } else {
        1.0
    };
    let drag_scale = clamped(input.drag_scale, 0.0, MAX_DRAG_SCALE, 1.0);
    let drag_magnitude = (0.5 * rho * drag_area * drag_scale * drs_multiplier * air_speed_sq)
        .clamp(0.0, MAX_LOAD_FORCE_N);
    if air_speed > 0.0 && drag_magnitude > 0.0 {
        let unit = [
            f64::from(relative_air.x) / air_speed,
            f64::from(relative_air.y) / air_speed,
            f64::from(relative_air.z) / air_speed,
        ];
        let force = bounded_vec3(
            -unit[0] * drag_magnitude,
            -unit[1] * drag_magnitude,
            -unit[2] * drag_magnitude,
        );
        if force.length_squared() > 0.0 {
            push_load(
                &mut loads,
                &mut total_force,
                &mut total_torque,
                AeroLoadKind::Drag,
                com,
                Vec3::new(0.0, DRAG_APPLICATION_HEIGHT_ABOVE_COM_M, 0.0),
                force,
            );
        }
    }

    // 3) 气动侧力：只用车自身速度求侧滑/自身前进速度，ρ 是输入密度。
    // 作用点在质心后 center_of_pressure_m（水平前向），由 r×F 产生回正横摆力矩。
    let side_coefficient = clamped(aero.side_force_coeff, 0.0, MAX_COEFFICIENT_M2, 0.0);
    let side_forward = f64::from(forward_signed.dot(velocity)).max(0.0);
    let lateral = f64::from(right.dot(velocity));
    if side_coefficient > 0.0 && side_forward + lateral.abs() > 0.5 {
        let sideslip = lateral.atan2(side_forward.max(0.5));
        let forward_sq = side_forward * side_forward;
        let speed_smoothing = forward_sq / (forward_sq + REFERENCE_SPEED_MPS * REFERENCE_SPEED_MPS);
        let sin_like = if sideslip.abs() < 0.5 {
            sideslip
        } else {
            sideslip.clamp(-1.5, 1.5).sin()
        };
        let magnitude = 0.5 * rho * side_coefficient * forward_sq * speed_smoothing;
        let side_force = (-magnitude * sin_like).clamp(-SIDE_FORCE_LIMIT_N, SIDE_FORCE_LIMIT_N);
        if side_force.abs() > LOAD_THRESHOLD_N {
            let cop = clamped(aero.center_of_pressure_m, 0.0, MAX_LOCAL_OFFSET_M, 0.0) as f32;
            let r = -horizontal_forward * cop;
            push_load(
                &mut loads,
                &mut total_force,
                &mut total_torque,
                AeroLoadKind::SideForce,
                com,
                r,
                right * (side_force as f32),
            );
        }
    }

    AeroOutput {
        loads,
        total_force_world_n: bounded_vec3(
            total_force[0].clamp(-MAX_TOTAL_FORCE_N, MAX_TOTAL_FORCE_N),
            total_force[1].clamp(-MAX_TOTAL_FORCE_N, MAX_TOTAL_FORCE_N),
            total_force[2].clamp(-MAX_TOTAL_FORCE_N, MAX_TOTAL_FORCE_N),
        ),
        total_torque_about_com_world_nm: bounded_vec3(
            total_torque[0].clamp(-MAX_TOTAL_TORQUE_NM, MAX_TOTAL_TORQUE_NM),
            total_torque[1].clamp(-MAX_TOTAL_TORQUE_NM, MAX_TOTAL_TORQUE_NM),
            total_torque[2].clamp(-MAX_TOTAL_TORQUE_NM, MAX_TOTAL_TORQUE_NM),
        ),
    }
}

fn push_load(
    loads: &mut Vec<AeroPointForce>,
    total_force: &mut [f64; 3],
    total_torque: &mut [f64; 3],
    kind: AeroLoadKind,
    com: Vec3,
    r: Vec3,
    force: Vec3,
) {
    let point_world_m = bounded_vec3(
        f64::from(com.x) + f64::from(r.x),
        f64::from(com.y) + f64::from(r.y),
        f64::from(com.z) + f64::from(r.z),
    );
    let r_arr = r.to_array().map(f64::from);
    let force_arr = force.to_array().map(f64::from);
    let torque = [
        r_arr[1] * force_arr[2] - r_arr[2] * force_arr[1],
        r_arr[2] * force_arr[0] - r_arr[0] * force_arr[2],
        r_arr[0] * force_arr[1] - r_arr[1] * force_arr[0],
    ];
    let torque_world = bounded_vec3(torque[0], torque[1], torque[2]);
    let torque_f32 = torque_world.to_array().map(f64::from);
    for axis in 0..3 {
        total_force[axis] += force_arr[axis];
        total_torque[axis] += torque_f32[axis];
    }
    loads.push(AeroPointForce {
        kind,
        point_world_m,
        point_offset_from_com_m: r,
        force_world_n: force,
        torque_about_com_world_nm: torque_world,
    });
}

fn finite_f64(value: f32, fallback: f64) -> f64 {
    if value.is_finite() {
        f64::from(value)
    } else {
        fallback
    }
}

/// 非有限回退，再夹到 `[min, max]`；调用方保证 min/max 有限且有序。
fn clamped(value: f32, min: f64, max: f64, fallback: f64) -> f64 {
    finite_f64(value, fallback).clamp(min, max)
}

/// 非有限按 0；有限负数按 0；正有限保留为 f64。
fn positive_finite(value: f32) -> f64 {
    if value.is_finite() {
        f64::from(value).max(0.0)
    } else {
        0.0
    }
}

fn bounded_vec3(x: f64, y: f64, z: f64) -> Vec3 {
    let to_f32 = |value: f64| {
        if value.is_finite() {
            value.clamp(-f64::from(f32::MAX), f64::from(f32::MAX)) as f32
        } else {
            0.0
        }
    };
    Vec3::new(to_f32(x), to_f32(y), to_f32(z))
}

fn sanitized_vector(value: Vec3, limit_magnitude: f64) -> Vec3 {
    let components = value.to_array();
    if components.iter().any(|component| !component.is_finite()) {
        return Vec3::ZERO;
    }
    let mapped = components
        .map(|component| f64::from(component).clamp(-limit_magnitude, limit_magnitude) as f32);
    Vec3::new(mapped[0], mapped[1], mapped[2])
}

fn sanitized_orientation(orientation: Quat) -> Quat {
    let components = [orientation.x, orientation.y, orientation.z, orientation.w];
    if components.iter().any(|component| !component.is_finite()) {
        return Quat::IDENTITY;
    }
    let [x, y, z, w] = components.map(f64::from);
    let length_squared = x * x + y * y + z * z + w * w;
    if length_squared > 1.0e-12 {
        let inverse = 1.0 / length_squared.sqrt();
        Quat::from_xyzw(
            (x * inverse) as f32,
            (y * inverse) as f32,
            (z * inverse) as f32,
            (w * inverse) as f32,
        )
    } else {
        Quat::IDENTITY
    }
}

fn norm_f64(vector: Vec3) -> f64 {
    let [x, y, z] = vector.to_array().map(f64::from);
    (x * x + y * y + z * z).sqrt()
}

fn reference_smoothing(speed_mps: f64) -> f64 {
    let speed_sq = speed_mps * speed_mps;
    speed_sq / (speed_sq + REFERENCE_SPEED_MPS * REFERENCE_SPEED_MPS)
}

fn dirty_air_multiplier(dirty_air_loss: f32, exposure: f32) -> f64 {
    let loss = clamped(dirty_air_loss, 0.0, 1.0, 0.0);
    let exposure = clamped(exposure, 0.0, 1.0, 0.0);
    (1.0 - loss * exposure).clamp(0.0, 1.0)
}

/// AC `POSITION` 到物理车体局部的兼容变换：X、Y 保持不变，只翻转 Z。
///
/// 现有 Jolt `wing_local_position` 就是 `(x, y, -z)`；即便 AC 文档的 X 手性与
/// `WingSpec` 注释不一致，v1 也必须保持该实际输出，不在求解器中暗改符号。
fn wing_local_offset(wing: &WingSpec) -> Vec3 {
    let position = sanitized_vector(wing.position, MAX_LOCAL_OFFSET_M);
    Vec3::new(position.x, position.y, -position.z)
}

fn effective_wing_area(wing: &WingSpec) -> f64 {
    (positive_finite(wing.chord_m) * positive_finite(wing.span_m)).clamp(0.0, MAX_AREA_M2)
}

/// 有效 LUT：至少两点、全部有限、x 非递减（允许并列）。其余表格整张视为无效。
fn valid_table(points: &[(f32, f32)]) -> bool {
    if points.len() < 2 {
        return false;
    }
    let mut previous_x = f64::NEG_INFINITY;
    for &(x, y) in points {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let x = f64::from(x);
        if x < previous_x {
            return false;
        }
        previous_x = x;
    }
    true
}

/// 在已确认有效的表上做与现有 `sample_curve` 相同的线性插值与两端夹住。
fn sample_valid_table(points: &[(f32, f32)], x: f64) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    let first_x = f64::from(first.0);
    let last_x = f64::from(last.0);
    if x <= first_x {
        return f64::from(first.1);
    }
    if x >= last_x {
        return f64::from(last.1);
    }
    for window in points.windows(2) {
        let [a, b] = window else {
            continue;
        };
        let (x0, y0) = (f64::from(a.0), f64::from(a.1));
        let (x1, y1) = (f64::from(b.0), f64::from(b.1));
        if x >= x0 && x <= x1 {
            let span = x1 - x0;
            if span.abs() < f64::from(f32::EPSILON) {
                return y1;
            }
            let t = (x - x0) / span;
            return y0 + (y1 - y0) * t;
        }
    }
    f64::from(last.1)
}

/// 逐翼升力面积 `Cl·A`，m²。有效 AoA LUT 直接给出系数，不再乘 `cl_gain`；
/// 缺少/损坏 AoA 表才以 `cl_gain` 作 fallback。gh 表有效才乘其值，否则乘 1。
fn effective_cl_area(wing: &WingSpec, aoa_deg: f64, clearance_m: f64) -> f64 {
    let coefficient = if valid_table(&wing.aoa_cl) {
        sample_valid_table(&wing.aoa_cl, aoa_deg)
    } else {
        clamped(wing.cl_gain, -MAX_WING_GAIN, MAX_WING_GAIN, 0.0)
    };
    let ground_factor = if valid_table(&wing.gh_cl) {
        sample_valid_table(&wing.gh_cl, clearance_m)
    } else {
        1.0
    };
    (coefficient * ground_factor * effective_wing_area(wing))
        .clamp(-MAX_COEFFICIENT_M2, MAX_COEFFICIENT_M2)
}

/// 逐翼阻力面积 `Cd·A`，m²；LUT/gain/gh 规则与 [`effective_cl_area`] 对称。
fn effective_cd_area(wing: &WingSpec, aoa_deg: f64, clearance_m: f64) -> f64 {
    let coefficient = if valid_table(&wing.aoa_cd) {
        sample_valid_table(&wing.aoa_cd, aoa_deg)
    } else {
        clamped(wing.cd_gain, -MAX_WING_GAIN, MAX_WING_GAIN, 0.0)
    };
    let ground_factor = if valid_table(&wing.gh_cd) {
        sample_valid_table(&wing.gh_cd, clearance_m)
    } else {
        1.0
    };
    (coefficient * ground_factor * effective_wing_area(wing))
        .clamp(-MAX_COEFFICIENT_M2, MAX_COEFFICIENT_M2)
}

fn suspension_extension(wheel: AeroWheelInput) -> f64 {
    if !wheel.suspension_length_m.is_finite() || wheel.suspension_length_m <= 1.0e-4 {
        return 0.0;
    }
    let rest = if wheel.rest_length_m.is_finite() {
        f64::from(wheel.rest_length_m).max(1.0e-3)
    } else {
        1.0
    };
    let ratio =
        (f64::from(wheel.suspension_length_m) / rest).clamp(0.0, MAX_SUSPENSION_EXTENSION + 1.0);
    (ratio - 1.0).clamp(0.0, MAX_SUSPENSION_EXTENSION)
}

fn axle_ride_height_fade(first: AeroWheelInput, second: AeroWheelInput, coefficient: f64) -> f64 {
    let extension = 0.5 * (suspension_extension(first) + suspension_extension(second));
    (1.0 - coefficient * extension).clamp(0.0, 1.0)
}
