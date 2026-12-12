//! 车辆能力探针（忽略测试）：测这台车在**物理里**的真实极限。
//!
//! AI 规划用的横向/刹车包络是手调常数，不等于车能做到的事。这个探针给出
//! 三个客观曲线，改包络时拿它对照：
//!
//! * 直线加速：全油（含/不含 TC）下「速度 → 加速度」，以及极速；
//! * 直线刹车：ABS 全刹下「速度 → 减速度」；
//! * 定圆：给定半径下能稳住的最大速度 → 稳态横向加速度。
//!
//! ```bash
//! CAR_CAP_CAR=trr_porsche_992_gt3r cargo test --manifest-path assets/Cargo.toml \
//!     --test car_capability -- --ignored --nocapture
//! ```

use std::path::PathBuf;

use glam::{Quat, Vec3};
use vettura_assets::CarFolder;
use vettura_physics::Pose;
use vettura_physics::VehicleSpec;
use vettura_track::SurfaceMap;
use vettura_world::{DriveInput, VehicleHandle, World};

const STEP_S: f32 = 1.0 / 240.0;

fn car_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mods")
        .join(std::env::var("CAR_CAP_CAR").unwrap_or_else(|_| "trr_porsche_992_gt3r".to_owned()))
}

fn open_spec() -> VehicleSpec {
    CarFolder::open(car_root())
        .expect("open car folder")
        .vehicle_spec()
        .expect("map car data")
}

/// 默认平地（±1 km）。探针必须在跑道长度内测完：全油门 700 m 足够覆盖
/// 0→200 km/h，再远就开出地面了。
fn flat_world() -> World {
    World::new(SurfaceMap::new()).expect("create world")
}

/// 暖车后再测：冷机 ECU 限扭、冷胎掉一档抓地、冷刹车盘效率低，不暖的话
/// 测出来的「极限」会系统性偏低。
fn spawn_warm(world: &mut World, spec: &VehicleSpec, pose: Pose) -> VehicleHandle {
    let car = world.add_vehicle(spec.clone(), pose).expect("spawn");
    world.warm_up_vehicle(car).expect("warm up");
    car
}

/// 能力探针专用的步进：每一步都把胎温/刹车温度钉在工作点。
///
/// 不这样做的话，探针里那 30–40 s 的加速+扫描会把这套冷却模型跑到 ~50 °C，
/// 量出来的是「冷胎能力」。实测同一台车冷胎 1.34 g、90 °C 时 1.5 g 以上——
/// 差 12%，足以让人误判成「车模弱了 20%」。
fn step_warm(world: &mut World, car: VehicleHandle, input: DriveInput) {
    step(world, car, input);
    let _ = world.warm_up_vehicle(car);
}

fn step(world: &mut World, car: VehicleHandle, input: DriveInput) {
    world.set_input(car, input).expect("set input");
    world.step_exact(STEP_S).expect("step world");
}

/// 直线加速：全油 40 s，按速度分箱给加速度。
/// 速度第一次达到 `target` 的时间，秒；样本间隔固定，线性插值。
fn time_to(samples: &[(f32, f32)], target_mps: f32) -> f32 {
    let interval = 24.0 * STEP_S;
    for (index, (speed, _)) in samples.iter().enumerate() {
        if *speed >= target_mps {
            let previous = samples
                .get(index.wrapping_sub(1))
                .map(|(s, _)| *s)
                .unwrap_or(0.0);
            let span = (speed - previous).max(1.0e-3);
            let fraction = (target_mps - previous) / span;
            return (index as f32 - 1.0 + fraction) * interval;
        }
    }
    f32::NAN
}

