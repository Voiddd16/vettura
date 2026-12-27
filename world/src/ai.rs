//! AI drivers on top of an AC racing line: pure-pursuit/Stanley steering,
//! curvature-based speed planning, traffic awareness and AC difficulty tiers.
//!
//! The line itself (parsing, projection, sampling) lives in `vettura-track`;
//! this module only turns a projection plus a vehicle snapshot into
//! [`DriveInput`]. It deliberately never touches [`World`](crate::World): the
//! caller reports positions and speeds, so the same driver works for a race,
//! a replay and a test fixture.

use glam::Vec3;
use vettura_physics::{ErsMode, VehicleSpec};
use vettura_track::{AiProjection, AiSpline};

use crate::vehicle::{DriveInput, VehicleSnapshot, VehicleTuning, steer_lock_deg};
use crate::world::VehicleView;

/// Tuning for [`AiDriver`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiDriverTuning {
    /// Lookahead time, seconds. Multiplied by current speed.
    pub lookahead_s: f32,
    /// Minimum lookahead distance, metres.
    pub min_lookahead_m: f32,
    /// Maximum lookahead distance, metres.
    pub max_lookahead_m: f32,
    /// Throttle per metre per second of speed error: `throttle = 0.3 + err × gain`.
    /// 0.6 让误差 1.2 m/s 就给满油（旧的 0.25 要 3.2 m/s，出弯长期半油）；
    /// 打滑由 [`traction_budget`] 收油兜底。
    pub throttle_gain: f32,
    /// Brake per metre per second of overspeed.
    pub brake_gain: f32,
    /// Steering feedforward per m/s² of lateral acceleration, radians.
    ///
    /// Ackermann geometry (`atan(wheelbase · κ)`) is only right for a tyre
    /// that makes force at zero slip angle. Above ~0.6 g the Jolt tyres need
    /// several degrees of extra lock to hold the same radius; without this
    /// term the car drifts metres wide before the feedback notices.
    pub understeer_gain: f32,
    /// Heading-error gain of the path feedback.
    pub heading_gain: f32,
    /// Cross-track gain of the path feedback, radians per metre at low speed.
    /// The demand is `atan(gain · lateral / (speed + 3))`, so a fast car does
    /// not saw at the wheel over a small offset.
    pub lateral_gain: f32,
    /// Hard speed cap, metres per second.
    pub max_speed_mps: f32,
    /// Target speed used when the spline has no extras or a zero sample.
    pub fallback_speed_mps: f32,
    /// How far ahead traffic is searched, multiples of the current lookahead.
    pub traffic_lookahead_factor: f32,
    /// Radius around a traffic car that blocks the racing line, metres.
    pub traffic_radius_m: f32,
    /// Lateral shift used to pass a blocking car, metres. Clamped by the
    /// authored track width at the blocking point.
    pub traffic_max_shift_m: f32,
    /// Maximum number of positions sampled along the lookahead corridor.
    /// The real count adapts so the spacing stays near three metres.
    pub traffic_max_samples: usize,
    /// Longitudinal gap kept behind a car that cannot be passed, metres.
    pub traffic_follow_gap_m: f32,
    /// 难度档位，AC 的 AI level：`0`（新手）～[`MAX_AI_SKILL`]（110，Pro）。
    ///
    /// 它不改动上面任何一个旋钮，而是单独决定司机「会多少」：横向抓地
    /// 使用率、刹车时机、预瞄距离、方向可用量、贴线精度和避让幅度。
    /// 默认 [`DEFAULT_AI_SKILL`]（100）就是原本调好的职业水平，0 与 110
    /// 之间是连续的能力梯度。
    pub skill: f32,
    /// 外部配速倍率：乘在难度档位自带的 `SkillProfile::pace` 上，默认 `1.0`。
    ///
    /// `1.0` 不改动任何东西；探针/调试可以用它把同一档位再加速（例如
    /// `1.2` 让 110 档的有效配速从 1.65 提到 1.98），而不必改代码常数。
    pub pace: f32,
    /// 路面抓地倍率（相对干沥青），默认 `1.0`。
    ///
    /// 由调用方按天气/路况设置（`Weather::road_grip_factor()`）。它同时缩
    /// 小规划的横向包络、刹车减速度和 AI 线的授权速度——湿地里如果继续
    /// 按干地规划，AI 会带着干胎的速度冲进第一个弯。
    pub surface_grip: f32,
    /// 偏航阻尼增益：每 1 rad/s 的「期望横摆角速度 − 实际横摆角速度」补多少
    /// 份额的锁角，默认 `0.0`。期望角速度 `v·κ`，推头补锁、甩尾减锁（Simplix
    /// `SteerAngle` 的偏航项）。
    ///
    /// Daytona + 992 GT3 R 实测任何非零值都变差且跳变（0.05 → 127.92 s；
    /// 0.10 → 136.23 s / 偏线 31 m；0.30 → 127.68 s；0.60 → 135.57 s 且只跑完
    /// 一圈）：它与航向/横向反馈共用权限预算，期望值取 `曲率×车速` 而非实际
    /// 横摆响应，极限附近互相激励。保留接口供「按位置自标定的包络」再试。
    pub yaw_gain: f32,
    /// 方向盘指令的速率上限，锁角份额/秒，默认 `2.5`；`0` 表示不限。
    ///
    /// 高速下一帧甩到底的方向盘既不真实，也会让前轮瞬间越过峰值侧偏角。
    /// 上限随车速收紧（见 [`steer_rate_limit`]）。
    pub steer_rate: f32,
}

impl Default for AiDriverTuning {
    fn default() -> Self {
        Self {
            lookahead_s: 0.9,
            min_lookahead_m: 6.0,
            max_lookahead_m: 40.0,
            throttle_gain: 0.6,
            brake_gain: 0.9,
            understeer_gain: 0.0015,
            heading_gain: 0.8,
            lateral_gain: 1.6,
            max_speed_mps: 90.0,
            fallback_speed_mps: 30.0,
            traffic_lookahead_factor: 4.0,
            traffic_radius_m: 2.4,
            traffic_max_shift_m: 3.0,
            traffic_max_samples: 24,
            traffic_follow_gap_m: 6.0,
            skill: DEFAULT_AI_SKILL,
            pace: 1.0,
            surface_grip: 1.0,
            yaw_gain: 0.0,
            steer_rate: 2.5,
        }
    }
}

/// Half the width of a car, metres. Used to decide whether a pass fits on one
/// side of the racing line.
const TRAFFIC_CAR_HALF_WIDTH_M: f32 = 0.95;

/// Half the length of a car, metres.
const TRAFFIC_CAR_HALF_LENGTH_M: f32 = 2.3;

/// 横向安全余量，米：两车中心线之间除了车宽还要留的缝。
const TRAFFIC_SIDE_MARGIN_M: f32 = 0.35;

/// 纵向安全余量，米：前后车之间除了车长还要留的缝。
const TRAFFIC_LENGTH_MARGIN_M: f32 = 1.0;

/// 两车中心线的最小横向间距，米。低于它就算「并排挤在一起」。
const TRAFFIC_MIN_LAT_M: f32 = 2.0 * TRAFFIC_CAR_HALF_WIDTH_M + TRAFFIC_SIDE_MARGIN_M;

/// 两车中心的最小纵向间距，米。`|Δs|` 小于它就算「并排」。
const TRAFFIC_MIN_LONG_M: f32 = 2.0 * TRAFFIC_CAR_HALF_LENGTH_M + TRAFFIC_LENGTH_MARGIN_M;

/// 超车时目标横向位置比「刚好错开」再多留的余量，米。
const TRAFFIC_PASS_EXTRA_M: f32 = 0.2;

/// 车身边缘到赛道边缘的余量，米（与 `racing_line` 的边距同量级）。
const TRAFFIC_EDGE_MARGIN_M: f32 = 0.35;

/// 他车搜索距离的下限/上限，米。下限要能看见「静止障碍在前方几十米」——
/// 视野只跟车速走的话，起步阶段看不见停着的车，等看见时已经来不及绕。
const TRAFFIC_HORIZON_MIN_M: f32 = 60.0;
const TRAFFIC_HORIZON_MAX_M: f32 = 120.0;

/// 他车必须离「自车里程 + 纵向距离」处的线采样点这么近才算在同一条路上，米。
/// 发夹弯对面的车直线距离很近，但离那个采样点很远。
const TRAFFIC_PATH_TOLERANCE_M: f32 = 15.0;

/// 至少要比前车快这么多才值得超车，m/s。
const TRAFFIC_MIN_CLOSING_MPS: f32 = 0.5;

/// 选边锁存时间，秒：目标车短暂离开视野时仍保持原侧，避免左右摇摆。
const TRAFFIC_AVOID_LATCH_S: f32 = 1.5;

/// 跟车时允许的减速度占规划减速度的比例，以及它的上下限，m/s²。
const TRAFFIC_FOLLOW_DECEL_SHARE: f32 = 0.6;
const TRAFFIC_FOLLOW_DECEL_MIN_MPS2: f32 = 3.0;
const TRAFFIC_FOLLOW_DECEL_MAX_MPS2: f32 = 10.0;

/// 脱困：判定「踩着油门却不动」的门槛。
const RECOVERY_STUCK_SPEED_MPS: f32 = 0.5;
const RECOVERY_STUCK_THROTTLE: f32 = 0.3;
const RECOVERY_STUCK_S: f32 = 2.0;
/// 脱困：车头与赛道方向夹角超过它就算「开反了」。
const RECOVERY_WRONG_WAY_RAD: f32 = 2.1;
/// 脱困：一次倒车持续多久、冷却多久，秒。
const RECOVERY_REVERSE_S: f32 = 2.0;
const RECOVERY_COOLDOWN_S: f32 = 4.0;
/// 脱困：倒车的油门与方向量。
const RECOVERY_THROTTLE: f32 = 0.7;
const RECOVERY_STEER: f32 = 0.8;
/// 脱困：速度超过它就算「动起来过」，起步前的静止不算卡死。
const RECOVERY_MOVED_MPS: f32 = 3.0;
/// 脱困：一直没动过也要允许脱困的等待时间，秒。
const RECOVERY_NEVER_MOVED_S: f32 = 60.0;
/// 脱困：司机刚创建的这段时间不判「开反了」，秒（发车格朝向的误差不该
/// 在第一帧就触发急刹）。
const RECOVERY_GRACE_S: f32 = 1.0;

/// [`AiDriver::update`] 默认假定的时间步长，秒。
const DEFAULT_UPDATE_DT_S: f32 = 1.0 / 60.0;

/// Spacing of the speed-planning samples along the braking corridor, metres.
/// 4 m keeps a 250 m horizon at 62 samples per call — trivial against the
/// spline's binary search, yet fine enough to catch a hairpin entry.
const PLAN_SPACING_M: f32 = 4.0;

/// Hard cap of the speed-planning horizon, metres. `v²/2a` at 90 m/s with
/// 7 m/s² planning deceleration is 578 m; 600 m covers a full braking zone
/// (150 four-metre samples per call, still trivial). The cap only guards
/// degenerate specs so a tiny deceleration cannot ask for kilometres.
const PLAN_MAX_HORIZON_M: f32 = 600.0;

/// Floor of the speed-planning deceleration, m/s². Below this a car brakes so
/// badly that planning cannot help; keep braking like a road car at least.
const PLAN_DECEL_MIN_MPS2: f32 = 5.0;

/// Ceiling of the speed-planning deceleration, m/s². Cap independent of how
/// strong a mod's brakes are: the planning must stay conservative.
///
/// The allowed speed at distance `d` is `√(v_target² + 2·a_plan·d)`, so a
/// larger `a_plan` *raises* the allowed speed at a fixed distance — i.e. it
/// makes the AI brake later. Measured on the F1: 1.15 g at 25 m/s, 2.0 g at
/// 50 m/s and 4.0 g at 75 m/s. The cap only binds for a car with enormous
/// brakes and no drag; aero-assisted braking is modelled below.
const PLAN_DECEL_MAX_MPS2: f32 = 30.0;

/// Share of `μ·g` the planner spends on braking with no downforce.
///
/// 992 GT3 R 实测（`car_capability`，90 °C 暖车、ABS）直线制动 25–45 m/s 为
/// 12.3–13.4 m/s²（1.25–1.37 g）；本模型 `share × 0.85 × 1.05` 在 0.74 时
/// 给出 ≈0.66 μ·g，仍低于实测 15%。0.68 时整圈 120.77 s，0.74 后 117.56 s
/// 且 5 圈干净（0.76 时偏线 1.9 m，0.72 时 119.93 s）。
const PLAN_BRAKE_GRIP_SHARE: f32 = 0.74;

/// Share of the aerodynamic downforce that becomes braking force. Measured
/// envelope: the F1 decelerates at ~2.0 g at 50 m/s and ~4.0 g at 75 m/s,
/// where `downforce/m` is 17 and 38 m/s². 0.40 lands on the measured curve
/// without assuming the full aero load arrives at the contact patch.
const PLAN_BRAKE_DOWNFORCE_SHARE: f32 = 0.40;

/// Final safety factor on the brake model. Keeps planning a few percent below
/// the measured envelope so the AI brakes before the limit rather than at it.
const PLAN_DECEL_SAFETY: f32 = 0.85;

/// 高下压力车的横向抓地策略：`(μ 使用份额, 基础上限 g)`。
///
/// 这一档是给 F1 这类车的：Jolt 的轮胎/载荷曲线在它们身上只交付约 1.05 g
/// （μ 是 1.73），按 μ 规划会冲出去。实测 0.85 g 的基础项在 Daytona 内场
/// 把车弹飞，所以 0.38 / 0.55 g 是历史验证值，保持不动。
const PLAN_LATERAL_HIGH_DF_SHARE: f32 = 0.38;
const PLAN_LATERAL_HIGH_DF_MAX_G: f32 = 0.55;

/// 普通车（GT3、房车、公路车）的横向抓地策略：`(μ 使用份额, 基础上限 g)`。
///
/// 0.38 / 0.55 g 用在 μ=1.67 的 GT3 上只兑现车辆能力的 42%（Daytona 167 s）；
/// GT3 没有 F1 那种「Jolt 交不出 μ」的问题，按轮胎数据走。
/// 0.855（≈1.43 g）来自定圆探针 `assets/tests/ai_skidpad.rs`：实测稳态
/// 1.35–1.43 g，取该份额后 AI 在 60/100/200 m 圆上稳态 1.32–1.39 g、横向误差
/// 0.01–0.10 m；0.75（1.25 g）只兑现 1.17 g，白扔 10% 抓地。
/// 上限 1.45 g 略高于份额算出的 1.43 g，只为避免封顶先咬住。
const PLAN_LATERAL_SHARE: f32 = 0.855;
const PLAN_LATERAL_BASE_MAX_G: f32 = 1.45;

/// 分流阈值：50 m/s 时下压力/重量超过 0.6 g 的车按高下压力档规划。
///
/// F1（Cl·A≈6.6、606 kg）约 1.4 g；GT3（Cl·A=4.0、1380 kg）约 0.45 g，
/// 公路车接近 0。阈值取得比 GT3 高一点、比 F1 低很多：不确定的车宁可留在
/// 保守档（慢一点），也不要用它没验证过的包络。阈值只决定「要不要保留
/// 历史保守值」，不参与抓地计算。
const PLAN_LATERAL_HIGH_DF_SPLIT_G: f32 = 0.6;

/// Floor of the tyre-only lateral limit, as a share of `g`. A surface that
/// barely holds the car (wet grass, ice) must still have a plan.
const PLAN_LATERAL_BASE_MIN_G: f32 = 0.35;

/// 50 m/s 时的下压力/重量，g。用来分辨「Jolt 交不出 μ」的高下压力车。
fn downforce_g_at_50_mps(spec: &VehicleSpec) -> f32 {
    downforce_n(spec, 50.0) / (spec.mass_kg.max(1.0) * 9.81)
}

/// 规划用的 `(μ 使用份额, 基础上限 g)`。
fn lateral_grip_policy(spec: &VehicleSpec) -> (f32, f32) {
    if downforce_g_at_50_mps(spec) > PLAN_LATERAL_HIGH_DF_SPLIT_G {
        (PLAN_LATERAL_HIGH_DF_SHARE, PLAN_LATERAL_HIGH_DF_MAX_G)
    } else {
        (PLAN_LATERAL_SHARE, PLAN_LATERAL_BASE_MAX_G)
    }
}

/// 无下压力时的横向极限，m/s²。
fn lateral_base_limit_mps2(spec: &VehicleSpec) -> f32 {
    let (share, ceiling_g) = lateral_grip_policy(spec);
    (spec.tyres.peak_friction * 9.81 * share)
        .clamp(9.81 * PLAN_LATERAL_BASE_MIN_G, 9.81 * ceiling_g)
}

/// Fraction of the computed corner speed the planner actually targets.
///
/// The model is calibrated to the tyre's limit, so driving at exactly that
/// speed leaves nothing for the steering feedback to correct with: the car
/// arrives hot, scrubs a wall and loses time. 5 % off the theoretical corner
/// speed is the usual "planning margin" a racing driver carries too.
const PLAN_SPEED_MARGIN: f32 = 0.95;

/// Share of the aerodynamic downforce that becomes usable lateral grip.
///
/// Measured on the F1 on flat ground after the load fix: a full-throttle
/// steady circle at 88 m/s sustains ~6.0 g, while `downforce/m` alone is
/// 52 m/s². Solving `6.0·g − base` for the share gives ≈ 0.92. Planning at
/// 0.48 (~half) made the AI leave the banked oval at 70 m/s; 0.36 keeps the
/// high-speed envelope at ~2 g, which the car holds on the racing line.
const PLAN_LATERAL_DOWNFORCE_SHARE: f32 = 0.36;

/// Air density used for the downforce estimate, kg/m³.
const AIR_DENSITY_KG_M3: f32 = 1.225;

