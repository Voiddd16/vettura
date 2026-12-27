//! 真实赛道赛车线优化诊断：原始线 / 最小曲率线 / 最小时间线的圈速模型与几何对比。
//!
//! ```bash
//! cargo test -p vettura-track --test racing_line_real -- --ignored --nocapture
//! ```
//!
//! 默认读 `mods/daytona_2017/roadcourse/ai/fast_lane.ai`，可用 `VETTURA_AI_LINE`
//! 指向别的 `fast_lane.ai`。

use std::path::PathBuf;

use vettura_track::{
    AiSpline, RacingLineConfig, SpeedModel, estimate_lap_time, optimize, optimize_min_time,
};

fn line_path() -> PathBuf {
    if let Ok(path) = std::env::var("VETTURA_AI_LINE") {
        return PathBuf::from(path);
    }
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../mods/daytona_2017/roadcourse/ai/fast_lane.ai")
}

fn line_distance_m(reference: &AiSpline, candidate: &AiSpline) -> (f32, f32) {
    let mut max = 0.0f32;
    let mut sum = 0.0f32;
    for point in candidate.points() {
        let distance = reference
            .project(point.position)
            .map(|projection| projection.distance_m)
            .unwrap_or(0.0);
        max = max.max(distance);
        sum += distance;
    }
    (sum / candidate.len().max(1) as f32, max)
}

#[test]
#[ignore = "needs a real fast_lane.ai under mods/"]
fn compare_min_curvature_and_min_time_lines() {
    let path = line_path();
    if !path.is_file() {
        eprintln!("skipping: {} is not available", path.display());
        return;
    }
    let raw = AiSpline::from_path(&path).expect("parse fast_lane.ai");
    let config = RacingLineConfig::default();
    let model = SpeedModel::default();
    println!(
        "raw:            points={} lap={:.1} m t={:.2} s",
        raw.len(),
        raw.lap_length_m(),
        estimate_lap_time(&raw, &model)
    );

    let curvy = optimize(&raw, &config);
    if let Some(line) = &curvy {
        let (mean, max) = line_distance_m(&raw, line);
        println!(
            "min-curvature:  points={} lap={:.1} m t={:.2} s  drift mean={mean:.2} max={max:.2} m",
            line.len(),
            line.lap_length_m(),
            estimate_lap_time(line, &model),
        );
    }

    let timed = optimize_min_time(&raw, &config, &model);
    if let Some(line) = &timed {
        let (mean, max) = line_distance_m(&raw, line);
        println!(
            "min-time:       points={} lap={:.1} m t={:.2} s  drift mean={mean:.2} max={max:.2} m",
            line.len(),
            line.lap_length_m(),
            estimate_lap_time(line, &model),
        );
        if let Some(reference) = &curvy {
            let (mean, max) = line_distance_m(reference, line);
            println!("min-time vs min-curvature: mean={mean:.2} max={max:.2} m");
        }
    } else {
        println!("min-time: none");
    }
}