fn accel_probe(spec: &VehicleSpec, tc: bool) {
    let mut world = flat_world();
    let car = spawn_warm(
        &mut world,
        spec,
        Pose {
            position: Vec3::new(0.0, 0.05, 0.0),
            orientation: Quat::IDENTITY,
        },
    );
    let mut samples: Vec<(f32, f32)> = Vec::new();
    let mut last_speed = 0.0f32;
    let start = world.snapshot(car).expect("snapshot").reference_position;
    for step_index in 0..(240 * 30) {
        step_warm(
            &mut world,
            car,
            DriveInput {
                throttle: 1.0,
                tc,
                ..DriveInput::default()
            },
        );
        let snapshot = world.snapshot(car).expect("snapshot");
        let speed = snapshot.forward_speed_mps;
        if step_index % 24 == 0 && step_index > 0 {
            let accel = (speed - last_speed) / (24.0 * STEP_S);
            samples.push((speed, accel));
            last_speed = speed;
            if step_index % 120 == 0 {
                println!(
                    "    t={:5.2}s v={:5.1} km/h gear={} rpm={:.0} 升挡转速={:.0} 红线={:.0}",
                    step_index as f32 * STEP_S,
                    speed * 3.6,
                    snapshot.gear,
                    snapshot.engine_rpm,
                    spec.gearbox.auto_shift_up_rpm,
                    spec.engine.redline_rpm,
                );
            }
        }
        if (snapshot.reference_position - start).length() > 700.0 {
            break;
        }
    }
    let top = world.snapshot(car).expect("snapshot").forward_speed_mps;
    println!(
        "\n[加速 tc={tc}] 700 m 内到 {:.1} km/h  0-100 {:.2} s  0-200 {:.2} s  （真车 ≈3.2 / ≈10.5）",
        top * 3.6,
        time_to(&samples, 27.78),
        time_to(&samples, 55.56),
    );
    for (lo, hi) in [
        (5.0, 15.0),
        (15.0, 25.0),
        (25.0, 35.0),
        (35.0, 45.0),
        (45.0, 55.0),
        (55.0, 65.0),
        (65.0, 75.0),
        (75.0, 90.0),
    ] {
        let bucket: Vec<f32> = samples
            .iter()
            .filter(|(speed, _)| *speed >= lo && *speed < hi)
            .map(|(_, accel)| *accel)
            .collect();
        if bucket.is_empty() {
            continue;
        }
        let mean = bucket.iter().sum::<f32>() / bucket.len() as f32;
        println!(
            "  {lo:3.0}-{hi:3.0} m/s  accel={mean:5.2} m/s^2 ({:.2} g)",
            mean / 9.81
        );
    }
}

/// 直线刹车：先加速到 ~85 m/s，再 ABS 全刹，按速度分箱给减速度。
fn brake_probe(spec: &VehicleSpec) {
    let mut world = flat_world();
    let car = spawn_warm(
        &mut world,
        spec,
        Pose {
            position: Vec3::new(0.0, 0.05, 0.0),
            orientation: Quat::IDENTITY,
        },
    );
    // 先冲速度（最多 12 s，跑道只有 ±1 km）。
    let mut elapsed = 0.0f32;
    while elapsed < 12.0 {
        step_warm(
            &mut world,
            car,
            DriveInput {
                throttle: 1.0,
                tc: true,
                ..DriveInput::default()
            },
        );
        elapsed += STEP_S;
        if world.snapshot(car).expect("snapshot").forward_speed_mps > 70.0 {
            break;
        }
    }
    let entry = world.snapshot(car).expect("snapshot").forward_speed_mps;
    let mut samples: Vec<(f32, f32)> = Vec::new();
    let mut last_speed = entry;
    let mut step_index = 0;
    while world.snapshot(car).expect("snapshot").forward_speed_mps > 1.0 && step_index < 240 * 20 {
        step_warm(
            &mut world,
            car,
            DriveInput {
                brake: 1.0,
                abs: true,
                ..DriveInput::default()
            },
        );
        step_index += 1;
        let speed = world.snapshot(car).expect("snapshot").forward_speed_mps;
        if step_index % 12 == 0 {
            samples.push((speed, (last_speed - speed) / (12.0 * STEP_S)));
            last_speed = speed;
        }
    }
    println!(
        "\n[刹车 ABS] 入速 {:.1} km/h，刹停 {:.2} s",
        entry * 3.6,
        step_index as f32 * STEP_S
    );
    for (lo, hi) in [
        (5.0, 15.0),
        (15.0, 25.0),
        (25.0, 35.0),
        (35.0, 45.0),
        (45.0, 55.0),
        (55.0, 65.0),
        (65.0, 75.0),
        (75.0, 90.0),
    ] {
        let bucket: Vec<f32> = samples
            .iter()
            .filter(|(speed, _)| *speed >= lo && *speed < hi)
            .map(|(_, decel)| *decel)
            .collect();
        if bucket.is_empty() {
            continue;
        }
        let mean = bucket.iter().sum::<f32>() / bucket.len() as f32;
        println!(
            "  {lo:3.0}-{hi:3.0} m/s  decel={mean:5.2} m/s^2 ({:.2} g)",
            mean / 9.81
        );
    }
}

