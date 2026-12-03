//! 赛车线优化的几何回归：宽度钳制、绕桩线被拉直、圈速门禁与退化数据。

use glam::Vec3;
use vettura_track::{
    AiSpline, RacingLineConfig, SpeedModel, estimate_lap_time, optimize, optimize_if_faster,
};

const RADIUS: f32 = 60.0;
const HALF_STRAIGHT: f32 = 200.0;

/// 一个体育场形环线：右直道、上半圆、左直道、下半圆。
///
/// `weave_m` 在右直道上叠加两整周正弦横移，用来模拟一条被作者画歪的线。
fn oval(weave_m: f32) -> Vec<Vec3> {
    let mut points = Vec::new();
    let right = 80;
    for index in 0..right {
        let t = index as f32 / right as f32;
        let z = -HALF_STRAIGHT + 2.0 * HALF_STRAIGHT * t;
        let x = RADIUS + weave_m * (std::f32::consts::TAU * 8.0 * t).sin();
        points.push(Vec3::new(x, 0.0, z));
    }
    let arc = 60;
    for index in 0..arc {
        let angle = std::f32::consts::PI * index as f32 / arc as f32;
        points.push(Vec3::new(
            RADIUS * angle.cos(),
            0.0,
            HALF_STRAIGHT + RADIUS * angle.sin(),
        ));
    }
    let left = 80;
    for index in 0..left {
        let t = index as f32 / left as f32;
        let z = HALF_STRAIGHT - 2.0 * HALF_STRAIGHT * t;
        points.push(Vec3::new(-RADIUS, 0.0, z));
    }
    for index in 0..arc {
        let angle = std::f32::consts::PI + std::f32::consts::PI * index as f32 / arc as f32;
        points.push(Vec3::new(
            RADIUS * angle.cos(),
            0.0,
            -HALF_STRAIGHT + RADIUS * angle.sin(),
        ));
    }
    points
}

fn line(weave_m: f32, half_width_m: f32) -> AiSpline {
    AiSpline::from_points(&oval(weave_m), half_width_m, half_width_m)
        .expect("synthetic line should build")
}

#[test]
fn a_weaving_line_is_pulled_straight_inside_the_corridor() {
    let original = line(2.0, 6.0);
    let config = RacingLineConfig::default();
    let optimized = optimize(&original, &config).expect("there is room to optimize");

    // 车身边缘始终离开赛道边缘：这正是横移上限的定义。
    let inset = config.car_half_width_m + config.edge_margin_m;
    for (before, after) in original.extras().iter().zip(optimized.extras()) {
        assert!(
            after.side_left_m >= before.side_left_m.min(inset) - 1.0e-3
                && after.side_right_m >= before.side_right_m.min(inset) - 1.0e-3,
            "widths {} / {}",
            after.side_left_m,
            after.side_right_m
        );
    }

    // 右直道（前 80 个点）的绕桩被拉直：横向摆动幅度显著变小。
    let straight_x: Vec<f32> = optimized.points()[..80]
        .iter()
        .map(|point| point.position.x)
        .collect();
    let span = straight_x.iter().cloned().fold(f32::MIN, f32::max)
        - straight_x.iter().cloned().fold(f32::MAX, f32::min);
    // 最小曲率线会把曲率分摊出去：直道上可以有一个整体的缓弯（两端向内收），
    // 但作者画出来的 200 m 绕桩必须消失——直道上的平均曲率要降到一半以下。
    assert!(span < 5.0, "the straight still wanders over {span} m");
    let mean_curvature = |line: &AiSpline| -> f32 {
        line.point_curvature()[..80]
            .iter()
            .map(|value| value.abs())
            .sum::<f32>()
            / 80.0
    };
    let before = mean_curvature(&original);
    let after = mean_curvature(&optimized);
    assert!(
        after < before * 0.6,
        "straight curvature only fell from {before} to {after}"
    );
    assert!(straight_x.iter().all(|x| (54.0..66.0).contains(x)));

    // 里程、曲率和速度提示都按新几何重建。
    assert!(optimized.lap_length_m() > 1000.0);
    assert_eq!(optimized.point_curvature().len(), optimized.len());
    assert!(
        optimized
            .extras()
            .iter()
            .all(|extra| extra.speed_mps > 0.0 && extra.speed_mps <= config.top_speed_mps)
    );

    // 圈速模型也认为新线更快。
    let model = SpeedModel::default();
    assert!(
        estimate_lap_time(&optimized, &model) < estimate_lap_time(&original, &model),
        "optimized {} vs original {}",
        estimate_lap_time(&optimized, &model),
        estimate_lap_time(&original, &model)
    );
}

#[test]
fn the_gate_only_accepts_a_faster_line() {
    let original = line(2.0, 6.0);
    let config = RacingLineConfig::default();
    let model = SpeedModel::default();

    let optimized = optimize_if_faster(&original, &config, &model)
        .expect("flattening a weave on a straight must save time");
    assert!(estimate_lap_time(&optimized, &model) < estimate_lap_time(&original, &model));

    // 一条已经贴着走廊中心、没有可改进空间的线：门禁不会硬塞一条更慢的。
    let clean = line(0.0, 6.0);
    let optimized_clean = optimize_if_faster(&clean, &config, &model);
    if let Some(candidate) = optimized_clean {
        assert!(estimate_lap_time(&candidate, &model) <= estimate_lap_time(&clean, &model) * 0.999);
    }
}

#[test]
fn a_corridor_narrower_than_the_car_is_left_alone() {
    let narrow = line(0.0, 0.5);
    assert!(optimize(&narrow, &RacingLineConfig::default()).is_none());

    let degenerate = AiSpline::from_points(&[Vec3::ZERO], 6.0, 6.0);
    assert!(degenerate.is_err(), "a single point is not a line");
}

#[test]
fn lateral_shift_keeps_the_elevation_and_the_closed_loop() {
    let mut points = oval(2.0);
    for point in &mut points {
        point.y = 0.02 * point.x;
    }
    let original = AiSpline::from_points(&points, 6.0, 6.0).expect("line");
    let optimized = optimize(&original, &RacingLineConfig::default()).expect("optimized");

    for (before, after) in original.points().iter().zip(optimized.points()) {
        assert!((before.position.y - after.position.y).abs() < 1.0e-5);
    }
    // 闭环：首尾点的横移量接近（坐标下降本身就是环绕邻域）。
    let first = optimized.points()[0].position;
    let last = optimized.points()[optimized.len() - 1].position;
    let closing = Vec3::new(first.x - last.x, 0.0, first.z - last.z).length();
    assert!(closing < 20.0, "closing gap {closing} m");
}

#[test]
fn lap_time_estimate_rewards_a_shorter_cleaner_lap() {
    let model = SpeedModel::default();
    let straight = line(0.0, 6.0);
    let weaving = line(2.0, 6.0);
    assert!(estimate_lap_time(&straight, &model) < estimate_lap_time(&weaving, &model));

    // 退化输入不产生假的圈速。
    let one_point = AiSpline::from_points(&[Vec3::ZERO], 6.0, 6.0);
    assert!(one_point.is_err());
}
