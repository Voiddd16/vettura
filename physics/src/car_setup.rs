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
/// 单位经 4 个车模（992 GT3 R / Audi R8 LMS evo II / BMW M4 GT3 / devcar）
/// 的 `setup.ini` 与 `suspensions.ini`、`brakes.ini`、`tyres.ini` 交叉核对：
/// `CAMBER_*` 度、`SPRING_RATE_*` N/mm、`DAMP_*` Ns/m、`PACKER_RANGE_*` mm
/// （写 `travel_m`；`bump_stop_travel_m` 来自 `BUMPSTOP_UP`，不是这一项）、
/// `ARB_FRONT` / `ARB_REAR` 直接是 `[ARB]` 的 Nm（写 `anti_roll * 0.5`，与
/// mapping 同口径）、`FRONT_BIAS` 前轴百分比、`BRAKE_POWER_MULT` 百分比。
///
/// 已声明但量纲没有可靠依据、因而只识别不写物理的项：`WING_*`（要按 aero.ini
/// 与 `wing_*.lut` 查表）、`ROD_LENGTH_*`（`setup.ini` 的 50–380 / −100..100 /
/// 0–500 与 `suspensions.ini` 的米制推杆长度对不上比例，且 `SuspensionSpec`
/// 没有对应字段）、`TOE_OUT_*`（声明值 −110..90 与 `suspensions.ini` 的转向
/// 拉杆长度（米）对不上，Jolt 也无 toe 入口）、`ARB_F` / `ARB_R`（LUT 表不在
/// `data.acd` 里）。这些项不算 unknown，玩家仍能保存并参与摘要/继承。
/// 差速器、燃油、限转等没有对应物理字段的项继续记在 `unknown`。
pub fn apply_setup(
    spec: &mut VehicleSpec,
    setup: &CarSetup,
    enums: &CarSetupEnums,
) -> (Vec<(Wheel, f32)>, Vec<String>) {
    let mut pressures = Vec::new();
    let mut unknown = Vec::new();
    for (key, value) in setup {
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
        // 整车项：刹车前后分配与刹车力度（AC 的声明值是百分比）。
        if key == "FRONT_BIAS" {
            if value.is_finite() {
                spec.brakes.front_share = (*value as f32 / 100.0).clamp(0.3, 0.9);
            }
            continue;
        }
        if key == "BRAKE_POWER_MULT" {
            if value.is_finite() {
                spec.brakes.max_torque_nm *= (*value as f32 / 100.0).clamp(0.5, 1.5);
            }
            continue;
        }
        // 防倾杆：Audi / BMW / devcar 的 `ARB_FRONT` / `ARB_REAR` 声明值是
        // `[ARB]` 的 Nm 绝对值（BMW：40000 ↔ `[ARB] FRONT=40000` ↔ spec 20000，
        // 992 的 `[ARB]` 30150 ↔ spec 15075），所以 `anti_roll = value * 0.5`。
        if key == "ARB_FRONT" || key == "ARB_REAR" {
            if value.is_finite() {
                let front = key == "ARB_FRONT";
                let stiffness = (*value as f32 * 0.5).max(0.0);
                for wheel in Wheel::ALL {
                    if wheel.is_front() == front {
                        spec.wheels[wheel.index()].suspension.anti_roll_n_per_m = stiffness;
                    }
                }
            }
            continue;
        }
        // 992 的 `ARB_F` / `ARB_R` 只给了 LUT 表、没有 MIN/MAX，表也不在
        // `data.acd` 里；识别但不改物理。
        if key.starts_with("ARB_") {
            continue;
        }

        if let Some(wheel) = wheel_from_suffix(key) {
            let susp = &mut spec.wheels[wheel.index()].suspension;
            if key.starts_with("CAMBER_") {
                let deg = angle_deg(*value);
                susp.static_camber_deg = deg;
                // `SuspensionSpec::camber_rad()` 在有 `geometry` 时读的是几何里
                // 那份 `static_camber_rad` 快照（mapping 时由硬点派生），不同步
                // 的话调校改外倾对物理完全无效（992 实测静态 −4/−3/−2 三档
                // 动态外倾都停在 −3.70°，圈速完全相同）。
                if let Some(geometry) = susp.geometry.as_mut() {
                    geometry.static_camber_rad = deg.to_radians();
                }
            } else if key.starts_with("DAMP_FAST_BUMP_") {
                // setup.ini 的阻尼是绝对值 Ns/m（992：10600–25000 ↔ spec 10600），
                // 不是相对原厂的倍率。
                if value.is_finite() {
                    susp.fast_bump_damper_ns_per_m = value.max(0.0) as f32;
                }
            } else if key.starts_with("DAMP_FAST_REBOUND_") {
                if value.is_finite() {
                    susp.fast_rebound_damper_ns_per_m = value.max(0.0) as f32;
                }
            } else if key.starts_with("DAMP_BUMP_") {
                if value.is_finite() {
                    susp.damper_bump_ns_per_m = value.max(0.0) as f32;
                }
            } else if key.starts_with("DAMP_REBOUND_") {
                if value.is_finite() {
                    susp.damper_rebound_ns_per_m = value.max(0.0) as f32;
                }
            } else if key.starts_with("SPRING_RATE_") {
                // 声明值 N/mm → spec 用 N/m（992：70–140 ↔ spec 110000）。
                if value.is_finite() {
                    susp.spring_rate_n_per_m = (*value as f32 * 1000.0).max(1.0);
                }
            } else if key.starts_with("ROD_LENGTH_") {
                // 同时出现在 `setup.ini`（992 为 50–380、Audi −100..100、BMW 0–500）
                // 与 `suspensions.ini`（米制推杆长度 0.025/0.030、0.000/0.002、0.02/0.023）。
                // 两边比例对不上（992 的 25 mm 甚至落在 50–380 之外），无法确定
                // setup 值的量纲；`SuspensionSpec` 也没有高度字段，先只识别不写物理。
            } else if key.starts_with("PACKER_RANGE_") {
                // 声明值 mm → `travel_m`（m）。`suspensions.ini` 的 `PACKER_RANGE`
                // 就是总行程：992 0.075 ↔ 75、Audi 0.085/0.090 ↔ 85/90、BMW
                // 0.055/0.070 ↔ 55/70；`bump_stop_travel_m` 来自 `BUMPSTOP_UP`，不同项。
                if value.is_finite() {
                    susp.travel_m = (*value as f32 / 1000.0).clamp(0.005, 0.3);
                }
            } else if key.starts_with("PRESSURE_") {
                pressures.push((wheel, pressure(*value)));
            } else if key.starts_with("TOE_OUT_") {
                // 四个车模都有这一项，但声明值（−110..90 等）与 `suspensions.ini`
                // 的转向拉杆长度（米）量纲对不上，Jolt 也没有 toe 入口；不写
                // `static_toe_rad` 以免塞进错误的角度。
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
        // 阻尼在 setup.ini 里是绝对值 Ns/m（新建 spec 默认 0，所以用一个正数验证）。
        setup.insert("DAMP_BUMP_LF".into(), 15_300.0);
        setup.insert("SPRING_RATE_LF".into(), 90.0);
        setup.insert("PACKER_RANGE_LF".into(), 60.0);
        setup.insert("ARB_FRONT".into(), 40_000.0);
        setup.insert("ARB_REAR".into(), 10_000.0);
        setup.insert("FRONT_BIAS".into(), 62.0);
        setup.insert("PRESSURE_RF".into(), 27.0);
        // 已声明但量纲未核的项：识别、不写物理、不算 unknown。
        setup.insert("ROD_LENGTH_LF".into(), 120.0);
        setup.insert("TOE_OUT_LF".into(), 20.0);
        setup.insert("ARB_F".into(), 5.0);
        setup.insert("NO_SUCH_ITEM".into(), 1.0);

        let original_travel = spec.wheels[Wheel::FrontLeft.index()].suspension.travel_m;
        let original_bump_stop = spec.wheels[Wheel::FrontLeft.index()]
            .suspension
            .bump_stop_travel_m;
        let original_toe = spec.wheels[Wheel::FrontLeft.index()]
            .suspension
            .static_toe_rad;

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
        assert_eq!(
            spec.wheels[Wheel::FrontLeft.index()]
                .suspension
                .damper_bump_ns_per_m,
            15_300.0
        );
        assert_eq!(
            spec.wheels[Wheel::FrontLeft.index()]
                .suspension
                .spring_rate_n_per_m,
            90_000.0,
            "SPRING_RATE 是 N/mm，应换算成 90000 N/m"
        );
        let front = &spec.wheels[Wheel::FrontLeft.index()].suspension;
        assert!(
            (front.travel_m - 0.06).abs() < 1.0e-6,
            "PACKER_RANGE 应写 travel_m"
        );
        assert!(
            (front.bump_stop_travel_m - original_bump_stop).abs() < 1.0e-6,
            "PACKER_RANGE 不应改 bump_stop_travel_m（那是 BUMPSTOP_UP）"
        );
        assert!(front.travel_m != original_travel);
        assert!((front.anti_roll_n_per_m - 20_000.0).abs() < 1.0e-3);
        assert!(
            (spec.wheels[Wheel::RearLeft.index()]
                .suspension
                .anti_roll_n_per_m
                - 5_000.0)
                .abs()
                < 1.0e-3
        );
        assert!((front.static_toe_rad - original_toe).abs() < 1.0e-9);
        assert!((spec.brakes.front_share - 0.62).abs() < 1.0e-5);
        assert_eq!(pressures, vec![(Wheel::FrontRight, 27.0)]);
        assert_eq!(unknown, vec!["NO_SUCH_ITEM".to_owned()]);
    }
}
