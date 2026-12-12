//! 定圆闭环验收：AI 能不能在 1.3 g 稳住线。
//!
//! `car_capability` 量的是**车**的能力，`ai_lap` 量的是**整圈**结果；中间缺一段：
//! 给定一个稳态弯，AI 到底能贴着线跑多少横向加速度。这个测试补的就是它——
//! 一条合成圆形线（宽度可调、没有作者标注速度，所以规划完全由横向包络决定），
//! 一台真车，一个真实的 `AiDriver`，从静止起步跑若干圈，统计稳态段。
//!
//! 用合成赛道而不是 Daytona，是为了把「赛道特性」彻底排除掉：圆的曲率处处
//! 相同，任何慢下来的原因只能是 AI 自己的控制律或包络。
//!
//! ```bash
//! AI_SKID_CAR=trr_porsche_992_gt3r \
//!   cargo test -p vettura-assets --test ai_skidpad -- --ignored --nocapture
//! ```

use std::path::PathBuf;

use glam::{Quat, Vec3};
use vettura_assets::CarFolder;
use vettura_world::{AiDriver, AiDriverTuning, SurfaceMap, World};

const STEP_S: f32 = 1.0 / 600.0;
const AI_PERIOD_S: f32 = 1.0 / 60.0;

fn env_f32(name: &str, fallback: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite())
        .unwrap_or(fallback)
}

fn car_root() -> PathBuf {
    let name = std::env::var("AI_SKID_CAR").unwrap_or_else(|_| "trr_porsche_992_gt3r".to_owned());
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mods")
        .join(name)
}

/// 合成圆形线：`radius` 米、宽度 `width`（单侧）米，采样间隔约 2 m。
///
/// `AiSpline::from_points` 不写作者速度（全 0），所以 AI 的弯速完全由
/// 「横向包络 × 曲率」决定——正是我们要测的那条链路。
fn circle_line(radius: f32, width: f32) -> vettura_world::AiSpline {
    let circumference = std::f32::consts::TAU * radius;
    let count = (circumference / 2.0).ceil().max(32.0) as usize;
    let positions: Vec<Vec3> = (0..count)
        .map(|index| {
            let angle = index as f32 / count as f32 * std::f32::consts::TAU;
            Vec3::new(radius * angle.cos(), 0.0, radius * angle.sin())
        })
        .collect();
    vettura_world::AiSpline::from_points(&positions, width, width).expect("circle line")
}

struct Outcome {
    laps: f32,
    lateral_mean_m: f32,
    lateral_p95_m: f32,
    lateral_max_m: f32,
    lateral_g_mean: f32,
    lateral_g_p95: f32,
    speed_mean_mps: f32,
}