/// Aerodynamic downforce at a given speed, newtons.
fn downforce_n(spec: &VehicleSpec, speed_mps: f32) -> f32 {
    0.5 * AIR_DENSITY_KG_M3 * spec.aero.downforce_coeff.max(0.0) * speed_mps.max(0.0).powi(2)
}

/// 轮胎侧偏补偿随气动下压力衰减的比例。
///
/// 低速时轮胎要靠 4–5° 的侧偏角才能攒出 0.8 g，Ackermann 角远远不够；
/// 高速时下压力把轮胎压得更紧，同样横向力只需要很小的侧偏角。实测
/// 50 m/s 的 Daytona 椭圆弯里，固定 0.0085·v²κ 会多打约 4° 方向，车
/// 一路切向弯内、从 bank 上滑下去（y 比 AI 线低 2.5 m），最后撞内侧墙。
/// 用 `mg/(mg+下压力)` 缩放侧偏项：22 m/s 时约 0.74，50 m/s 时约 0.37。
fn understeer_load_scale(spec: &VehicleSpec, speed_mps: f32) -> f32 {
    let weight = spec.mass_kg.max(1.0) * 9.81;
    weight / (weight + downforce_n(spec, speed_mps))
}

/// AC 的 AI 难度默认档：100 是 AC 自己的「标准职业」水平。
pub const DEFAULT_AI_SKILL: f32 = 100.0;
/// AC AI 难度的上界：110 是 AC 社区里著名的「超人类抓地」档。
pub const MAX_AI_SKILL: f32 = 110.0;

/// 一个难度档位对应的驾驶能力剖面。
///
/// AC 的 `0…110` 不是把速度整体缩放，而是分别按下表的维度缩放司机的
/// 能力：低难度司机看得近、打得少、刹得软、压不住线。这样同一台车在
/// 同一个难度梯度上会表现为真实的水平差距，而不只是「快一点/慢一点」。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct SkillProfile {
    /// 横向抓地使用倍率，乘在 [`lateral_limit_mps2`] 上。
    pub grip: f32,
    /// 规划减速度倍率，乘在 [`planning_decel_mps2`] 上。
    pub brake: f32,
    /// 曲率预瞄时间倍率。
    pub preview: f32,
    /// 方向盘可用上限，`0..=1` 相对锁角：新手不敢把方向打完。
    pub steer: f32,
    /// 反馈权限倍率：前馈不准时，低难度没有能力修正。
    pub reaction: f32,
    /// 稳态侧偏补偿倍率：低难度不知道该补多少锁。
    pub understeer: f32,
    /// 行驶线晃动幅度，米（0 = 完全贴线）。
    pub wander_m: f32,
    /// 避让横移倍率。
    pub traffic: f32,
    /// 出界后的恢复倍率：大于 1 表示更晚、更保守地爬回线。
    pub recovery: f32,
    /// 油门倍率：低难度出弯不敢全油。
    pub throttle: f32,
    /// 前馈刹车倍率：低难度只会等速度掉下来才踩刹车。
    pub feedforward: f32,
    /// 整体配速倍率：同时放大 AI 线标注的授权速度与规划横向包络。
    ///
    /// 只在**低难度**用来压慢（0.85…1.0）。100 档及以上固定 1.0：包络已经
    /// 由按位置的自标定学到车能受多少，再乘一个 >1 的配速只会被自标定
    /// 抵消掉，还额外引入振荡。
    pub pace: f32,
    /// 弯速规划余量倍率，乘在 [`PLAN_SPEED_MARGIN`] 上。默认 100 档 1.0、
    /// 110 档 1.01（把 5% 的规划余量收到 ≈4%）。
    ///
    /// 走廊重写（含摩擦圆反向传播 + 满踏板包络前馈 + 坡顶载荷折减）后实测
    /// 110 档 Daytona 4 圈、纽北 1 圈均干净；100 档留 5% 余量用来修正线路误差。
    /// 余量再收到 2% 时定圆 p95 0.50 m（贴线）、收到 0 时 1.79 m（不通过），
    /// 1.01 是实测能守住精度又最快的位置。
    pub margin: f32,
}

/// 归一化难度：`0..=100` 平滑映射到 `0..=1`，`100..=110` 单独给一段
/// 「超人类」加成——AC 里 105 以上 AI 抓地会超出车辆物理极限。
fn skill_ratio(skill: f32) -> (f32, f32) {
    let skill = if skill.is_finite() {
        skill.clamp(0.0, MAX_AI_SKILL)
    } else {
        DEFAULT_AI_SKILL
    };
    let normal = (skill / 100.0).clamp(0.0, 1.0);
    let smooth = normal * normal * (3.0 - 2.0 * normal);
    let pro = ((skill - 100.0).max(0.0) / (MAX_AI_SKILL - 100.0)).clamp(0.0, 1.0);
    (smooth, pro)
}

/// 由难度档位推导 [`SkillProfile`]。
pub(crate) fn skill_profile(skill: f32) -> SkillProfile {
    let (smooth, pro) = skill_ratio(skill);
    // 100 → 1.0。100→110 的「超人类」：
    // - 抓地/刹车只加 3–5%（包络已按车辆物理标定，再放大就会冲出弯）；
    // - 控制精度（预瞄/反应/前馈/侧偏补偿）加 5–15%；
    // - 规划余量从 5% 收到 ≈0（`margin` 1.05）。
    // 实测：110 档 4 圈干净（最大偏线 1.3 m），比 100 档快约 3%。
    let between = |low: f32, high: f32, extra: f32| low + (high - low) * smooth + extra * pro;
    SkillProfile {
        grip: between(0.52, 1.0, 0.03),
        brake: between(0.45, 1.0, 0.05),
        preview: between(0.65, 1.0, 0.15),
        steer: between(0.55, 1.0, 0.05),
        reaction: between(0.55, 1.0, 0.15),
        understeer: between(0.60, 1.0, 0.05),
        wander_m: (1.0 - smooth) * (1.0 - smooth) * 2.0,
        traffic: between(0.60, 1.0, 0.0),
        recovery: between(1.5, 1.0, -0.15),
        throttle: between(0.65, 1.0, 0.08),
        feedforward: between(0.40, 1.0, 0.08),
        // 低难度压慢；100/110 都是 1.0，不再额外压 5%。
        //
        // 0.95 是 aero 解析修好后临时加的：那时 `ClA` 从虚高的 4.0 降到
        // 3.30，AI 的包络偏乐观，压 5% 才不冲出椭圆弯。后来查明真正的
        // 原因是**底盘碰撞盒刮路面被弹飞**（底面离地只有 6 cm，见
        // `HULL_MIN_GROUND_CLEARANCE_M`），抬高之后 1.0 也能干净跑完。
        pace: between(0.81, 1.0, 0.0),
        // 100 与 110 的规划余量：110 把 5% 收到 ≈4%。
        margin: between(1.0, 1.0, 0.01),
    }
}

/// 低难度司机的行驶线晃动，米：把理想线偏移一个只随里程变化的正弦量。
///
/// 用累计里程而不是时间做相位，所以 [`AiDriver`] 不需要积分状态也能复现
/// 同一条「生手路线」——一个在弯心来回摆动的司机，比一个贴线但开得慢的
/// 司机更像低难度 AI。高难度下幅度归零，什么都不改变。
pub(crate) fn line_wander_m(profile: &SkillProfile, along_m: f32) -> (f32, f32) {
    if profile.wander_m <= 1.0e-3 {
        return (0.0, 0.0);
    }
    let slow = (along_m / 37.0) * std::f32::consts::TAU + 1.3;
    let fast = (along_m / 101.0) * std::f32::consts::TAU + 4.2;
    let lateral = slow.sin() + 0.5 * fast.sin();
    let speed = slow.cos();
    (profile.wander_m * lateral, profile.wander_m * speed)
}

/// 曲率预瞄时间，秒。前馈要提前于车，而不是等车身已经偏出去。
const PREVIEW_S: f32 = 0.45;
/// 预瞄距离下限，米。
const PREVIEW_MIN_M: f32 = 7.0;
/// 预瞄距离上限，米。
const PREVIEW_MAX_M: f32 = 28.0;
/// 三点圆估算曲率时的采样间隔，米。
const PREVIEW_SPAN_M: f32 = 5.0;

// ---- 极限附近的油门/刹车/转向管理（参考 Simplix 的 FilterTrack /
// ---- FilterTCL / FilterDrifting / FilterSteerSpeed） ----

/// 跑宽容差，米。横向误差在这个范围内不算「跑宽」。
///
/// 必须是「车已经明显不在线上」的量级：实测贴线跑整圈的横向误差峰值就有
/// 1.3 m，容差取 0.6 m 会让每一个弯都被判成跑宽、在弯中刹车，反而把车
/// 甩出去。取 1.5 m 意味着只在真的失控边缘才介入。
const WIDE_TOLERANCE_M: f32 = 1.5;

/// 横向误差超出容差达到它就按最大折减处理，米。
const WIDE_FULL_LIFT_M: f32 = 3.0;

/// 横向误差的 outward 速率达到它时完全收油，m/s。
const WIDE_RATE_FULL_MPS: f32 = 1.2;

/// 车轮滑移率的「开始收油」与「完全收油」阈值，无量纲。
///
/// 超过峰值滑移率之后轮胎纵向力不再增长，继续给油只是在转空轮。滑移率
/// 是从轮速与地面速度算出来的实测值，与车型/赛道无关。阈值取得偏松：这个
/// 预算只在「明显已经在空转」时介入，正常出弯的滑移不该被它削掉。
const SLIP_SOFT: f32 = 0.20;
const SLIP_HARD: f32 = 0.55;

/// 滑移感知介入的最低车速，m/s（低于它线性淡入到 0）。
///
/// 起步阶段驱动轮的滑移主要来自离合器打滑而不是轮胎空转，这时该管的是
/// 离合器（车模线的事），司机收油只会把起步拖慢。
const SLIP_MIN_SPEED_MPS: f32 = 6.0;
const SLIP_FULL_SPEED_MPS: f32 = 14.0;

/// 转向速率上限的低速/高速值，锁角份额/秒。
///
/// 低速允许 3.0（左右打满一次约 0.7 s），高速收到 1.5：200 km/h 下
/// 一帧甩半把方向只会让前轮瞬间越过峰值侧偏角。
const STEER_RATE_LOW: f32 = 3.0;
const STEER_RATE_HIGH: f32 = 1.5;
/// 速率从低速值过渡到高速值的车速区间，m/s。
const STEER_RATE_SPEED_LO_MPS: f32 = 20.0;
const STEER_RATE_SPEED_HI_MPS: f32 = 70.0;

/// 跑宽时目标速度的下限，m/s。
///
/// 跑宽的处置是「别再加速、慢慢把速度降下来」，不是「停在这里」——留一条
/// 下限保证车永远能自己爬回线上。
const WIDE_MIN_TARGET_MPS: f32 = 6.0;

/// 跑宽严重度为 1 时目标速度相对当前车速的折减比例。
const WIDE_SPEED_CUT: f32 = 0.4;

// ---- 包络自标定（参考 Simplix `LearnBraking`：按位置记录实际 vs 规划，
// ---- 超阈值下调、连续偏慢再回调。全程是标量修正，没有神经网络） ----

/// 自标定的位置分辨率，米。10 m 一段：Daytona 5.7 km 是 573 段，
/// Nürburgring 20.8 km 是 2080 段（8 KB），都可以忽略不计。
const ENVELOPE_BUCKET_M: f32 = 10.0;

/// 学出来的横向包络系数上下限。
///
/// 下限 0.55：再低就意味着「这段连一半抓地都没有」，通常是车已经撞坏或
/// 数据异常，继续往下学没有意义。
const ENVELOPE_MIN: f32 = 0.55;
const ENVELOPE_MAX: f32 = 1.0;

/// 自标定的初始值：先保守，再往上长。
///
/// 手调 `PLAN_LATERAL_SHARE = 0.75`（≈1.25 g）贴着实测极限 1.34 g@低速，
/// 余量仅 7%，几厘米走线误差就决定过弯还是撞墙：同样代码 2 圈干净、第 3 圈
/// 在椭圆弯撞墙，换常数就换结果。
///
/// 起始值取 0.75（≈0.94 g，车实际能力的 70%），每段先用有余量的包络跑，
/// 干净再慢慢长回 1.0，让「哪里能用满、哪里必须收」由学习决定。实测
/// 0.80 / 0.85 起步第三圈仍撞墙，0.75 起步三圈干净。
const ENVELOPE_START: f32 = 0.75;

/// 跑宽时下调包络的速率（每秒、严重度为 1 时）。
const ENVELOPE_DOWN_RATE: f32 = 0.6;

/// 干净通过时回调包络的速率（每秒）。
///
/// 比下调慢一个数量级：学慢一点只会损失一点圈速，学快了会在「这弯能过」
/// 与「这弯过不去」之间来回摆。
const ENVELOPE_UP_RATE: f32 = 0.30;

/// 下调时要连带处理的前方距离，米。
///
/// 跑宽总是「已经进弯之后」才被看见，而真正过不去的是前方几十米的弯心。
const ENVELOPE_LEARN_AHEAD_M: f32 = 60.0;

/// 判定「干净通过」的横向误差，米。
const ENVELOPE_CLEAN_M: f32 = 0.35;

/// 刹车自标定的上下限与速率（每秒）：一直「踩满刹车还超速」就往下学。
const BRAKE_FACTOR_MIN: f32 = 0.6;
const BRAKE_FACTOR_DOWN_RATE: f32 = 0.25;
const BRAKE_FACTOR_UP_RATE: f32 = 0.02;
/// 判定「刹不住」的超速比例与刹车量。
const BRAKE_LEARN_OVERSPEED: f32 = 1.10;
const BRAKE_LEARN_PEDAL: f32 = 0.5;

/// 避让横移的「记忆」衰减速率，m/s。
///
/// 超车结束后司机要几秒才回到线上；这段时间里车相对 AI 线的偏离是超车
/// 造成的，不是跑宽，不该收油。3 m 的横移按 1.5 m/s 衰减就是 2 s 的宽限。
const WIDE_AVOID_DECAY_MPS: f32 = 1.5;

/// 反馈权限的基础上限与「跑宽时追加」的上限，相对锁角。
const FEEDBACK_CAP_BASE: f32 = 0.35;
const FEEDBACK_CAP_WIDE: f32 = 0.30;

/// 反馈权限开始放宽的横向误差尺度，米：误差到它就放到最大权限。
///
/// 与跑宽容差分开：这两个尺度各自有自己的物理含义（跑宽判定是「车已经
/// 明显不在线上」，权限放宽是「需要更多修正量」），共用一个常数会互相
/// 牵制。
const FEEDBACK_OFF_LINE_M: f32 = 2.0;

/// 实测车轮滑移给出的牵引力预算，`0..=1`。
///
/// 驱动轮转得比地面快（正滑移率）超过 [`SLIP_SOFT`] 就按比例收油，到
/// [`SLIP_HARD`] 完全收油。AI 自己不开发动机 TC（`DriveInput::tc` 是驾驶员
/// 输入），所以牵引力必须由司机自己管——这是 Simplix `FilterTCL` 的做法。
fn traction_budget(snapshot: &VehicleSnapshot) -> f32 {
    let mut worst = 0.0f32;
    for wheel in &snapshot.wheels {
        if wheel.contact {
            worst = worst.max(wheel.slip_ratio);
        }
    }
    let cut = (1.0 - (worst - SLIP_SOFT) / (SLIP_HARD - SLIP_SOFT)).clamp(0.0, 1.0);
    let speed = snapshot.forward_speed_mps.abs();
    let fade =
        ((speed - SLIP_MIN_SPEED_MPS) / (SLIP_FULL_SPEED_MPS - SLIP_MIN_SPEED_MPS)).clamp(0.0, 1.0);
    1.0 - (1.0 - cut) * fade
}

/// 跑宽严重度，`0..=1`（0 = 没跑宽）。
///
/// 两条触发：横向误差超过容差，以及车正在**继续往外**跑。正在往回修正的
/// 车不该被按住——否则每一个弯的入弯都会被自己的修正动作砍掉油门。
///
/// `tolerance_m` 由调用方给：避让时司机自己要求让出几米，那段距离不算
/// 跑宽。`outward_rate_mps` 是**相对虚拟线**的误差变化率乘误差符号——用
/// 车相对路面的横向速度会把避让的横移本身误判成跑宽。
fn wide_severity(lateral_error_m: f32, outward_rate_mps: f32, tolerance_m: f32) -> f32 {
    let excess = (lateral_error_m.abs() - tolerance_m).max(0.0);
    // 还在容差之内就不算跑宽——避让时虚拟线自己会移开，误差变化不是跑宽。
    if excess <= 0.0 {
        return 0.0;
    }
    // 超出量按 outward 速率放大：同样偏出 0.5 m，正在继续外抛比已经停住的
    // 危险得多。乘而不是加，容差边界上才连续（不会一越界就压到最慢）。
    let growth = 1.0 + (outward_rate_mps.max(0.0) / WIDE_RATE_FULL_MPS).clamp(0.0, 2.0);
    (excess / WIDE_FULL_LIFT_M * growth).clamp(0.0, 1.0)
}

/// 方向盘速率上限，锁角份额/秒：低速 [`STEER_RATE_LOW`]，高速 [`STEER_RATE_HIGH`]。
fn steer_rate_limit(speed_mps: f32) -> f32 {
    let span = STEER_RATE_SPEED_HI_MPS - STEER_RATE_SPEED_LO_MPS;
    let t = ((speed_mps - STEER_RATE_SPEED_LO_MPS) / span).clamp(0.0, 1.0);
    STEER_RATE_LOW + (STEER_RATE_HIGH - STEER_RATE_LOW) * t
}

