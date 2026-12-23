//! 拟真物理基准：仅收录能用第一性原理检验的公式（纯数据，不参与求解）。
//!
//! 来源背景：整理 rustyAC 公开移植报告中关于 AC / CSP 的观测值时发现，
//! 「与原版 AC 一致」并不等于「更拟真」——其中大量数值是游戏性补偿、
//! 赛事流程简化或数据缺失时的 fallback。本模块**只保留物理定律成立的部分**，
//! 并用标准物理公式（而非照抄 AC 的经验拟合）表达，反过来校验观测值。
//!
//! 被剔除的项目及逐条理由见 [`docs/ac-physics-data.md`](../../docs/ac-physics-data.md)。
//! 不含任何 GPL 源码、反汇编函数地址或逆向常量表；不接入 `Simulation` /
//! `VehicleBackend`，改动手感需单独评估与 A/B 回归。

/// 干空气比气体常数，J/(kg·K)。
pub const R_AIR_J_PER_KG_K: f64 = 287.058;

/// 海平面标准大气压（ISA），Pa。
pub const SEA_LEVEL_PRESSURE_PA: f64 = 101_325.0;

/// 对流层上限，m；以下 ISA 气压公式有效。
pub const TROPOSPHERE_LIMIT_M: f64 = 11_000.0;

/// ISA 标准大气压（Pa）：`p0 × (1 - 2.25577e-5 × h)^5.25588`。
///
/// 对 `h` 夹到 0..11 km，避免超出对流层公式的适用范围。
pub fn isa_pressure_pa(altitude_m: f64) -> f64 {
    let h = altitude_m.clamp(0.0, TROPOSPHERE_LIMIT_M);
    SEA_LEVEL_PRESSURE_PA * (1.0 - 2.25577e-5 * h).powf(5.25588)
}

/// 干空气密度（kg/m³）：理想气体 `ρ = p(h) / (R · T)`。
///
/// `air_temp_c` 为环境气温（°C），`altitude_m` 为海拔（m）。同时计入气温与
/// 气压，是当前 Vettura 只按海拔衰减的 `1.225 × exp(-h/8500)` 所缺的那一半。
///
/// 与 AC plain 的线性经验式 `1.2922 - 0.0041 × T` 相比：该式正好是本式在
/// 海平面、0..40 °C 的一阶线性化（偏差 ≤ 0.51 %），但它完全不含海拔项，
/// 因此 Spa（约 400 m）会高估约 5.4 %。用物理式即可，无需抄拟合常数。
/// 15 °C 海平面 → 1.2250 kg/m³（ISA 标准值）。
pub fn ideal_air_density_kg_m3(air_temp_c: f64, altitude_m: f64) -> f64 {
    let temp_k = (air_temp_c + 273.15).max(1.0);
    isa_pressure_pa(altitude_m) / (R_AIR_J_PER_KG_K * temp_k)
}

/// 胎内压力（psi，表压）：理想气体 `p_abs = p0_abs × T / T0`。
///
/// 以 `cold_pressure_psi`（`cold_temp_c` 时的冷压）为基准，按**绝对温度**
/// 与**绝对压力**比例演化，再减去大气压回到表压。这样就不用像 AC 那样
/// 假设一个固定斜率：斜率天然随胎压与温度变化，也保留了车数据对冷压的区分。
///
/// 校验：10 psi @26 °C 的胎升至 80 °C → 14.46 psi（割线斜率 0.0826 psi/°C，
/// 与 CSP 观测的 0.084 相符）；33 psi @26 °C → 41.61 psi（斜率 0.1594，
/// 与 plain AC 的 0.16 相符）。可见 plain AC 的 0.16 隐含约 33 psi 冷压，
/// 与它自身 10 psi 基线不自洽，属于游戏性放大，故不采纳。
pub fn tyre_pressure_psi_gas_law(
    cold_pressure_psi: f64,
    cold_temp_c: f64,
    core_temp_c: f64,
) -> f64 {
    const ATM_PSI: f64 = 14.695_948_5;
    let t0_k = (cold_temp_c + 273.15).max(1.0);
    let t_k = (core_temp_c + 273.15).max(1.0);
    let p0_abs = (cold_pressure_psi + ATM_PSI).max(ATM_PSI);
    (p0_abs * (t_k / t0_k) - ATM_PSI).max(0.0)
}
