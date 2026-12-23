//! Assetto Corsa 1.16 / CSP 物理观测基准（纯数据，不参与解析与求解）。
//!
//! 本模块只收录**已公开观测到的数值与经验公式**，来源为 rustyAC 的移植报告
//! （`docs/port/conditions.md`、`docs/port/drivetrain.md`、
//! `docs/port/grip_investigation.md`），用于后续物理对齐时作可编译、可测试的
//! 参照物。不含任何 GPL 源码、反汇编函数地址或逆向常量表。
//!
//! 约定：
//! - 单位写在名字或注释里，不靠调用方猜；
//! - 这里**不接入** `Simulation` / `VehicleBackend`，改动手感需要单独评估与验证；
//! - 逐项与我们实现的差异见 [`docs/ac-physics-data.md`](../../docs/ac-physics-data.md)。

/// 原版 `acs.exe` 1.16 的空气密度（kg/m³）：`1.2922 - 0.0041 × 气温 °C`。
///
/// 与原版一致，与海拔无关。14 °C → 1.2348，26 °C → 1.1856。
/// CSP 会在此基础上按海拔稀薄空气，Spa 14 °C 实测为 1.157–1.172。
pub fn vanilla_air_density(air_temp_c: f32) -> f32 {
    1.2922 - 0.0041 * air_temp_c
}

/// 原版胎压规律（psi）：26 °C 时 10 psi，每升高 1 °C 加 0.16 psi。
///
/// 80 °C → 18.64 psi。适用于 plain `acs.exe` / 无 CSP。
pub fn vanilla_tyre_pressure_psi(core_temp_c: f32) -> f32 {
    10.0 + 0.16 * (core_temp_c - 26.0)
}

/// CSP 胎压规律拟合（F2004、气温 14 °C、冷压约 10 psi，三圈内误差 < 0.03 psi）。
///
/// `10.97 + 0.084 × (core - 26)`。热胎比 plain AC 低约 6 psi，带来约
/// 1–2.4 % 抓地损失、22–30 % 更软的胎体刚度。
pub fn csp_tyre_pressure_psi_f2004(core_temp_c: f32) -> f32 {
    10.97 + 0.084 * (core_temp_c - 26.0)
}

/// 动态赛道抓地（%）：`clamp(start + laps × gain, 85, 100)`。
///
/// `start` 来自 `race.ini [DYNAMIC_TRACK] SESSION_START`，`gain` 来自 `LAP_GAIN`。
pub fn dynamic_track_grip_percent(start_percent: f32, gain_percent: f32, laps: u32) -> f32 {
    (start_percent + laps as f32 * gain_percent).clamp(85.0, 100.0)
}

/// rad/s → rpm，原版单精度路径：`((float)w * 0.15915507f) * 60f`。
pub fn rad_per_s_to_rpm_f32(rad_per_s: f32) -> f32 {
    (rad_per_s * 0.15915507_f32) * 60.0
}

/// rad/s → rpm，原版双精度路径（自动离合 / 降挡保护 / H 挡）：乘 `0.15915507152579872`。
pub fn rad_per_s_to_rpm_f64(rad_per_s: f64) -> f64 {
    (rad_per_s * 0.15915507152579872_f64) * 60.0
}

/// 原版物理步长（Hz）：固定 3 ms 一步。我们是 600 Hz，见 `docs/ac-physics-data.md`。
pub const VANILLA_PHYSICS_STEP_HZ: f32 = 1000.0 / 3.0;

/// `ai.ini [ULTRA_GRIP] VALUE`：AI 离油门时获得的额外抓地倍率（+20 %）。
pub const AI_ULTRA_GRIP: f32 = 1.2;

/// 油门与 TC 默认：TC level 4 of 10、`traction_control.lut` 的 `SLIP_RATIO_LIMIT = 0.08`。
pub const DEFAULT_TC_LEVEL: u32 = 4;
pub const DEFAULT_TC_SLIP_RATIO_LIMIT: f32 = 0.08;

/// 发动机低于怠速时的扭矩下限（Nm），这就是原版全部的怠速控制。
pub const IDLE_TORQUE_FLOOR_NM: f32 = 15.0;
/// 断油 / 死机时每 rpm 的拖曳扭矩（Nm/rpm）。
pub const NO_FUEL_DRAG_NM_PER_RPM: f32 = 0.01;

/// 原版缺省回退值（`drivetrain.md` §3.3，例如 F2004 FWD 变体里原值为 0 时）。
pub const CLUTCH_TORQUE_FALLBACK_NM: f32 = 450.0;
pub const IDLE_SPEED_FALLBACK_RPM: f32 = 1000.0;
pub const SHIFT_TIME_FALLBACK_UP_S: f32 = 0.1;
pub const SHIFT_TIME_FALLBACK_DOWN_S: f32 = 0.15;
pub const AUTOCLUTCH_SPEED_FALLBACK_LO_RPM: f32 = 1500.0;
pub const AUTOCLUTCH_SPEED_FALLBACK_HI_RPM: f32 = 2500.0;
pub const LIMITER_RATE_FALLBACK_STEPS: u32 = 50;
/// Turbo lag / 发动机损伤 / 控制器平滑使用的常量（不是步长）。
pub const TURBO_LAG_SMOOTHING: f32 = 0.003;

/// Spa 14 °C、CSP 开启时的空气密度范围；plain AC 同温下为 1.2348（少 5–6 %）。
pub const CSP_AIR_DENSITY_SPA_14C_RANGE: (f32, f32) = (1.157, 1.172);
/// 模拟 CSP 薄空气用的实验常数（非 AC 原生开关）。
pub const CSP_AIR_DENSITY_EXAMPLE_14C: f32 = 1.165;

/// 会话启动状态（`grip_investigation.md` §2、§11）：胎毯 80 °C 保持到 10 km/h，
/// 冷压 10 psi、燃油 80 l、赛道抓地 100 %、气温 14 °C / 路面 20 °C（用户 `race.ini`）。
pub const TYRE_BLANKET_TEMPERATURE_C: f32 = 80.0;
pub const TYRE_BLANKET_RELEASE_SPEED_MPS: f32 = 10.0 / 3.6;
pub const REFERENCE_COLD_PRESSURE_PSI: f32 = 10.0;
pub const REFERENCE_FUEL_LITRES: f32 = 80.0;
pub const REFERENCE_AIR_TEMPERATURE_C: f32 = 14.0;
pub const REFERENCE_ROAD_TEMPERATURE_C: f32 = 20.0;

/// 风的抽值规则（`conditions.md` §4.3）：基础风速在配置的 `[min, max]` 内抽，
/// 再乘 0.8–1.2，方向在 `DIRECTION_DEG ± 20°`，风速以 60 s 周期摆动 10 %。
pub const WIND_SPEED_JITTER_RANGE: (f32, f32) = (0.8, 1.2);
pub const WIND_DIRECTION_JITTER_DEG: f32 = 20.0;
pub const WIND_SWING_FRACTION: f32 = 0.10;
pub const WIND_SWING_PERIOD_S: f32 = 60.0;

/// 路肩 / 车身网格碰撞的 CSP 实验键（`grip_investigation.md` §8.1）。
/// 仅作观测记录；CSP 的具体碰撞规则尚未证实，不要据此改 Jolt 碰撞设置。
pub const CSP_MESH_COLLIDER_KEYS: &[&str] = &[
    "ENABLE_MESH_COLLIDER_SOONER",
    "CLAMP_MESH_COLLIDERS",
    "EXTEND_COLLIDER_BOXES",
    "ODE_BATCH_RAYCAST",
];
