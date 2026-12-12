//! 帧预算探针：物理 600 Hz 在 60 fps 下到底吃多少毫秒。
//!
//! `step` 基准只回答「一次 `step_exact` 多贵」。这里是玩家真正感受到的那个数：
//! **一帧**里发生的事 —— N 台车的 AI 决策、`frame_dt / fixed_dt` 个物理子步、
//! 输入下发、快照读取、碰撞事件排空。输出直接和 16.67 ms 的帧预算对比。
//!
//! 两段测量：
//!
//! 1. **纯物理**：怠速车队（无 AI），比较 600 Hz 与 240 Hz 的「每步成本 × 每帧
//!    子步数」。这一步是纯加法，用来把「步长变细的代价」单独摘出来。
//! 2. **真实驾驶**：车队沿快车道排开、每台车一个 `AiDriver`、AI 按 60 Hz 决策。
//!    输出每帧总耗时与 AI / 物理的占比，以及 p50 / p95 / p99（掉帧看尾延迟）。
//!
//! ```bash
//! cargo bench -p vettura-world --bench frame
//! VETTURA_TRACK_ROOT=mods/daytona_2017 \
//! VETTURA_CAR_ROOT=mods/trr_porsche_992_gt3r \
//!   cargo bench -p vettura-world --bench frame
//! ```
//!
//! 环境变量：
//! - `VETTURA_TRACK_ROOT` / `VETTURA_CAR_ROOT`：真实赛道与车；缺省用程序生成的
//!   平地 + 默认 `VehicleSpec`（此时第二段「真实驾驶」会自动跳过，因为需要
//!   `fast_lane.ai`）。
//! - `VETTURA_FRAME_HZ`：帧率，默认 60。
//! - `VETTURA_PHYS_HZ`：要对比的物理频率列表，默认 `600,240`。
//! - `VETTURA_FRAME_CARS`：第二段的车数列表，默认 `1,4`。
//! - `VETTURA_STEP_CARS`：第一段的车数列表，默认 `1,4,8`。
//! - `VETTURA_STEP_ITERS` / `VETTURA_STEP_RUNS`：第一段每次采样的步数与重复次数。
//! - `VETTURA_FRAME_COUNT` / `VETTURA_FRAME_RUNS`：第二段的帧数与重复次数。

use std::path::{Path, PathBuf};
use std::time::Instant;

use glam::{Quat, Vec3};
use vettura_assets::{CarFolder, TrackModule};
use vettura_physics::{Pose, VehicleSpec};
use vettura_world::{
    AiDriver, AiDriverTuning, AiTraffic, DriveInput, SurfaceMap, VehicleHandle, World,
};

fn env_usize(name: &str, default: usize) -> usize {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn env_f32(name: &str, default: f32) -> f32 {
    std::env::var(name)
        .ok()
        .and_then(|value| value.parse().ok())
        .filter(|value: &f32| value.is_finite() && *value > 0.0)
        .unwrap_or(default)
}

/// 逗号分隔的数字列表，例如 `VETTURA_PHYS_HZ=600,240,120`。
fn env_list(name: &str, default: &str) -> Vec<f32> {
    let text = std::env::var(name).unwrap_or_else(|_| default.to_owned());
    let parsed: Vec<f32> = text
        .split(',')
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
        .collect();
    if parsed.is_empty() {
        default
            .split(',')
            .filter_map(|part| part.trim().parse::<f32>().ok())
            .collect()
    } else {
        parsed
    }
}

/// 解析环境变量里的目录：先按当前工作目录（`cargo bench` 时是 `world/`），
/// 再按 crate 的上一级（仓库根）找。这样 `VETTURA_TRACK_ROOT=mods/daytona_2017`
/// 可以直接写，不必写绝对路径。
fn resolve_dir(name: &str) -> Option<PathBuf> {
    let value = std::env::var(name).ok()?;
    let direct = PathBuf::from(&value);
    if direct.is_dir() {
        return Some(direct);
    }
    let rooted = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join(&value);
    rooted.is_dir().then_some(rooted)
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f64 * fraction).round() as usize;
    sorted[index]
}

fn mean(values: &[f64]) -> f64 {
    if values.is_empty() {
        0.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    }
}

