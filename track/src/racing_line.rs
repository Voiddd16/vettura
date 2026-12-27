//! 赛道内的赛车线优化：在 `fast_lane.ai` 自带的左右宽度里重排一条曲率更小的
//! 线，并且只有在简化圈速模型也认为它更快时才采用。
//!
//! 做法和 LibreCorsa 的优化器同一个起点（最小曲率线），但这里刻意做成纯几何、
//! 无物理、可离线重放：
//!
//! 1. 每点可横移的范围 = `side_left/right − 半车宽 − 安全边距`，车永远不会
//!    被推到白线外（原本就比边距窄的点，只能保持或变宽）；
//! 2. 目标函数是水平曲率的平方和（二阶差分按段长 `1/ds⁴` 归一），加「贴回
//!    原线」和「相邻横移平滑」两项弱正则。单点偏移会同时影响相邻三点的
//!    二阶差分，所以坐标下降的解析解把三项都算进去；超松弛把低频模态在
//!    几十轮内收敛；
//! 3. 横移后的线重建 `AiSpline`（里程/曲率/宽度/前向全部重算），速度提示按
//!    新曲率和给定横向 g 重写，避免拿着旧线的作者速度跑新线；
//! 4. 用「横向 g + 加速/刹车 g」的前后向速度剖面估计两条线的圈速，只有新线
//!    至少快 0.1% 才返回它——几何更漂亮但更慢的线不会被悄悄装上。
//!
//! 线的形状由赛道宽度和车宽决定，装车时算一次。
//! 运行期的走线偏移、超车让线在 `vettura_world::ai` 里。

use glam::Vec3;

use vettura_physics::GRAVITY;

use crate::AiSpline;

/// 优化参数。默认值对应一台 GT3 级别的车（半宽 0.95 m）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RacingLineConfig {
    /// 半车宽，m。决定车能贴多近的边。
    pub car_half_width_m: f32,
    /// 车身边缘到赛道边缘还要留的余量，m。
    pub edge_margin_m: f32,
    /// 坐标下降的扫描轮数。
    pub iterations: u32,
    /// 把线拉回原线的权重（相对曲率项）。
    pub pull_to_original: f32,
    /// 相邻点横移差的平滑权重。
    pub smoothness: f32,
    /// 线在路面上的最大横向斜率，m/m。超过它的横移不是「走线」而是横滑。
    pub max_lateral_slope: f32,
    /// 重写速度提示时用的横向加速度，g。
    pub lateral_g: f32,
    /// 速度提示的上限，m/s。
    pub top_speed_mps: f32,
}

impl Default for RacingLineConfig {
    fn default() -> Self {
        Self {
            car_half_width_m: 0.95,
            edge_margin_m: 0.45,
            iterations: 40,
            // 两项正则只是防噪：曲率项的权重必须压得住它们，否则「平滑」会把
            // 该拉直的绕桩留住。0.02 / 0.0002 是 5 m 点距、12 m 走廊上的实测值
            // （曲率项按 1/ds⁴ 归一后，二阶差分 ~0.05 m 的点与 δ 的米制可比）。
            pull_to_original: 0.0002,
            smoothness: 0.02,
            max_lateral_slope: 0.15,
            lateral_g: 1.7,
            top_speed_mps: 90.0,
        }
    }
}

/// 简化圈速模型：只有横向抓地、加速和刹车三个常数。
///
/// 它不替代车辆的物理限速，只用来比较两条线谁更快；比较双方用同一套数，
/// 所以常数取多少不影响「哪条更快」的判断，只影响阈值附近的取舍。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpeedModel {
    pub lateral_g: f32,
    pub accel_g: f32,
    pub brake_g: f32,
    pub top_speed_mps: f32,
}

impl Default for SpeedModel {
    fn default() -> Self {
        Self {
            lateral_g: 1.7,
            accel_g: 0.45,
            brake_g: 1.1,
            top_speed_mps: 90.0,
        }
    }
}

/// 最小时间迭代的轮数：每轮用当前候选线的速度剖面对曲率权重做一次加权
/// 最小曲率重解（快的地方更值钱），保留圈速模型下最快的一条。
const MIN_TIME_PASSES: u32 = 6;

