//! 共享车辆动力学核心（纯 Rust、后端无关）。
//!
//! 本模块把 Rapier 竖切片中的车辆动力学完整收进 `physics`：静态悬架几何与预载、冷胎
//! 抓取窗口、射线悬架、轮胎滑移曲线与摩擦圆、驱动/制动/手刹/手动换挡、轮速与转速、
//! 滚阻以及共享气动求解器的输入构建与调用。它不认识 Rapier、Jolt、`glamx`、`track`
//! 或 `world`，也不读文件、不连网络、不做刚体积分。
//!
//! # 所有权边界
//!
//! - 后端（刚体求解器）独占底盘刚体真实位姿/速度、碰撞形状、重力、积分、CCD/sleep、
//!   射线宽相查询与事件。每步把刚体当前读数作为 [`ChassisSnapshot`] 传入，并逐轮完成
//!   射线查询后把 [`WheelRayHit`] 交回。
//! - 本核心独占编译后的四轮几何、四轮动力学状态、挡位、发动机转速、换挡沿记忆与最近
//!   一次气动合力；全部车辆动力学公式与校准常量都在这里，后端只负责施加
//!   [`DynamicsOutput::forces`]。
//! - 坐标恒为物理帧：右手系，`+X` 右、`+Y` 上、`-Z` 前；长度 m、时间 s、质量 kg、
//!   力 N、力矩 N·m、速度 m/s、角速度 rad/s、角度内部 rad、温度 °C。数组下标恒为
//!   `[FL, FR, RL, RR]`（0/1 前轴，2/3 后轴）。
//!
//! # 事务性
//!
//! [`VehicleDynamics::solve`]、[`VehicleDynamics::sync_wheel_spin_to_rolling`] 与
//! [`VehicleDynamics::vehicle_state`] 都先校验输入、在工作副本上计算并检查结果有限，
//! 成功才提交/返回。因此 `Ok` 保证状态与输出全有限，`Err` 保证核心状态与调用前逐位
//! 相同（包括换挡沿记忆）。

use glam::{Quat, Vec3};
use thiserror::Error;

use crate::aerodynamics::{AeroInput, AeroOutput, AeroWheelInput, solve_aero};
use crate::controls::Controls;
use crate::spec::{AIR_DENSITY_KG_M3, Pose, VehicleSpec, series_spring_rate};
use crate::state::{VehicleState, WheelState};
use crate::units::GRAVITY;

/// 悬架长度下限（压缩极限），m。
const WHEEL_MIN_LENGTH_M: f32 = 0.005;
/// 设计（静载）悬架长度在 bump room 之上额外留的余量，m。
const WHEEL_REST_EXTRA_M: f32 = 0.005;
/// 干沥青默认滚阻系数，来自 `track`。
const ROLLING_RESISTANCE_COEFFICIENT: f32 = 0.012;
/// 侧向抓地对 Jolt 拟合侧向曲线的校准：冷胎窗口已对齐垂向/纵向力平衡，Jolt 的侧向
/// 曲线在持续过弯时略早衰减，射线悬挂模型沿用同一 5% 余量。
const LATERAL_GRIP_SCALE: f32 = 0.95;
const WHEEL_RADIUS_MIN_M: f32 = 0.05;
const WHEEL_RADIUS_MAX_M: f32 = 2.0;
const SUSPENSION_TRAVEL_MIN_M: f32 = 0.02;
const SUSPENSION_TRAVEL_MAX_M: f32 = 0.35;
/// 接触法线接受判据：法线与车体上方点积的最小值（归一化后）。
const NORMAL_ACCEPTANCE_DOT: f32 = 0.25;
/// 轮速（自转角速度）夹紧上限，rad/s。
const WHEEL_SPIN_LIMIT_RAD_S: f32 = 1000.0;
/// 纵向滑移率夹紧上限（对称）。
const SLIP_RATIO_LIMIT: f32 = 4.0;

/// 车辆动力学核心错误。
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DynamicsError {
    /// `new`/`validate_vehicle_spec`：规格非法。
    #[error("invalid vehicle specification: {0}")]
    InvalidVehicleSpec(String),
    /// `solve`/射线查询/`sync`/状态组装：调用方提供的快照、命中或输入非法。
    #[error("invalid vehicle dynamics input: {0}")]
    InvalidInput(String),
    /// 事务内算出非有限值，拒绝提交。
    #[error("vehicle dynamics produced a non-finite value")]
    NonFinite,
}