/// 路面横向单位向量：水平切线 × 路面法向。平坦路面就是 `+X`（右）。
///
/// 倾斜赛道上它是路面平面里的横向方向，所以「比线低 2 m」能换算成真实的
/// 横向偏移，也能算出倾斜替轮胎分担了多少横向加速度。
fn road_right(normal: Vec3, tangent: Vec3) -> Vec3 {
    if normal.length_squared() > 1.0e-6 {
        let right = tangent.cross(normal.normalize());
        if right.length_squared() > 1.0e-6 {
            return right.normalize();
        }
    }
    Vec3::X
}

/// 摩擦圆剩下的纵向抓地份额，`0..=1`。
///
/// `demand` 是横向抓地利用率（`v²κ / a_lat_limit`）。轮胎只有一个抓地
/// 预算：横向用掉 `demand`，纵向只剩 `√(1 − demand²)`（椭圆近似）。刹车和
/// 油门都由它定上限——这就是循迹刹车/加速时收油的物理，也是商业竞速 AI
/// 管理联合滑移的标准做法。
///
/// `share` 是保留比例、`floor` 是地板：真车也永远留一点纵向余量（用来调车
/// 尾、稳定车身），所以地板上 0.15 而不是 0。
fn friction_budget(demand: f32, share: f32, floor: f32) -> f32 {
    let demand = demand.clamp(0.0, 1.0);
    ((1.0 - demand * demand).max(0.0).sqrt() * share + floor).clamp(0.0, 1.0)
}

/// 路面倾斜替轮胎分担的横向加速度，m/s²。
///
/// 内侧低、外侧高（正确倾斜）时重力把车压向弯心；反之外高内低就是缺口，
/// 返回负值由调用方裁掉。平坦路面返回 0，所以这条规则对普通赛道完全无感。
fn bank_assist_mps2(right: Vec3, curvature: f32) -> f32 {
    9.81 * right.y * curvature.signum()
}

/// Speed-dependent lateral acceleration limit, m/s².
///
/// At low speed the tyres set the limit; with aero the same corner can be
/// taken faster, so the planner must not use one constant for a 60 km/h
/// hairpin and a 250 km/h bend. Every term comes from the car's own data
/// (`peak_friction`, `mass_kg`, `downforce_coeff`), so a road car and a
/// downforce single-seater get the same rule and different numbers.
fn lateral_limit_mps2(spec: &VehicleSpec, speed_mps: f32) -> f32 {
    let base = lateral_base_limit_mps2(spec);
    let speed = speed_mps.clamp(0.0, 120.0);
    let dynamic = 0.5 * AIR_DENSITY_KG_M3 * spec.aero.downforce_coeff.max(0.0) * speed * speed
        / spec.mass_kg.max(1.0);
    (base + dynamic * PLAN_LATERAL_DOWNFORCE_SHARE).clamp(base, 30.0)
}

/// Conservative braking deceleration at a given speed, m/s².
///
/// The planner takes the lower of two limits: brake torque (`brakes.ini`
/// MAX_TORQUE × front/rear share ÷ wheel radius), independent of speed, and
/// tyre grip, which grows with downforce (F1: 1.15 g in a hairpin, 4 g at
/// 270 km/h). Torque alone would brake far too early at speed or assume a
/// hairpin stop the tyres cannot deliver.
fn planning_decel_mps2(spec: &VehicleSpec, speed_mps: f32) -> f32 {
    let peak = spec.brakes.max_torque_nm.max(0.0);
    let share = spec.brakes.front_share.clamp(0.0, 1.0);
    let force = spec
        .wheels
        .iter()
        .enumerate()
        .map(|(index, wheel)| {
            let axle = if index < 2 { share } else { 1.0 - share };
            peak * axle / wheel.radius_m.max(0.05)
        })
        .sum::<f32>();
    let mass = spec.mass_kg.max(1.0);
    let torque_decel = force / mass;
    let speed = speed_mps.clamp(0.0, 120.0);
    let grip_decel = spec.tyres.peak_friction.max(0.0) * 9.81 * PLAN_BRAKE_GRIP_SHARE
        + downforce_n(spec, speed) / mass * PLAN_BRAKE_DOWNFORCE_SHARE;
    (torque_decel.min(grip_decel) * PLAN_DECEL_SAFETY)
        .clamp(PLAN_DECEL_MIN_MPS2, PLAN_DECEL_MAX_MPS2)
}

/// Maximum number of traffic entries a driver keeps.
const TRAFFIC_CAPACITY: usize = 32;

impl AiDriverTuning {
    /// Replace non-finite values and clamp every knob to a usable range.
    pub fn clamped(mut self) -> Self {
        self.lookahead_s = sane(self.lookahead_s, 0.9, 0.1, 3.0);
        self.min_lookahead_m = sane(self.min_lookahead_m, 6.0, 1.0, 100.0);
        self.max_lookahead_m = sane(self.max_lookahead_m, 40.0, self.min_lookahead_m, 200.0);
        self.throttle_gain = sane(self.throttle_gain, 0.6, 0.01, 2.0);
        self.brake_gain = sane(self.brake_gain, 0.9, 0.01, 3.0);
        self.understeer_gain = sane(self.understeer_gain, 0.0015, 0.0, 0.05);
        self.heading_gain = sane(self.heading_gain, 0.7, 0.0, 3.0);
        self.lateral_gain = sane(self.lateral_gain, 0.8, 0.0, 4.0);
        self.max_speed_mps = sane(self.max_speed_mps, 90.0, 1.0, 150.0);
        self.fallback_speed_mps = sane(self.fallback_speed_mps, 30.0, 0.0, self.max_speed_mps);
        self.traffic_lookahead_factor = sane(self.traffic_lookahead_factor, 1.5, 0.5, 4.0);
        self.traffic_radius_m = sane(self.traffic_radius_m, 2.4, 1.0, 8.0);
        self.traffic_max_shift_m = sane(self.traffic_max_shift_m, 3.0, 0.0, 5.0);
        self.traffic_max_samples = self.traffic_max_samples.clamp(2, 64);
        self.traffic_follow_gap_m = sane(self.traffic_follow_gap_m, 6.0, 1.0, 30.0);
        self.skill = sane(self.skill, DEFAULT_AI_SKILL, 0.0, MAX_AI_SKILL);
        self.pace = sane(self.pace, 1.0, 0.5, 3.0);
        self.surface_grip = sane(self.surface_grip, 1.0, 0.1, 1.5);
        self.yaw_gain = sane(self.yaw_gain, 0.0, 0.0, 3.0);
        self.steer_rate = sane(self.steer_rate, 2.5, 0.0, 10.0);
        self
    }
}

/// One other car as seen by an [`AiDriver`].
///
/// The driver never touches the [`World`](crate::World): the caller reports
/// the positions and speeds it already knows, so the same driver works for a
/// race, a replay and a test fixture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AiTraffic {
    /// Physics-frame reference position of the other car.
    pub position: Vec3,
    /// Forward speed of the other car, metres per second.
    pub speed_mps: f32,
    /// 物理帧下的世界速度，m/s。
    ///
    /// 零向量表示「不知道」（调用方只有标量车速时用 [`AiTraffic::new`]）：
    /// 这时按「他车沿赛道切向以 `speed_mps` 行驶」处理，横向速度取 0。
    /// 给了向量就能算出他车的横向速度，预测并排时的挤压才准。
    pub velocity_mps: Vec3,
}

impl AiTraffic {
    pub fn new(position: Vec3, speed_mps: f32) -> Self {
        Self {
            position,
            speed_mps: if speed_mps.is_finite() {
                speed_mps
            } else {
                0.0
            },
            velocity_mps: Vec3::ZERO,
        }
    }

    /// 带世界速度的构造函数：接近/横向挤压都按真实相对运动算。
    pub fn with_velocity(position: Vec3, velocity_mps: Vec3) -> Self {
        let velocity_mps = if velocity_mps.is_finite() {
            velocity_mps
        } else {
            Vec3::ZERO
        };
        Self {
            position,
            speed_mps: velocity_mps.length(),
            velocity_mps,
        }
    }
}

/// Follows an [`AiSpline`] with curvature feedforward and path feedback.
///
/// Steering combines preview-curvature feedforward (Ackermann plus tyre slip)
/// and Stanley-style heading/cross-track feedback; pure pursuit alone needed
/// metres of offset before commanding enough lock, running wide in long corners.
///
/// The driver is independent of [`World`](crate::World): feed the latest view to
/// [`AiDriver::update_view`] and pass the returned [`DriveInput`] to
/// [`World::set_input`](crate::World::set_input). This keeps it usable in tests,
/// replays and the Godot bridge without hidden state in the world.
#[derive(Clone, Debug)]
pub struct AiDriver {
    line: AiSpline,
    tuning: AiDriverTuning,
    last_projection: Option<AiProjection>,
    traffic: Vec<AiTraffic>,
    /// 避让横移的当前值，米，正 = 向右。带速率限制（见 [`Self::traffic_plan`]），
    /// 所以让线/回线是连续动作，不会在目标车出现的同一帧把方向打到底。
    avoid_offset_m: f32,
    /// 选定的超车侧：`+1` 右、`-1` 左、`0` 未定。带迟滞，避免两辆慢车之间左右摇摆。
    avoid_side: f32,
    /// 避让锁存剩余时间，秒。目标车暂时离开视野时仍保持选边一小段时间。
    avoid_latch_s: f32,
    /// 脱困倒车剩余时间，秒。大于 0 时输出倒车 + 反打方向。
    recovery_left_s: f32,
    /// 距离上次脱困结束的时间，秒。冷却期内不再判卡死，避免来回抽搐。
    recovery_cooldown_s: f32,
    /// 「踩着油门却不动」持续了多久，秒。
    stuck_s: f32,
    /// 上一帧输出的油门，用来判断「想走却走不动」。
    last_throttle: f32,
    /// 是否已经动起来过。起步前的静止不算卡死。
    has_moved: bool,
    /// 累计运行时间，秒。一直没动过也允许在足够久之后脱困。
    elapsed_s: f32,
    /// 本次 [`Self::update`] 假定的时间步长，秒。
    dt_s: f32,
    /// 上一帧相对虚拟线的横向误差，米。用来算「是否还在继续往外跑」。
    last_lateral_error_m: Option<f32>,
    /// 避让横移的「记忆」，米。避让期间等于 `|shift|`，之后按
    /// [`WIDE_AVOID_DECAY_MPS`] 衰减——跑宽检测靠它区分「超车造成的偏离」
    /// 和「真的跑宽了」。
    avoid_memory_m: f32,
    /// 按位置学出来的横向包络系数，每 [`ENVELOPE_BUCKET_M`] 一段，初始 1.0。
    ///
    /// 这是把「这里实际能用多少横向抓地」变成可学量的地方：换车、换天气、
    /// 换赛道都不需要改常数，也没有任何赛道相关的硬编码。
    envelope: Vec<f32>,
    /// 刹车能力的全局系数，`0.6..=1.0`。规划减速度乘它——刹不住的赛段
    /// 会把它学低，AI 于是提前刹车。
    brake_factor: f32,
    /// 上一帧输出的方向盘指令，`-1..=1`（相对锁角）。转向速率限制用。
    last_steering: Option<f32>,
}

/// 一辆他车在「自车 + 赛道」坐标系里的相对量。
///
/// 参考 Speed Dreams `TOpponent::Update/Classify` 的做法：不按「他车离某个
/// 采样点多近」判断，而是统一换算成纵向距离、横向距离和沿赛道的速度，
/// 于是并排、追尾、让线都能用同一套几何判断。
#[derive(Clone, Copy, Debug)]
struct Opponent {
    /// 沿赛道方向的距离，米，正 = 在自车前方。
    long_m: f32,
    /// 相对自车的横向距离，米，正 = 在自车右侧。
    lat_m: f32,
    /// 他车相对 AI 线的横向偏移，米，正 = 右。
    offset_m: f32,
    /// 他车沿赛道方向的速度，m/s。
    speed_long_mps: f32,
    /// 他车横向速度，m/s。预测「到达它身边时它在哪」要用。
    speed_lat_mps: f32,
}

/// 一次交通决策的结果。
#[derive(Clone, Copy, Debug, Default)]
struct TrafficPlan {
    /// 虚拟线的横向偏移，米，正 = 向右。已带速率限制。
    offset_m: f32,
    /// 目标速度上限，m/s；`None` = 不限。
    speed_cap: Option<f32>,
}

impl AiDriver {
    pub fn new(line: AiSpline) -> Self {
        Self::with_tuning(line, AiDriverTuning::default())
    }

    pub fn with_tuning(line: AiSpline, tuning: AiDriverTuning) -> Self {
        // 自标定按位置分段，长度取线的总里程。
        let envelope = {
            let length = line.lap_length_m().max(1.0);
            vec![ENVELOPE_START; ((length / ENVELOPE_BUCKET_M).ceil() as usize).max(1)]
        };
        Self {
            line,
            tuning: tuning.clamped(),
            last_projection: None,
            traffic: Vec::new(),
            avoid_offset_m: 0.0,
            avoid_side: 0.0,
            avoid_latch_s: 0.0,
            recovery_left_s: 0.0,
            recovery_cooldown_s: 0.0,
            stuck_s: 0.0,
            last_throttle: 0.0,
            has_moved: false,
            elapsed_s: 0.0,
            dt_s: DEFAULT_UPDATE_DT_S,
            last_lateral_error_m: None,
            avoid_memory_m: 0.0,
            envelope,
            brake_factor: 1.0,
            last_steering: None,
        }
    }

    /// 设置 [`Self::update`] 假定的时间步长，秒（默认 `1/60`）。
    ///
    /// 避让横移、脱困计时都按它积分。调用方若不是 60 Hz，应在每帧调用前设置。
    pub fn set_update_dt(&mut self, dt_s: f32) {
        self.dt_s = if dt_s.is_finite() {
            dt_s.clamp(1.0e-4, 0.25)
        } else {
            DEFAULT_UPDATE_DT_S
        };
    }

    /// 当前避让横移，米，正 = 向右。遥测/调试用。
    pub fn avoid_offset_m(&self) -> f32 {
        self.avoid_offset_m
    }

    /// 是否正在倒车脱困。
    pub fn is_recovering(&self) -> bool {
        self.recovery_left_s > 0.0
    }

    pub fn line(&self) -> &AiSpline {
        &self.line
    }

    /// Report traffic at construction time. Same cap as [`Self::set_traffic`].
    pub fn with_traffic(mut self, traffic: &[AiTraffic]) -> Self {
        self.set_traffic(traffic);
        self
    }

    /// Report the other cars the driver should react to.
    ///
    /// Only [`TRAFFIC_CAPACITY`] entries are kept so a race cannot make a
    /// driver's cost explode; the closest cars matter most, so sort the list
    /// by distance before calling.
    pub fn set_traffic(&mut self, traffic: &[AiTraffic]) {
        self.traffic.clear();
        self.traffic.extend(
            traffic
                .iter()
                .copied()
                .filter(|car| car.position.is_finite()),
        );
        self.traffic.truncate(TRAFFIC_CAPACITY);
    }

    /// Drop every other car: the driver only follows the line again.
    pub fn clear_traffic(&mut self) {
        self.traffic.clear();
    }

    /// The traffic currently reported to the driver.
    pub fn traffic(&self) -> &[AiTraffic] {
        &self.traffic
    }

    pub fn tuning(&self) -> AiDriverTuning {
        self.tuning
    }

    /// 当前难度档位，AC 的 AI level：`0..=110`。
    pub fn skill(&self) -> f32 {
        self.tuning.skill
    }

    /// 运行时改难度档位（AC 的 AI level），越界值按 [`MAX_AI_SKILL`] 钳制。
    ///
    /// 同一个 driver 上直接切档：`0` 是新手，`100` 是职业，`110` 是 AC 社区
    /// 里那个抓地超出物理极限的「不可战胜」档。
    pub fn set_skill(&mut self, skill: f32) {
        self.tuning.skill = if skill.is_finite() {
            skill.clamp(0.0, MAX_AI_SKILL)
        } else {
            DEFAULT_AI_SKILL
        };
    }

    /// 方便链式调用：构造时直接指定难度档位。
    pub fn with_skill(mut self, skill: f32) -> Self {
        self.set_skill(skill);
        self
    }

    /// 外部配速倍率（乘在难度档位自带的配速上），`0.5..=3.0`。
    pub fn set_pace(&mut self, pace: f32) {
        self.tuning.pace = if pace.is_finite() {
            pace.clamp(0.5, 3.0)
        } else {
            1.0
        };
    }

    /// 方便链式调用：构造时直接指定配速倍率。
    pub fn with_pace(mut self, pace: f32) -> Self {
        self.set_pace(pace);
        self
    }

    /// 设置路面抓地倍率（`1.0` 干地，湿地下调）。
    ///
    /// 每帧调用也不会重置任何学习/循迹状态，只改变规划包络。
    pub fn set_surface_grip(&mut self, grip: f32) {
        self.tuning.surface_grip = if grip.is_finite() {
            grip.clamp(0.1, 1.5)
        } else {
            1.0
        };
    }

    /// 当前路面抓地倍率。
    pub fn surface_grip(&self) -> f32 {
        self.tuning.surface_grip
    }

    /// Last projection computed by [`Self::update`], useful for telemetry.
    pub fn last_projection(&self) -> Option<AiProjection> {
        self.last_projection
    }

    /// Update from a borrowed [`VehicleView`].
    pub fn update_view(&mut self, view: VehicleView<'_>) -> DriveInput {
        self.update(view.snapshot, view.spec, view.tuning)
    }