/// 一条线在宽度走廊里的单变量参数化：每个点 `i` 沿水平法向 `left[i]` 偏移
/// `delta[i]` 米，`lower/upper` 是车身边缘不越界的走廊。
struct Corridor {
    count: usize,
    base: Vec<Vec3>,
    left: Vec<Vec3>,
    lower: Vec<f32>,
    upper: Vec<f32>,
}

impl Corridor {
    fn positions(&self, delta: &[f32]) -> Vec<Vec3> {
        (0..self.count)
            .map(|index| self.base[index] + self.left[index] * delta[index])
            .collect()
    }
}

fn build_corridor(line: &AiSpline, config: &RacingLineConfig) -> Option<Corridor> {
    let points = line.points();
    let extras = line.extras();
    let count = points.len();
    if count < 8 || extras.len() != count {
        return None;
    }
    let half_width = sane(config.car_half_width_m, 0.95, 0.0, 2.0);
    let margin = sane(config.edge_margin_m, 0.45, 0.0, 2.0);
    let inset = half_width + margin;

    let mut left = Vec::with_capacity(count);
    let mut lower = Vec::with_capacity(count);
    let mut upper = Vec::with_capacity(count);
    for index in 0..count {
        let previous = points[(index + count - 1) % count].position;
        let next = points[(index + 1) % count].position;
        let forward = horizontal(next - previous).normalize_or_zero();
        let forward = if forward.length_squared() > 0.5 {
            forward
        } else {
            horizontal(extras[index].forward).normalize_or_zero()
        };
        if forward.length_squared() < 0.5 {
            return None;
        }
        let normal =
            if extras[index].normal.is_finite() && extras[index].normal.length_squared() > 0.25 {
                extras[index].normal.normalize()
            } else {
                Vec3::Y
            };
        // 左向量 = up × forward（`+X` 右、`-Z` 前时为 −X），与 AC 的
        // `side_left_m` 同向；横移是水平的，不把车抬离路面。
        let mut lateral = normal.cross(forward);
        lateral.y = 0.0;
        let lateral = lateral.normalize_or_zero();
        if lateral.length_squared() < 0.5 {
            return None;
        }

        let room_left = extras[index].side_left_m - inset;
        let room_right = extras[index].side_right_m - inset;
        left.push(lateral);
        upper.push(room_left.max(0.0));
        lower.push(-room_right.max(0.0));
    }

    if upper.iter().all(|room| *room <= 1.0e-4) && lower.iter().all(|room| *room >= -1.0e-4) {
        return None;
    }
    let base: Vec<Vec3> = points.iter().map(|point| point.position).collect();
    Some(Corridor {
        count,
        base,
        left,
        lower,
        upper,
    })
}

/// 超松弛坐标下降：最小化 `Σ weight_i·|S_i|²`（`S_i` 为二阶差分）。
fn solve_sweep(corridor: &Corridor, delta: &mut [f32], weight: &[f32], config: &RacingLineConfig) {
    let count = corridor.count;
    let smoothness = sane(config.smoothness, 0.02, 0.0, 5.0);
    let pull = sane(config.pull_to_original, 0.0002, 0.0, 1.0);
    // 超松弛：纯 Gauss-Seidel 在几十点长的波上收敛很慢，1.7 的松弛因子把
    // 低频模态压下去，同时仍逐步满足边界钳制。
    const OVER_RELAXATION: f32 = 1.7;
    for _ in 0..config.iterations.clamp(1, 60) {
        for index in 0..count {
            let before = (index + count - 1) % count;
            let after = (index + 1) % count;
            let before2 = (index + count - 2) % count;
            let after2 = (index + 2) % count;
            // 三个受 δ_i 影响的二阶差分：S_{i-1}、S_i、S_{i+1}。旧式只算 S_i，
            // 漏掉了相邻两点的依赖，因此并不真的在最小化曲率。
            let c_before = corridor.base[before2] + corridor.left[before2] * delta[before2]
                - (corridor.base[before] + corridor.left[before] * delta[before]) * 2.0
                + corridor.base[index];
            let c_mid = corridor.base[before] + corridor.left[before] * delta[before]
                - corridor.base[index] * 2.0
                + corridor.base[after]
                + corridor.left[after] * delta[after];
            let c_after = corridor.base[index]
                - (corridor.base[after] + corridor.left[after] * delta[after]) * 2.0
                + corridor.base[after2]
                + corridor.left[after2] * delta[after2];
            let axis = corridor.left[index];
            let numerator = 2.0 * weight[index] * axis.dot(c_mid)
                - weight[before] * axis.dot(c_before)
                - weight[after] * axis.dot(c_after)
                + smoothness * (delta[before] + delta[after]);
            let denominator =
                4.0 * weight[index] + weight[before] + weight[after] + 2.0 * smoothness + pull;
            let target =
                (numerator / denominator).clamp(corridor.lower[index], corridor.upper[index]);
            delta[index] += OVER_RELAXATION * (target - delta[index]);
            delta[index] = delta[index].clamp(corridor.lower[index], corridor.upper[index]);
        }
    }
}