/// 跑一个定圆：从静止起步，AI 每 60 Hz 决策一次，物理 600 Hz。
fn run_circle(radius: f32, width: f32, skill: f32, seed: f32, seconds: f32) -> Option<Outcome> {
    let spec = CarFolder::open(car_root()).ok()?.vehicle_spec().ok()?;
    let line = circle_line(radius, width);
    // 从线上 5 m 处出发，避开接缝：闭合线在 index 0 / N-1 处两点重合，投影会
    // 在两者之间来回跳，`along_m` 一步从 0 跳到整圈长，车立刻被判成「开反了」。
    let start = line.sample_at_distance(5.0)?;
    let tangent = start.tangent.normalize_or_zero();
    // 与 `AiSpline::pose_at` 同一套朝向约定（identity 是 -Z）。
    let orientation = if tangent.length_squared() > 1.0e-8 {
        Quat::from_rotation_y((-tangent.x).atan2(-tangent.z))
    } else {
        Quat::IDENTITY
    };

    let mut world = World::new(SurfaceMap::new()).ok()?;
    let car = world
        .add_vehicle(
            spec.clone(),
            vettura_physics::Pose {
                // 圆周起点在 +X，切向 +Z；车身再抬高一点避免初始穿地。
                position: start.position + Vec3::Y * 0.35,
                orientation,
            },
        )
        .ok()?;
    world.warm_up_vehicle(car).ok()?;

    let pace = env_f32("AI_SKID_PACE", 1.0);
    let understeer = env_f32(
        "AI_SKID_UNDERSTEER",
        AiDriverTuning::default().understeer_gain,
    );
    let tuning = AiDriverTuning {
        skill,
        pace,
        understeer_gain: understeer,
        // 默认「回退速度」只有 108 km/h（`AiSpline::from_points` 造出的线速度
        // 列为 0，AI 会退回它），大半径圆会被它卡住而测不到横向极限。
        max_speed_mps: 100.0,
        fallback_speed_mps: 100.0,
        ..AiDriverTuning::default()
    };
    let mut driver = AiDriver::with_tuning(line.clone(), tuning);
    driver.set_update_dt(AI_PERIOD_S);
    // 自标定的起始包络：1.0 = 直接按规划包络跑（测控制律）；0.75 = 先保守再学
    // （测学习曲线）。默认给 1.0，把「能不能控住」和「学得快不快」分开。
    driver.seed_envelope(seed);

    let mut input = Default::default();
    let mut elapsed = 0.0f32;
    let mut next_ai = 0.0f32;
    let mut distance = 0.0f32;
    let mut last_along = 0.0f32;
    // 稳态统计只取后半段（前 40% 留给起步与收敛）。
    let settle_s = seconds * 0.4;
    let mut lateral = Vec::new();
    let mut lateral_g = Vec::new();
    let mut speed = Vec::new();

    while elapsed < seconds {
        if elapsed + 1.0e-6 >= next_ai {
            input = {
                let view = world.vehicle(car)?;
                driver.update_view(view)
            };
            input.abs = true;
            input.tc = true;
            next_ai += AI_PERIOD_S;
        }
        world.set_input(car, input).ok()?;
        world.step_exact(STEP_S).ok()?;
        elapsed += STEP_S;
        if std::env::var("AI_SKID_DEBUG").is_ok()
            && elapsed < 2.0
            && (elapsed * 600.0) as i32 % 30 == 0
            && let (Some(snapshot), Some(projection)) =
                (world.snapshot(car), driver.last_projection())
        {
            eprintln!(
                "[dbg] t={elapsed:5.2} along={:7.1} lat={:6.2} v={:5.1} km/h thr={:.2} brk={:.2} steer={:+.3}",
                projection.along_m,
                projection.lateral_m,
                snapshot.forward_speed_mps * 3.6,
                input.throttle,
                input.brake,
                input.steering,
            );
        }

        let snapshot = world.snapshot(car)?;
        let forward_speed = snapshot.forward_speed_mps;
        // 里程：投影沿线的 `along_m` 单调增长时累加，跨圈时回绕。
        if let Some(projection) = driver.last_projection() {
            let delta = projection.along_m - last_along;
            if delta >= 0.0 {
                distance += delta;
            } else if -delta > line.lap_length_m() * 0.5 {
                // 跨圈：从整圈末端回到起点。小幅回退是投影抖动，不计。
                distance += line.lap_length_m() + delta;
            }
            last_along = projection.along_m;
            if elapsed >= settle_s {
                lateral.push(projection.lateral_m.abs());
            }
        }
        if elapsed >= settle_s {
            let yaw_rate = snapshot.angular_velocity.y.abs();
            lateral_g.push(forward_speed * yaw_rate / 9.81);
            speed.push(forward_speed);
        }
    }

    if lateral.is_empty() {
        return None;
    }
    let mean = |values: &[f32]| values.iter().sum::<f32>() / values.len() as f32;
    let p95 = |values: &[f32]| {
        let mut sorted = values.to_vec();
        sorted.sort_by(f32::total_cmp);
        sorted[((sorted.len() - 1) as f32 * 0.95) as usize]
    };
    Some(Outcome {
        laps: distance / line.lap_length_m(),
        lateral_mean_m: mean(&lateral),
        lateral_p95_m: p95(&lateral),
        lateral_max_m: lateral.iter().copied().fold(0.0, f32::max),
        lateral_g_mean: mean(&lateral_g),
        lateral_g_p95: p95(&lateral_g),
        speed_mean_mps: mean(&speed),
    })
}

#[test]
#[ignore = "drives a real car around a synthetic circle for 40 s of simulated time"]
fn holds_a_steady_circle() {
    let seconds = env_f32("AI_SKID_SECONDS", 46.0);
    let seed = env_f32("AI_SKID_SEED", 1.0);
    let skill = env_f32("AI_SKID_SKILL", 110.0);
    let target_g = env_f32("AI_SKID_TARGET_G", 1.3);

    println!(
        "[skidpad] car={} skill={skill:.0} seed={seed:.2} pace={:.2} understeer={:.5} 每段 {seconds:.0} s",
        car_root().display(),
        env_f32("AI_SKID_PACE", 1.0),
        env_f32(
            "AI_SKID_UNDERSTEER",
            AiDriverTuning::default().understeer_gain
        ),
    );
    for radius in [60.0f32, 100.0, 200.0] {
        let target_speed = (target_g * 9.81 * radius).sqrt();
        println!(
            "\n--- 半径 {radius:.0} m（1.3 g 对应 {:.1} km/h）---",
            target_speed * 3.6
        );
        match run_circle(radius, 6.0, skill, seed, seconds) {
            Some(outcome) => {
                println!(
                    "跑了 {:.2} 圈  稳态 {:.1} km/h  a_lat 均值 {:.2} g / p95 {:.2} g  \
                     横向误差 均值 {:.2} m / p95 {:.2} m / max {:.2} m",
                    outcome.laps,
                    outcome.speed_mean_mps * 3.6,
                    outcome.lateral_g_mean,
                    outcome.lateral_g_p95,
                    outcome.lateral_mean_m,
                    outcome.lateral_p95_m,
                    outcome.lateral_max_m,
                );
                // 验收：按满包络（seed 1.0）跑时，AI 必须真的把车带到 1.3 g
                // 以上并贴住线。低 seed 是「从保守值开始学」的对照，不做断言。
                if seed >= 0.99 {
                    assert!(
                        outcome.laps >= 0.9,
                        "R={radius:.0} m 上没跑满一圈：{:.2} 圈",
                        outcome.laps
                    );
                    assert!(
                        outcome.lateral_g_mean >= target_g - 0.05,
                        "R={radius:.0} m 稳态只有 {:.2} g，目标 {target_g:.2} g",
                        outcome.lateral_g_mean
                    );
                    assert!(
                        outcome.lateral_p95_m < 0.5,
                        "R={radius:.0} m 横向误差 p95 {:.2} m，超过 0.5 m",
                        outcome.lateral_p95_m
                    );
                }
            }
            None => panic!("R={radius:.0} m 跑不起来（车没动或投影丢失）"),
        }
    }
}