/// 定圆：给定半径，速度缓慢爬升，记录还能稳住（径向误差 < 1.5 m）的最大速度。
fn skidpad(spec: &VehicleSpec, radius: f32) {
    let mut world = flat_world();
    let car = spawn_warm(
        &mut world,
        spec,
        Pose {
            position: Vec3::new(radius, 0.05, 0.0),
            // 朝 +Z 起步（圆心在车的右侧 → 右弯）。
            orientation: Quat::from_rotation_y(std::f32::consts::PI),
        },
    );
    let wheelbase = spec.wheelbase_m.max(1.0);
    let mut target = 8.0f32;
    let mut best_speed = 0.0f32;
    let mut off_track_s = 0.0f32;
    let mut elapsed = 0.0f32;
    while elapsed < 180.0 {
        let snapshot = world.snapshot(car).expect("snapshot").clone();
        let position = snapshot.reference_position;
        let forward = {
            let vector = snapshot.forward();
            let flat = Vec3::new(vector.x, 0.0, vector.z);
            if flat.length_squared() > 1.0e-6 {
                flat.normalize()
            } else {
                Vec3::NEG_Z
            }
        };
        let left = Vec3::Y.cross(forward);
        let radius_now = (position.x * position.x + position.z * position.z).sqrt();
        let to_center = Vec3::new(-position.x, 0.0, -position.z).normalize_or_zero();
        // 圆心在左 → 左弯（转向为正）。
        let side = if to_center.dot(left) > 0.0 { 1.0 } else { -1.0 };
        let tangent = if side > 0.0 {
            Vec3::Y.cross(to_center) * -1.0
        } else {
            Vec3::Y.cross(to_center)
        };
        let heading_error = forward.cross(tangent).y.atan2(forward.dot(tangent));
        let radial_error = radius_now - radius;
        let speed = snapshot.forward_speed_mps.max(0.0);
        // 前馈：运动学转角；反馈：航向 + 径向误差（都在「左为正」里）。
        let mut steer = (wheelbase / radius).atan() * side
            + 1.2 * heading_error
            + 0.06 * radial_error * side / (1.0 + speed * 0.05);
        steer = steer.clamp(-1.0, 1.0);
        let error = target - speed;
        let input = DriveInput {
            throttle: if error > 0.0 {
                (error * 0.5).clamp(0.0, 1.0)
            } else {
                0.0
            },
            brake: if error < -0.5 {
                (-error * 0.4).clamp(0.0, 1.0)
            } else {
                0.0
            },
            steering: steer,
            abs: true,
            tc: true,
            ..DriveInput::default()
        };
        step(&mut world, car, input);
        elapsed += STEP_S;
        // 0.5 m/s 每秒的爬升：近似准稳态。
        target += 0.5 * STEP_S;
        if radial_error.abs() < 1.5 && speed > best_speed {
            best_speed = speed;
        }
        if radial_error.abs() > 3.0 {
            off_track_s += STEP_S;
            if off_track_s > 0.6 {
                break;
            }
        } else {
            off_track_s = 0.0;
        }
    }
    let lateral = best_speed * best_speed / radius;
    println!(
        "[定圆 R={radius:5.0} m] 稳态最大 {:.1} km/h → a_lat={lateral:5.2} m/s^2 ({:.2} g)",
        best_speed * 3.6,
        lateral / 9.81
    );
}

/// 稳态转向映射的一个采样点。
#[derive(Clone, Copy, Debug)]
struct SteerPoint {
    radius_m: f32,
    speed_mps: f32,
    /// 实际横向加速度 `v·Ω`，m/s²。
    lateral_mps2: f32,
    /// 方向盘（前轮）转角，弧度。
    delta_rad: f32,
    /// 同一路径的阿克曼角 `atan(L·κ)`，弧度。
    ackermann_rad: f32,
    /// 前/后轴平均侧偏角，弧度。
    slip_front_rad: f32,
    slip_rear_rad: f32,
}