/// 扫完之后的收尾：限横向斜率、[¼,½,¼] 平滑、重新落回走廊。返回新位置。
fn settle(corridor: &Corridor, delta: &mut [f32], max_slope: f32) -> Vec<Vec3> {
    let positions = corridor.positions(delta);
    let distances = segment_lengths(&positions);
    clamp_slope(
        delta,
        &corridor.lower,
        &corridor.upper,
        &distances,
        max_slope,
    );
    smooth_delta(delta, &corridor.lower, &corridor.upper, 3);
    corridor.positions(delta)
}

/// 按 `delta` 重建线（宽度、曲率、里程、速度提示全部重算）。
fn rebuild(
    line: &AiSpline,
    corridor: &Corridor,
    delta: &[f32],
    config: &RacingLineConfig,
) -> Option<AiSpline> {
    let count = corridor.count;
    let positions = corridor.positions(delta);
    let left_widths: Vec<f32> = (0..count)
        .map(|index| (line.extras()[index].side_left_m - delta[index]).max(0.0))
        .collect();
    let right_widths: Vec<f32> = (0..count)
        .map(|index| (line.extras()[index].side_right_m + delta[index]).max(0.0))
        .collect();

    // 先不带速度重建一次，读出新线的曲率，再按横向 g 写速度提示。
    let placeholder = vec![0.0f32; count];
    let provisional = line
        .with_geometry(&positions, &left_widths, &right_widths, &placeholder)
        .ok()?;
    let lateral_g = sane(config.lateral_g, 1.7, 0.1, 5.0);
    let top_speed = sane(config.top_speed_mps, 90.0, 5.0, 150.0);
    let speeds: Vec<f32> = provisional
        .point_curvature()
        .iter()
        .map(|curvature| speed_limit(*curvature, lateral_g, top_speed))
        .collect();
    line.with_geometry(&positions, &left_widths, &right_widths, &speeds)
        .ok()
}

/// 在可用宽度内把线重排成曲率更小的一条。
///
/// 数据退化（点太少、宽度列缺失、所有点都没有横移空间、扫完几乎没动）时返回
/// `None`，调用方保留原线。
pub fn optimize(line: &AiSpline, config: &RacingLineConfig) -> Option<AiSpline> {
    let corridor = build_corridor(line, config)?;
    let count = corridor.count;
    let max_slope = sane(config.max_lateral_slope, 0.15, 0.02, 0.6);
    let mut delta = vec![0.0f32; count];
    let weight = base_weights(&corridor);
    solve_sweep(&corridor, &mut delta, &weight, config);
    let _ = settle(&corridor, &mut delta, max_slope);
    if delta.iter().all(|shift| shift.abs() < 1.0e-3) {
        return None;
    }
    rebuild(line, &corridor, &delta, config)
}

/// 曲率权重：`1/ds⁴` 归一（曲率 ≡ 二阶差分 ÷ 段长²），点距差异很大的线
/// （发夹弯 1 m 一点、直道 8 m 一点）不会被长段稀释。
fn base_weights(corridor: &Corridor) -> Vec<f32> {
    let count = corridor.count;
    let mut weight = Vec::with_capacity(count);
    for index in 0..count {
        let a = corridor.base[index];
        let b = corridor.base[(index + 1) % count];
        let spacing = (b.x - a.x).hypot(b.z - a.z).max(0.05);
        weight.push(1.0 / spacing.powi(4));
    }
    let mean = weight.iter().sum::<f32>() / count as f32;
    for value in &mut weight {
        *value /= mean.max(1.0e-12);
    }
    weight
}