/// 单个车轮编译后的几何（构造时由 `VehicleSpec` 静态编译）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelGeometry {
    /// 轮半径，夹到 `[0.05, 2.0]` m。
    pub radius_m: f32,
    /// 设计（静载）悬架长度：`bump_room + 0.005`，m。
    pub rest_length_m: f32,
    /// 未装载悬架长度：`rest_length_m + static_compression`，m。
    pub max_length_m: f32,
    /// 轮心安装点，相对质心、车体局部物理帧，m。
    pub mount_local_m: Vec3,
}

/// 单个车轮的动力学状态（核心独占）。
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct WheelDynamicsState {
    /// 轮子自转角速度（绕轮轴，符号随前进/倒车），rad/s。
    pub spin_rad_s: f32,
    /// 累计转角，rad。
    pub rotation_rad: f32,
    /// 当前转角（不可转向轮为 0），rad。
    pub steer_angle_rad: f32,
    /// 是否接触地面。
    pub contact: bool,
    /// 当前垂向载荷（非负），N。
    pub load_n: f32,
    /// 纵向滑移率（无量纲）。
    pub slip_ratio: f32,
    /// 横向滑移角，rad。
    pub slip_angle: f32,
    /// 当前悬架长度，m；仅 `contact` 时有意义，默认 0。
    pub suspension_length_m: f32,
}

/// 后端传入的底盘刚体读数快照（世界系）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChassisSnapshot {
    /// 质心世界位置（刚体平移），m。
    pub com_world_m: Vec3,
    /// 世界←车体姿态；由核心归一化（调用方勿预归一化）。
    pub orientation: Quat,
    /// 质心世界线速度，m/s。
    pub linear_velocity_world_mps: Vec3,
    /// 世界角速度，rad/s。
    pub angular_velocity_world_radps: Vec3,
}

/// 单轮悬架射线的查询参数（由核心给出、后端执行）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelRayQuery {
    /// 轮心安装点世界位置，m。
    pub origin_world_m: Vec3,
    /// 射线方向（单位向量），竖直向下 `= -(orientation * Y)`。
    pub direction_world: Vec3,
    /// 最大查询距离：`max_length_m + radius_m`，m。
    pub max_toi_m: f32,
}

/// 后端射线查询返回的原始命中数据。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WheelRayHit {
    /// 从 `origin_world_m` 沿 `direction_world` 的距离（Rapier `time_of_impact`），m。
    pub toi_m: f32,
    /// 命中面世界法线；无需预归一化，核心校验并归一化。
    pub normal_world: Vec3,
}

/// 一次求解使用的气动环境（默认值等于 Rapier 竖切片旧实参）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AeroEnvironment {
    /// 空气相对地面的速度，m/s。
    pub wind_world_mps: Vec3,
    /// 已解析的有效空气密度，kg/m³。
    pub air_density_kg_m3: f32,
    /// `VehicleTuning.drag_scale`。
    pub drag_scale: f32,
    /// 下压力系数覆盖；`<= 0` 使用 spec。
    pub downforce_coefficient_override: f32,
    /// 尾流暴露度，`0..1`。
    pub dirty_air_exposure: f32,
}

impl Default for AeroEnvironment {
    fn default() -> Self {
        Self {
            wind_world_mps: Vec3::ZERO,
            air_density_kg_m3: AIR_DENSITY_KG_M3,
            drag_scale: 1.0,
            downforce_coefficient_override: 0.0,
            dirty_air_exposure: 0.0,
        }
    }
}

/// 一步求解的全部输入。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DynamicsInput {
    /// 刚体当前读数快照。
    pub chassis: ChassisSnapshot,
    /// 驾驶员输入；核心内部再 `.clamped()`（幂等）。
    pub controls: Controls,
    /// 步长，s；必须有限且为正。
    pub dt_s: f32,
    /// 气动环境。
    pub aero: AeroEnvironment,
}

/// 一条待后端施加到刚体的世界系力。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AppliedForce {
    /// 世界系力，N。
    pub force_world_n: Vec3,
    /// 世界系作用点，m；刚体求解器据此算 `r × F`。
    pub point_world_m: Vec3,
}

/// 一步求解的输出。
#[derive(Debug, Clone, PartialEq)]
pub struct DynamicsOutput {
    /// 顺序固定：按轮号升序每个接触轮 `[悬架法向力, 轮胎力]`，然后滚阻力（若有），
    /// 最后气动载荷（若有）。
    pub forces: Vec<AppliedForce>,
    /// 本次 `solve_aero` 的原始结果。
    pub aero: AeroOutput,
}

