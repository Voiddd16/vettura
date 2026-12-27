//! AI 参考调校生成器（ignored）：把候选 setup 通过 `apply_setup` 写进
//! `VehicleSpec`，让 110 档 AI 在默认基准（Daytona roadcourse + 992 GT3 R）上
//! 跑飞行圈，按坐标下降找比原厂更快的调校，并打印可直接粘进
//! `game/ai_setup_reference.gd` 的推荐表。
//!
//! ```bash
//! cargo test --manifest-path assets/Cargo.toml --test ai_setup_advisor -- --ignored --nocapture
//! ```
//!
//! 环境变量：`AI_SETUP_TRACK`（默认 `daytona_2017`）、`AI_SETUP_LAYOUT`
//! （默认 `roadcourse`）、`AI_SETUP_CAR`（默认 `trr_porsche_992_gt3r`）、
//! `AI_SETUP_LAPS`（默认 2，含起步圈）、`AI_SETUP_SKILL`（默认 110）。
//!
//! 玩家手动调校不受影响：这里产出的只是一张「参考值」表，调校页滑杆仍然
//! 完全由玩家控制，可一键套用参考值后再自己微调。

use std::path::PathBuf;

use vettura_assets::{CarFolder, TrackModule};
use vettura_physics::{CarSetup, VehicleSpec, apply_setup};
use vettura_track::{AiSpline, RacingLineConfig, SpeedModel, optimize_if_faster};
use vettura_world::{AiDriver, AiDriverTuning, DriveInput};

/// 与 `ai_lap` 回归一致的物理/控制步长。
const STEP_S: f32 = 1.0 / 600.0;
const AI_PERIOD_S: f32 = 1.0 / 60.0;

fn env_text(name: &str, fallback: &str) -> String {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| fallback.to_owned())
}

fn env_f32(name: &str, fallback: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|text| text.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .unwrap_or(fallback)
}

#[derive(Clone, Debug)]
struct Outcome {
    best_s: f32,
    max_lat_m: f32,
    max_speed_mps: f32,
}

/// 用一套调校跑 `laps` 圈（含起步圈），返回飞行圈 best。
fn evaluate(
    track: &TrackModule,
    line: &AiSpline,
    base_spec: &VehicleSpec,
    setup: &CarSetup,
    laps: u32,
    skill: f32,
) -> Option<Outcome> {
    let mut spec = base_spec.clone();
    apply_setup(&mut spec, setup, &Default::default());
    let spawn = track
        .spawn_poses(1, 8.0)
        .ok()?
        .first()
        .copied()
        .unwrap_or_else(|| line.start_pose().expect("line start pose"));
    let mut world = track.create_world_without_ground().ok()?;
    let car = world.add_vehicle(spec, spawn).ok()?;
    world.warm_up_vehicle(car).ok()?;
    let mut driver = AiDriver::with_tuning(
        line.clone(),
        AiDriverTuning {
            skill,
            ..AiDriverTuning::default()
        },
    );
    driver.set_update_dt(AI_PERIOD_S);
    let mut timer = track.lap_timer().ok()?.expect("track ships sections.ini");

    let mut input = DriveInput::default();
    let mut elapsed_s = 0.0f32;
    let mut next_ai_s = 0.0f32;
    let mut max_lat_m = 0.0f32;
    let mut max_speed_mps = 0.0f32;
    let budget_s = 60.0 + 160.0 * laps as f32;
    while elapsed_s < budget_s && timer.laps() < laps {
        if elapsed_s + 1.0e-6 >= next_ai_s {
            input = {
                let view = world.vehicle(car)?;
                driver.update_view(view)
            };
            input.abs = true;
            input.tc = true;
            next_ai_s += AI_PERIOD_S;
        }
        world.set_input(car, input).ok()?;
        world.step_exact(STEP_S).ok()?;
        elapsed_s += STEP_S;
        let snapshot = world.snapshot(car)?;
        if let Some(projection) = driver.last_projection() {
            max_lat_m = max_lat_m.max(projection.lateral_m.abs());
        }
        max_speed_mps = max_speed_mps.max(snapshot.forward_speed_mps.max(0.0));
        timer.update(snapshot.reference_position, elapsed_s);
    }
    if timer.laps() < laps {
        return None;
    }
    let best_s = timer.best_lap_s()?;
    if !best_s.is_finite() || max_lat_m > 4.0 {
        return None;
    }
    Some(Outcome {
        best_s,
        max_lat_m,
        max_speed_mps,
    })
}

