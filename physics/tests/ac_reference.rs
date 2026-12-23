//! 拟真物理基准的数值回归：验证 ISA 理想气体与胎内气体定律，
//! 并用 AC / CSP 的公开观测值反向检验「哪些能抄、哪些不能抄」。

use vettura_physics::ac_reference as phys;

fn close(actual: f64, expected: f64, eps: f64) {
    assert!(
        (actual - expected).abs() <= eps,
        "期望 {expected}，实际 {actual}（容差 {eps}）"
    );
}

#[test]
fn isa_air_density_matches_standard_atmosphere() {
    // ISA 海平面 15 °C 的标准值 1.225 kg/m³
    close(phys::ideal_air_density_kg_m3(15.0, 0.0), 1.2250, 1e-4);
    // AC plain 的 1.2922 - 0.0041*T 在 0 °C 与理想气体重合
    close(phys::ideal_air_density_kg_m3(0.0, 0.0), 1.2922, 1e-3);
    // 海拔升高 → 气压下降 → 密度下降（Spa 约 400 m，14 °C ≈ 1.172）
    let sea = phys::ideal_air_density_kg_m3(14.0, 0.0);
    let spa = phys::ideal_air_density_kg_m3(14.0, 400.0);
    assert!(spa < sea);
    close(spa, 1.1721, 1e-3);
    // 与 CSP Spa 14 °C 实测区间 1.157..1.172 的上沿相接
    assert!((1.157..=1.173).contains(&spa));
}

#[test]
fn vanilla_air_density_formula_is_only_a_sea_level_linearisation() {
    // 0..40 °C 内 AC 线性式与理想气体偏差 ≤ 0.51 %，说明它是海平面线性化，
    // 但它不含海拔项，400 m 处会高估 5 % 以上——因此只抄物理式。
    for t in 0..=40 {
        let ac = 1.2922_f64 - 0.0041 * t as f64;
        let ideal = phys::ideal_air_density_kg_m3(t as f64, 0.0);
        assert!(((ac / ideal) - 1.0).abs() < 0.006, "T={t} °C 偏差过大");
    }
    let spa_ideal = phys::ideal_air_density_kg_m3(14.0, 400.0);
    let spa_ac = 1.2922_f64 - 0.0041 * 14.0;
    assert!((spa_ac / spa_ideal - 1.0) > 0.05);
}

#[test]
fn tyre_pressure_gas_law_explains_both_ac_and_csp_slopes() {
    // 10 psi @26 °C → 80 °C：CSP 的 0.084 psi/°C 与气体定律一致
    let csp_like = phys::tyre_pressure_psi_gas_law(10.0, 26.0, 80.0);
    close(csp_like, 14.458, 1e-3);
    let csp_slope = (csp_like - 10.0) / (80.0 - 26.0);
    close(csp_slope, 0.0826, 1e-3);

    // 33 psi @26 °C → 80 °C：斜率 0.1594 才是 plain AC 0.16 的隐含基线
    let vanilla_like = phys::tyre_pressure_psi_gas_law(33.0, 26.0, 80.0);
    close(vanilla_like, 41.610, 1e-3);
    let vanilla_slope = (vanilla_like - 33.0) / (80.0 - 26.0);
    close(vanilla_slope, 0.1594, 1e-3);

    // 因此 plain AC「10 psi 基线 + 0.16 psi/°C」不自洽，不采纳为拟真数据
    let ac_claim = 10.0 + 0.16 * (80.0 - 26.0);
    assert!(ac_claim - csp_like > 4.0);
}

#[test]
fn tyre_pressure_scales_with_cold_pressure() {
    // 同一温升下，高冷压胎的压力涨幅更大——固定斜率做不到这一点
    let low = phys::tyre_pressure_psi_gas_law(10.0, 26.0, 80.0) - 10.0;
    let high = phys::tyre_pressure_psi_gas_law(33.0, 26.0, 80.0) - 33.0;
    assert!(high > low * 1.8);
    // 温度不变则压力不变
    close(phys::tyre_pressure_psi_gas_law(26.0, 26.0, 26.0), 26.0, 1e-9);
}