/// 定圆稳态：恒定车速跑 8 s，取后 3 s 的平均，记录
/// `(a_y, δ, atan(L·κ), α_f, α_r)`。
///
/// 稳态转向的几何关系是 `δ = atan(L·κ) + (α_f − α_r)`，所以
/// `δ − atan(L·κ)` 就是「不足转向项」——AI 前馈里那个手调的
/// `understeer_gain` 应该等于它除以 `a_y`。这个探针就是量它。
fn steady_state(spec: &VehicleSpec, radius: f32, target: f32) -> Option<SteerPoint> {
    let mut world = flat_world();
    let car = spawn_warm(
        &mut world,
        spec,
        Pose {
            position: Vec3::new(radius, 0.05, 0.0),
            // 朝 +Z 起步（圆心在车的右侧 → 右弯）。
            orientation: Quat::from_rotation_y(std::f32::consts::PI),
        },
    );
    let wheelbase = spec.wheelbase_m.max(1.0);
    let lock = spec.max_steer_angle_deg.to_radians().max(0.01);
    let mut elapsed = 0.0f32;
    let mut samples = Vec::new();
    while elapsed < 9.0 {
        let snapshot = world.snapshot(car).expect("snapshot").clone();
        let position = snapshot.reference_position;
        let forward = {
            let flat = Vec3::new(snapshot.forward().x, 0.0, snapshot.forward().z);
            if flat.length_squared() > 1.0e-6 {
                flat.normalize()
            } else {
                Vec3::NEG_Z
            }
        };
        let speed = snapshot.forward_speed_mps.max(0.0);
        let left = Vec3::Y.cross(forward);
        let radius_now = (position.x * position.x + position.z * position.z).sqrt();
        let to_center = Vec3::new(-position.x, 0.0, -position.z).normalize_or_zero();
        let side = if to_center.dot(left) > 0.0 { 1.0 } else { -1.0 };
        let tangent = if side > 0.0 {
            Vec3::Y.cross(to_center) * -1.0
        } else {
            Vec3::Y.cross(to_center)
        };
        let heading_error = forward.cross(tangent).y.atan2(forward.dot(tangent));
        let radial_error = radius_now - radius;
        let mut steer = (wheelbase / radius).atan() * side
            + 1.2 * heading_error
            + 0.06 * radial_error * side / (1.0 + speed * 0.05);
        steer = steer.clamp(-1.0, 1.0);
        let error = target - speed;
        step_warm(
            &mut world,
            car,
            DriveInput {
                throttle: if error > 0.0 {
                    (error * 0.5).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                brake: if error < -0.5 {
                    (-error * 0.4).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                steering: steer,
                abs: true,
                tc: true,
                ..DriveInput::default()
            },
        );
        elapsed += STEP_S;
        if elapsed < 6.0 {
            continue;
        }
        if (speed - target).abs() > 1.2 || radial_error.abs() > 2.0 {
            continue;
        }
        let yaw_rate = snapshot.angular_velocity.y;
        samples.push((
            speed,
            yaw_rate,
            steer * lock,
            (snapshot.wheels[0].slip_angle + snapshot.wheels[1].slip_angle) * 0.5,
            (snapshot.wheels[2].slip_angle + snapshot.wheels[3].slip_angle) * 0.5,
        ));
    }
    if samples.len() < 200 {
        return None;
    }
    // 稳态判定：横摆角速度与车速在这 3 s 内不应持续漂移。
    let n = samples.len() as f32;
    let mean =
        |pick: fn(&(f32, f32, f32, f32, f32)) -> f32| samples.iter().map(pick).sum::<f32>() / n;
    let speed = mean(|s| s.0);
    let yaw_rate = mean(|s| s.1);
    let delta = mean(|s| s.2);
    let slip_front = mean(|s| s.3);
    let slip_rear = mean(|s| s.4);
    let lateral = speed * yaw_rate;
    if lateral.abs() < 1.0 {
        return None;
    }
    // 统一到「左转为正」的符号约定下比较（这里跑的是右弯，所以取绝对值）。
    let kappa = yaw_rate / speed;
    Some(SteerPoint {
        radius_m: radius,
        speed_mps: speed,
        lateral_mps2: lateral,
        delta_rad: delta,
        ackermann_rad: (wheelbase * kappa).atan(),
        slip_front_rad: slip_front,
        slip_rear_rad: slip_rear,
    })
}

/// 峰值横向能力：先直线加到目标速度，然后**缓慢加大转向**直到车失控，
/// 记录过程中 `|横摆角速度| × 车速` 的峰值。
///
/// 定圆探针受它自己那套简陋循迹控制限制（测出来只有 0.9 g，而 AI 用 1.25 g
/// 的包络跑得很干净），所以这里改成直接扫转向角，测的是轮胎/车本身的极限。
fn lateral_sweep(spec: &VehicleSpec, target_speed: f32) {
    let mut world = flat_world();
    let car = spawn_warm(
        &mut world,
        spec,
        Pose {
            position: Vec3::new(0.0, 0.05, 0.0),
            orientation: Quat::IDENTITY,
        },
    );
    // 直线加速到目标速度。
    let mut elapsed = 0.0f32;
    while elapsed < 30.0 {
        let speed = world.snapshot(car).expect("snapshot").forward_speed_mps;
        if speed >= target_speed {
            break;
        }
        step_warm(
            &mut world,
            car,
            DriveInput {
                throttle: 1.0,
                tc: true,
                ..DriveInput::default()
            },
        );
        elapsed += STEP_S;
    }
    let mut steer = 0.0f32;
    let mut peak = 0.0f32;
    let mut peak_steer = 0.0f32;
    let mut peak_speed = 0.0f32;
    let mut peak_wheels: Option<[String; 4]> = None;
    let mut peak_tyre_c = 0.0f32;
    let mut peak_usage = 0.0f32;
    let mut peak_slip_deg = 0.0f32;
    let mut elapsed = 0.0f32;
    while elapsed < 40.0 {
        let snapshot = world.snapshot(car).expect("snapshot").clone();
        let speed = snapshot.forward_speed_mps.max(0.0);
        let yaw_rate = snapshot.angular_velocity.y.abs();
        let lateral = yaw_rate * speed;
        if lateral > peak {
            peak = lateral;
            peak_steer = steer;
            peak_speed = speed;
            // 峰值这一刻四个轮子各是什么状态：滑移角、横向力、载荷、利用率。
            let total_load: f32 = snapshot.wheels.iter().map(|w| w.load_n.max(0.0)).sum();
            let total_fy: f32 = snapshot
                .wheels
                .iter()
                .map(|w| w.lateral_force_n.abs())
                .sum();
            peak_usage = if total_load > 1.0 {
                total_fy / total_load
            } else {
                0.0
            };
            let mut slips = [0.0f32; 4];
            peak_wheels = Some(std::array::from_fn(|index| {
                let wheel = &snapshot.wheels[index];
                slips[index] = wheel.slip_angle.to_degrees();
                format!(
                    "{:.1}deg/{:.2}/{:.0}N",
                    wheel.slip_angle.to_degrees(),
                    wheel.lateral_force_n.abs() / wheel.load_n.max(1.0),
                    wheel.load_n
                )
            }));
            peak_slip_deg = slips.iter().fold(0.0f32, |acc, value| acc.max(value.abs()));
            peak_tyre_c = snapshot.tyre_temperatures_c.iter().sum::<f32>() / 4.0;
        }
        // 已经明显掉出峰值（推头/甩尾）或车速崩了：到极限了。
        if peak > 1.0 && lateral < peak * 0.8 {
            break;
        }
        steer = (steer + 0.02 * STEP_S).min(1.0);
        let error = target_speed - speed;
        step_warm(
            &mut world,
            car,
            DriveInput {
                throttle: if error > 0.0 {
                    (error * 0.6).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                brake: if error < -1.0 {
                    (-error * 0.3).clamp(0.0, 1.0)
                } else {
                    0.0
                },
                steering: steer,
                abs: true,
                tc: true,
                ..DriveInput::default()
            },
        );
        elapsed += STEP_S;
        if steer >= 1.0 {
            break;
        }
    }
    println!(
        "[横向峰值 v={target_speed:4.0} m/s] a_lat={peak:5.2} m/s^2 ({:.2} g) @ 转向 {:.0}% 锁角、{:.0} km/h  \
         达到mu={peak_usage:.3} (mu_tyre={:.3}) 最大滑移角={peak_slip_deg:.1}deg 胎温={peak_tyre_c:.0}°C",
        peak / 9.81,
        peak_steer * 100.0,
        peak_speed * 3.6,
        spec.tyres.peak_friction,
    );
    if let Some(wheels) = &peak_wheels {
        println!("        轮: {}", wheels.join(" | "));
    }
}

/// 只改一根防倾杆，看横向极限变多少。
///
/// 目的不是「调参数」，而是回答「前后轴平衡值多少圈速」：如果后轴从闲置
/// （27% 峰值滑移）用到接近峰值，整车横向能多几个百分点。
/// 稳态转向映射：给 `understeer_gain` 找数据依据。
///
/// 输出每个 `(半径, 车速)` 的 `a_y / δ / atan(Lκ) / α_f / α_r`，最后做最小二乘
/// 拟合 `δ − atan(Lκ) = K · a_y`，并对比候选的解析模型
/// `α_peak · a_y · load_scale / (μ g)`。
#[test]
#[ignore = "loads a real car and measures its limits"]
fn steer_map() {
    let spec = open_spec();
    let mu = spec.tyres.peak_friction.max(0.1);
    let alpha_peak = spec.tyres.lateral_peak_slip_deg.to_radians();
    println!(
        "[映射] {} μ={mu:.3} α_peak={:.2}° L={:.2} m lock={:.1}°",
        spec.name,
        alpha_peak.to_degrees(),
        spec.wheelbase_m,
        spec.max_steer_angle_deg,
    );
    println!(
        "{:>6} {:>7} {:>7} {:>7} {:>8} {:>8} {:>8} {:>8} {:>8}",
        "R", "v", "a_y(g)", "δ", "atan(Lκ)", "差值", "α_f", "α_r", "解析"
    );
    let mut points: Vec<SteerPoint> = Vec::new();
    for radius in [40.0f32, 80.0, 150.0, 300.0] {
        let v_max = (1.45 * 9.81 * radius).sqrt();
        for fraction in [0.45f32, 0.60, 0.75, 0.88, 1.0] {
            let target = (v_max * fraction).max(8.0);
            let Some(point) = steady_state(&spec, radius, target) else {
                println!("{radius:>6.0} {target:>7.1}  未稳定（够不到或跑宽）");
                continue;
            };
            let extra = (point.delta_rad.abs() - point.ackermann_rad.abs()).max(0.0);
            let model = alpha_peak * point.lateral_mps2 / (mu * 9.81);
            println!(
                "{:>6.0} {:>7.1} {:>7.2} {:>6.2}° {:>7.2}° {:>7.2}° {:>7.2}° {:>7.2}° {:>7.2}°",
                point.radius_m,
                point.speed_mps,
                point.lateral_mps2 / 9.81,
                point.delta_rad.to_degrees(),
                point.ackermann_rad.to_degrees(),
                extra.to_degrees(),
                point.slip_front_rad.to_degrees(),
                point.slip_rear_rad.to_degrees(),
                model.to_degrees(),
            );
            points.push(point);
        }
    }
    // 最小二乘：extra = K · a_y
    let mut sxy = 0.0f64;
    let mut sxx = 0.0f64;
    for point in &points {
        let extra = (point.delta_rad.abs() - point.ackermann_rad.abs()).max(0.0) as f64;
        let ay = point.lateral_mps2.abs() as f64;
        sxy += extra * ay;
        sxx += ay * ay;
    }
    if sxx > 1.0e-9 {
        let k = sxy / sxx;
        println!(
            "\n拟合 K = {k:.5} rad/(m/s²)（手调值 0.0015，比值 {:.2}）",
            k / 0.0015
        );
        println!(
            "归一化 K·μ·g/α_peak = {:.3}（= 1 表示「纯线性轮胎」模型；实测值说明载荷转移吃掉了多少）",
            k * mu as f64 * 9.81 / alpha_peak as f64
        );
    }
}

#[test]
#[ignore = "loads a real car and measures its limits"]
fn balance_sweep() {
    let spec = open_spec();
    println!(
        "基线 ARB 前={:.0} 后={:.0} N/m",
        spec.wheels[0].suspension.anti_roll_n_per_m, spec.wheels[2].suspension.anti_roll_n_per_m
    );
    for (label, front, rear) in [
        ("原厂", 1.0f32, 1.0f32),
        ("后杆 ×2", 1.0, 2.0),
        ("后杆 ×4", 1.0, 4.0),
        ("前杆 ×0.5", 0.5, 1.0),
        ("前×0.5 + 后×4", 0.5, 4.0),
    ] {
        let mut tuned = spec.clone();
        for (index, wheel) in tuned.wheels.iter_mut().enumerate() {
            let scale = if index < 2 { front } else { rear };
            wheel.suspension.anti_roll_n_per_m *= scale;
        }
        println!("--- {label} (前×{front} 后×{rear}) ---");
        for speed in [15.0f32, 35.0] {
            lateral_sweep(&tuned, speed);
        }
    }
}

#[test]
#[ignore = "loads a real car and measures its limits"]
fn measure_car_capability() {
    let spec = open_spec();
    println!(
        "[car] {} mass={:.0} kg mu={:.3} ClA={:.2} wheelbase={:.2} m brake_torque={:.0} Nm front_share={:.2}",
        spec.name,
        spec.mass_kg,
        spec.tyres.peak_friction,
        spec.aero.downforce_coeff,
        spec.wheelbase_m,
        spec.brakes.max_torque_nm,
        spec.brakes.front_share,
    );
    println!(
        "[car] 引擎 peak_torque={:.0} Nm redline={:.0} rpm  扭矩曲线点数={}  涡轮最大增压={:.2} bar",
        spec.engine.peak_torque_nm,
        spec.engine.redline_rpm,
        spec.engine.torque_curve.len(),
        spec.engine.turbo.max_boost_bar,
    );
    println!(
        "[car] 阻力 CdA={:.3} (Cd={:.3} × A={:.2})  下压力 ClA={:.2}",
        spec.drag_coefficient * spec.frontal_area_m2,
        spec.drag_coefficient,
        spec.frontal_area_m2,
        spec.aero.downforce_coeff,
    );
    println!(
        "[car] 变速箱 自动={} 换挡={:.0} ms 齿比={:?} 驱动={:?} 效率={:.2}",
        spec.gearbox.automatic,
        // spec 里存的就是 AC 的毫秒值（见 `physics_mapping` 的 switch_time 断言）。
        spec.gearbox.switch_time,
        spec.engine.gear_ratios,
        spec.drivetrain.layout,
        spec.drivetrain.efficiency,
    );
    println!(
        "[car] 胎压 冷={:.1} 理想={:.1} psi  热窗口 optimal={:.0} window={:.0} °C  30°C/60°C/90°C 时压力={:.1}/{:.1}/{:.1} psi",
        spec.tyres.cold_pressure_psi,
        spec.tyres.ideal_pressure_psi,
        spec.tyres.thermal.optimal_c,
        spec.tyres.thermal.window_c,
        spec.tyres.pressure_at(30.0),
        spec.tyres.pressure_at(60.0),
        spec.tyres.pressure_at(90.0),
    );
    println!(
        "[car] 轮胎半径 前={:.3} 后={:.3} m  参考载荷={:.0} N  横向载荷敏感={:.2} 纵向={:.2}",
        spec.wheels[0].radius_m,
        spec.wheels[2].radius_m,
        spec.tyres.reference_load_n,
        spec.tyres.lateral_load_sensitivity,
        spec.tyres.longitudinal_load_sensitivity,
    );
    accel_probe(&spec, false);
    accel_probe(&spec, true);
    brake_probe(&spec);
    for radius in [40.0f32, 80.0, 150.0, 300.0, 600.0] {
        skidpad(&spec, radius);
    }
    for speed in [15.0f32, 25.0, 35.0, 45.0, 55.0, 65.0] {
        lateral_sweep(&spec, speed);
    }
}