fn describe(setup: &CarSetup) -> String {
    if setup.is_empty() {
        return "原厂".to_owned();
    }
    setup
        .iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
#[ignore = "runs a full-lap AI simulation per candidate setup (minutes)"]
fn recommend_setup_with_ai() {
    let track_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mods")
        .join(env_text("AI_SETUP_TRACK", "daytona_2017"));
    let layout = env_text("AI_SETUP_LAYOUT", "roadcourse");
    let car_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mods")
        .join(env_text("AI_SETUP_CAR", "trr_porsche_992_gt3r"));
    if !car_root.is_dir() {
        eprintln!("skipping: {}", car_root.display());
        return;
    }
    let track = TrackModule::load_layout(&track_root, &layout).expect("load track");
    let spec = CarFolder::open(&car_root)
        .expect("open car")
        .vehicle_spec()
        .expect("map car data");
    let raw_line = track
        .load_fast_lane()
        .expect("parse fast_lane.ai")
        .expect("track ships fast_lane.ai");
    let line = optimize_if_faster(
        &raw_line,
        &RacingLineConfig::default(),
        &SpeedModel::default(),
    )
    .unwrap_or(raw_line);

    let laps = env_f32("AI_SETUP_LAPS", 2.0) as u32;
    let skill = env_f32("AI_SETUP_SKILL", 110.0);
    let (front_camber, rear_camber) = (
        spec.wheels[0].suspension.static_camber_deg,
        spec.wheels[2].suspension.static_camber_deg,
    );
    println!(
        "[advisor] car={} track={}/{} skill={:.0} laps={} 原厂 camber f={:.1} r={:.1} bias={:.2}",
        spec.name, env_text("AI_SETUP_TRACK", "daytona_2017"), layout, skill, laps,
        front_camber, rear_camber, spec.brakes.front_share
    );

    // 当前候选（覆盖在原厂之上）。
    let mut current: CarSetup = CarSetup::new();
    let mut current_outcome =
        evaluate(&track, &line, &spec, &current, laps, skill).expect("baseline lap");
    println!(
        "[advisor] 原厂: best={:.2} s  偏线={:.2} m  vmax={:.1}",
        current_outcome.best_s, current_outcome.max_lat_m, current_outcome.max_speed_mps
    );

    // 坐标下降：每个维度试几个候选取值，取「快且不跑宽（偏线 ≤ 2.0 m）」的最优。
    #[allow(clippy::type_complexity)]
    let axis: Vec<(&str, Vec<Vec<(&str, f64)>>)> = vec![
        (
            "FRONT_BIAS",
            vec![
                vec![("FRONT_BIAS", 60.0)],
                vec![("FRONT_BIAS", 64.0)],
                vec![("FRONT_BIAS", 70.0)],
                vec![("FRONT_BIAS", 74.0)],
            ],
        ),
        (
            "CAMBER_F",
            vec![
                vec![("CAMBER_LF", -4.0), ("CAMBER_RF", -4.0)],
                vec![("CAMBER_LF", -3.0), ("CAMBER_RF", -3.0)],
                vec![("CAMBER_LF", -2.0), ("CAMBER_RF", -2.0)],
            ],
        ),
        (
            "CAMBER_R",
            vec![
                vec![("CAMBER_LR", -3.0), ("CAMBER_RR", -3.0)],
                vec![("CAMBER_LR", -2.0), ("CAMBER_RR", -2.0)],
                vec![("CAMBER_LR", -1.0), ("CAMBER_RR", -1.0)],
            ],
        ),
        (
            "SPRING_F",
            vec![
                vec![
                    ("SPRING_RATE_LF", 90.0),
                    ("SPRING_RATE_RF", 90.0),
                ],
                vec![
                    ("SPRING_RATE_LF", 110.0),
                    ("SPRING_RATE_RF", 110.0),
                ],
                vec![
                    ("SPRING_RATE_LF", 130.0),
                    ("SPRING_RATE_RF", 130.0),
                ],
            ],
        ),
        (
            "SPRING_R",
            vec![
                vec![
                    ("SPRING_RATE_LR", 100.0),
                    ("SPRING_RATE_RR", 100.0),
                ],
                vec![
                    ("SPRING_RATE_LR", 120.0),
                    ("SPRING_RATE_RR", 120.0),
                ],
                vec![
                    ("SPRING_RATE_LR", 140.0),
                    ("SPRING_RATE_RR", 140.0),
                ],
            ],
        ),
    ];

    for (name, candidates) in &axis {
        let mut best: Option<(Vec<(&str, f64)>, Outcome)> = None;
        for candidate in candidates {
            let mut trial = current.clone();
            for (key, value) in candidate {
                trial.insert((*key).to_owned(), *value);
            }
            let Some(outcome) = evaluate(&track, &line, &spec, &trial, laps, skill) else {
                println!("[advisor]   {name}: {} → 跑不完/跑宽", describe(&trial));
                continue;
            };
            println!(
                "[advisor]   {name}: best={:.2} s 偏线={:.2} m  vmax={:.1}  [{}]",
                outcome.best_s,
                outcome.max_lat_m,
                outcome.max_speed_mps,
                candidate
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            );
            let clean = outcome.max_lat_m <= 2.0;
            let faster = outcome.best_s < current_outcome.best_s - 0.05;
            if clean && faster && best.as_ref().is_none_or(|(_, b)| outcome.best_s < b.best_s) {
                best = Some((candidate.clone(), outcome));
            }
        }
        if let Some((candidate, outcome)) = best {
            println!(
                "[advisor] 采纳 {name}: {:.2} s → {:.2} s",
                current_outcome.best_s, outcome.best_s
            );
            for (key, value) in candidate {
                current.insert(key.to_owned(), value);
            }
            current_outcome = outcome;
        } else {
            println!("[advisor] {name}: 保持原值");
        }
    }

    println!(
        "[advisor] 推荐: best={:.2} s 偏线={:.2} m  [{}]",
        current_outcome.best_s,
        current_outcome.max_lat_m,
        describe(&current)
    );
    println!("[advisor] GDScript 片段：");
    println!("  \"trr_porsche_992_gt3r@daytona_2017/roadcourse\": {{");
    for (key, value) in &current {
        println!("      \"{key}\": {value},");
    }
    println!("  }},");
}