/// 程序生成的方格三角网：每格 2 个三角形，边长 `cell`。没有 mods 时用它当场地。
fn synthetic_ground(half_extent: f32, cell: f32) -> (Vec<Vec3>, Vec<[u32; 3]>) {
    let steps = (2.0 * half_extent / cell).ceil() as usize;
    let mut vertices = Vec::with_capacity((steps + 1) * (steps + 1));
    for z in 0..=steps {
        for x in 0..=steps {
            vertices.push(Vec3::new(
                -half_extent + x as f32 * cell,
                0.0,
                -half_extent + z as f32 * cell,
            ));
        }
    }
    let row = steps + 1;
    let mut triangles = Vec::with_capacity(steps * steps * 2);
    for z in 0..steps {
        for x in 0..steps {
            let i = (z * row + x) as u32;
            triangles.push([i, i + row as u32, i + 1]);
            triangles.push([i + 1, i + row as u32, i + row as u32 + 1]);
        }
    }
    (vertices, triangles)
}

/// 一段测量结果：每帧（或每步）耗时的分布，毫秒。
struct Timing {
    mean: f64,
    p50: f64,
    p95: f64,
    p99: f64,
    max: f64,
}

impl Timing {
    fn from_samples(mut samples: Vec<f64>) -> Self {
        if samples.is_empty() {
            return Self {
                mean: 0.0,
                p50: 0.0,
                p95: 0.0,
                p99: 0.0,
                max: 0.0,
            };
        }
        let mean = mean(&samples);
        samples.sort_by(f64::total_cmp);
        Self {
            mean,
            p50: percentile(&samples, 0.50),
            p95: percentile(&samples, 0.95),
            p99: percentile(&samples, 0.99),
            max: *samples.last().unwrap(),
        }
    }
}

/// 一台车的物理负载 + 一个司机，第二段测量用。
struct Rig {
    world: World,
    handles: Vec<VehicleHandle>,
    drivers: Vec<AiDriver>,
    /// 一次测量里累计的碰撞事件数（判断场景有没有炸开）。
    impacts: usize,
}

fn spawn_idle(world: &mut World, spec: &VehicleSpec, cars: usize) -> Vec<VehicleHandle> {
    (0..cars.max(1))
        .map(|index| {
            world
                .add_vehicle(
                    spec.clone(),
                    Pose {
                        position: Vec3::new(index as f32 * 8.0, 0.6, 0.0),
                        orientation: Quat::IDENTITY,
                    },
                )
                .expect("spawn idle car")
        })
        .collect()
}

/// 第一段：只跑物理。车队小油门直线行驶（**不能用怠速**：Jolt 会把静止刚体
/// 判成休眠，步进成本掉到接近零，量出来的是休眠成本），测「每步成本 × 每帧
/// 子步数」。
fn physics_only(
    spec: &VehicleSpec,
    track_root: Option<&Path>,
    cars: usize,
    phys_hz: f32,
    frame_dt: f32,
    iters: usize,
    runs: usize,
) -> Option<Timing> {
    let dt = 1.0 / phys_hz;
    let mut world = match track_root {
        Some(root) => match TrackModule::load(root) {
            Ok(track) => {
                let mut world = track.create_world().expect("world from track");
                let pose = track.start_pose().ok().flatten().unwrap_or(Pose {
                    position: Vec3::new(0.0, 0.5, 0.0),
                    orientation: Quat::IDENTITY,
                });
                for index in 0..cars.max(1) {
                    let _ = world.add_vehicle(
                        spec.clone(),
                        Pose {
                            position: pose.position + Vec3::new(0.0, 0.05, -8.0 * index as f32),
                            orientation: pose.orientation,
                        },
                    );
                }
                world
            }
            Err(error) => {
                eprintln!(
                    "track {} unusable ({error}); using synthetic ground",
                    root.display()
                );
                synthetic_world(spec, cars)
            }
        },
        None => synthetic_world(spec, cars),
    };

    for _ in 0..120 {
        // 发散（`dt` 太粗时积分会炸）就如实返回 None，不要用 expect 打断整轮测量。
        world.step_exact(dt).ok()?;
    }

    let handles: Vec<VehicleHandle> = world.vehicle_handles().collect();

    let mut samples = Vec::with_capacity(runs);
    for _ in 0..runs {
        let start = Instant::now();
        for _ in 0..iters {
            for handle in &handles {
                let _ = world.set_input(
                    *handle,
                    DriveInput {
                        throttle: 0.25,
                        ..DriveInput::default()
                    },
                );
            }
            world.step_exact(dt).ok()?;
        }
        samples.push(start.elapsed().as_secs_f64() * 1e3 / iters as f64);
    }
    // 每帧的实际步数由帧率与物理频率决定，四舍五入，至少 1 步。
    let substeps = (frame_dt * phys_hz).round().max(1.0) as f64;
    let per_frame: Vec<f64> = samples.iter().map(|ms| ms * substeps).collect();
    Some(Timing::from_samples(per_frame))
}