    /// Compute the next driver input.
    // 热路径：每台 AI 车每帧规划一次，含转向预瞄与刹车走廊反向传播；
    // 1.101 的 #[optimize] 也会作用于函数内部定义的闭包。
    #[optimize(speed)]
    pub fn update(
        &mut self,
        snapshot: &VehicleSnapshot,
        spec: &VehicleSpec,
        tuning: VehicleTuning,
    ) -> DriveInput {
        if !snapshot.reference_position.is_finite() {
            self.reset_filters();
            return DriveInput::default();
        }
        // 用上一帧的段索引作为提示：AI 每帧只前进几米，窗口扫描比全量
        // 扫描快两个数量级（Nürburgring 有 13k 个点）。首次调用、重置或
        // 离开提示路段时 `project_near` 会自动退回全量扫描。
        let hint = self.last_projection.map(|projection| projection.index);
        let Some(projection) = self.line.project_near(
            snapshot.reference_position,
            hint,
            AiSpline::DEFAULT_PROJECT_WINDOW,
        ) else {
            self.reset_filters();
            return DriveInput::default();
        };
        self.last_projection = Some(projection);

        let forward = snapshot.forward();
        let forward = Vec3::new(forward.x, 0.0, forward.z);
        let forward = if forward.length_squared() > 1.0e-6 {
            forward.normalize()
        } else {
            Vec3::NEG_Z
        };
        let speed = snapshot
            .forward_speed_mps
            .max(0.0)
            .min(self.tuning.max_speed_mps);
        let lookahead = (speed * self.tuning.lookahead_s)
            .clamp(self.tuning.min_lookahead_m, self.tuning.max_lookahead_m);
        let Some(target) = self.line.sample_at_distance(projection.along_m + lookahead) else {
            self.reset_filters();
            return DriveInput::default();
        };

        let heading_error = forward
            .cross(projection.tangent)
            .y
            .atan2(forward.dot(projection.tangent));
        // 脱困优先：卡死或车头朝反方向时先倒车反打，其余控制律都不参与。
        let dt = self.dt_s;
        if let Some(input) = self.recovery_input(heading_error, speed, dt) {
            self.reset_filters();
            return input;
        }

        // Traffic may ask for a lateral offset and cap the target speed.
        let brake_learn = self.brake_factor;
        let follow_decel =
            (planning_decel_mps2(spec, speed) * brake_learn * TRAFFIC_FOLLOW_DECEL_SHARE)
                .clamp(TRAFFIC_FOLLOW_DECEL_MIN_MPS2, TRAFFIC_FOLLOW_DECEL_MAX_MPS2);
        let traffic = self.traffic_plan(&projection, speed, follow_decel, lookahead, dt);
        let shift = traffic.offset_m;

        // The car's authored lock, overridable through the tuning exactly as
        // the physics does it.
        let max_steer = steer_lock_deg(spec, &tuning).to_radians().max(0.01);

        // 曲率前馈 + 航向/横向误差反馈（Stanley 形式）。
        //
        // 纯追踪只给 `atan(2L·x/d²)`：默认 `2L/d²` 在大前瞻下只有 0.01 rad/m，
        // 车要偏线 20 m 才攒出弯中需要的 5° 额外锁角。实测 Horseshoe 一路
        // 外漂 10–14 m 才达到稳态。根因是轮胎在 0.6 g 以上需要明显大于
        // Ackermann 的锁角（实测 20.5 m/s、半径 61.6 m 时方向盘角 7.7°，
        // 而运动学只要 3.0°），小增益反馈补不齐这个稳态差。
        //
        // 因此把转向拆成两部分：
        //   1. 预瞄点曲率前馈：Ackermann + 轮胎侧偏补偿 `k·v²κ`；
        //   2. 反馈：航向误差 + 横向误差（低速时横向项更强，高速时减弱）。
        // 前馈负责弯中稳态，反馈只修残余误差，车就不会先漂出去再救。
        // 难度剖面：AC 的 0..110 在这里变成一组能力缩放，而不是速度缩放。
        let skill = skill_profile(self.tuning.skill);
        // 路面抓地：干地 1.0。横向包络、刹车距离和授权速度同时按它缩放。
        let surface_grip = self.tuning.surface_grip.clamp(0.1, 1.5);
        // 配速：难度档位自带 + 外部倍率。只放大授权速度与规划横向包络，
        // 不改转向/刹车控制律。
        let pace = (skill.pace * self.tuning.pace).clamp(0.5, 3.0);
        let preview = (speed * PREVIEW_S * skill.preview).clamp(PREVIEW_MIN_M, PREVIEW_MAX_M);
        let curvature = self.preview_curvature(projection.along_m + preview);
        // 侧偏补偿吃下压力衰减：`v²` 同时出现在“需要多少横向力”和“下压力
        // 给多少抓地”里，不除以总载荷的话高速弯会多打好几度方向。
        let load_scale = understeer_load_scale(spec, speed);
        let feedforward = (spec.wheelbase_m * curvature).atan()
            + self.tuning.understeer_gain
                * speed
                * speed
                * curvature
                * load_scale
                * skill.understeer;

        // 低难度司机不贴线：理想线按里程偏一个缓慢变化的正弦量，作为虚拟
        // 线的目标偏移。用里程做相位，所以无状态、可复现。
        let (wander, wander_speed) = line_wander_m(&skill, projection.along_m);
        // 倾斜路面（Daytona oval 的 31° bank）上，水平投影看不见车顺着 bank
        // 滑下去：实测车比线低 1.5 m、横向误差却只有 1 m。横向误差要沿路面
        // 横向（水平切线 × 路面法向）投影，控制器才看得见爬出 bank 的车。
        let surface_lateral = {
            let normal = self
                .line
                .extra(projection.index)
                .map(|extra| extra.normal)
                .filter(|normal| normal.length_squared() > 0.25)
                .map(glam::Vec3::normalize)
                .unwrap_or(Vec3::Y);
            let offset = snapshot.reference_position - projection.position;
            offset.dot(road_right(normal, projection.tangent))
        };
        // 交通避让不是「多打一点方向」：反馈会立刻把车拉回线上。把横移量
        // 当成虚拟线的目标偏移，横向误差相对它计算，车才会真正让出空间。
        let lateral_error = surface_lateral - shift * skill.traffic - wander;
        // 相对虚拟线的误差变化率，m/s；乘误差符号就是「还在继续往外跑」。
        let error_rate = match self.last_lateral_error_m {
            Some(previous) => {
                let rate = (lateral_error - previous) / dt;
                self.last_lateral_error_m = Some(lateral_error);
                if rate.is_finite() { rate } else { 0.0 }
            }
            None => {
                self.last_lateral_error_m = Some(lateral_error);
                0.0
            }
        };
        let outward_rate = error_rate * lateral_error.signum();
        // 避让时司机自己要求让出的距离不算跑宽；超车结束后回线的那几秒也
        // 不算（见 [`WIDE_AVOID_DECAY_MPS`]）。
        // 记忆 = 「最近见过的最大避让横移」，按时间衰减。交通规划器会临时
        // 把目标横移收成 0（并排/被挤回来时），但车还在线外——那段偏离是
        // 超车造成的，不该当成跑宽去收油。
        self.avoid_memory_m = (self.avoid_memory_m - WIDE_AVOID_DECAY_MPS * dt).max(shift.abs());
        let wide_tolerance_m =
            WIDE_TOLERANCE_M + self.avoid_memory_m.max((shift * skill.traffic).abs());
        // 跑宽严重度：速度规划、包络自标定和反馈权限都用它。
        let wide = wide_severity(lateral_error, outward_rate, wide_tolerance_m);
        // 自标定必须在本帧规划之前跑：刚跑宽过的地方，这一帧的弯速就要降下来。
        self.learn_envelope(projection.along_m, wide, lateral_error, dt);
        let mut feedback = self.tuning.heading_gain * heading_error * skill.reaction
            + (self.tuning.lateral_gain * lateral_error / (speed + 3.0)).atan() * skill.reaction;
        // 已经贴着抓地极限时不要再加锁：前轮越过峰值侧偏角只会更推头。
        // 实测 F1 在 15 m/s 满舵稳态半径 46 m，而 60% 锁角反而 40.6 m——
        // 多打的方向全变成了前轮的额外滑移。
        //
        // 这里的 `demand` 取「按预瞄曲率应该用掉多少」与「轮胎此刻真的用掉
        // 多少」（[`measured_lateral_usage`]）的大者；后者才知道倾斜弯里重力
        // 替轮胎分担了多少。
        let planned_demand = (speed * speed * curvature.abs()
            / (lateral_limit_mps2(spec, speed) * surface_grip).max(1.0))
        .clamp(0.0, 1.0);
        let demand = planned_demand;
        // 偏离越大，越需要把方向救回来：贴线时反馈只需要修几度残余，跑宽时
        // 再按 `demand` 折半就修不动了（实测椭圆弯 200 km/h 处横向误差从
        // -0.4 m 涨到 -1.4 m 而方向几乎不动）。
        let off_line = (lateral_error.abs() / FEEDBACK_OFF_LINE_M).clamp(0.0, 1.0);
        feedback *= 1.0 - 0.5 * demand * (1.0 - off_line);
        let feedback_cap =
            (FEEDBACK_CAP_BASE + FEEDBACK_CAP_WIDE * off_line) * max_steer * skill.reaction;
        // 偏航阻尼：期望横摆角速度是 `v·κ`。推头（实际 < 期望）时补锁，
        // 甩尾（实际 > 期望）时减锁。它与航向/横向反馈叠加后一起受权限限制。
        //
        // 期望值必须用**车当前位置**的曲率，不能用预瞄点的：预瞄提前 0.45 s，
        // 入弯时「期望」永远大于「实际」，等效于在入弯点加一个相位超前的
        // 方向踢，车会先冲进弯再被甩出去。
        let yaw_curvature = self.preview_curvature(projection.along_m);
        let yaw_error = speed * yaw_curvature - snapshot.angular_velocity.y;
        let yaw_term = self.tuning.yaw_gain * yaw_error * skill.reaction * max_steer;
        let feedback = (feedback + yaw_term).clamp(-feedback_cap, feedback_cap);
        // 方向盘可用量也吃难度：新手只敢用前段行程，Pro 才敢用满锁。
        let steering_target =
            ((feedforward + feedback) / max_steer).clamp(-skill.steer, skill.steer);
        let steering = self.rate_limit_steering(steering_target, speed, dt);
        // 一条没有 speed 列的线（部分模组的 `ideal_line` 或小型自制赛道）不能
        // 被 fallback 速度拖成全程龟速：那就交给曲率限速和最高速说话。
        let fallback = if self.line.extras().is_empty() {
            self.tuning.max_speed_mps
        } else {
            self.tuning.fallback_speed_mps
        };
        // 作者标注的速度乘以配速；没有 speed 列时仍走 fallback（不再放大）。
        let mut target_speed = target
            .speed_mps
            .map(|value| value * pace * surface_grip.sqrt())
            .unwrap_or(fallback);
        if !target_speed.is_finite() || target_speed < 0.5 {
            target_speed = self.tuning.fallback_speed_mps;
        }
        // 刹车感知速度规划：单 lookahead 在 43 m/s 时只有 ≈39 m，等目标点进弯
        // 已不到一个车身的刹车距离（实测 horseshoe 双倍限速进弯撞墙搁浅）。
        // 把未来整段刹车距离内的授权速度折回当前取最小：
        // `v_allow(d)² = v_target(d)² + 2·a_plan·d`。
        // 减速度随难度：低难度晚刹，>100（Pro）甚至比车辆真实能力更狠（AC 设定）；
        // 随速度：下压力在 250 km/h 给 ~4 g、发夹弯 ~1.2 g，走廊里再与弯速值取平均。
        let plan_decel =
            (planning_decel_mps2(spec, speed) * brake_learn * surface_grip * skill.brake)
                .clamp(2.0, PLAN_DECEL_MAX_MPS2 * 1.2);
        let horizon = (speed * speed / (2.0 * plan_decel) + self.tuning.max_lookahead_m)
            .min(PLAN_MAX_HORIZON_M);
        // 采样走廊 + 反向传播（含摩擦圆）：把前方 `horizon` 内每个采样点的局部
        // 限速（曲率弯速与 AI 线速提示取小）列出来，再从远到近按「每个点此刻
        // 还能给多少纵向抓地」回推允许速度 `v_j² = v_{j+1}² + 2·a_eff·Δs`。
        //
        // 为什么不能继续用闭式 `√(v_lat² + 2·a·d)`：走廊里的 `a` 是直线刹车
        // 能力，而车在弯里转向时摩擦圆会把纵向预算让给横向（`friction_budget`，
        // 满横向时只剩 45% 刹车），闭式模型会晚刹、进弯带过高的速度推头外抛。
        // 同时旧前馈取 `max_d (v² − v_lat(d)²)/(2d)`——只要前方有更慢的弯就恒
        // > 0，于是车在距弯心两三百米处就踩着半个刹车温柔减速（实测整圈
        // 32.7 s 在踩刹车、多数刹车区只有 0.5–0.6 踏板 ≈ 0.5 g，而直线能刹
        // 1.0 g 以上）。现在减速度用控制器真能兑现的
        // `a_eff(v, s) = plan_decel(v) · friction_budget(demand(v, κ))`，前馈只
        // 看包络自身在采样步长上的斜率。
        struct CorridorSample {
            /// 该点的局部限速（无可见限速时为 `INFINITY`）。
            cap: f32,
            /// 该点弯曲率绝对值，1/m。
            kappa: f32,
            /// 倾斜路面替轮胎分担的横向加速度，m/s²。
            bank: f32,
            /// 横向包络倍率（抓地 × 难度 × 配速 × 该段自标定）。
            grip_mult: f32,
            /// 垂直曲率 `d(tangent.y)/ds`，1/m：负值为坡顶（crest），车轮会
            /// 卸载甚至离地（纽北 15.2 km 实测过坡顶时只有 3 轮触地、制动
            /// 从 1.0 g 掉到 0.25 g）。正值为压缩（dip），不作加成。
            vertical_curvature: f32,
        }
        let margin = PLAN_SPEED_MARGIN * skill.margin;
        let mut corridor: Vec<CorridorSample> = Vec::new();
        let mut distance = PLAN_SPACING_M;
        let mut prev_tangent: Option<Vec3> = None;
        let mut prev_position: Option<Vec3> = None;
        while distance <= horizon {
            if let Some(sample) = self.line.sample_at_distance(projection.along_m + distance) {
                let mut cap = f32::INFINITY;
                let mut kappa = 0.0f32;
                let mut bank = 0.0f32;
                let mut grip_mult = surface_grip * skill.grip * pace;
                let mut vertical_curvature = 0.0f32;
                // 曲率限速：取这一段里程内的最大水平曲率 κ，再以横向加速度
                // 上限折算限速 v=√(a_lat_max·R)。AI 线自己的 speed 在某些弯
                // 后段偏乐观（实测线速 25 m/s 处曲率需要 <20 m/s），纯靠线速
                // 会让车在弯中外漂撞墙。固定网格切线差会把半径 26 m 的回头弯
                // 平均成 40 m，等于把限速放宽到两倍，所以这里取区间最大值。
                if let Some(prev) = prev_tangent {
                    // 垂直曲率：`sample.tangent` 是水平单位向量（y 恒为 0），
                    // 所以用采样点 `position.y` 的中心二阶差分：
                    // κ_v ≈ (y₊ − 2y₀ + y₋)/h²，坡顶为负。轮胎载荷系数
                    // `n = 1 + v²·κ_v/g`，上限 1（压缩不额外加成），下限 0.35
                    // （纽北 15.2 km 坡顶实测 ct=3 即一轴车轮卸载、制动从
                    // 1.0 g 掉到 0.25 g；近似腾空时仍留一点制动力）。
                    let y_plus = self
                        .line
                        .sample_at_distance(projection.along_m + distance + PLAN_SPACING_M)
                        .map(|next| next.position.y)
                        .unwrap_or(sample.position.y);
                    let y_minus = prev_position.map(|p| p.y).unwrap_or(sample.position.y);
                    vertical_curvature = (y_plus - 2.0 * sample.position.y + y_minus)
                        / (PLAN_SPACING_M * PLAN_SPACING_M);
                    let interval_start = projection.along_m + distance - PLAN_SPACING_M;
                    let curved = self
                        .line
                        .max_curvature_between(interval_start, projection.along_m + distance);
                    // 点太少（手工制作的线）时退回相邻采样点的带符号切线差。
                    let curvature = if curved.abs() > 1.0e-4 {
                        curved
                    } else {
                        (prev.x * sample.tangent.z - prev.z * sample.tangent.x) / PLAN_SPACING_M
                    };
                    if curvature.abs() > 1.0e-4 {
                        let radius = 1.0 / curvature.abs();
                        // 限速本身也吃下压力：同一曲率在高速下允许更高。
                        let reference = sample
                            .speed_mps
                            .filter(|value| value.is_finite() && *value > 0.5)
                            .unwrap_or(speed)
                            .clamp(0.0, self.tuning.max_speed_mps);
                        // 抓地使用倍率：低难度只用一半抓地，弯速低一大截。倾斜赛道额外吃
                        // bank 的加成——同一条弯在 31° bank 上就是比平地上快。
                        // 5% 的规划余量：贴着极限进弯的车没有修正转向误差的余地。
                        let normal = self
                            .line
                            .extra(sample.index)
                            .map(|extra| extra.normal)
                            .filter(|normal| normal.length_squared() > 0.25)
                            .unwrap_or(Vec3::Y);
                        bank = bank_assist_mps2(road_right(normal, sample.tangent), curvature);
                        // 这段路学出来的包络：跑宽过的地方弯速就低。
                        let learned = self.envelope_at(projection.along_m + distance);
                        grip_mult *= learned;
                        let grip_at = |speed: f32| {
                            // 配速同时放大规划横向包络：直道按 pace、弯速约按
                            // √pace 提升；自标定再按「这段实际能受多少」修正。
                            // 坡顶按载荷系数折减；bank 把车压向路面，能抵消
                            // 一部分垂直卸载（Daytona 椭圆坡道过渡处）。
                            let load = (1.0 + (speed * speed * vertical_curvature + bank) / 9.81)
                                .clamp(0.35, 1.0);
                            (lateral_limit_mps2(spec, speed) * grip_mult * load + bank).max(2.0)
                        };
                        let mut v_lat = (grip_at(reference) * radius).sqrt() * margin;
                        for _ in 0..2 {
                            v_lat = (grip_at(v_lat) * radius).sqrt() * margin;
                        }
                        cap = cap.min(v_lat);
                        kappa = curvature.abs();
                    }
                }
                prev_tangent = Some(sample.tangent);
                prev_position = Some(sample.position);
                if let Some(v_target) = sample
                    .speed_mps
                    .filter(|speed| speed.is_finite() && *speed > 0.5)
                    .map(|speed| speed * pace * surface_grip.sqrt())
                {
                    cap = cap.min(v_target);
                }
                corridor.push(CorridorSample {
                    cap,
                    kappa,
                    bank,
                    grip_mult,
                    vertical_curvature,
                });
            }
            distance += PLAN_SPACING_M;
        }
        // 反向传播：从走廊最远端往回收，每个采样点的允许速度取「局部限速」与
        // 「从下一点以控制器可兑现的减速度刹回来」的较小值。横向需求按该点
        // 曲率与速度算，所以弯里只剩部分纵向抓地时回推会自动提前刹车点。
        let mut allowed = vec![f32::INFINITY; corridor.len()];
        let mut ahead = f32::INFINITY;
        for index in (0..corridor.len()).rev() {
            let sample = &corridor[index];
            let mut v = sample.cap;
            if ahead.is_finite() {
                let probe = ahead;
                // 坡顶载荷系数：n = 1 + (v²·κ_v + bank)/g（上限 1，下限 0.35）。
                // bank 把车压向路面，可抵消椭圆坡道过渡处的垂直卸载。
                let load = (1.0 + (probe * probe * sample.vertical_curvature + sample.bank) / 9.81)
                    .clamp(0.35, 1.0);
                let grip = (lateral_limit_mps2(spec, probe) * sample.grip_mult * load
                    + sample.bank)
                    .max(1.0);
                let demand = (probe * probe * sample.kappa / grip).clamp(0.0, 1.0);
                let budget = friction_budget(demand, 0.85, 0.45);
                let a_plan = (planning_decel_mps2(spec, probe)
                    * brake_learn
                    * surface_grip
                    * skill.brake
                    * load)
                    .clamp(2.0, PLAN_DECEL_MAX_MPS2 * 1.2);
                let reachable =
                    (ahead * ahead + 2.0 * (a_plan * budget).max(0.5) * PLAN_SPACING_M).sqrt();
                v = v.min(reachable);
            }
            allowed[index] = v;
            ahead = v;
        }
        let mut target_ahead = f32::INFINITY;
        if let Some(&first) = allowed.first().filter(|value| value.is_finite()) {
            target_speed = target_speed.min(first);
            if let Some(&second) = allowed.get(1).filter(|value| value.is_finite()) {
                target_ahead = second;
            }
        }
        // A car that cannot be passed is followed instead of rammed.
        if let Some(follow) = traffic.speed_cap {
            target_speed = target_speed.min(follow);
        }
        // 偏线不等于出赛道：用 AI 线自带的路宽判断真正的边界。
        // 老逻辑只要偏线超过 8 m 就限速 15 m/s，在 Daytona 的宽弯里把圈速
        // 拖到 250 s 以上。现在只有越过本侧路肩一定距离才开始回收速度，
        // 并按超出量渐进降速，而不是一刀切。
        let (side_left, side_right) = self.sample_widths(projection.index);
        let edge = if surface_lateral >= 0.0 {
            side_right
        } else {
            side_left
        };
        let over_edge = surface_lateral.abs() - edge;
        if over_edge > 1.0 {
            // severity 也吃难度：低难度要偏出很多才意识到自己出界，而且
            // 只会慢慢爬回来；Pro 一压线就开始回收速度。
            let severity = (over_edge / 12.0 * skill.recovery).clamp(0.0, 1.0);
            let recovery_cap = self.tuning.fallback_speed_mps * (1.0 - 0.6 * severity);
            target_speed = target_speed.min(recovery_cap);
        }
        // 跑宽：别再加速，并把目标速度往当前车速以下压。
        //
        // 这里刻意**不直接砍油门**：实测在 Daytona 上把油门按跑宽量直接乘下去
        // 会在高横向载荷下诱发收油甩尾（pace 1.15 时车被甩出赛道 14 m）。
        // 压低目标速度让常规速度控制器按摩擦圆处理，减速是渐进的。
        if wide > 0.0 {
            let cap = (speed * (1.0 - WIDE_SPEED_CUT * wide)).max(WIDE_MIN_TARGET_MPS);
            target_speed = target_speed.min(cap);
        }
        // 行驶线晃动同时带来速度节律：同一个弯有时快有时慢，这正是低难度
        // AI 圈速不稳定的来源。
        let wander_scale = if skill.wander_m > 0.05 {
            (1.0 - 0.12 * (wander_speed / skill.wander_m)).clamp(0.8, 1.05)
        } else {
            1.0
        };
        let target_speed = (target_speed * wander_scale).clamp(0.0, self.tuning.max_speed_mps);
        let speed_error = target_speed - speed;
        // 抓地利用率：横向已经用掉多少。刹车和油门都按摩擦圆从它推导——
        // 这正是循迹刹车的物理：刹车不是入弯点一刀切掉，而是随横向需求增长
        // 按椭圆把纵向预算让出去。`demand` 是上面算好的「规划 ∪ 实测」。
        let (mut throttle, mut brake) = if speed_error > 0.5 {
            (
                ((speed_error * self.tuning.throttle_gain + 0.3) * skill.throttle).clamp(0.0, 1.0),
                0.0,
            )
        } else if speed_error < -0.3 {
            (
                0.0,
                ((-speed_error) * self.tuning.brake_gain).clamp(0.0, 1.0),
            )
        } else {
            (0.05, 0.0)
        };
        // 摩擦圆给出的纵向余量：`√(1 − demand²)`。demand=0（直道）→ 满刹；
        // demand→1（弯心满载）→ 只留 15% 的地板（真车也永远留一点，用来
        // 调车尾rotation / 稳定车身）。这比旧的 `1 − 0.25·|转向|` 正确得多：
        // 旧规则按转向行程砍刹车，与抓地预算无关，入弯点就把刹车掐光了，
        // 于是完全没有循迹刹车（实测整圈只有 4% 的采样点刹车与转向重叠）。
        // 0.85 的折减 + 0.45 的地板：地板必须留够，否则弯里刹车被砍到
        // 15% 会刹不住（实测整圈跑不完）；0.45 也接近旧 `1 − 0.25·|steer|`
        // 在满舵时的取值。
        let brake_budget = friction_budget(demand, 0.85, 0.45);
        brake *= brake_budget;
        // 包络前馈：速度误差为 0 时仍要按包络减速，否则会“贴着上限滑行”，
        // 到弯口才发现刹不住。减速度取目标包络自身的局部斜率（下一采样步长
        // 处比现在低多少）——它已经含了摩擦圆折扣，所以踏板再按当前横向需求
        // 的预算折回去，避免和 `brake_budget` 重复扣两次。只在车贴着包络
        // （`speed ≥ target − 1 m/s`）时生效；低于包络时交给速度误差反馈，
        // 还没到刹车点就不该收油。前馈也吃难度：低难度只敢等超速再刹。
        let ramp_decel = if target_ahead.is_finite() && target_ahead < target_speed {
            ((target_speed * target_speed - target_ahead * target_ahead) / (2.0 * PLAN_SPACING_M))
                .max(0.0)
        } else {
            0.0
        };
        let tracking = (speed - (target_speed - 1.0)).clamp(0.0, 1.0);
        let feedforward = if brake_budget > 0.05 {
            (ramp_decel / (plan_decel * brake_budget)).clamp(0.0, 1.0)
                * skill.feedforward
                * tracking
        } else {
            0.0
        };
        if feedforward > 0.1 {
            brake = brake.max(feedforward);
            throttle = 0.0;
        }
        // Ease off in corners; the AI speed already accounts for grip, and
        // this keeps a high-power car from spinning its rear tyres.
        // 已经在抓地极限上就不能再给油：纵向需求会吃掉横向预算，车会继续
        // 推着外抛。实测 Daytona 回头弯里超速 15% 的车一边全油一边满舵，
        // 偏线 15 m 还越跑越远。（demand 已在刹车段按摩擦圆算过。）
        // 油门同理：横向需求越高，能给的后轴纵向抓地越少。
        // share 0.8 让这条曲线贴合旧的 `1 − 0.35·|steer|` × `1 − 0.7·demand`
        // （实测直接用 0.55 会把弯中出弯油砍太狠，整圈慢 8 s）。
        throttle *= (1.0 - 0.35 * steering.abs()).max(0.2) * friction_budget(demand, 0.95, 0.42);
        // 起步：静止时至少给 40% 油门，否则离合器咬合前车根本不动。
        // 放在下面两个收油系数**之前**——起步时驱动轮本来就在打滑，
        // 让滑移感知去当起步牵引力控制，而不是被这个地板顶掉。
        if speed < 0.5 && speed_error > 0.5 {
            throttle = throttle.max(0.4);
        }
        // 跑宽收油：横向误差超过容差且仍在增长时按比例收油。旧逻辑只会
        // 「多打一点方向」，而实测失控前 AI 一直保持 0.8–0.9 油门、横向误差
        // 从 -0.4 m 涨到 -1.4 m 也不收油——包络一提高 7% 就飞出赛道。
        // 滑移感知：驱动轮转得比地面快就收油。AI 不开发动机 TC，牵引力必须
        // 自己管。
        throttle *= traction_budget(snapshot);
        self.learn_brake(speed, target_speed, brake, dt);
        self.last_throttle = throttle;
        DriveInput {
            throttle,
            steering,
            brake,
            handbrake: false,
            // The AI does not manage DRS, the hybrid system or the driver aids:
            // they are driver inputs, so they stay off unless the caller turns
            // them on.
            drs: false,
            abs: false,
            tc: false,
            ers: ErsMode::Off,
        }
    }