/// 归一化后的底盘快照（仅核心内部使用）。
#[derive(Debug, Clone, Copy)]
struct NormalizedChassis {
    com: Vec3,
    orientation: Quat,
    linear: Vec3,
    angular: Vec3,
}

/// 后端无关的共享车辆动力学核心。
///
/// 核心不保存第二份底盘位姿：刚体位姿/速度只经 [`ChassisSnapshot`] 传入，核心状态
/// 只有四轮几何、四轮动力学状态、挡位、发动机转速、换挡沿记忆与最近一次气动合力。
#[derive(Debug, Clone)]
pub struct VehicleDynamics {
    spec: VehicleSpec,
    geometry: [WheelGeometry; 4],
    wheels: [WheelDynamicsState; 4],
    gear: i32,
    engine_rpm: f32,
    prev_shift_up: bool,
    prev_shift_down: bool,
    last_aero_force_world_n: Vec3,
}

impl VehicleDynamics {
    /// 校验规格并编译四轮几何；失败不产生对象。
    pub fn new(spec: VehicleSpec) -> Result<Self, DynamicsError> {
        validate_vehicle_spec(&spec)?;
        let geometry = compile_geometry(&spec);
        if geometry.iter().any(|geom| !geometry_is_finite(geom)) {
            return Err(DynamicsError::InvalidVehicleSpec(
                "compiled wheel geometry must be finite".to_owned(),
            ));
        }
        let engine_rpm = spec.engine.idle_rpm;
        Ok(Self {
            spec,
            geometry,
            wheels: [WheelDynamicsState::default(); 4],
            gear: 1,
            engine_rpm,
            prev_shift_up: false,
            prev_shift_down: false,
            last_aero_force_world_n: Vec3::ZERO,
        })
    }

    /// 规格只读视图。
    pub fn spec(&self) -> &VehicleSpec {
        &self.spec
    }

    /// 构造时编译的四轮几何。
    pub fn geometry(&self) -> &[WheelGeometry; 4] {
        &self.geometry
    }

    /// 当前四轮动力学状态（只读）。
    pub fn wheels(&self) -> &[WheelDynamicsState; 4] {
        &self.wheels
    }

    /// 当前挡位：`1` 起为正挡，`0` 空挡，`-1` 倒挡。
    pub fn gear(&self) -> i32 {
        self.gear
    }

    /// 当前发动机转速，rpm。
    pub fn engine_rpm(&self) -> f32 {
        self.engine_rpm
    }

    /// 最近一次 `solve` 得到的气动合力（世界系，N）；首次求解前为 `ZERO`。
    pub fn last_aero_force_world_n(&self) -> Vec3 {
        self.last_aero_force_world_n
    }

    /// 由同一 [`ChassisSnapshot`] 生成四轮射线查询；后端逐轮做射线查询后得到命中，
    /// 再交给 [`Self::solve`]。本方法不修改核心状态。
    pub fn wheel_ray_queries(
        &self,
        chassis: &ChassisSnapshot,
    ) -> Result<[WheelRayQuery; 4], DynamicsError> {
        let snapshot = validate_chassis(chassis)?;
        let up_world = snapshot.orientation * Vec3::Y;
        let down_world = -up_world;
        let queries: [WheelRayQuery; 4] = std::array::from_fn(|index| {
            let geom = &self.geometry[index];
            WheelRayQuery {
                origin_world_m: snapshot.com + snapshot.orientation * geom.mount_local_m,
                direction_world: down_world,
                max_toi_m: geom.max_length_m + geom.radius_m,
            }
        });
        for query in &queries {
            if !query.origin_world_m.is_finite()
                || !query.direction_world.is_finite()
                || !query.max_toi_m.is_finite()
            {
                return Err(DynamicsError::NonFinite);
            }
        }
        Ok(queries)
    }

