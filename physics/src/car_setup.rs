//! 玩家调校：键值表 + 语义摘要 + 写回物理参数。
//!
//! 可调项的**声明**来自车模 `setup.ini`（在 `vettura-assets`），这里只负责：
//! 1. 存玩家的选择（key → 值），不写死字段表；
//! 2. 算摘要，供跨节继承与联机比对；
//! 3. 把 key 翻译成物理字段——这是唯一做翻译的地方。
//!
//! 没有 `setup.ini` 的车会得到空表，调校页显示"此车无可调项"。

use std::collections::BTreeMap;

use crate::VehicleSpec;
use crate::spec::Wheel;

/// 一套调校：模组项 key → 数值。只存被改过的项，没写的沿用原厂。
pub type CarSetup = BTreeMap<String, f64>;

/// 枚举型项（轮胎配方）的 id 表，与数值表分开。
pub type CarSetupEnums = BTreeMap<String, String>;

/// FNV-1a 64：与 `race-control` / `race-weekend` 的摘要算法一致。
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// 数值表的语义摘要：key 按字典序写，值按 f64 位模式写。
/// 空的数值表有固定摘要，便于联机比对"没改过"。
pub fn setup_digest(setup: &CarSetup, enums: &CarSetupEnums) -> u64 {
    let mut bytes = Vec::new();
    for (key, value) in setup {
        bytes.extend_from_slice(key.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    bytes.push(0xff);
    for (key, value) in enums {
        bytes.extend_from_slice(key.as_bytes());
        bytes.push(0);
        bytes.extend_from_slice(value.as_bytes());
        bytes.push(0);
    }
    fnv1a64(&bytes)
}

/// 摘要的 16 位十六进制形式，跨语言传给 Godot（GDScript int 放不下 u64）。
pub fn setup_digest_hex(setup: &CarSetup, enums: &CarSetupEnums) -> String {
    format!("{:016x}", setup_digest(setup, enums))
}

/// 把 key 尾部的轮位解析成 `Wheel`。`LF` / `RF` / `LR` / `RR`。
fn wheel_from_suffix(key: &str) -> Option<Wheel> {
    let suffix = key.rsplit('_').next()?;
    match suffix {
        "LF" => Some(Wheel::FrontLeft),
        "RF" => Some(Wheel::FrontRight),
        "LR" => Some(Wheel::RearLeft),
        "RR" => Some(Wheel::RearRight),
        _ => None,
    }
}

/// 把调校写回车辆规格。`pressures` 收集需要调用方通过 `world` 设置的胎压
/// （运行时胎压由 world 的车辆状态管理，不在 `VehicleSpec` 里）。
/// 未知 key 也记在返回值里，由调用方决定如何提示。
///
/// 只写有物理落点的项：AC 的 `setup.ini` 里还有电子/差速器这类项，
/// 暂时没有对应字段，跳过而不是硬套到一个不相干的倍率上。
pub fn apply_setup(
    spec: &mut VehicleSpec,
    setup: &CarSetup,
    enums: &CarSetupEnums,
) -> (Vec<(Wheel, f32)>, Vec<String>) {
    let mut pressures = Vec::new();
    let mut unknown = Vec::new();
    for (key, value) in setup {
        let factor = |raw: f64| -> f32 {
            if raw.is_finite() {
                raw.clamp(0.1, 10.0) as f32
            } else {
                1.0
            }
        };
        let angle_deg = |raw: f64| -> f32 {
            if raw.is_finite() {
                raw.clamp(-30.0, 30.0) as f32
            } else {
                0.0
            }
        };
        let pressure = |raw: f64| -> f32 {
            if raw.is_finite() {
                raw.clamp(0.5, 120.0) as f32
            } else {
                20.0
            }
        };

        // 翼片是整车项（无轮位后缀）。值已存在调校表里并参与摘要/继承，
        // 但 Cl·A 是物理量，不能直接拿档位覆盖；真正应用要按车模的
        // wing_*.lut 查表换算，等 assets 暴露那张表后再接，不在此硬套倍率。
        if key.starts_with("WING_") {
            continue;
        }

        if let Some(wheel) = wheel_from_suffix(key) {
            let susp = &mut spec.wheels[wheel.index()].suspension;
            if key.starts_with("CAMBER_") {
                susp.static_camber_deg = angle_deg(*value);
            } else if key.starts_with("DAMP_BUMP_") {
                susp.damper_bump_ns_per_m *= factor(*value);
            } else if key.starts_with("DAMP_REBOUND_") {
                susp.damper_rebound_ns_per_m *= factor(*value);
            } else if key.starts_with("DAMP_FAST_BUMP_") {
                susp.fast_bump_damper_ns_per_m *= factor(*value);
            } else if key.starts_with("DAMP_FAST_REBOUND_") {
                susp.fast_rebound_damper_ns_per_m *= factor(*value);
            } else if key.starts_with("SPRING_RATE_") {
                susp.spring_rate_n_per_m *= factor(*value);
            } else if key.starts_with("ARB_") {
                susp.anti_roll_n_per_m *= factor(*value);
            } else if key.starts_with("ROD_LENGTH_") {
                // AC 的 ROD_LENGTH 是毫米；相对原厂值按倍率处理。
                susp.travel_m *= factor(*value);
            } else if key.starts_with("PACKER_RANGE_") {
                susp.bump_stop_travel_m *= factor(*value);
            } else if key.starts_with("PRESSURE_") {
                pressures.push((wheel, pressure(*value)));
            } else if key.starts_with("TOE_OUT_") {
                // 静态 toe 目前没有 Jolt 入口，存在 Spec 里供遥测/将来自研后端使用。
                susp.static_toe_rad = angle_deg(*value).to_radians();
            } else {
                unknown.push(key.clone());
            }
        } else {
            unknown.push(key.clone());
        }
    }
    let _ = enums; // 轮胎配方由 assets 侧换 TyreSpec，这里不重复应用。
    (pressures, unknown)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_is_stable_and_order_independent() {
        let mut a = CarSetup::new();
        a.insert("CAMBER_LF".into(), -3.0);
        a.insert("PRESSURE_RF".into(), 26.0);
        let mut b = CarSetup::new();
        b.insert("PRESSURE_RF".into(), 26.0);
        b.insert("CAMBER_LF".into(), -3.0);
        assert_eq!(
            setup_digest(&a, &CarSetupEnums::new()),
            setup_digest(&b, &CarSetupEnums::new())
        );

        b.insert("CAMBER_LF".into(), -2.5);
        assert_ne!(
            setup_digest(&a, &CarSetupEnums::new()),
            setup_digest(&b, &CarSetupEnums::new())
        );
    }

    #[test]
    fn wing_items_are_recognised_without_faking_physics() {
        let mut spec = VehicleSpec::default();
        let mut setup = CarSetup::new();
        setup.insert("WING_1".into(), 3.0);
        let (pressures, unknown) = apply_setup(&mut spec, &setup, &CarSetupEnums::new());
        assert!(pressures.is_empty());
        assert!(unknown.is_empty(), "翼片是已知项，只是物理换算待接");
    }

    #[test]
    fn digest_hex_is_sixteen_chars() {
        let hex = setup_digest_hex(&CarSetup::new(), &CarSetupEnums::new());
        assert_eq!(hex.len(), 16);
    }

    #[test]
    fn apply_writes_camber_damper_and_collects_pressure() {
        let mut spec = VehicleSpec::default();
        let original_damper = spec.wheels[Wheel::FrontLeft.index()]
            .suspension
            .damper_bump_ns_per_m;
        let mut setup = CarSetup::new();
        setup.insert("CAMBER_LF".into(), -2.5);
        setup.insert("DAMP_BUMP_LF".into(), 1.2);
        setup.insert("PRESSURE_RF".into(), 27.0);
        setup.insert("NO_SUCH_ITEM".into(), 1.0);

        let (pressures, unknown) = apply_setup(&mut spec, &setup, &CarSetupEnums::new());
        assert_eq!(
            spec.wheels[Wheel::FrontLeft.index()]
                .suspension
                .static_camber_deg,
            -2.5
        );
        assert!(
            spec.wheels[Wheel::FrontLeft.index()]
                .suspension
                .damper_bump_ns_per_m
                > original_damper
        );
        assert_eq!(pressures, vec![(Wheel::FrontRight, 27.0)]);
        assert_eq!(unknown, vec!["NO_SUCH_ITEM".to_owned()]);
    }
}