    /// 用三点圆估算线在某个累计距离附近的带符号曲率，1/m，正值为左弯。
    ///
    /// 只取水平面：坡度/倾斜不应改变转向需求。三点间隔 5 m，既压掉
    /// fast_lane 采样噪声，又比相邻两点的切线差更接近真实弯心曲率。
    fn preview_curvature(&self, distance_m: f32) -> f32 {
        let (Some(a), Some(b), Some(c)) = (
            self.line.sample_at_distance(distance_m - PREVIEW_SPAN_M),
            self.line.sample_at_distance(distance_m),
            self.line.sample_at_distance(distance_m + PREVIEW_SPAN_M),
        ) else {
            return 0.0;
        };
        let ab = Vec3::new(
            b.position.x - a.position.x,
            0.0,
            b.position.z - a.position.z,
        );
        let bc = Vec3::new(
            c.position.x - b.position.x,
            0.0,
            c.position.z - b.position.z,
        );
        let ca = Vec3::new(
            a.position.x - c.position.x,
            0.0,
            a.position.z - c.position.z,
        );
        let denom = ab.length() * bc.length() * ca.length();
        if denom < 1.0e-6 {
            return 0.0;
        }
        // κ = 4A/(abc)；水平叉积的 +Y 分量给符号，左转为正。
        let area_twice = ab.cross(bc).y;
        (2.0 * area_twice / denom).clamp(-0.5, 0.5)
    }

    /// 把一辆他车换算到「自车 + 赛道」坐标系里。
    ///
    /// 纵向按自车投影点的切向、横向按水平右向量分解；`offset_m` 是他车相对
    /// AI 线的横向偏移（正 = 右），选边与「是否挡路」都按它判断。
    fn relative(&self, projection: &AiProjection, car: &AiTraffic) -> Option<Opponent> {
        let tangent = projection.tangent;
        if tangent.length_squared() < 1.0e-8 {
            return None;
        }
        let right = tangent.cross(Vec3::Y);
        let right = if right.length_squared() > 1.0e-8 {
            right.normalize()
        } else {
            Vec3::X
        };
        let offset = car.position - projection.position;
        let long_m = offset.dot(tangent);
        // 用「自车里程 + 纵向距离」处的采样点确认它确实在我们前方的路上：
        // 发夹弯对面的车直线距离很近，但不在我们将要走的线上，不该被当成
        // 挡路车。横向偏移也按该点的切向取，弯里才不会算歪。
        let sample = self.line.sample_at_distance(projection.along_m + long_m)?;
        let sample_right = sample.tangent.cross(Vec3::Y);
        let sample_right = if sample_right.length_squared() > 1.0e-8 {
            sample_right.normalize()
        } else {
            Vec3::X
        };
        let delta = car.position - sample.position;
        if (delta.x * delta.x + delta.z * delta.z).sqrt() > TRAFFIC_PATH_TOLERANCE_M {
            return None;
        }
        let lat_m = offset.dot(right);
        let (speed_long_mps, speed_lat_mps) = if car.velocity_mps.length_squared() > 1.0e-6 {
            (car.velocity_mps.dot(tangent), car.velocity_mps.dot(right))
        } else {
            // 只有标量车速：当作沿赛道切向行驶，横向速度取 0。
            (car.speed_mps, 0.0)
        };
        Some(Opponent {
            long_m,
            lat_m,
            offset_m: delta.dot(sample_right),
            speed_long_mps,
            speed_lat_mps,
        })
    }

    /// 交通决策：并排车的横向约束、选边超车、跟车限速。
    ///
    /// 参考 Speed Dreams `TOpponent::Classify` / `TCollision::AvoidTo` /
    /// `TDriver::Runaround` 的分层：
    ///
    /// 1. 并排优先：`|Δs| < 车长+余量` 的车不允许被挤，其所在侧的可用横移
    ///    压到最小横向间距；
    /// 2. 前方挡路的最近一辆决定超车侧：只有确实更快且放得下才超，否则跟车；
    /// 3. 速度上限取两条约束的较小值：跟车安全速度
    ///    `√(v_other² + 2·a·(gap − 跟车距离))`，与完成横移反推的
    ///    `v_other + gap / t_横移`；
    /// 4. 横移带速率限制并锁存选边，让线 / 回线是连续动作。
    fn traffic_plan(
        &mut self,
        projection: &AiProjection,
        ego_speed_mps: f32,
        follow_decel_mps2: f32,
        lookahead_m: f32,
        dt_s: f32,
    ) -> TrafficPlan {
        if self.traffic.is_empty() {
            self.relax_avoidance(0.0, ego_speed_mps, dt_s);
            return TrafficPlan::default();
        }

        let horizon = (lookahead_m * self.tuning.traffic_lookahead_factor)
            .clamp(TRAFFIC_HORIZON_MIN_M, TRAFFIC_HORIZON_MAX_M);
        let ego_offset = projection.lateral_m;
        let mut opponents = Vec::with_capacity(self.traffic.len());
        for car in &self.traffic {
            if let Some(opponent) = self.relative(projection, car) {
                opponents.push(opponent);
            }
        }

        // 并排车的横向约束：它在哪一侧，那一侧的可用横移就被压到「离它一个
        // 最小横向间距」为止。
        let mut side_min = f32::NEG_INFINITY;
        let mut side_max = f32::INFINITY;
        let mut speed_cap = f32::INFINITY;
        for opponent in &opponents {
            if opponent.long_m.abs() >= TRAFFIC_MIN_LONG_M {
                continue;
            }
            if opponent.lat_m > 0.0 {
                side_max = side_max.min(opponent.offset_m - TRAFFIC_MIN_LAT_M);
            } else {
                side_min = side_min.max(opponent.offset_m + TRAFFIC_MIN_LAT_M);
            }
        }

        // 赛道本身允许的横移范围（相对 AI 线，正 = 右）。
        let (side_left, side_right) = self.sample_widths(projection.index);
        let room_left = (side_left - TRAFFIC_CAR_HALF_WIDTH_M - TRAFFIC_EDGE_MARGIN_M).max(0.0);
        let room_right = (side_right - TRAFFIC_CAR_HALF_WIDTH_M - TRAFFIC_EDGE_MARGIN_M).max(0.0);
        let lower = (-room_left).max(side_min);
        let upper = room_right.min(side_max);
        let (lower, upper) = if lower > upper {
            (upper, upper)
        } else {
            (lower, upper)
        };

        // 前方挡路的最近一辆决定超车侧。
        let mut blocker: Option<Opponent> = None;
        let mut blocker_gap = f32::INFINITY;
        for opponent in &opponents {
            if opponent.long_m <= 0.0 || opponent.long_m > horizon {
                continue;
            }
            let gap = (opponent.long_m - TRAFFIC_MIN_LONG_M).max(0.0);
            let blocks = (opponent.offset_m - ego_offset).abs() < TRAFFIC_MIN_LAT_M;
            if blocks && gap < blocker_gap {
                blocker_gap = gap;
                blocker = Some(*opponent);
            }
        }

        let mut target = 0.0f32;
        let mut pass_side = 0.0f32;
        if let Some(blocker) = blocker {
            let closing = ego_speed_mps - blocker.speed_long_mps;
            let pass_right = upper - blocker.offset_m >= TRAFFIC_MIN_LAT_M;
            let pass_left = blocker.offset_m - lower >= TRAFFIC_MIN_LAT_M;
            if closing > TRAFFIC_MIN_CLOSING_MPS && (pass_right || pass_left) {
                let kept = self.avoid_side != 0.0
                    && if self.avoid_side > 0.0 {
                        pass_right
                    } else {
                        pass_left
                    };
                pass_side = if kept {
                    self.avoid_side
                } else if pass_right && pass_left {
                    // 两侧都放得下：走更宽的一侧。
                    if upper - blocker.offset_m >= blocker.offset_m - lower {
                        1.0
                    } else {
                        -1.0
                    }
                } else if pass_right {
                    1.0
                } else {
                    -1.0
                };
                target = blocker.offset_m + pass_side * (TRAFFIC_MIN_LAT_M + TRAFFIC_PASS_EXTRA_M);
            }
        }
        let max_shift = self.tuning.traffic_max_shift_m.max(TRAFFIC_MIN_LAT_M);
        let mut target = target.clamp(lower, upper).clamp(-max_shift, max_shift);
        // 钳制之后还错不开（并排车/路肩把位置压回来了）：放弃超车，改为跟车。
        if let Some(blocker) = blocker
            && (target - blocker.offset_m).abs() < TRAFFIC_MIN_LAT_M
        {
            pass_side = 0.0;
            target = 0.0;
        }

        // 选边锁存：目标车离开视野后还保持一小段时间。
        if pass_side != 0.0 {
            self.avoid_side = pass_side;
            self.avoid_latch_s = TRAFFIC_AVOID_LATCH_S;
        } else {
            self.avoid_latch_s = (self.avoid_latch_s - dt_s).max(0.0);
            if self.avoid_latch_s <= 0.0 {
                self.avoid_side = 0.0;
            }
        }
        self.avoid_offset_m = approach_offset(
            self.avoid_offset_m,
            target,
            lateral_rate_mps(ego_speed_mps) * dt_s,
        );

        // 速度上限：跟车安全速度 与 「到达时刚好错开」 取小。
        let rate = lateral_rate_mps(ego_speed_mps);
        let need_m = (target - ego_offset).abs();
        let need_s = need_m / rate;
        for opponent in &opponents {
            if opponent.long_m <= 0.0 || opponent.long_m > horizon {
                continue;
            }
            if opponent.long_m < TRAFFIC_MIN_LONG_M {
                // 并排且横向还重叠：没有超车方案时先把速度压到对方那样，别
                // 顶上去；已经在绕（pass_side ≠ 0）就交给横向约束，不刹车。
                if pass_side == 0.0 && (opponent.offset_m - ego_offset).abs() < TRAFFIC_MIN_LAT_M {
                    speed_cap = speed_cap.min(opponent.speed_long_mps.max(0.0));
                }
                continue;
            }
            let gap = (opponent.long_m - TRAFFIC_MIN_LONG_M).max(0.0);
            let closing = (ego_speed_mps - opponent.speed_long_mps).max(0.0);
            let reach_s = if closing > 0.1 {
                gap / closing
            } else {
                f32::INFINITY
            };
            // 到达它身边时它的横向位置（它可能正在横移）。
            let other_offset = opponent.offset_m + opponent.speed_lat_mps * reach_s.min(3.0);
            if (other_offset - ego_offset).abs() >= TRAFFIC_MIN_LAT_M {
                continue;
            }
            // 已经决定从旁边过去：不再按「跟车距离」限速（那会把车钉死在
            // 慢车后面，永远挪不过去），只受「到达时刚好错开」约束。
            let follow = if pass_side != 0.0 {
                f32::INFINITY
            } else {
                follow_speed_limit(
                    opponent.speed_long_mps,
                    gap,
                    follow_decel_mps2,
                    self.tuning.traffic_follow_gap_m,
                )
            };
            let pass = if pass_side != 0.0 && need_s > 0.05 {
                opponent.speed_long_mps.max(0.0) + gap / need_s
            } else {
                f32::INFINITY
            };
            speed_cap = speed_cap.min(follow).min(pass);
        }

        TrafficPlan {
            offset_m: self.avoid_offset_m,
            speed_cap: if speed_cap.is_finite() {
                Some(speed_cap)
            } else {
                None
            },
        }
    }