fn synthetic_world(spec: &VehicleSpec, cars: usize) -> World {
    let (vertices, triangles) = synthetic_ground(200.0, 5.0);
    let mut world = World::without_ground(SurfaceMap::new()).expect("world");
    world
        .add_static_mesh(&vertices, &triangles, 1.0, 0.0)
        .expect("static mesh");
    spawn_idle(&mut world, spec, cars);
    world
}

/// 第二段：真实驾驶。车沿快车道排开，每台一个司机，AI 每帧决策一次。
fn driving_rig(
    spec: &VehicleSpec,
    track_root: Option<&Path>,
    cars: usize,
    ai_period_s: f32,
) -> Option<Rig> {
    let track = TrackModule::load(track_root?).ok()?;
    let line = track.load_fast_lane().ok().flatten()?;
    let poses = track.spawn_poses_on_line(&line, cars.max(1), 8.0);
    let mut world = track.create_world().ok()?;

    let mut handles = Vec::with_capacity(cars.max(1));
    let mut drivers = Vec::with_capacity(cars.max(1));
    for index in 0..cars.max(1) {
        let pose = poses.get(index).copied().unwrap_or(Pose {
            position: Vec3::new(0.0, 0.5, 0.0),
            orientation: Quat::IDENTITY,
        });
        let handle = world.add_vehicle(spec.clone(), pose).ok()?;
        // 比赛温度：冷胎会改变载荷与接触行为，和整圈回归保持同一口径。
        let _ = world.warm_up_vehicle(handle);
        let mut driver = AiDriver::with_tuning(line.clone(), AiDriverTuning::default());
        driver.set_update_dt(ai_period_s);
        handles.push(handle);
        drivers.push(driver);
    }
    Some(Rig {
        world,
        handles,
        drivers,
        impacts: 0,
    })
}

/// 一帧的耗时拆分。
struct FrameBreakdown {
    total: Timing,
    ai: f64,
    physics: f64,
    other: f64,
    impacts_per_frame: f64,
}

fn measure_frames(
    rig: &mut Rig,
    phys_hz: f32,
    frame_dt: f32,
    frames: usize,
    runs: usize,
    warmup: usize,
    traffic_on: bool,
) -> Option<FrameBreakdown> {
    let dt = 1.0 / phys_hz;
    let substeps = ((frame_dt * phys_hz).round() as usize).max(1);

    let step_frame = |rig: &mut Rig| -> Option<(f64, f64, f64)> {
        let frame_start = Instant::now();
        let ai_start = Instant::now();
        for (index, handle) in rig.handles.iter().enumerate() {
            // 和 `WorldBody::ai_controls` 走同一条路径：把其余车的位置与世界速度
            // 按距离排序后喂给司机。多车时这是 O(N²)，不测就会低估 AI 成本。
            let ego = rig
                .world
                .snapshot(*handle)
                .map(|snapshot| snapshot.reference_position);
            let mut traffic: Vec<AiTraffic> = Vec::with_capacity(rig.handles.len());
            if traffic_on {
                for other in &rig.handles {
                    if other == handle {
                        continue;
                    }
                    if let Some(snapshot) = rig.world.snapshot(*other) {
                        traffic.push(AiTraffic::with_velocity(
                            snapshot.reference_position,
                            snapshot.linear_velocity,
                        ));
                    }
                }
                if let Some(ego) = ego {
                    traffic.sort_by(|a, b| {
                        a.position
                            .distance_squared(ego)
                            .partial_cmp(&b.position.distance_squared(ego))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    });
                }
                rig.drivers[index].set_traffic(&traffic);
            }
            let input = {
                let view = rig.world.vehicle(*handle).expect("vehicle view");
                rig.drivers[index].update_view(view)
            };
            rig.world.set_input(*handle, input).expect("set input");
        }
        let ai_ms = ai_start.elapsed().as_secs_f64() * 1e3;

        let physics_start = Instant::now();
        for _ in 0..substeps {
            rig.world.step_exact(dt).ok()?;
        }
        let physics_ms = physics_start.elapsed().as_secs_f64() * 1e3;

        rig.impacts += rig.world.drain_impacts().len();
        let total_ms = frame_start.elapsed().as_secs_f64() * 1e3;
        Some((total_ms, ai_ms, physics_ms))
    };

    for _ in 0..warmup {
        step_frame(rig)?;
    }
    rig.impacts = 0;

    let mut samples = Vec::with_capacity(frames * runs);
    let mut ai_total = 0.0;
    let mut physics_total = 0.0;
    for _ in 0..runs {
        for _ in 0..frames {
            let (total, ai, physics) = step_frame(rig)?;
            samples.push(total);
            ai_total += ai;
            physics_total += physics;
        }
    }
    let count = (frames * runs) as f64;
    let mean_total = mean(&samples);
    Some(FrameBreakdown {
        total: Timing::from_samples(samples),
        ai: ai_total / count,
        physics: physics_total / count,
        other: (mean_total - ai_total / count - physics_total / count).max(0.0),
        impacts_per_frame: rig.impacts as f64 / count,
    })
}