/// 时间权重：`w_i = v_i / ds_i³`（等价于在 `Σ ds·v·κ²` 上最小化曲率）。
///
/// 为什么不是均匀权重：圈速 `t = Σ ds/v`，对曲率的敏感度 `∂t/∂κ ∝ ds·v`——
/// 同一个曲率放在 70 m/s 的高速弯比放在 25 m/s 的回头弯贵得多。按速度加权
/// 会把曲率从快的地方「搬」到慢的地方（直道更直、弯里多拐一点），这正是
/// 最小曲率线和最小时间线的主要差别。
fn time_weights(line: &AiSpline, corridor: &Corridor, model: &SpeedModel) -> Vec<f32> {
    let Some((distances, speeds)) = speed_profile(line, model) else {
        return base_weights(corridor);
    };
    let count = corridor.count;
    if distances.len() != count || speeds.len() != count {
        return base_weights(corridor);
    }
    let mut weight: Vec<f32> = (0..count)
        .map(|index| {
            let ds = distances[index].max(0.05);
            speeds[index].max(1.0) / (ds * ds * ds)
        })
        .collect();
    let mean = weight.iter().sum::<f32>() / count as f32;
    for value in &mut weight {
        *value /= mean.max(1.0e-12);
    }
    weight
}

/// 最小时间线：从最小曲率解出发，迭代「按当前线速度剖面加权 → 重解最小曲率」。
///
/// 每一轮都从上一轮的 `delta` 热启动，只保留简化圈速模型下最快的一条。
/// 权重只依赖车/线/物理量（速度来自 `SpeedModel`），不看赛道名。
pub fn optimize_min_time(
    line: &AiSpline,
    config: &RacingLineConfig,
    model: &SpeedModel,
) -> Option<AiSpline> {
    let corridor = build_corridor(line, config)?;
    let count = corridor.count;
    let max_slope = sane(config.max_lateral_slope, 0.15, 0.02, 0.6);
    let mut delta = vec![0.0f32; count];
    let mut weight = base_weights(&corridor);
    let mut best: Option<(AiSpline, f32)> = None;
    for _ in 0..MIN_TIME_PASSES {
        solve_sweep(&corridor, &mut delta, &weight, config);
        let _ = settle(&corridor, &mut delta, max_slope);
        let Some(candidate) = rebuild(line, &corridor, &delta, config) else {
            break;
        };
        let lap = estimate_lap_time(&candidate, model);
        if lap.is_finite() && best.as_ref().is_none_or(|(_, best_lap)| lap < *best_lap) {
            best = Some((candidate.clone(), lap));
        }
        weight = time_weights(&candidate, &corridor, model);
    }
    best.map(|(candidate, _)| candidate)
}

/// 优化这条线，但只有简化模型估计的圈速更快时才返回新线。
///
/// 调用方拿 `None` 就继续用原线；这样「最小曲率」不会在环岛这种总转角固定、
/// 外线更长更慢的地方把车带到错误的一侧。
pub fn optimize_if_faster(
    line: &AiSpline,
    config: &RacingLineConfig,
    model: &SpeedModel,
) -> Option<AiSpline> {
    let before = estimate_lap_time(line, model);
    if !before.is_finite() {
        return None;
    }
    let optimized = optimize_min_time(line, config, model)?;
    let after = estimate_lap_time(&optimized, model);
    if after.is_finite() && after < before * 0.999 {
        Some(optimized)
    } else {
        None
    }
}