    /// 没有交通（或不需要避让）时把横移慢慢收回 0。
    fn relax_avoidance(&mut self, target: f32, ego_speed_mps: f32, dt_s: f32) {
        self.avoid_latch_s = (self.avoid_latch_s - dt_s).max(0.0);
        if self.avoid_latch_s <= 0.0 {
            self.avoid_side = 0.0;
        }
        self.avoid_offset_m = approach_offset(
            self.avoid_offset_m,
            target,
            lateral_rate_mps(ego_speed_mps) * dt_s,
        );
    }

    /// 方向盘指令的速率限制（参考 Simplix `FilterSteerSpeed`）。
    ///
    /// 第一帧不限速：没有「上一帧」可比。`self.tuning.steer_rate` 为 0 时
    /// 整条限制关闭（调试/对比用）。
    fn rate_limit_steering(&mut self, target: f32, speed_mps: f32, dt_s: f32) -> f32 {
        let Some(previous) = self.last_steering else {
            self.last_steering = Some(target);
            return target;
        };
        let limited = if self.tuning.steer_rate <= 0.0 {
            target
        } else {
            let rate =
                steer_rate_limit(speed_mps) * (self.tuning.steer_rate / STEER_RATE_LOW).max(0.0);
            approach_offset(previous, target, rate * dt_s)
        };
        self.last_steering = Some(limited);
        limited
    }

    /// 某个里程处的自标定横向包络系数。
    fn envelope_at(&self, distance_m: f32) -> f32 {
        if self.envelope.is_empty() || !distance_m.is_finite() {
            return 1.0;
        }
        let last = self.envelope.len() - 1;
        let index = ((distance_m.max(0.0) / ENVELOPE_BUCKET_M) as usize).min(last);
        self.envelope[index]
    }

    /// 按位置学习横向包络：跑宽就下调当前段和前方一段，干净通过就慢慢回调。
    ///
    /// 这是整条 AI 里唯一「会学」的东西，而且学的是一个**标量**：这段路
    /// 实际能用规划包络的百分之多少。它不看赛道名、不看圈速目标，只看
    /// 轮胎与路面的真实反应，所以换车、换天气、换赛道都自动成立。
    fn learn_envelope(&mut self, distance_m: f32, severity: f32, lateral_error_m: f32, dt_s: f32) {
        if self.envelope.is_empty() || !distance_m.is_finite() {
            return;
        }
        let last = self.envelope.len() - 1;
        let bucket = ((distance_m.max(0.0) / ENVELOPE_BUCKET_M) as usize).min(last);
        if severity > 0.02 {
            let ahead = (ENVELOPE_LEARN_AHEAD_M / ENVELOPE_BUCKET_M) as usize;
            let delta = ENVELOPE_DOWN_RATE * severity * dt_s;
            let end = (bucket + ahead).min(last);
            for factor in &mut self.envelope[bucket..=end] {
                *factor = (*factor - delta).max(ENVELOPE_MIN);
            }
        } else if lateral_error_m.abs() < ENVELOPE_CLEAN_M {
            let factor = &mut self.envelope[bucket];
            *factor = (*factor + ENVELOPE_UP_RATE * dt_s).min(ENVELOPE_MAX);
        }
    }

    /// 刹车自标定：踩满刹车仍然明显超速，就把规划的减速度学低一点。
    fn learn_brake(&mut self, speed_mps: f32, target_speed_mps: f32, brake: f32, dt_s: f32) {
        let overspeed = speed_mps > target_speed_mps * BRAKE_LEARN_OVERSPEED;
        if overspeed && brake > BRAKE_LEARN_PEDAL {
            self.brake_factor =
                (self.brake_factor - BRAKE_FACTOR_DOWN_RATE * dt_s).max(BRAKE_FACTOR_MIN);
        } else if !overspeed && brake <= 0.0 {
            self.brake_factor = (self.brake_factor + BRAKE_FACTOR_UP_RATE * dt_s).min(1.0);
        }
    }

    /// 自标定出来的横向包络与刹车系数，遥测/调试用。
    pub fn calibration(&self) -> (f32, f32) {
        let lowest = self
            .envelope
            .iter()
            .copied()
            .fold(ENVELOPE_MAX, |acc, value| acc.min(value));
        (lowest, self.brake_factor)
    }

    /// 把整条线的自标定包络统一设成 `factor`（钳到 `0.55..=1.0`）。
    ///
    /// 默认从 [`ENVELOPE_START`] 起步、干净通过才慢慢长上去。要把「控制律
    /// 能不能控住某个包络」和「自学得快不快」分开量时（例如定圆验收），先
    /// 把它种到目标值，再让车跑。
    pub fn seed_envelope(&mut self, factor: f32) {
        let value = if factor.is_finite() {
            factor.clamp(ENVELOPE_MIN, ENVELOPE_MAX)
        } else {
            ENVELOPE_MAX
        };
        self.envelope.fill(value);
    }

    /// 清掉跨帧滤波器状态。
    ///
    /// 脱困、早退（投影失败等）时调用：这些帧不参与正常控制律，下一帧
    /// 不应该拿它们当「上一帧」去算横向误差速率和方向盘速率。
    fn reset_filters(&mut self) {
        self.last_lateral_error_m = None;
        self.last_steering = None;
    }

    /// 脱困状态机（参考 Speed Dreams `TDriver::IsStuck/Unstuck`）。
    ///
    /// 两种触发：踩着油门却不动超过 2 s，或者车头与赛道方向夹角超过约 120°。
    /// 触发后倒车 `RECOVERY_REVERSE_S` 秒并反打方向——倒车时方向打反，车头
    /// 才会朝线转过去。起步前的静止不判卡死；一次脱困后有冷却时间。
    fn recovery_input(
        &mut self,
        heading_error: f32,
        speed_mps: f32,
        dt_s: f32,
    ) -> Option<DriveInput> {
        self.elapsed_s += dt_s;
        if speed_mps > RECOVERY_MOVED_MPS {
            self.has_moved = true;
        }
        self.recovery_cooldown_s = (self.recovery_cooldown_s - dt_s).max(0.0);

        if self.recovery_left_s > 0.0 {
            self.recovery_left_s = (self.recovery_left_s - dt_s).max(0.0);
            if self.recovery_left_s <= 0.0 {
                self.recovery_cooldown_s = RECOVERY_COOLDOWN_S;
            }
            self.last_throttle = -RECOVERY_THROTTLE;
            return Some(DriveInput {
                throttle: -RECOVERY_THROTTLE,
                // 倒车时方向打反：车尾往另一侧走，车头才朝线转。
                steering: (-heading_error.signum() * RECOVERY_STEER).clamp(-1.0, 1.0),
                brake: 0.0,
                handbrake: false,
                drs: false,
                abs: false,
                tc: false,
                ers: ErsMode::Off,
            });
        }

        let wrong_way =
            heading_error.abs() > RECOVERY_WRONG_WAY_RAD && self.elapsed_s > RECOVERY_GRACE_S;
        if wrong_way && speed_mps >= RECOVERY_STUCK_SPEED_MPS {
            // 开反了但还在动：先刹停，再由下面的静止分支接管。
            self.last_throttle = 0.0;
            return Some(DriveInput {
                throttle: 0.0,
                steering: 0.0,
                brake: 1.0,
                handbrake: false,
                drs: false,
                abs: false,
                tc: false,
                ers: ErsMode::Off,
            });
        }

        let may_recover = self.has_moved || self.elapsed_s > RECOVERY_NEVER_MOVED_S;
        let not_moving =
            speed_mps < RECOVERY_STUCK_SPEED_MPS && self.last_throttle > RECOVERY_STUCK_THROTTLE;
        if may_recover && self.recovery_cooldown_s <= 0.0 && (not_moving || wrong_way) {
            self.stuck_s += dt_s;
        } else {
            self.stuck_s = (self.stuck_s - dt_s).max(0.0);
        }
        if self.stuck_s >= RECOVERY_STUCK_S {
            self.stuck_s = 0.0;
            self.recovery_left_s = RECOVERY_REVERSE_S;
            return self.recovery_input(heading_error, speed_mps, 0.0);
        }
        None
    }

    /// Authored width to either side of the line at a sample.
    fn sample_widths(&self, index: usize) -> (f32, f32) {
        const FALLBACK_M: f32 = 5.0;
        match self.line.extras().get(index) {
            Some(extra) if extra.side_left_m.is_finite() && extra.side_right_m.is_finite() => {
                (extra.side_left_m.max(0.5), extra.side_right_m.max(0.5))
            }
            _ => (FALLBACK_M, FALLBACK_M),
        }
    }
}

/// 跟车安全速度，m/s。
///
/// `gap` 是前后车之间的净距（已扣掉车长与余量）。净距大于跟车距离时按
/// 「以 `decel` 减速刚好在跟车距离处落到对方速度」反推；小于跟车距离时按
/// 比例继续压低，贴到 0 就不撞。
fn follow_speed_limit(other_mps: f32, gap_m: f32, decel_mps2: f32, follow_gap_m: f32) -> f32 {
    let other = other_mps.max(0.0);
    let follow_gap = follow_gap_m.max(0.5);
    if gap_m >= follow_gap {
        (other * other + 2.0 * decel_mps2 * (gap_m - follow_gap)).sqrt()
    } else {
        other * (gap_m / follow_gap).clamp(0.0, 1.0)
    }
}

/// 让线/回线的最大横向速度，m/s：低速也能挪，高速不至于甩尾。
fn lateral_rate_mps(speed_mps: f32) -> f32 {
    (0.15 * speed_mps + 0.8).clamp(0.8, 4.0)
}

/// 朝目标挪一步，不超过 `max_step`。
fn approach_offset(current: f32, target: f32, max_step: f32) -> f32 {
    let step = max_step.max(0.0);
    current + (target - current).clamp(-step, step)
}

