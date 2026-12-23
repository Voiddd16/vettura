//! AC / CSP 物理观测基准的数值回归。
//!
//! 这些断言锁定的是**上游观测事实**（见 `docs/ac-physics-data.md`），
//! 不是我们的运行时物理；改公式时这里会报出偏差，便于核对引用是否有误。

use vettura_physics::ac_reference as ac;

fn close(actual: f32, expected: f32, eps: f32) {
    assert!(
        (actual - expected).abs() <= eps,
        "期望 {expected}，实际 {actual}（容差 {eps}）"
    );
}

#[test]
fn vanilla_air_density_matches_observed_values() {
    close(ac::vanilla_air_density(14.0), 1.2348, 1e-4);
    close(ac::vanilla_air_density(26.0), 1.1856, 1e-4);
    // 与 CSP 的 5–6 % 密度差
    let plain = ac::vanilla_air_density(14.0);
    let csp = ac::CSP_AIR_DENSITY_EXAMPLE_14C;
    assert!(((plain - csp) / plain - 0.056).abs() < 0.002);
    assert!(ac::CSP_AIR_DENSITY_SPA_14C_RANGE.0 <= csp);
    assert!(csp <= ac::CSP_AIR_DENSITY_SPA_14C_RANGE.1);
}

#[test]
fn tyre_pressure_laws_match_observed_values() {
    // plain AC 静止 80 °C → 18.64 psi（与 grip_investigation.md 遥测一致）
    close(ac::vanilla_tyre_pressure_psi(80.0), 18.64, 1e-4);
    close(ac::vanilla_tyre_pressure_psi(26.0), ac::REFERENCE_COLD_PRESSURE_PSI, 1e-4);
    // CSP F2004 热胎明显低于 plain AC
    let plain_hot = ac::vanilla_tyre_pressure_psi(112.0);
    let csp_hot = ac::csp_tyre_pressure_psi_f2004(112.0);
    assert!(plain_hot - csp_hot > 5.0);
    close(ac::csp_tyre_pressure_psi_f2004(112.0), 18.194, 1e-3);
}

#[test]
fn dynamic_track_grip_is_clamped_to_85_100_percent() {
    close(ac::dynamic_track_grip_percent(100.0, 1.0, 5), 100.0, 1e-6);
    close(ac::dynamic_track_grip_percent(88.0, 0.5, 10), 93.0, 1e-6);
    close(ac::dynamic_track_grip_percent(86.0, -2.0, 10), 85.0, 1e-6);
}

#[test]
fn rad_per_s_conversions_preserve_precision_paths() {
    // 1000 rpm = 104.719755... rad/s
    let w = 1000.0 / 60.0 * std::f64::consts::TAU;
    close(ac::rad_per_s_to_rpm_f32(w as f32), 1000.0, 0.01);
    close(ac::rad_per_s_to_rpm_f64(w) as f32, 1000.0, 0.001);
}

#[test]
fn constants_match_upstream_observations() {
    close(ac::VANILLA_PHYSICS_STEP_HZ, 333.333_34, 1e-4);
    close(ac::AI_ULTRA_GRIP, 1.2, 1e-6);
    close(ac::IDLE_TORQUE_FLOOR_NM, 15.0, 1e-6);
    close(ac::NO_FUEL_DRAG_NM_PER_RPM, 0.01, 1e-6);
    close(ac::CLUTCH_TORQUE_FALLBACK_NM, 450.0, 1e-6);
    close(ac::IDLE_SPEED_FALLBACK_RPM, 1000.0, 1e-6);
    close(ac::SHIFT_TIME_FALLBACK_UP_S, 0.1, 1e-6);
    close(ac::SHIFT_TIME_FALLBACK_DOWN_S, 0.15, 1e-6);
    close(ac::AUTOCLUTCH_SPEED_FALLBACK_LO_RPM, 1500.0, 1e-6);
    close(ac::AUTOCLUTCH_SPEED_FALLBACK_HI_RPM, 2500.0, 1e-6);
    assert_eq!(ac::LIMITER_RATE_FALLBACK_STEPS, 50);
    close(ac::TURBO_LAG_SMOOTHING, 0.003, 1e-6);
    close(ac::DEFAULT_TC_SLIP_RATIO_LIMIT, 0.08, 1e-6);
    assert_eq!(ac::DEFAULT_TC_LEVEL, 4);
    close(ac::TYRE_BLANKET_TEMPERATURE_C, 80.0, 1e-6);
    close(ac::TYRE_BLANKET_RELEASE_SPEED_MPS, 10.0 / 3.6, 1e-6);
    assert_eq!(ac::CSP_MESH_COLLIDER_KEYS.len(), 4);
}