fn main() {
    let frame_hz = env_f32("VETTURA_FRAME_HZ", 60.0);
    let frame_dt = 1.0 / frame_hz;
    let budget_ms = frame_dt as f64 * 1e3;
    let phys_list = env_list("VETTURA_PHYS_HZ", "600,240");
    let step_cars = env_list("VETTURA_STEP_CARS", "1,4,8");
    let frame_cars = env_list("VETTURA_FRAME_CARS", "1,4");
    let step_iters = env_usize("VETTURA_STEP_ITERS", 4_000);
    let step_runs = env_usize("VETTURA_STEP_RUNS", 5);
    let frame_count = env_usize("VETTURA_FRAME_COUNT", 300);
    let frame_runs = env_usize("VETTURA_FRAME_RUNS", 3);
    let ai_period_s = 1.0 / frame_hz;
    // 交通感知默认开（与游戏一致）；`VETTURA_FRAME_TRAFFIC=0` 关掉，用来分离
    // 「AI 决策本身」与「O(N²) 的交通收集」各占多少。
    let traffic_on = !std::env::var("VETTURA_FRAME_TRAFFIC").is_ok_and(|value| value == "0");

    let track_root = resolve_dir("VETTURA_TRACK_ROOT");
    let car_root = resolve_dir("VETTURA_CAR_ROOT");

    let spec = match &car_root {
        Some(root) => CarFolder::open(root)
            .and_then(|car| car.vehicle_spec())
            .unwrap_or_else(|error| {
                eprintln!(
                    "car {} unusable ({error}); using the default spec",
                    root.display()
                );
                VehicleSpec::default()
            }),
        None => VehicleSpec::default(),
    };

    println!(
        "帧预算探针：{:.0} fps → {:.2} ms/帧   车={} ({:.0} kg)",
        frame_hz, budget_ms, spec.name, spec.mass_kg
    );
    println!(
        "场地={}",
        track_root
            .as_deref()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "synthetic".to_owned())
    );

    println!("\n== 1. 纯物理（小油门直线，无 AI）：每步成本 × 每帧子步 ==");
    println!(
        "{:>4}  {:>8}  {:>5}  {:>10}  {:>10}  {:>8}",
        "车", "物理频率", "子步", "ms/步", "ms/帧", "占预算"
    );
    let mut worst_physics: Vec<(usize, f32, f64)> = Vec::new();
    for cars in &step_cars {
        let cars = *cars as usize;
        for phys_hz in &phys_list {
            let Some(timing) = physics_only(
                &spec,
                track_root.as_deref(),
                cars,
                *phys_hz,
                frame_dt,
                step_iters,
                step_runs,
            ) else {
                println!(
                    "{:>4}  {:>7.0}Hz  {:>5.0}  {:>10}  {:>10}  {:>7}",
                    cars,
                    phys_hz,
                    (frame_dt * phys_hz).round().max(1.0),
                    "发散",
                    "-",
                    "-"
                );
                continue;
            };
            let substeps = (frame_dt * phys_hz).round().max(1.0);
            let per_frame_ms = timing.p50;
            println!(
                "{:>4}  {:>7.0}Hz  {:>5.0}  {:>10.3}  {:>10.3}  {:>7.1}%",
                cars,
                phys_hz,
                substeps,
                per_frame_ms / substeps as f64,
                per_frame_ms,
                per_frame_ms / budget_ms * 100.0
            );
            worst_physics.push((cars, *phys_hz, per_frame_ms));
        }
    }

    println!("\n== 2. 真实驾驶（每台车一个 AI，AI 每帧决策一次） ==");
    // (车数, 物理频率, 均值, p50, p95, AI 均值)
    let mut drive_rows: Vec<(usize, f32, f64, f64, f64, f64)> = Vec::new();
    if track_root.is_none() {
        println!("跳过：没有 VETTURA_TRACK_ROOT，拿不到 fast_lane.ai");
    } else {
        println!(
            "{:>4}  {:>8}  {:>8}  {:>8}  {:>8}  {:>8}  {:>8}  {:>6}  {:>6}  {:>6}  {:>8}",
            "车",
            "物理频率",
            "均值",
            "p50",
            "p95",
            "p99",
            "最大",
            "AI%",
            "物理%",
            "其他%",
            "碰撞/帧"
        );
        for cars in &frame_cars {
            let cars = *cars as usize;
            for phys_hz in &phys_list {
                let Some(mut rig) = driving_rig(&spec, track_root.as_deref(), cars, ai_period_s)
                else {
                    println!("{:>4}  跳过：赛道/车加载失败", cars);
                    break;
                };
                let Some(breakdown) = measure_frames(
                    &mut rig,
                    *phys_hz,
                    frame_dt,
                    frame_count,
                    frame_runs,
                    60,
                    traffic_on,
                ) else {
                    println!("{:>4}  {:>7.0}Hz  发散（积分不稳，跳过）", cars, phys_hz);
                    continue;
                };
                drive_rows.push((
                    cars,
                    *phys_hz,
                    breakdown.total.mean,
                    breakdown.total.p50,
                    breakdown.total.p95,
                    breakdown.ai,
                ));
                let scale = 100.0 / breakdown.total.mean.max(1.0e-9);
                println!(
                    "{:>4}  {:>7.0}Hz  {:>8.2}  {:>8.2}  {:>8.2}  {:>8.2}  {:>8.2}  {:>6.1}  {:>6.1}  {:>6.1}  {:>8.2}",
                    cars,
                    phys_hz,
                    breakdown.total.mean,
                    breakdown.total.p50,
                    breakdown.total.p95,
                    breakdown.total.p99,
                    breakdown.total.max,
                    breakdown.ai * scale,
                    breakdown.physics * scale,
                    breakdown.other * scale,
                    breakdown.impacts_per_frame,
                );
            }
        }
    }

    println!("\n== 结论 ==");
    let mut at_600: Vec<&(usize, f32, f64, f64, f64, f64)> = drive_rows
        .iter()
        .filter(|row| (row.1 - 600.0).abs() < 1.0)
        .collect();
    at_600.sort_by_key(|row| row.0);
    if let (Some(first), Some(last)) = (at_600.first(), at_600.last()) {
        println!(
            "600 Hz 真实驾驶：{} 车 p50 {:.2} ms（{:.0}% 预算，p95 {:.2} ms / {:.0}%）；\
             {} 车 p50 {:.2} ms（{:.0}% 预算，p95 {:.2} ms / {:.0}%）",
            first.0,
            first.3,
            first.3 / budget_ms * 100.0,
            first.4,
            first.4 / budget_ms * 100.0,
            last.0,
            last.3,
            last.3 / budget_ms * 100.0,
            last.4,
            last.4 / budget_ms * 100.0,
        );
        if last.0 > first.0 {
            let per_car = (last.3 - first.3) / (last.0 - first.0) as f64;
            println!("边际成本：每多一台车 +{per_car:.2} ms/帧");
            // 给渲染留 40% 预算（10 ms），剩下的给物理。
            let room = budget_ms * 0.6 - first.3;
            if per_car > 1.0e-6 && room > 0.0 {
                println!(
                    "若渲染占 60%（留给物理 {:.1} ms），600 Hz 约可带 {:.0} 车",
                    budget_ms * 0.6,
                    first.0 as f64 + room / per_car
                );
            }
        }
        println!(
            "AI（含交通收集与排序）占 {:.1}%，物理占 {:.1}%",
            last.5 / last.2 * 100.0,
            (1.0 - last.5 / last.2) * 100.0
        );
    } else if let Some((cars, _phys, ms)) = worst_physics
        .iter()
        .filter(|(_, phys, _)| (phys - 600.0).abs() < 1.0)
        .max_by(|a, b| a.2.total_cmp(&b.2))
    {
        // 没有赛道（第一段走了合成地面）：只能报纯物理。
        println!(
            "600 Hz 纯物理：{cars} 车 {ms:.2} ms/帧（{:.1}% 预算）",
            ms / budget_ms * 100.0
        );
    }
}