fn sane(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vettura_physics::Pose;
    use vettura_track::SPLINE_VERSION;

    fn push_i32(bytes: &mut Vec<u8>, value: i32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn push_f32(bytes: &mut Vec<u8>, value: f32) {
        bytes.extend_from_slice(&value.to_le_bytes());
    }

    fn push_vec3(bytes: &mut Vec<u8>, value: Vec3) {
        push_f32(bytes, value.x);
        push_f32(bytes, value.y);
        push_f32(bytes, value.z);
    }
    fn synthetic_spline() -> Vec<u8> {
        let mut bytes = Vec::new();
        push_i32(&mut bytes, SPLINE_VERSION);
        push_i32(&mut bytes, 2);
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, 2);

        // Two AC-frame points heading along +Z.
        push_vec3(&mut bytes, Vec3::new(10.0, 1.0, 0.0));
        push_f32(&mut bytes, 0.0);
        push_i32(&mut bytes, 0);
        push_vec3(&mut bytes, Vec3::new(10.0, 1.0, 20.0));
        push_f32(&mut bytes, 20.0);
        push_i32(&mut bytes, 1);

        push_i32(&mut bytes, 2);
        for _ in 0..2 {
            push_f32(&mut bytes, 30.0); // speed
            push_f32(&mut bytes, 0.8); // gas
            push_f32(&mut bytes, 0.0); // brake
            push_f32(&mut bytes, 1.2); // obsolete lat g
            push_f32(&mut bytes, 120.0); // radius
            push_f32(&mut bytes, 4.0); // side left
            push_f32(&mut bytes, 5.0); // side right
            push_f32(&mut bytes, 0.05); // camber
            push_f32(&mut bytes, 1.0); // direction
            push_vec3(&mut bytes, Vec3::new(0.0, 1.0, 0.0));
            push_f32(&mut bytes, 20.0);
            push_vec3(&mut bytes, Vec3::new(0.0, 0.0, 1.0));
            push_f32(&mut bytes, 2.0);
            push_f32(&mut bytes, 0.1);
        }
        push_i32(&mut bytes, 0);
        bytes
    }
    /// 直道 70 m/s 四段 + 15 m/s 两段的测试线：规划器必须在直道上就开始
    /// 为 100 m 外的慢弯刹车，而不是等车速误差变负（旧逻辑：纯 lookahead
    /// 点在 40 m 处看到的仍是 70 m/s，进弯速度快一倍——线上 grove 撞墙）。
    fn braking_test_spline() -> Vec<u8> {
        let mut bytes = Vec::new();
        let speeds = [70.0, 70.0, 70.0, 70.0, 15.0, 15.0];
        push_i32(&mut bytes, SPLINE_VERSION);
        push_i32(&mut bytes, 6); // points
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, 6); // samples
        for index in 0..6 {
            push_vec3(&mut bytes, Vec3::new(10.0, 1.0, index as f32 * 25.0));
            push_f32(&mut bytes, index as f32 * 25.0);
            push_i32(&mut bytes, index);
        }
        push_i32(&mut bytes, 6); // extras
        for (index, speed) in speeds.iter().enumerate() {
            push_f32(&mut bytes, *speed);
            push_f32(&mut bytes, 0.8); // gas
            push_f32(&mut bytes, 0.0); // brake
            push_f32(&mut bytes, 1.2); // obsolete lat g
            push_f32(&mut bytes, 120.0); // radius
            push_f32(&mut bytes, 4.0); // side left
            push_f32(&mut bytes, 5.0); // side right
            push_f32(&mut bytes, 0.05); // camber
            push_f32(&mut bytes, 1.0); // direction
            push_vec3(&mut bytes, Vec3::new(0.0, 1.0, 0.0));
            push_f32(&mut bytes, index as f32 * 25.0);
            push_vec3(&mut bytes, Vec3::new(0.0, 0.0, 1.0));
            push_f32(&mut bytes, 2.0);
            push_f32(&mut bytes, 0.1);
        }
        push_i32(&mut bytes, 0);
        bytes
    }
    #[test]
    fn driver_throttles_forward_and_steers_toward_the_line() {
        let spline = AiSpline::parse(&synthetic_spline()).unwrap();
        let mut driver = AiDriver::new(spline);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();

        let centered = VehicleSnapshot {
            reference_position: Vec3::new(-10.0, 0.35, 0.0),
            ..VehicleSnapshot::default()
        };
        let input = driver.update(&centered, &spec, tuning);
        assert!(input.throttle > 0.5, "{input:?}");
        assert!(input.steering.abs() < 1.0e-3, "{input:?}");

        // Right of the line: the car must steer left (positive input).
        // 方向盘指令带速率上限（`steer_rate`），所以看几帧之后的稳态值，
        // 而不是第一帧——第一帧只能挪 `rate × dt`。
        let right = VehicleSnapshot {
            reference_position: Vec3::new(-9.0, 0.35, 0.0),
            ..VehicleSnapshot::default()
        };
        let mut steering = 0.0;
        for _ in 0..30 {
            steering = driver.update(&right, &spec, tuning).steering;
        }
        assert!(steering > 0.0, "right-of-line car should steer left");

        // Left of the line: negative steering.
        let left = VehicleSnapshot {
            reference_position: Vec3::new(-11.0, 0.35, 0.0),
            ..VehicleSnapshot::default()
        };
        for _ in 0..30 {
            steering = driver.update(&left, &spec, tuning).steering;
        }
        assert!(steering < 0.0, "left-of-line car should steer right");
    }
    /// 把一组物理帧点写成 AI spline（含统一的 extras）。
    fn spline_from_points(points: &[Vec3], speed: f32, normal_ac: Vec3) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_i32(&mut bytes, SPLINE_VERSION);
        push_i32(&mut bytes, points.len() as i32);
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, points.len() as i32);
        for (index, point) in points.iter().enumerate() {
            // 解析时会把 AC 帧转成物理帧，这里反向写回去。
            push_vec3(&mut bytes, Vec3::new(-point.x, point.y, -point.z));
            push_f32(&mut bytes, 0.0);
            push_i32(&mut bytes, index as i32);
        }
        push_i32(&mut bytes, points.len() as i32);
        for _ in 0..points.len() {
            push_f32(&mut bytes, speed);
            push_f32(&mut bytes, 0.8);
            push_f32(&mut bytes, 0.0);
            push_f32(&mut bytes, 1.2);
            push_f32(&mut bytes, 40.0);
            push_f32(&mut bytes, 5.0);
            push_f32(&mut bytes, 5.0);
            push_f32(&mut bytes, 0.05);
            push_f32(&mut bytes, 1.0);
            push_vec3(&mut bytes, normal_ac);
            push_f32(&mut bytes, 0.0);
            push_vec3(&mut bytes, Vec3::new(0.0, -1.0, 0.0));
            push_f32(&mut bytes, 2.0);
            push_f32(&mut bytes, 0.1);
        }
        push_i32(&mut bytes, 0);
        bytes
    }

    /// 半径 `radius` 的闭合圆环线：整圈都是同一半径的弯。
    fn circle_spline(radius: f32) -> Vec<u8> {
        let count = 96;
        let points: Vec<Vec3> = (0..count)
            .map(|index| {
                let theta = std::f32::consts::TAU * index as f32 / count as f32;
                Vec3::new(radius * theta.cos(), 0.0, radius * theta.sin())
            })
            .collect();
        spline_from_points(&points, 30.0, Vec3::new(0.0, 1.0, 0.0))
    }
    #[test]
    fn corner_speed_comes_from_the_car_not_from_the_track() {
        // 一台普通的公路车：抓地一般、没有下压力。
        let mut road = VehicleSpec::default();
        road.tyres.peak_friction = 1.1;
        road.aero.downforce_coeff = 0.0;
        road.mass_kg = 1500.0;
        // 一台带空力的单座赛车。
        let mut racer = VehicleSpec::default();
        racer.tyres.peak_friction = 1.73;
        racer.aero.downforce_coeff = 6.64;
        racer.mass_kg = 606.0;

        // 基础项按车自己的分流策略封顶：越野级的抓地也不该让 AI 以为能过
        // 悬崖；高下压力车保留 F1 的保守值。下压力是额外加上去的，分开算。
        for spec in [&road, &racer] {
            let ceiling = lateral_base_limit_mps2(spec)
                + downforce_n(spec, 12.0) * PLAN_LATERAL_DOWNFORCE_SHARE / spec.mass_kg;
            let low = lateral_limit_mps2(spec, 12.0);
            assert!(low <= ceiling + 1.0e-6, "{low} m/s² 超过了上限 {ceiling}");
        }
        // 高下压力车保持 0.55 g 的历史包络，普通车用轮胎数据（上限 1.45 g）。
        assert!(lateral_base_limit_mps2(&racer) <= 9.81 * 0.55 + 1.0e-4);
        let mut gt3 = VehicleSpec::default();
        gt3.tyres.peak_friction = 1.668;
        gt3.aero.downforce_coeff = 4.0;
        gt3.mass_kg = 1380.0;
        assert!(
            lateral_base_limit_mps2(&gt3) > 9.81 * 1.2,
            "GT3 的基础横向极限应该按 μ 走：{}",
            lateral_base_limit_mps2(&gt3)
        );
        assert!(lateral_base_limit_mps2(&gt3) <= 9.81 * 1.45 + 1.0e-4);
        // 份额 0.855 × μ 1.668 ≈ 1.43 g：实测这台车稳态能拉 1.35–1.43 g，
        // 定圆上 AI 兑现 1.39–1.47 g（`assets/tests/ai_skidpad.rs`）。
        assert!(
            (lateral_base_limit_mps2(&gt3) / 9.81 - 1.43).abs() < 0.03,
            "基础横向极限应该落在 1.43 g：{}",
            lateral_base_limit_mps2(&gt3) / 9.81
        );
        // 高速上赛车靠下压力拿到更多横向极限，且公路车永远拿不到。25 m/s
        // 时下压力还很小，要比 60 m/s 才能看出空气动力的差距。
        let road_fast = lateral_limit_mps2(&road, 60.0);
        let racer_fast = lateral_limit_mps2(&racer, 60.0);
        assert!(
            racer_fast > road_fast * 1.5,
            "下压力应该拉开差距：racer {racer_fast:.2} vs road {road_fast:.2}"
        );
        assert!(
            road_fast < lateral_limit_mps2(&road, 5.0) + 0.5,
            "没有空力的车高速不该突然变强：{road_fast:.2}"
        );
    }

    #[test]
    fn skill_levels_order_pace_precision_and_mistakes() {
        let rookie = skill_profile(0.0);
        let decent = skill_profile(40.0);
        let pro = skill_profile(100.0);
        let alien = skill_profile(110.0);

        // 抓地使用率、刹车距离、预瞄距离都随难度单调上升。
        assert!(rookie.grip < decent.grip && decent.grip < pro.grip && pro.grip <= alien.grip);
        assert!(rookie.brake < pro.brake && pro.brake <= alien.brake);
        assert!(rookie.preview < pro.preview && pro.preview <= alien.preview);
        // 方向盘可用量：新手只敢用前半段，100 以上（Pro）才用满。
        assert!(rookie.steer < decent.steer && decent.steer < pro.steer);
        assert!(pro.steer <= 1.0);
        // 反馈权限与前馈刹车同理。
        assert!(rookie.reaction < pro.reaction && pro.reaction <= alien.reaction);
        assert!(rookie.feedforward < pro.feedforward && pro.feedforward <= alien.feedforward);
        // 110 的抓地只比 100 高 3%：包络已按车辆物理标定，再放大就会
        // 冲出赛道。110 的优势主要来自预瞄/反应/前馈等控制精度。
        assert!(alien.grip > pro.grip * 1.02, "{:?}", alien);
        // 配速只在低难度用来压慢；100 及以上都是 1.0（见 `skill_profile` 注释：
        // 以前那次 0.95 是为了绕开底盘刮路面被弹飞，根因修掉后不再需要）。
        assert!((pro.pace - 1.0).abs() < 1.0e-6, "{:?}", pro);
        assert!((alien.pace - pro.pace).abs() < 1.0e-6, "{:?}", alien);
        assert!(rookie.pace < pro.pace);
        // 110 的规划余量从 5% 收到 ≈4%（`margin × PLAN_SPEED_MARGIN ≈ 0.96`）：
        // 走廊重写（含摩擦圆反向传播 + 满踏板包络前馈 + 坡顶载荷折减）后，
        // 110 档 Daytona 4 圈偏线 1.14 m、纽北 1 圈偏线 1.10 m 都干净，定圆
        // 探针 p95 0.40 m；收到 2% 时定圆 p95 0.50 m 贴线、收到 0 时 1.79 m
        // 不通过，所以 1.01 是实测能守住精度又最快的位置。
        assert!(alien.margin > pro.margin + 0.005, "{:?}", alien);
        assert!((pro.margin - 1.0).abs() < 1.0e-6, "{:?}", pro);
        assert!(alien.margin <= 1.05 + 1.0e-6, "{:?}", alien);
        // 贴线抖动只在低难度出现，100 完全消失。上限 2 m：再大就会让
        // 新手压到路肩被弹飞、卡在底盘上（实测 3 m 时 skill 0 整圈跑不完）。
        assert!(
            rookie.wander_m >= 1.9,
            "rookie should wander {} m",
            rookie.wander_m
        );
        assert!(pro.wander_m < 1.0e-6);
        // 越界后新手更晚、更保守地爬回去。
        assert!(rookie.recovery > pro.recovery);
    }

    #[test]
    fn wander_only_shows_up_on_low_skill_and_is_stateless() {
        let low = skill_profile(0.0);
        let pro = skill_profile(100.0);
        let (lateral, speed) = line_wander_m(&low, 1200.0);
        assert!((-4.5..=4.5).contains(&lateral), "{lateral}");
        assert!((-3.5..=3.5).contains(&speed), "{speed}");
        // 同一个里程永远得到同一个偏移：无状态、可复现。
        let (again_lateral, again_speed) = line_wander_m(&low, 1200.0);
        assert_eq!((lateral, speed), (again_lateral, again_speed));
        // 高难度什么都不加。
        assert_eq!(line_wander_m(&pro, 1200.0), (0.0, 0.0));
    }

    #[test]
    fn banked_corner_lateral_offset_sees_the_drop() {
        // 车就在线的正下方 1.5 m：水平投影看不出任何偏移，沿路面横向才看得见。
        let flat = AiSpline::parse(&spline_from_points(
            &[Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, -15.0)],
            20.0,
            Vec3::new(0.0, 1.0, 0.0),
        ))
        .unwrap();
        let banked = AiSpline::parse(&spline_from_points(
            &[Vec3::new(0.0, 0.0, -5.0), Vec3::new(0.0, 0.0, -15.0)],
            20.0,
            // AC 帧法向绕 +X 倾斜 25°：右半边低下去（ Daytona 那种 bank）。
            Vec3::new(0.423, 0.906, 0.0),
        ))
        .unwrap();
        let mut flat_driver = AiDriver::new(flat);
        let mut banked_driver = AiDriver::new(banked);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let dropped = VehicleSnapshot {
            // 水平位移为零、比线低 1.5 m：只有沿路面横向的量才看得见。
            reference_position: Vec3::new(0.0, -1.15, -5.0),
            forward_speed_mps: 20.0,
            speed_mps: 20.0,
            ..VehicleSnapshot::default()
        };
        let flat_input = flat_driver.update(&dropped, &spec, tuning);
        let banked_input = banked_driver.update(&dropped, &spec, tuning);
        assert!(
            flat_input.steering.abs() < 0.02,
            "flat road: a vertical drop is not a lateral offset, {flat_input:?}"
        );
        assert!(
            banked_input.steering.abs() > 0.05,
            "banked road: sliding 1.5 m down must be corrected, {banked_input:?}"
        );
    }

    #[test]
    fn planner_brakes_harder_the_faster_the_car_arrives() {
        let spline = AiSpline::parse(&braking_test_spline()).unwrap();
        let mut driver = AiDriver::new(spline);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let brake_at = |speed: f32, driver: &mut AiDriver| {
            let snapshot = VehicleSnapshot {
                reference_position: Vec3::new(-10.0, 0.35, 0.0),
                forward_speed_mps: speed,
                speed_mps: speed,
                ..VehicleSnapshot::default()
            };
            driver.update(&snapshot, &spec, tuning).brake
        };
        let cruising = brake_at(20.0, &mut driver);
        let arriving = brake_at(70.0, &mut driver);
        assert!(
            cruising < 0.1,
            "20 m/s 不该为一个 100 m 外的慢弯重刹：{cruising}"
        );
        assert!(arriving > 0.5, "70 m/s 必须在直道上就开始刹车：{arriving}");
    }

    #[test]
    fn a_wet_surface_makes_the_driver_brake_sooner() {
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        // 同一台车、同一条半径 80 m 的弯、同一个入弯速度：湿地必须更早刹车。
        let brake_for = |grip: f32| -> f32 {
            let spline = AiSpline::parse(&circle_spline(200.0)).unwrap();
            let mut driver = AiDriver::with_tuning(
                spline,
                AiDriverTuning {
                    surface_grip: grip,
                    ..AiDriverTuning::default()
                },
            );
            // 26 m/s：干地还没到满刹（否则干湿都饱和在 1.0，测不出差别）。
            let snapshot = VehicleSnapshot {
                reference_position: Vec3::new(200.0, 0.35, 0.0),
                forward_speed_mps: 26.0,
                speed_mps: 26.0,
                ..VehicleSnapshot::default()
            };
            driver.update(&snapshot, &spec, tuning).brake
        };
        let dry = brake_for(1.0);
        let wet = brake_for(0.6);
        assert!(
            wet > dry + 0.2,
            "湿地应该更早、更重地刹车：dry {dry:.2} vs wet {wet:.2}"
        );
    }

    #[test]
    fn a_tighter_circle_brakes_the_same_car_sooner() {
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        // 同一台车、同一步入速度：半径越小，弯速越低，就越该刹车。
        let brake_for_radius = |radius: f32, speed: f32| -> f32 {
            let spline = AiSpline::parse(&circle_spline(radius)).unwrap();
            let mut driver = AiDriver::new(spline);
            let snapshot = VehicleSnapshot {
                reference_position: Vec3::new(radius, speed * 0.0 + 0.35, 0.0),
                forward_speed_mps: speed,
                speed_mps: speed,
                ..VehicleSnapshot::default()
            };
            driver.update(&snapshot, &spec, tuning).brake
        };
        let wide = brake_for_radius(80.0, 20.0);
        let tight = brake_for_radius(25.0, 20.0);
        assert!(
            tight > wide + 0.3,
            "半径 25 m 的弯应该比 80 m 的更早要求刹车：{tight} vs {wide}"
        );
        // 20 m/s 恰好是 80 m 弯的弯速附近：不该无脑全刹。
        assert!(wide < 0.6, "过弯速度附近不该全刹：{wide}");
    }

    #[test]
    fn planner_brakes_for_a_corner_beyond_the_lookahead() {
        let spline = AiSpline::parse(&braking_test_spline()).unwrap();
        let mut driver = AiDriver::new(spline);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();

        // 70 m/s 线车速，距 100 m 外的 15 m/s 弯口。纯 lookahead（40 m 上限）
        // 看到的还是直道的 70 m/s——速度误差为零，不会刹车；刹车感知规划器
        // 必须已经收油/踩刹。
        let fast = VehicleSnapshot {
            reference_position: Vec3::new(-10.0, 0.35, 0.0),
            forward_speed_mps: 70.0,
            speed_mps: 70.0,
            ..VehicleSnapshot::default()
        };
        let input = driver.update(&fast, &spec, tuning);
        assert!(
            input.brake > 0.1,
            "no braking for the corner ahead: {input:?}"
        );
        assert!(
            input.throttle < 0.1,
            "still accelerating toward a 100 m corner: {input:?}"
        );

        // 同样的线上，弯已经过了（沿着线再走 125 m，仍在 15 m/s 段）：
        // 目标速度就是当前速度，规划器不该继续施压刹车超过 0.1。
        let slow = VehicleSnapshot {
            reference_position: Vec3::new(-10.0, 0.35, -125.0),
            forward_speed_mps: 15.0,
            speed_mps: 15.0,
            ..VehicleSnapshot::default()
        };
        let input = driver.update(&slow, &spec, tuning);
        assert!(input.brake < 0.1, "braking on the slow straight: {input:?}");
    }
    fn synthetic_straight_spline(count: usize, spacing_m: f32, speed_mps: f32) -> Vec<u8> {
        synthetic_straight(count, spacing_m, speed_mps, 4.0, 5.0)
    }

    /// A straight line with configurable widths, so a test can build a road
    /// that is too narrow to pass on.
    fn synthetic_straight(
        count: usize,
        spacing_m: f32,
        speed_mps: f32,
        side_left_m: f32,
        side_right_m: f32,
    ) -> Vec<u8> {
        let mut bytes = Vec::new();
        push_i32(&mut bytes, SPLINE_VERSION);
        push_i32(&mut bytes, count as i32);
        push_i32(&mut bytes, 0);
        push_i32(&mut bytes, count as i32);

        for index in 0..count {
            // Physics frame: x = 0, z = -index * spacing. AC flips both signs.
            push_vec3(&mut bytes, Vec3::new(0.0, 0.0, index as f32 * spacing_m));
            push_f32(&mut bytes, index as f32 * spacing_m);
            push_i32(&mut bytes, index as i32);
        }

        push_i32(&mut bytes, count as i32);
        for index in 0..count {
            push_f32(&mut bytes, speed_mps);
            push_f32(&mut bytes, 0.8);
            push_f32(&mut bytes, 0.0);
            push_f32(&mut bytes, 1.2);
            push_f32(&mut bytes, 120.0);
            push_f32(&mut bytes, side_left_m);
            push_f32(&mut bytes, side_right_m);
            push_f32(&mut bytes, 0.05);
            push_f32(&mut bytes, 1.0);
            push_vec3(&mut bytes, Vec3::new(0.0, 1.0, 0.0));
            push_f32(&mut bytes, index as f32 * spacing_m);
            push_vec3(&mut bytes, Vec3::new(0.0, 0.0, 1.0));
            push_f32(&mut bytes, 2.0);
            push_f32(&mut bytes, 0.1);
        }
        push_i32(&mut bytes, 0);
        bytes
    }

    #[test]
    fn traffic_on_the_line_shifts_the_aim_point_sideways() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let mut driver = AiDriver::new(spline);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();

        // Moving, so the corridor reaches the car 12 m ahead.
        let ego = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            forward_speed_mps: 25.0,
            ..VehicleSnapshot::default()
        };

        // Without traffic the car drives straight.
        let free = driver.update(&ego, &spec, tuning);
        assert!(free.steering.abs() < 1.0e-3, "{free:?}");

        // A car dead on the line 40 m ahead: the driver must pick a side, and
        // the wider right side (5.0 m vs 4.0 m authored) is the one it takes.
        // 横移带速率限制，所以要看几帧之后的转向，而不是第一帧。
        driver.set_traffic(&[AiTraffic::new(Vec3::new(0.0, 0.35, -40.0), 20.0)]);
        let mut avoiding = DriveInput::default();
        for _ in 0..30 {
            avoiding = driver.update(&ego, &spec, tuning);
        }
        assert!(
            avoiding.steering < -0.01,
            "a car on the line should be avoided towards the right: {avoiding:?}"
        );

        // The same car sitting on the right half of the road forces a pass on
        // the left instead. 新司机：上一段的选边锁存不该带到这一段。
        let mut other_driver =
            AiDriver::new(AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap());
        other_driver.set_traffic(&[AiTraffic::new(Vec3::new(2.0, 0.35, -40.0), 20.0)]);
        let mut other_side = DriveInput::default();
        for _ in 0..30 {
            other_side = other_driver.update(&ego, &spec, tuning);
        }
        assert!(
            other_side.steering > 0.01,
            "a right-side car should be avoided on the left: {other_side:?}"
        );
    }

    /// A slow car far ahead on a wide road.
    fn near_far() -> AiTraffic {
        AiTraffic::new(Vec3::new(0.0, 0.35, -40.0), 4.0)
    }

    #[test]
    fn traffic_that_cannot_be_passed_slows_the_driver_down() {
        // A road only 0.8 m wide: no pass fits on either side, so the driver
        // has to queue behind the car in front.
        let spline = AiSpline::parse(&synthetic_straight(200, 10.0, 30.0, 0.4, 0.4)).unwrap();
        assert!((spline.extras()[0].width_m() - 0.8).abs() < 1.0e-6);

        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let fast = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            forward_speed_mps: 25.0,
            ..VehicleSnapshot::default()
        };
        let close = AiTraffic::new(Vec3::new(0.0, 0.35, -3.0), 4.0);

        // Three metres ahead, well inside the follow gap: the speed target has
        // to drop below the line's 30 m/s.
        let mut following = AiDriver::new(spline.clone()).with_traffic(&[close]);
        let blocked = following.update(&fast, &spec, tuning);
        assert!(
            blocked.brake > 0.0 || blocked.throttle < 0.1,
            "a car 3 m ahead must be braked for: {blocked:?}"
        );

        // Even a slow car 60 m ahead has to be followed on that road: with no
        // room to pass, speed has to come down to its 4 m/s.
        let far = AiTraffic::new(Vec3::new(0.0, 0.35, -60.0), 4.0);
        let mut following_far = AiDriver::new(spline).with_traffic(&[far]);
        let away = following_far.update(&fast, &spec, tuning);
        assert!(
            away.brake > 0.0 || away.throttle < 0.1,
            "an impassable road must slow the driver even far away: {away:?}"
        );

        // On a wide road the same slow car is passable, so the driver keeps
        // its speed and heads for a side instead. 横移带速率限制，看几帧之后。
        let wide = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let mut passable = AiDriver::new(wide).with_traffic(&[near_far()]);
        let mut passing = DriveInput::default();
        for _ in 0..30 {
            passing = passable.update(&fast, &spec, tuning);
        }
        assert!(
            passing.brake.abs() < 1.0e-6 && passing.throttle > 0.1,
            "a passable car should not slow the driver: {passing:?}"
        );
        assert!(
            passing.steering < -0.01,
            "the driver should move aside to pass: {passing:?}"
        );
    }

    /// 跟车限速是「安全速度」而不是「前车速度」：60 m 外的一辆慢车不该让
    /// 自车现在就刹到它的速度，但 20 m 外必须开始减速。
    #[test]
    fn follow_speed_is_a_safe_speed_not_the_other_car_speed() {
        let spline = AiSpline::parse(&synthetic_straight(200, 10.0, 30.0, 0.4, 0.4)).unwrap();
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let fast = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            forward_speed_mps: 25.0,
            ..VehicleSnapshot::default()
        };
        let brake_at = |distance: f32| {
            let car = AiTraffic::new(Vec3::new(0.0, 0.35, -distance), 20.0);
            let mut driver = AiDriver::new(spline.clone()).with_traffic(&[car]);
            driver.update(&fast, &spec, tuning).brake
        };
        let far = brake_at(80.0);
        let near = brake_at(25.0);
        assert!(
            near > far,
            "a car 20 m ahead must cost more speed than one 60 m ahead: near {near:.2} vs far {far:.2}"
        );
        assert!(near > 0.1, "a car 20 m ahead must be braked for: {near:.2}");
    }

    #[test]
    fn driver_passes_a_slower_car_on_the_straight() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let spawn = spline.start_pose().unwrap();
        let mut world = crate::World::new(crate::SurfaceMap::new()).unwrap();
        let mut place = spawn;
        place.position.y = 0.05;
        let ego = world.add_vehicle(VehicleSpec::default(), place).unwrap();
        // A 40 m slower car parked on the line: the ego has to go around it.
        let obstacle = world
            .add_vehicle(
                VehicleSpec::default(),
                Pose {
                    position: Vec3::new(0.0, 0.05, -40.0),
                    orientation: spawn.orientation,
                },
            )
            .unwrap();

        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);
        let mut max_pass_offset_m = 0.0f32;
        for _ in 0..(240 * 8) {
            let other = world.snapshot(obstacle).unwrap();
            let traffic = [AiTraffic::new(
                other.reference_position,
                other.forward_speed_mps,
            )];
            let other_z = other.reference_position.z;
            driver.set_traffic(&traffic);
            let input = driver.update_view(world.vehicle(ego).unwrap());
            world.set_input(ego, input).unwrap();
            world.step_exact(1.0 / 240.0).unwrap();
            // Track the biggest offset from the racing line the driver chose
            // while the obstacle was still ahead of the car.
            let ego_now = world.snapshot(ego).unwrap().reference_position;
            if ego_now.z < other_z + 2.0 {
                max_pass_offset_m = max_pass_offset_m.max(ego_now.x);
            }
        }

        let ego_state = world.snapshot(ego).unwrap();
        let other_state = world.snapshot(obstacle).unwrap();
        assert!(
            max_pass_offset_m > 1.5,
            "the AI car did not move off the line to pass: {max_pass_offset_m} m"
        );
        assert!(
            ego_state.reference_position.z < other_state.reference_position.z - 1.0,
            "the AI car did not get past the obstacle: {ego_state:?} vs {other_state:?}"
        );
        // The obstacle stayed where it was spawned: no shoving it out of the
        // way, only a clean pass.
        assert!(
            (other_state.reference_position - Vec3::new(0.0, 0.05, -40.0)).length() < 3.0,
            "the AI car pushed the obstacle aside: {other_state:?}"
        );
    }

    #[test]
    fn traffic_ahead_of_the_lookahead_is_ignored() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let ego = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            ..VehicleSnapshot::default()
        };

        driver.set_traffic(&[AiTraffic::new(Vec3::new(0.0, 0.35, -600.0), 5.0)]);
        let input = driver.update(&ego, &spec, tuning);
        assert!(input.steering.abs() < 1.0e-3, "{input:?}");
        assert_eq!(driver.traffic().len(), 1);
        driver.clear_traffic();
        assert!(driver.traffic().is_empty());
    }

    #[test]
    fn driver_moves_a_car_along_a_straight_line() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let spawn = spline.start_pose().unwrap();
        let mut world = crate::World::new(crate::SurfaceMap::new()).unwrap();
        let car = world
            .add_vehicle(
                VehicleSpec::default(),
                Pose {
                    position: Vec3::new(spawn.position.x, 0.05, spawn.position.z),
                    orientation: spawn.orientation,
                },
            )
            .unwrap();
        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);

        for _ in 0..720 {
            let input = {
                let view = world.vehicle(car).unwrap();
                driver.update_view(view)
            };
            world.set_input(car, input).unwrap();
            world.step_exact(1.0 / 240.0).unwrap();
        }

        let snapshot = world.snapshot(car).unwrap();
        assert!(
            snapshot.reference_position.z < -10.0,
            "car did not follow the line: {snapshot:?}"
        );
        assert!(
            snapshot.reference_position.x.abs() < 1.5,
            "car wandered off the straight line: {snapshot:?}"
        );
        assert!(
            snapshot.forward_speed_mps > 3.0,
            "car did not accelerate: {snapshot:?}"
        );
    }

    /// 卡死脱困：动过一次之后踩着油门不动 2 s → 倒车（方向与航向误差反号）。
    #[test]
    fn a_car_that_cannot_move_reverses_to_free_itself() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);
        let moving = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            forward_speed_mps: 10.0,
            speed_mps: 10.0,
            ..VehicleSnapshot::default()
        };
        driver.update(&moving, &spec, tuning);

        let stuck = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            // 车头偏了约 30°：倒车时方向必须与航向误差反号。
            orientation: glam::Quat::from_rotation_y(0.5),
            ..VehicleSnapshot::default()
        };
        let mut reversed = None;
        // 240 Hz 步进：4 s 仿真。
        for _ in 0..(240 * 4) {
            let input = driver.update(&stuck, &spec, tuning);
            if input.throttle < 0.0 {
                reversed = Some(input);
                break;
            }
        }
        let input = reversed.expect("a car that cannot move must start reversing");
        assert!(driver.is_recovering());
        assert!(input.brake.abs() < 1.0e-6, "{input:?}");
        assert!(
            input.steering.abs() > 0.1,
            "reversing must steer against the heading error: {input:?}"
        );
    }

    /// 起步前的静止不算卡死：没动过的车不会一上来就倒车。
    #[test]
    fn a_car_that_never_moved_is_not_treated_as_stuck() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);
        let standing = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            ..VehicleSnapshot::default()
        };
        // 240 Hz 步进：3 s 仿真。
        for _ in 0..(240 * 3) {
            let input = driver.update(&standing, &spec, tuning);
            assert!(input.throttle >= 0.0, "standing start must not reverse");
        }
        assert!(!driver.is_recovering());
    }

    /// 车头朝反方向且还在动：宽限期之后必须先刹停。
    #[test]
    fn a_car_facing_the_wrong_way_brakes() {
        let spline = AiSpline::parse(&synthetic_straight_spline(200, 10.0, 30.0)).unwrap();
        let spec = VehicleSpec::default();
        let tuning = VehicleTuning::default();
        let mut driver = AiDriver::new(spline);
        driver.set_update_dt(1.0 / 240.0);
        let moving = VehicleSnapshot {
            reference_position: Vec3::new(0.0, 0.35, 0.0),
            forward_speed_mps: 10.0,
            speed_mps: 10.0,
            ..VehicleSnapshot::default()
        };
        driver.update(&moving, &spec, tuning);

        let backwards = VehicleSnapshot {
            orientation: glam::Quat::from_rotation_y(std::f32::consts::PI),
            ..moving
        };
        let mut braked = false;
        // 240 Hz 步进：3 s 仿真。
        for _ in 0..(240 * 3) {
            if driver.update(&backwards, &spec, tuning).brake > 0.9 {
                braked = true;
                break;
            }
        }
        assert!(braked, "a car driving the wrong way must be braked");
    }
}
/// QSS 诊断用的最高速（等于 `AiDriverTuning::default().max_speed_mps`）。
#[cfg(test)]
const QSS_MAX_SPEED_MPS: f32 = 90.0;