/// 简化速度剖面：逐点 `v = √(a_lat/|κ|)`，再做两遍反向刹车传播和两遍正向
/// 加速传播（环线绕两圈，保证首尾一致）。返回（相邻点距离，各点速度）。
fn speed_profile(line: &AiSpline, model: &SpeedModel) -> Option<(Vec<f32>, Vec<f32>)> {
    let points = line.points();
    let curvature = line.point_curvature();
    let count = points.len();
    if count < 4 || curvature.len() != count {
        return None;
    }
    let lap_length = line.lap_length_m();
    if !lap_length.is_finite() || lap_length < 1.0 {
        return None;
    }

    let mut distances = Vec::with_capacity(count);
    for index in 0..count {
        let a = points[index].position;
        let b = points[(index + 1) % count].position;
        let dx = b.x - a.x;
        let dz = b.z - a.z;
        distances.push((dx * dx + dz * dz).sqrt().max(0.01));
    }

    let lateral_accel = sane(model.lateral_g, 1.7, 0.05, 6.0) * GRAVITY;
    let top_speed = sane(model.top_speed_mps, 90.0, 5.0, 150.0);
    let mut speed: Vec<f32> = curvature
        .iter()
        .map(|value| {
            let curvature = value.abs();
            if curvature < 1.0e-4 {
                top_speed
            } else {
                (lateral_accel / curvature).sqrt().min(top_speed)
            }
        })
        .collect();

    let brake = sane(model.brake_g, 1.1, 0.05, 4.0) * GRAVITY;
    let accel = sane(model.accel_g, 0.45, 0.0, 4.0) * GRAVITY;
    for _ in 0..2 {
        for index in (0..count).rev() {
            let next = (index + 1) % count;
            let allowed = (speed[next] * speed[next] + 2.0 * brake * distances[index]).sqrt();
            speed[index] = speed[index].min(allowed);
        }
    }
    for _ in 0..2 {
        for index in 0..count {
            let previous = (index + count - 1) % count;
            let allowed =
                (speed[previous] * speed[previous] + 2.0 * accel * distances[previous]).sqrt();
            speed[index] = speed[index].min(allowed);
        }
    }
    Some((distances, speed))
}

/// 简化圈速：逐点 `v = √(a_lat/|κ|)`，再做两遍反向刹车传播和两遍正向加速
/// 传播（环线绕两圈，保证首尾一致）。
pub fn estimate_lap_time(line: &AiSpline, model: &SpeedModel) -> f32 {
    let Some((distances, speed)) = speed_profile(line, model) else {
        return f32::INFINITY;
    };
    let count = distances.len();
    let time: f32 = (0..count)
        .map(|index| distances[index] / speed[index].max(0.5))
        .sum();
    if time.is_finite() {
        time
    } else {
        f32::INFINITY
    }
}

fn segment_lengths(positions: &[Vec3]) -> Vec<f32> {
    let count = positions.len();
    (0..count)
        .map(|index| {
            let a = positions[index];
            let b = positions[(index + 1) % count];
            (b.x - a.x).hypot(b.z - a.z).max(0.01)
        })
        .collect()
}

/// 把相邻点的横移差限制在「每米最多 `slope` 米」以内，正反各扫几遍。
fn clamp_slope(delta: &mut [f32], lower: &[f32], upper: &[f32], distances: &[f32], slope: f32) {
    let count = delta.len();
    if count == 0 {
        return;
    }
    for _ in 0..4 {
        for index in 0..count {
            let previous = (index + count - 1) % count;
            let limit = (distances[previous] * slope).max(1.0e-3);
            delta[index] = delta[index]
                .clamp(delta[previous] - limit, delta[previous] + limit)
                .clamp(lower[index], upper[index]);
        }
        for index in (0..count).rev() {
            let next = (index + 1) % count;
            let limit = (distances[index] * slope).max(1.0e-3);
            delta[index] = delta[index]
                .clamp(delta[next] - limit, delta[next] + limit)
                .clamp(lower[index], upper[index]);
        }
    }
}

/// [¼,½,¼] 平滑，之后重新落回走廊。
fn smooth_delta(delta: &mut [f32], lower: &[f32], upper: &[f32], passes: u32) {
    let count = delta.len();
    for _ in 0..passes {
        let previous = delta.to_vec();
        for index in 0..count {
            let before = (index + count - 1) % count;
            let after = (index + 1) % count;
            let smoothed = 0.25 * previous[before] + 0.5 * previous[index] + 0.25 * previous[after];
            delta[index] = smoothed.clamp(lower[index], upper[index]);
        }
    }
}

fn speed_limit(curvature: f32, lateral_g: f32, top_speed_mps: f32) -> f32 {
    let curvature = if curvature.is_finite() {
        curvature.abs()
    } else {
        0.0
    };
    if curvature < 1.0e-4 {
        top_speed_mps
    } else {
        (lateral_g * GRAVITY / curvature).sqrt().min(top_speed_mps)
    }
}

fn horizontal(vector: Vec3) -> Vec3 {
    Vec3::new(vector.x, 0.0, vector.z)
}

fn sane(value: f32, fallback: f32, low: f32, high: f32) -> f32 {
    if value.is_finite() {
        value.clamp(low, high)
    } else {
        fallback
    }
}