    /// 推进一轮车辆动力学（换挡沿、轮速/轮载/滑移、传动、滚阻、气动）。
    ///
    /// 先校验全部输入，再在状态副本上计算；只有全部输出与状态字段有限时才一次性
    /// 提交。任何 `Err` 都不改动核心状态。
    pub fn solve(
        &mut self,
        input: &DynamicsInput,
        hits: &[Option<WheelRayHit>; 4],
    ) -> Result<DynamicsOutput, DynamicsError> {
        if !(input.dt_s.is_finite() && input.dt_s > 0.0) {
            return Err(DynamicsError::InvalidInput(
                "dt_s must be finite and positive".to_owned(),
            ));
        }
        let snapshot = validate_chassis(&input.chassis)?;
        for (index, hit) in hits.iter().enumerate() {
            let Some(hit) = hit else { continue };
            if !(hit.toi_m.is_finite() && hit.toi_m >= 0.0) {
                return Err(DynamicsError::InvalidInput(format!(
                    "wheel {index} raycast hit toi_m must be finite and non-negative"
                )));
            }
            let normal = hit.normal_world;
            let normal_length_squared = normal.length_squared();
            if !normal.is_finite()
                || !normal_length_squared.is_finite()
                || normal_length_squared <= 1.0e-12
            {
                return Err(DynamicsError::InvalidInput(format!(
                    "wheel {index} raycast hit normal_world must be finite and non-zero"
                )));
            }
        }

        let mut working = self.clone();
        let dt = input.dt_s;
        let controls = input.controls.clamped();
        let aero_env = input.aero;
        let com = snapshot.com;
        let orientation = snapshot.orientation;
        let linear = snapshot.linear;
        let angular = snapshot.angular;
        let up_world = orientation * Vec3::Y;
        let down_world = -up_world;
        let front_world = orientation * Vec3::NEG_Z;
        let right_world = orientation * Vec3::X;

        // --- 换挡：只认上升沿，即使自动挡设为 true 也按手动处理。 ---
        let up_edge = controls.shift_up && !working.prev_shift_up;
        let down_edge = controls.shift_down && !working.prev_shift_down;
        working.prev_shift_up = controls.shift_up;
        working.prev_shift_down = controls.shift_down;
        let gear_count = working.spec.engine.gear_ratios.len() as i32;
        if gear_count > 0 && up_edge != down_edge {
            if up_edge {
                working.gear = match working.gear {
                    -1 => 0,
                    0 => 1,
                    gear if gear > 0 && gear < gear_count => gear + 1,
                    gear => gear,
                };
            } else {
                working.gear = match working.gear {
                    1 => 0,
                    0 => -1,
                    gear if gear > 1 => gear - 1,
                    gear => gear,
                };
            }
        }

        // --- 发动机扭矩来自当前（积分前）轮速。 ---
        let spec = &working.spec;
        let idle_rpm = spec.engine.idle_rpm;
        let redline_rpm = spec.engine.redline_rpm;
        let ratio = gear_ratio(spec, working.gear, gear_count);
        let mut driven_count = 0usize;
        let mut driven_spin_sum = 0.0f32;
        for index in 0..4 {
            if spec.wheels[index].driven {
                driven_count += 1;
                driven_spin_sum += working.wheels[index].spin_rad_s;
            }
        }
        let raw_rpm = wheel_rpm(
            driven_spin_sum,
            driven_count,
            ratio,
            spec.engine.final_drive,
        );
        let engine_torque =
            if driven_count == 0 || working.gear == 0 || ratio == 0.0 || raw_rpm >= redline_rpm {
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
        let handbrake_per_rear = if spec.gearbox.handbrake_torque_nm.is_finite()
            && spec.gearbox.handbrake_torque_nm > 0.0
        {
            spec.gearbox.handbrake_torque_nm * 0.5
        } else {
            handbrake_fallback
        };
        let max_steer_rad = spec.max_steer_angle_deg.to_radians();
        // Jolt 的轮胎回调会把峰值摩擦乘上抓取窗口（温度、胎压、磨损）。当前核心
        // 没有热状态，因此按车辆环境温度取冷态静态窗口，避免悄悄用满峰值。
        let ambient_c = spec.brakes.ambient_c;
        let cold_grip =
            spec.tyres
                .grip_multiplier(ambient_c, spec.tyres.pressure_at(ambient_c), 0.0);
        let mu = (spec.tyres.peak_friction * cold_grip).clamp(0.0, 10.0);
        let mu_lateral = mu * LATERAL_GRIP_SCALE;
        let falloff = spec.tyres.falloff_level.clamp(0.0, 1.0);
        let kappa_peak = spec.tyres.longitudinal_peak_slip;
        let alpha_peak = spec.tyres.lateral_peak_slip_deg.to_radians();
        let wheel_mass = (0.02 * spec.mass_kg).clamp(1.0, 100.0);

        let mut forces: Vec<AppliedForce> = Vec::new();

        // --- 车轮：射线悬架、轮胎力、轮速积分。 ---
        for index in 0..4 {
            let geom = working.geometry[index];
            let wheel_spec = &spec.wheels[index];
            let steer_angle_rad = if wheel_spec.steerable {
                controls.steering * max_steer_rad
            } else {
                0.0
            };
            let mount_world = com + orientation * geom.mount_local_m;
            let wheel = &mut working.wheels[index];
            wheel.steer_angle_rad = steer_angle_rad;
            let (contact, normal, contact_point, suspension_length, compression) =
                if let Some(hit) = hits[index] {
                    let raw_normal = hit.normal_world;
                    let normal_length = raw_normal.length();
                    if normal_length > 1.0e-6
                        && raw_normal.dot(up_world) / normal_length >= NORMAL_ACCEPTANCE_DOT
                    {
                        let normal = raw_normal / normal_length;
                        let contact_point = mount_world + down_world * hit.toi_m;
                        let suspension_length = (hit.toi_m - geom.radius_m)
                            .clamp(WHEEL_MIN_LENGTH_M, geom.max_length_m);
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
                let suspension_force = (wheel_spec.suspension.spring_rate_n_per_m * compression
                    + damper_force)
                    .max(0.0);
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

                forces.push(AppliedForce {
                    force_world_n: normal * suspension_force,
                    point_world_m: contact_point,
                });
                forces.push(AppliedForce {
                    force_world_n: heading * longitudinal_force + lateral_axis * lateral_force,
                    point_world_m: contact_point,
                });
            } else {
                wheel.load_n = 0.0;
            }

            wheel.slip_ratio = slip_ratio;
            wheel.slip_angle = slip_angle;

            // 轮速积分：驱动扭矩、轮胎反作用、制动扭矩（只能停住轮子，绝不在单步内
            // 反转）。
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

        // 默认干沥青滚阻，作用于质心，与 Jolt 的外部力通道一致；不区分是否接触。
        let horizontal = Vec3::new(linear.x, 0.0, linear.z);
        if horizontal.length() > 0.1 {
            let rolling_force =
                -horizontal.normalize() * ROLLING_RESISTANCE_COEFFICIENT * spec.mass_kg * GRAVITY;
            forces.push(AppliedForce {
                force_world_n: rolling_force,
                point_world_m: com,
            });
        }

        // --- 共享气动：在同一份步前快照与步后轮态上求值。 ---
        let aero_wheels: [AeroWheelInput; 4] = std::array::from_fn(|index| AeroWheelInput {
            suspension_length_m: if working.wheels[index].contact {
                working.wheels[index].suspension_length_m
            } else {
                working.geometry[index].rest_length_m
            },
            rest_length_m: working.geometry[index].rest_length_m,
            mount_local_m: working.geometry[index].mount_local_m,
        });
        let aero_output = solve_aero(&AeroInput {
            aero: &spec.aero,
            drs: &spec.drs,
            position_world_m: com,
            orientation,
            velocity_world_mps: linear,
            wind_world_mps: aero_env.wind_world_mps,
            air_density_kg_m3: aero_env.air_density_kg_m3,
            wheels: aero_wheels,
            drs_requested: controls.drs,
            drag_scale: aero_env.drag_scale,
            downforce_coefficient_override: aero_env.downforce_coefficient_override,
            body_drag_coefficient: spec.drag_coefficient,
            frontal_area_m2: spec.frontal_area_m2,
            dirty_air_exposure: aero_env.dirty_air_exposure,
        });
        for load in &aero_output.loads {
            forces.push(AppliedForce {
                force_world_n: load.force_world_n,
                point_world_m: load.point_world_m,
            });
        }
        working.last_aero_force_world_n = aero_output.total_force_world_n;

        // 终态转速使用刚积分后的轮速。
        let mut final_spin_sum = 0.0f32;
        for index in 0..4 {
            if spec.wheels[index].driven {
                final_spin_sum += working.wheels[index].spin_rad_s;
            }
        }
        let final_raw_rpm = wheel_rpm(final_spin_sum, driven_count, ratio, spec.engine.final_drive);
        working.engine_rpm = if driven_count == 0 || working.gear == 0 || ratio == 0.0 {
            idle_rpm
        } else if final_raw_rpm >= redline_rpm {
            redline_rpm
        } else {
            final_raw_rpm.clamp(idle_rpm, redline_rpm)
        };

        // 事务提交前检查：任何非有限值都拒绝提交，不触碰 self。
        if !forces_finite(&forces)
            || !aero_output_finite(&aero_output)
            || !working.wheels.iter().all(wheel_state_finite)
            || !working.engine_rpm.is_finite()
        {
            return Err(DynamicsError::NonFinite);
        }
        *self = working;
        Ok(DynamicsOutput {
            forces,
            aero: aero_output,
        })
    }

    /// 用刚体当前快照 + 核心轮端/传动状态组装 [`VehicleState`]（不改状态）。
    ///
    /// 参考位置为质心减去姿态旋转后的 `(0, cg_height_m, 0)`；`speed_mps` 是线速度在
    /// 前向上的投影。
    pub fn vehicle_state(&self, chassis: &ChassisSnapshot) -> Result<VehicleState, DynamicsError> {
        let snapshot = validate_chassis(chassis)?;
        let reference_position =
            snapshot.com - snapshot.orientation * Vec3::new(0.0, self.spec.cg_height_m, 0.0);
        let forward = snapshot.orientation * Vec3::NEG_Z;
        let wheels: [WheelState; 4] = std::array::from_fn(|index| {
            let wheel = &self.wheels[index];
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
        let state = VehicleState {
            position: reference_position,
            orientation: snapshot.orientation,
            linear_velocity: snapshot.linear,
            angular_velocity: snapshot.angular,
            speed_mps: snapshot.linear.dot(forward),
            wheels,
            engine_rpm: self.engine_rpm,
            gear: self.gear,
        };
        if !vehicle_state_finite(&state) {
            return Err(DynamicsError::NonFinite);
        }
        Ok(state)
    }

    /// `add_vehicle` 的初始快照：`position = pose.position`，姿态归一化一次，零速度，
    /// 轮态默认，`rpm = idle`，`gear = 1`。
    pub fn initial_vehicle_state(&self, pose: Pose) -> Result<VehicleState, DynamicsError> {
        if !pose.position.is_finite() {
            return Err(DynamicsError::InvalidInput(
                "vehicle pose position must be finite".to_owned(),
            ));
        }
        let orientation = pose.orientation;
        if !orientation.is_finite() || orientation.length_squared() <= 1.0e-8 {
            return Err(DynamicsError::InvalidInput(
                "vehicle pose orientation must be finite and non-zero".to_owned(),
            ));
        }
        let state = VehicleState {
            position: pose.position,
            orientation: orientation.normalize(),
            linear_velocity: Vec3::ZERO,
            angular_velocity: Vec3::ZERO,
            speed_mps: 0.0,
            wheels: [WheelState::default(); 4],
            engine_rpm: self.spec.engine.idle_rpm,
            gear: 1,
        };
        if !vehicle_state_finite(&state) {
            return Err(DynamicsError::NonFinite);
        }
        Ok(state)
    }

    /// `set_vehicle_velocity` 的纯滚动轮速同步：每轮
    /// `spin = forward_speed / radius.max(0.05)`。只改 `spin_rad_s`。
    pub fn sync_wheel_spin_to_rolling(
        &mut self,
        chassis: &ChassisSnapshot,
    ) -> Result<(), DynamicsError> {
        let snapshot = validate_chassis(chassis)?;
        let forward = snapshot.orientation * Vec3::NEG_Z;
        let rolling_forward_speed = snapshot.linear.dot(forward);
        let spins: [f32; 4] = std::array::from_fn(|index| {
            rolling_forward_speed / self.geometry[index].radius_m.max(WHEEL_RADIUS_MIN_M)
        });
        if !spins.iter().all(|spin| spin.is_finite()) {
            return Err(DynamicsError::NonFinite);
        }
        for (wheel, spin) in self.wheels.iter_mut().zip(spins) {
            wheel.spin_rad_s = spin;
        }
        Ok(())
    }
}

/// 按冻结公式编译四轮几何。字面量与求值顺序不可改：`9.81` 是静态压缩的冻结字面量，
/// 不是 [`GRAVITY`]。
fn compile_geometry(spec: &VehicleSpec) -> [WheelGeometry; 4] {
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
        // 与 Jolt 轮端几何一致：未装载长度是设计长度加静载压缩，因此车放到地面
        // 上时处于静平衡而不是先砸到弹簧上。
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

fn geometry_is_finite(geom: &WheelGeometry) -> bool {
    geom.radius_m.is_finite()
        && geom.rest_length_m.is_finite()
        && geom.max_length_m.is_finite()
        && geom.mount_local_m.is_finite()
}

/// 校验并归一化底盘快照；消息与阈值冻结。
fn validate_chassis(chassis: &ChassisSnapshot) -> Result<NormalizedChassis, DynamicsError> {
    let com = chassis.com_world_m;
    if !com.is_finite() {
        return Err(DynamicsError::InvalidInput(
            "chassis com_world_m must be finite".to_owned(),
        ));
    }
    let linear = chassis.linear_velocity_world_mps;
    if !linear.is_finite() {
        return Err(DynamicsError::InvalidInput(
            "chassis linear_velocity_world_mps must be finite".to_owned(),
        ));
    }
    let angular = chassis.angular_velocity_world_radps;
    if !angular.is_finite() {
        return Err(DynamicsError::InvalidInput(
            "chassis angular_velocity_world_radps must be finite".to_owned(),
        ));
    }
    let orientation = chassis.orientation;
    let length_squared = orientation.length_squared();
    if !orientation.is_finite() || !length_squared.is_finite() || length_squared <= 1.0e-12 {
        return Err(DynamicsError::InvalidInput(
            "chassis orientation must be finite with a finite non-zero norm".to_owned(),
        ));
    }
    Ok(NormalizedChassis {
        com,
        orientation: orientation.normalize(),
        linear,
        angular,
    })
}

fn forces_finite(forces: &[AppliedForce]) -> bool {
    forces
        .iter()
        .all(|applied| applied.force_world_n.is_finite() && applied.point_world_m.is_finite())
}

fn aero_output_finite(output: &AeroOutput) -> bool {
    output.total_force_world_n.is_finite()
        && output.total_torque_about_com_world_nm.is_finite()
        && output.loads.iter().all(|load| {
            load.point_world_m.is_finite()
                && load.point_offset_from_com_m.is_finite()
                && load.force_world_n.is_finite()
                && load.torque_about_com_world_nm.is_finite()
        })
}

fn wheel_state_finite(wheel: &WheelDynamicsState) -> bool {
    wheel.spin_rad_s.is_finite()
        && wheel.rotation_rad.is_finite()
        && wheel.steer_angle_rad.is_finite()
        && wheel.load_n.is_finite()
        && wheel.slip_ratio.is_finite()
        && wheel.slip_angle.is_finite()
        && wheel.suspension_length_m.is_finite()
}

fn vehicle_state_finite(state: &VehicleState) -> bool {
    state.position.is_finite()
        && state.orientation.is_finite()
        && state.linear_velocity.is_finite()
        && state.angular_velocity.is_finite()
        && state.speed_mps.is_finite()
        && state.wheels.iter().all(|wheel| {
            wheel.rotation.is_finite()
                && wheel.steer_angle.is_finite()
                && wheel.angular_velocity.is_finite()
                && wheel.slip_ratio.is_finite()
                && wheel.slip_angle.is_finite()
                && wheel.load_n.is_finite()
        })
        && state.engine_rpm.is_finite()
}

/// 校验车辆规格；规则与错误消息逐字冻结自 Rapier 竖切片。
pub fn validate_vehicle_spec(spec: &VehicleSpec) -> Result<(), DynamicsError> {
    let invalid = |message: String| Err(DynamicsError::InvalidVehicleSpec(message));
    if !(spec.mass_kg.is_finite() && spec.mass_kg > 0.0) {
        return invalid("mass_kg must be finite and positive".to_owned());
    }
    if !(spec.cg_height_m.is_finite() && spec.cg_height_m > 0.05) {
        return invalid("cg_height_m must be finite and above 0.05 m".to_owned());
    }
    if !(spec.max_steer_angle_deg.is_finite() && spec.max_steer_angle_deg >= 0.0) {
        return invalid("max_steer_angle_deg must be finite and non-negative".to_owned());
    }
    for (index, wheel) in spec.wheels.iter().enumerate() {
        if !wheel.position.is_finite() {
            return invalid(format!("wheel {index} position must be finite"));
        }
        if !(wheel.radius_m.is_finite() && wheel.radius_m > 0.0) {
            return invalid(format!(
                "wheel {index} radius_m must be finite and positive"
            ));
        }
        let suspension = &wheel.suspension;
        if !(suspension.spring_rate_n_per_m.is_finite() && suspension.spring_rate_n_per_m > 0.0) {
            return invalid(format!(
                "wheel {index} spring_rate_n_per_m must be finite and positive"
            ));
        }
        if !(suspension.damper_bump_ns_per_m.is_finite() && suspension.damper_bump_ns_per_m >= 0.0)
        {
            return invalid(format!(
                "wheel {index} damper_bump_ns_per_m must be finite and non-negative"
            ));
        }
        if !(suspension.damper_rebound_ns_per_m.is_finite()
            && suspension.damper_rebound_ns_per_m >= 0.0)
        {
            return invalid(format!(
                "wheel {index} damper_rebound_ns_per_m must be finite and non-negative"
            ));
        }
        if !(suspension.travel_m.is_finite() && suspension.travel_m > 0.0) {
            return invalid(format!(
                "wheel {index} travel_m must be finite and positive"
            ));
        }
    }
    let tyres = &spec.tyres;
    if !(tyres.peak_friction.is_finite() && tyres.peak_friction >= 0.0) {
        return invalid("tyres.peak_friction must be finite and non-negative".to_owned());
    }
    if !(tyres.lateral_peak_slip_deg.is_finite() && tyres.lateral_peak_slip_deg > 0.0) {
        return invalid("tyres.lateral_peak_slip_deg must be finite and positive".to_owned());
    }
    if !(tyres.longitudinal_peak_slip.is_finite() && tyres.longitudinal_peak_slip > 0.0) {
        return invalid("tyres.longitudinal_peak_slip must be finite and positive".to_owned());
    }
    if !tyres.falloff_level.is_finite() {
        return invalid("tyres.falloff_level must be finite".to_owned());
    }
    let engine = &spec.engine;
    if !(engine.idle_rpm.is_finite()
        && engine.redline_rpm.is_finite()
        && engine.redline_rpm > engine.idle_rpm
        && engine.idle_rpm > 0.0)
    {
        return invalid(
            "engine idle_rpm/redline_rpm must be finite with redline > idle > 0".to_owned(),
        );
    }
    if !(engine.peak_torque_nm.is_finite() && engine.peak_torque_nm >= 0.0) {
        return invalid("engine.peak_torque_nm must be finite and non-negative".to_owned());
    }
    if engine
        .gear_ratios
        .iter()
        .any(|ratio| !(ratio.is_finite() && *ratio > 0.0))
    {
        return invalid("engine.gear_ratios must all be finite and positive".to_owned());
    }
    if !(engine.final_drive.is_finite() && engine.final_drive > 0.0) {
        return invalid("engine.final_drive must be finite and positive".to_owned());
    }
    if !(spec.brakes.max_torque_nm.is_finite() && spec.brakes.max_torque_nm >= 0.0) {
        return invalid("brakes.max_torque_nm must be finite and non-negative".to_owned());
    }
    if !spec.brakes.front_share.is_finite() {
        return invalid("brakes.front_share must be finite".to_owned());
    }
    if !spec.drivetrain.efficiency.is_finite() {
        return invalid("drivetrain.efficiency must be finite".to_owned());
    }
    Ok(())
}

/// 当前挡位对应的总传动比（含倒挡符号）。分支与回退顺序冻结。
pub fn gear_ratio(spec: &VehicleSpec, gear: i32, gear_count: i32) -> f32 {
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

/// 由驱动轮自转角速度之和求发动机转速（rpm）。
pub fn wheel_rpm(spin_sum: f32, driven_count: usize, ratio: f32, final_drive: f32) -> f32 {
    if driven_count == 0 || ratio == 0.0 {
        return 0.0;
    }
    let average_spin = spin_sum / driven_count as f32;
    average_spin.abs() * ratio.abs() * final_drive * 60.0 / std::f32::consts::TAU
}

/// 归一化轮胎滑移曲线：`0 -> 0`，线性升到 `peak` 处为 1，在 `3*peak` 处线性降到
/// `falloff.clamp(0,1)` 并保持。
///
/// 非有限 `slip`、或 `peak` 非有限/`<= 0` 返回 0；非有限 `falloff` 视为 0。
pub fn tire_curve(slip: f32, peak: f32, falloff: f32) -> f32 {
    let slip = slip.abs();
    if !slip.is_finite() || !(peak.is_finite() && peak > 0.0) {
        return 0.0;
    }
    let falloff = if falloff.is_finite() {
        falloff.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if slip <= peak {
        (slip / peak).clamp(0.0, 1.0)
    } else if slip < 3.0 * peak {
        let t = ((slip - peak) / (2.0 * peak)).clamp(0.0, 1.0);
        1.0 + (falloff - 1.0) * t
    } else {
        falloff
    }
}