// -----------------------------------------------------------------------
// 准稳态（QSS）圈速诊断：把这条线的物理极限跑一遍，看规划器离极限有多远。
// 权威方法见 docs/architecture/architecture-overview.md「AI 司机与 AC 难度档」：反向刹车/横向
// 极限 + 正向动力极限，然后逐点取最小。
// -----------------------------------------------------------------------

#[test]
#[ignore = "reads the real Daytona line under mods/"]
fn qss_optimum_lap_time() {
    use std::path::PathBuf;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../mods/daytona_2017");
    let Some(module) = vettura_assets::TrackModule::load_layout(&root, "roadcourse").ok() else {
        eprintln!("skipping: mods/daytona_2017 not found");
        return;
    };
    let Some(line) = module.load_fast_lane().ok().flatten() else {
        eprintln!("skipping: no fast_lane.ai");
        return;
    };
    let spec = VehicleSpec::default();
    let lap = line.lap_length_m();
    let step = 2.0f32;
    let count = (lap / step) as usize;

    // 采样：里程、线速、该点带符号曲率、该点 bank 加成。
    let mut distance = Vec::with_capacity(count + 1);
    let mut line_speed = Vec::with_capacity(count + 1);
    let mut corner = Vec::with_capacity(count + 1);
    let mut normal = Vec::with_capacity(count + 1);
    for index in 0..=count {
        let along = index as f32 * step;
        distance.push(along);
        let sample = line.sample_at_distance(along).unwrap();
        line_speed.push(sample.speed_mps.unwrap_or(30.0).max(0.5));
        let curvature = line.max_curvature_between(along - step, along);
        corner.push(curvature);
        normal.push(
            line.extra(sample.index)
                .map(|extra| extra.normal)
                .filter(|value| value.length_squared() > 0.25)
                .unwrap_or(Vec3::Y),
        );
    }

    // 横向极限 + bank 加成，换算成弯速。
    let mut lateral = vec![0.0f32; count + 1];
    for index in 0..=count {
        let curvature = corner[index].abs();
        let radius = if curvature > 1.0e-4 {
            1.0 / curvature
        } else {
            f32::INFINITY
        };
        if !radius.is_finite() {
            lateral[index] = QSS_MAX_SPEED_MPS;
            continue;
        }
        let bank = bank_assist_mps2(
            road_right(
                normal[index],
                line.sample_at_distance(distance[index]).unwrap().tangent,
            ),
            corner[index],
        );
        let grip_at = |speed: f32| (lateral_limit_mps2(&spec, speed) + bank).max(2.0);
        let mut v = (grip_at(15.0) * radius).sqrt();
        for _ in 0..3 {
            v = (grip_at(v) * radius).sqrt();
        }
        lateral[index] = v.min(QSS_MAX_SPEED_MPS);
    }

    let lap_time = |limit: &[f32]| -> f32 {
        let mut total = 0.0;
        for &value in limit.iter().take(count) {
            let v = value.max(1.0);
            total += step / v;
        }
        total
    };
    let line_only = lap_time(&line_speed);
    let lateral_only = lap_time(&lateral);

    // 反向刹车包络 + 正向动力包络。
    let run_pass = |a_brake: f32, a_accel: f32| -> Vec<f32> {
        let mut brake = vec![0.0f32; count + 1];
        let mut accel = vec![0.0f32; count + 1];
        brake[count] = lateral[count];
        for index in (0..count).rev() {
            let v = lateral[index];
            let ahead = brake[index + 1];
            brake[index] = v.min((ahead * ahead + 2.0 * a_brake * step).sqrt());
        }
        accel[0] = brake[0].min(8.0);
        for index in 1..=count {
            let behind = accel[index - 1];
            accel[index] = brake[index]
                .min((behind * behind + 2.0 * a_accel * step).sqrt())
                .min(QSS_MAX_SPEED_MPS);
        }
        accel
    };

    println!(
        "[qss] lap={lap:.1} m, 线自身速度积分={line_only:.1} s, 纯横向极限={lateral_only:.1} s"
    );
    for (brake, accel) in [
        (6.0f32, 4.0f32),
        (8.0, 5.0),
        (10.0, 7.0),
        (12.0, 9.0),
        (15.0, 12.0),
    ] {
        let profile = run_pass(brake, accel);
        let total = lap_time(&profile);
        let top = profile.iter().cloned().fold(0.0f32, f32::max);
        println!("[qss] a_brake={brake:.0} a_accel={accel:.0} -> {total:.1} s (最高 {top:.1} m/s)");
    }
    println!("[qss] 当前 AI 实测圈速 ≈ 145.9 s（100 难度）/ 144.4 s（110 难度，Rust 回归）");
}

#[cfg(test)]
mod planner_probe {
    use super::*;
    use std::path::PathBuf;

    #[test]
    #[ignore]
    fn print_real_car_planner() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari");
        let spec = vettura_assets::CarFolder::open(&root)
            .unwrap()
            .vehicle_spec()
            .unwrap();
        println!(
            "mass={:.0} mu={:.2} ClA={:.2} brake_torque={:.0} front_share={:.2}",
            spec.mass_kg,
            spec.tyres.peak_friction,
            spec.aero.downforce_coeff,
            spec.brakes.max_torque_nm,
            spec.brakes.front_share,
        );
        println!(
            "planning_decel={:.2} m/s^2  base_lat={:.2} m/s^2",
            planning_decel_mps2(&spec, 0.0),
            lateral_limit_mps2(&spec, 0.0),
        );
        for speed in [10.0f32, 20.0, 30.0, 50.0, 70.0, 90.0] {
            println!(
                "  v={:4.0} m/s  lat_limit={:6.2} m/s^2 ({:.2} g)  decel={:5.2} m/s^2 ({:.2} g)",
                speed,
                lateral_limit_mps2(&spec, speed),
                lateral_limit_mps2(&spec, speed) / 9.81,
                planning_decel_mps2(&spec, speed),
                planning_decel_mps2(&spec, speed) / 9.81,
            );
        }
        println!(
            "heave front={} N/m preload={} m; rear={} N/m preload={} m",
            spec.heave_springs[0].spring_rate_n_per_m,
            spec.heave_springs[0].preload_m,
            spec.heave_springs[1].spring_rate_n_per_m,
            spec.heave_springs[1].preload_m,
        );
        println!(
            "arb front={} N/m rear={} N/m; springs front={} rear={}",
            spec.wheels[0].suspension.anti_roll_n_per_m,
            spec.wheels[2].suspension.anti_roll_n_per_m,
            spec.wheels[0].suspension.spring_rate_n_per_m,
            spec.wheels[2].suspension.spring_rate_n_per_m,
        );
    }
}
