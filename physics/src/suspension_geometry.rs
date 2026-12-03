//! 双叉臂悬架硬点几何解算。
//!
//! 坐标系：`+X` 右、`+Y` 上、`+Z` 前（右手系），原点在**每个车轮中心**。
//! [`WishboneHardpoints`] 的每个点都在这个「单角坐标系」里；左/右轮的点互为
//! 镜像（由调用方决定，见 [`CornerSide`]）。
//!
//! AC 的 `suspensions.ini` 用 `+X` 向车内、`+Y` 上、`+Z` 前，而且只给一侧；
//! 这个换算属于资产边界，放在 `vettura-assets` 里做，物理层不认识 AC 约定。
//!
//! 解算的是**运动学**，不是柔度：
//!
//! * 下摆臂与上摆臂各绕自己的车身铰轴（两个车身硬点连线）旋转，轮端球头随
//!   之画圆；
//! * 上摆臂转角由「立柱上下球头距离恒定」这一刚性约束解出（一维求根）；
//! * 立柱绕主销轴还剩一个自由度，由转向拉杆长度约束解出；后轴没有拉杆时
//!   取最小旋转（φ = 0）；
//! * 从解出的立柱姿态读出 camber / steer，从主销轴读出 KPI / caster 以及接
//!   地点的机械 trail / scrub；
//! * 前视/侧视瞬心给出侧倾中心高度与 anti-dive / anti-squat 的几何份额。
//!
//! 这里没有弹簧/减振器硬点——AC 没有发布它们，而且 AC 的弹簧刚度本来就在
//! 轮端，所以不需要 motion ratio。

use glam::{Quat, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// 摆臂/拉杆的最短有效长度，m。低于此认为硬点是坏的。
const MIN_LINK_M: f32 = 0.02;
/// 主销轴至少要有多少竖直分量，低于此认为硬点不可信。
const MIN_KINGPIN_UP: f32 = 0.35;
/// 摆臂转角的搜索范围，rad（约 ±40°，远超真实行程）。
const MAX_ARM_ANGLE: f32 = 0.7;
/// 一维求根的二分次数。
const BISECTION_STEPS: u32 = 48;
/// 求导用的摆臂转角步长，rad。
const DERIVATIVE_STEP: f32 = 0.02;
/// 前视瞬心的搜索上限，m。
///
/// 近似平行的摆臂（GT3 常见）会把瞬心推到几百米外，但「接触点—瞬心」连线
/// 在中线处的高度仍然稳定（就是一两条近平行线的斜率），所以上限放宽；真正
/// 的数值噪声由下面的 [-0.4, 0.8] m 高度闸门挡住。
const MAX_ROLL_CENTRE_IC_M: f32 = 2_000.0;
/// 侧视瞬心的搜索上限，m：2°~5° 的抗俯仰几何，瞬心本来就在几十上百米外。
const MAX_SIDE_VIEW_IC_M: f32 = 2_000.0;

/// 车轮在车上的哪一侧。
///
/// 只影响两个带符号的量：KPI / scrub 的「向内为正」约定，以及镜像时 `X` 的
/// 符号。camber / caster / trail 与侧别无关。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CornerSide {
    Left,
    Right,
}

impl CornerSide {
    /// 从车轮中心指向车内的 `X` 符号：左轮 `+1`，右轮 `-1`。
    pub const fn inboard_sign(self) -> f32 {
        match self {
            CornerSide::Left => 1.0,
            CornerSide::Right => -1.0,
        }
    }

    /// 从车轮中心指向车外的单位向量。
    pub const fn outboard(self) -> Vec3 {
        match self {
            CornerSide::Left => Vec3::NEG_X,
            CornerSide::Right => Vec3::X,
        }
    }
}

/// 一个角的 8 个悬架硬点，全部相对车轮中心，单位米。
///
/// 前 6 个是双叉臂必需的；`car_steer` / `tyre_steer` 是转向拉杆（后轴也常
/// 有 toe link），缺一个就当作没有拉杆处理。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WishboneHardpoints {
    /// 上摆臂前车身铰点。
    pub car_top_front: Vec3,
    /// 上摆臂后车身铰点。
    pub car_top_rear: Vec3,
    /// 下摆臂前车身铰点。
    pub car_bottom_front: Vec3,
    /// 下摆臂后车身铰点。
    pub car_bottom_rear: Vec3,
    /// 立柱上球头。
    pub tyre_top: Vec3,
    /// 立柱下球头。
    pub tyre_bottom: Vec3,
    /// 转向拉杆车身端（齿条端）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_steer: Option<Vec3>,
    /// 转向拉杆立柱端（转向节臂）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tyre_steer: Option<Vec3>,
}

impl WishboneHardpoints {
    /// 数据是否具备解算的最低条件：全部有限、量级合理、主销足够长。
    pub fn is_plausible(&self) -> bool {
        let points = [
            self.car_top_front,
            self.car_top_rear,
            self.car_bottom_front,
            self.car_bottom_rear,
            self.tyre_top,
            self.tyre_bottom,
        ];
        if !points
            .iter()
            .all(|point| point.is_finite() && point.length() < 1.5)
        {
            return false;
        }
        if let (Some(inner), Some(outer)) = (self.car_steer, self.tyre_steer) {
            if !inner.is_finite() || !outer.is_finite() {
                return false;
            }
            if inner.length() > 1.5 || outer.length() > 1.5 {
                return false;
            }
        }
        (self.tyre_top - self.tyre_bottom).length() >= MIN_LINK_M
    }

    /// 本角的转向拉杆长度，两端都齐才返回。
    pub fn tie_rod_length(&self) -> Option<f32> {
        let inner = self.car_steer?;
        let outer = self.tyre_steer?;
        let length = (outer - inner).length();
        (length >= MIN_LINK_M).then_some(length)
    }
}

/// 解算出的单角姿态。
#[derive(Debug, Clone, Copy)]
pub struct CornerPose {
    /// 车轮外倾，rad，正 = 顶部向外。
    pub camber_rad: f32,
    /// 车轮转角，rad，正 = 向左（逆时针俯视）。
    pub steer_rad: f32,
    /// 主销内倾，rad，正 = 顶部向内。
    pub kpi_rad: f32,
    /// 主销后倾，rad，正 = 顶部向后。
    pub caster_rad: f32,
    /// 机械拖距，m，正 = 主销接地点在接触点**前方**（自回正）。
    pub caster_trail_m: f32,
    /// 主销偏移距，m，正 = 主销接地点在接触点**内侧**。
    pub scrub_radius_m: f32,
    /// 轮心相对静置位置的位移，m。
    pub hub_offset_m: Vec3,
    /// 轮心竖直位移（压缩为正），m。
    pub hub_travel_m: f32,
}

/// 从硬点派生、可缓存进 `SuspensionSpec` 的几何量。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuspensionGeometry {
    /// 原始硬点，留给将来逐步解算的后端。
    pub hardpoints: WishboneHardpoints,
    pub side: CornerSide,
    /// 静置外倾，rad（AC 的 `STATIC_CAMBER`，正 = 顶部向外）。
    pub static_camber_rad: f32,
    /// 压缩时的外倾增量，rad/m（通常为负）。
    pub camber_gain_rad_per_m: f32,
    /// 外倾的二阶项，rad/m²。
    pub camber_curvature_rad_per_m2: f32,
    /// 静态主销后倾，rad。
    pub caster_rad: f32,
    /// 静态主销内倾，rad。
    pub kingpin_inclination_rad: f32,
    /// 静态机械拖距，m。
    pub caster_trail_m: f32,
    /// 静态主销偏移距，m。
    pub scrub_radius_m: f32,
    /// 颠簸转向，rad/m（正 = 压缩时向左）。
    pub bump_steer_rad_per_m: f32,
    /// 前视瞬心（相对轮心），`None` 表示两摆臂在 front view 里平行。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub front_view_ic: Option<Vec2>,
    /// 侧视瞬心相对接触点的仰角，rad（`None` 表示平行/数据退化）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub side_view_angle_rad: Option<f32>,
}

impl SuspensionGeometry {
    /// 压缩 `compression_m` 时的外倾，rad。
    pub fn camber_rad(&self, compression_m: f32) -> f32 {
        let c = if compression_m.is_finite() {
            compression_m.max(0.0)
        } else {
            0.0
        };
        self.static_camber_rad
            + self.camber_gain_rad_per_m * c
            + self.camber_curvature_rad_per_m2 * c * c
    }

    /// 侧倾中心高度，m（**相对地面**）：接触点—前视瞬心连线与中线的交点。
    ///
    /// `radius_m` 是静载半径，`centreline_x_m` 是中线在单角坐标系里的 `X`
    /// （左轮 `+track/2`，右轮 `-track/2`）。平行摆臂会得到接近 0 的值，负值
    /// 表示侧倾中心在地面以下——这在低车身赛车上真实存在，不是数据错误。
    pub fn roll_centre_height_m(&self, radius_m: f32, centreline_x_m: f32) -> Option<f32> {
        let ic = self.front_view_ic?;
        let radius = unit_radius(radius_m);
        let contact = Vec2::new(0.0, -radius);
        let dx = ic.x - contact.x;
        if !dx.is_finite() || dx.abs() < 1.0e-3 {
            return None;
        }
        let height = contact.y + (ic.y - contact.y) * (centreline_x_m - contact.x) / dx;
        let above_ground = height - contact.y;
        (above_ground.is_finite() && (-0.15..0.8).contains(&above_ground)).then_some(above_ground)
    }

    /// 几何上被悬架斜撑吃掉的载荷转移份额，`0..=0.5`。
    ///
    /// 侧视瞬心越高、越靠后，纵向力在摆臂里的竖直分量越大：anti-dive 与
    /// anti-squat 是同一个式子在前后轴上的两个名字。
    pub fn anti_pitch_fraction(&self, wheelbase_m: f32, cg_height_m: f32) -> Option<f32> {
        let angle = self.side_view_angle_rad?;
        let wheelbase = if wheelbase_m.is_finite() {
            wheelbase_m.max(0.5)
        } else {
            0.5
        };
        let cg = if cg_height_m.is_finite() {
            cg_height_m.clamp(0.15, 1.2)
        } else {
            0.15
        };
        let share = angle.tan() * wheelbase / cg;
        (share.is_finite() && share > 0.0).then(|| share.clamp(0.0, 0.5))
    }
}

fn unit_radius(radius_m: f32) -> f32 {
    if radius_m.is_finite() {
        radius_m.clamp(0.05, 0.6)
    } else {
        0.3
    }
}

/// 一个角的解算器。构造时就把两摆臂的铰轴、长度和静置姿态固化下来。
#[derive(Debug, Clone)]
pub struct CornerGeometry {
    hardpoints: WishboneHardpoints,
    side: CornerSide,
    static_camber_rad: f32,
    lower_origin: Vec3,
    lower_axis: Vec3,
    lower_rest: Vec3,
    upper_origin: Vec3,
    upper_axis: Vec3,
    upper_rest: Vec3,
    upper_separation_m: f32,
    tie_rod: Option<(Vec3, Vec3, f32)>,
    rest_kingpin: Vec3,
    rest_spin: Vec3,
    rest_forward: Vec3,
    rest_up: Vec3,
    front_view_ic: Option<Vec2>,
    side_view_ic: Option<Vec2>,
}

impl CornerGeometry {
    /// 从硬点构解算器。数据退化（摆臂共点、主销水平、静置约束无解）返回 `None`。
    pub fn new(
        hardpoints: WishboneHardpoints,
        side: CornerSide,
        static_camber_rad: f32,
    ) -> Option<Self> {
        if !hardpoints.is_plausible() {
            return None;
        }
        let static_camber_rad = if static_camber_rad.is_finite() {
            static_camber_rad.clamp(-0.35, 0.35)
        } else {
            0.0
        };

        let (lower_origin, lower_axis, lower_rest) = arm(
            hardpoints.car_bottom_front,
            hardpoints.car_bottom_rear,
            hardpoints.tyre_bottom,
        )?;
        let (upper_origin, upper_axis, upper_rest) = arm(
            hardpoints.car_top_front,
            hardpoints.car_top_rear,
            hardpoints.tyre_top,
        )?;

        let rest_kingpin = (hardpoints.tyre_top - hardpoints.tyre_bottom).normalize_or_zero();
        if rest_kingpin.y < MIN_KINGPIN_UP {
            return None;
        }
        let rest_spin = rest_spin_axis(side, static_camber_rad)?;
        let rest_forward = perpendicular_forward(rest_spin)?;
        let mut rest_up = rest_forward.cross(rest_spin).normalize_or_zero();
        if rest_up.y < 0.0 {
            rest_up = -rest_up;
        }
        if rest_up.length_squared() < 0.5 {
            return None;
        }

        let tie_rod = match (
            hardpoints.car_steer,
            hardpoints.tyre_steer,
            hardpoints.tie_rod_length(),
        ) {
            (Some(inner), Some(outer), Some(length)) => Some((inner, outer, length)),
            _ => None,
        };

        let upper_separation_m = (hardpoints.tyre_top - hardpoints.tyre_bottom).length();
        let mut geometry = Self {
            hardpoints,
            side,
            static_camber_rad,
            lower_origin,
            lower_axis,
            lower_rest,
            upper_origin,
            upper_axis,
            upper_rest,
            upper_separation_m,
            tie_rod,
            rest_kingpin,
            rest_spin,
            rest_forward,
            rest_up,
            front_view_ic: None,
            side_view_ic: None,
        };
        geometry.front_view_ic = geometry.instant_centre(View::Front);
        geometry.side_view_ic = geometry.instant_centre(View::Side);
        geometry.solve(0.0, 0.3)?;
        Some(geometry)
    }

    pub fn hardpoints(&self) -> &WishboneHardpoints {
        &self.hardpoints
    }

    pub fn side(&self) -> CornerSide {
        self.side
    }

    /// 在给定的下摆臂转角（rad）下解出整个角。`radius_m` 只用于 trail/scrub。
    pub fn solve(&self, lower_angle: f32, radius_m: f32) -> Option<CornerPose> {
        let angle = if lower_angle.is_finite() {
            lower_angle.clamp(-MAX_ARM_ANGLE, MAX_ARM_ANGLE)
        } else {
            0.0
        };
        let lower = rotate_about(self.lower_rest, self.lower_origin, self.lower_axis, angle);
        let upper = self.solve_upper(lower)?;
        let kingpin = (upper - lower).normalize_or_zero();
        if kingpin.y < MIN_KINGPIN_UP {
            return None;
        }
        let align = Quat::from_rotation_arc(self.rest_kingpin, kingpin);
        let tie_angle = self.solve_tie_rod(lower, kingpin, align).unwrap_or(0.0);
        let rotation = Quat::from_axis_angle(kingpin, tie_angle) * align;

        let spin = (rotation * self.rest_spin).normalize_or_zero();
        let forward = (rotation * self.rest_forward).normalize_or_zero();
        let up = (rotation * self.rest_up).normalize_or_zero();
        let hub = lower + rotation * (Vec3::ZERO - self.lower_rest);

        let camber_rad = -spin.y.clamp(-1.0, 1.0).asin();
        let steer_rad = (-forward.x).atan2(forward.z);

        let radius = unit_radius(radius_m);
        let contact = hub - up * radius;
        let inboard = self.side.inboard_sign();
        let (caster_trail_m, scrub_radius_m) =
            kingpin_ground_offsets(lower, kingpin, contact, inboard);

        Some(CornerPose {
            camber_rad,
            steer_rad,
            kpi_rad: (kingpin.x * inboard).atan2(kingpin.y),
            caster_rad: (-kingpin.z).atan2(kingpin.y),
            caster_trail_m,
            scrub_radius_m,
            hub_offset_m: hub,
            hub_travel_m: hub.y,
        })
    }

    /// 解出轮心竖直位移等于 `travel_m`（压缩为正）的姿态。
    ///
    /// 先在整个摆臂行程里扫一遍找「位移跨过目标」的区间（两端可能有解不出
    /// 的极端姿态），再二分。区间取离静置最近的那个，避免跳到另一支解。
    pub fn solve_at_travel(&self, travel_m: f32, radius_m: f32) -> Option<CornerPose> {
        let travel = if travel_m.is_finite() {
            travel_m.clamp(-0.12, 0.12)
        } else {
            0.0
        };
        let samples = 80u32;
        let mut bracket: Option<(f32, f32, f32, f32)> = None;
        let mut previous: Option<(f32, f32)> = None;
        for index in 0..=samples {
            let angle = -MAX_ARM_ANGLE + 2.0 * MAX_ARM_ANGLE * index as f32 / samples as f32;
            let Some(pose) = self.solve(angle, radius_m) else {
                previous = None;
                continue;
            };
            let value = pose.hub_travel_m - travel;
            if value == 0.0 {
                return Some(pose);
            }
            if let Some((previous_angle, previous_value)) = previous
                && previous_value.signum() != value.signum()
            {
                let midpoint = 0.5 * (previous_angle + angle);
                if bracket.is_none_or(|(best_mid, ..)| midpoint.abs() < best_mid.abs()) {
                    bracket = Some((midpoint, previous_angle, previous_value, angle));
                }
            }
            previous = Some((angle, value));
        }
        let (_, mut low, mut f_low, mut high) = bracket?;
        for _ in 0..BISECTION_STEPS {
            let mid = 0.5 * (low + high);
            let f_mid = self.solve(mid, radius_m)?.hub_travel_m - travel;
            if f_mid.signum() == f_low.signum() {
                low = mid;
                f_low = f_mid;
            } else {
                high = mid;
            }
        }
        self.solve(0.5 * (low + high), radius_m)
    }

    /// 把几何派生量打包成可缓存的 [`SuspensionGeometry`]。
    ///
    /// 求导在摆臂转角空间做，再除以 `d(轮心高度)/d(转角)` 换成「每米压缩」，
    /// 这样只需要三次解算。
    pub fn derive(&self, radius_m: f32) -> Option<SuspensionGeometry> {
        let rest = self.solve(0.0, radius_m)?;
        let low = self.solve(-DERIVATIVE_STEP, radius_m)?;
        let high = self.solve(DERIVATIVE_STEP, radius_m)?;

        let travel_slope = 0.5 * (high.hub_travel_m - low.hub_travel_m) / DERIVATIVE_STEP;
        if !travel_slope.is_finite() || travel_slope.abs() < 5.0e-3 {
            return None;
        }
        let camber_slope = 0.5 * (high.camber_rad - low.camber_rad) / DERIVATIVE_STEP;
        let camber_gain = camber_slope / travel_slope;
        let camber_second = (high.camber_rad + low.camber_rad - 2.0 * rest.camber_rad)
            / (DERIVATIVE_STEP * DERIVATIVE_STEP);
        let camber_curvature = 0.5 * camber_second / (travel_slope * travel_slope);
        let bump_steer = if self.tie_rod.is_some() {
            let raw = 0.5 * (high.steer_rad - low.steer_rad) / DERIVATIVE_STEP / travel_slope;
            // 只做限幅，不因它否掉整套几何：bump steer 取决于拉杆与转向节臂
            // 的配合，差的车能到 1 rad/m；外倾/主销/侧倾中心仍然是可信的。
            if raw.is_finite() {
                raw.clamp(-0.4, 0.4)
            } else {
                0.0
            }
        } else {
            // 没有转向拉杆就没有约束 toe 的第二条链路：立柱绕主销的角由最小
            // 旋转给出，那个「bump steer」是姿态约定的产物，不是几何。
            0.0
        };

        if !camber_gain.is_finite()
            || camber_gain.abs() > 8.0
            || !camber_curvature.is_finite()
            || camber_curvature.abs() > 60.0
        {
            return None;
        }
        if rest.caster_rad.abs() > 0.55
            || rest.kpi_rad.abs() > 0.55
            || rest.caster_trail_m.abs() > 0.2
            || rest.scrub_radius_m.abs() > 0.2
        {
            return None;
        }

        let side_view_angle_rad = self
            .side_view_ic
            .map(|ic| {
                let contact = Vec2::new(0.0, -unit_radius(radius_m));
                let dz = ic.x - contact.x;
                if dz.abs() < 0.05 {
                    f32::NAN
                } else {
                    (ic.y - contact.y).atan2(dz.abs())
                }
            })
            .filter(|angle| angle.is_finite() && angle.abs() < 1.0);

        Some(SuspensionGeometry {
            hardpoints: self.hardpoints.clone(),
            side: self.side,
            static_camber_rad: self.static_camber_rad,
            camber_gain_rad_per_m: camber_gain,
            camber_curvature_rad_per_m2: camber_curvature,
            caster_rad: rest.caster_rad,
            kingpin_inclination_rad: rest.kpi_rad,
            caster_trail_m: rest.caster_trail_m,
            scrub_radius_m: rest.scrub_radius_m,
            bump_steer_rad_per_m: bump_steer,
            front_view_ic: self
                .front_view_ic
                .filter(|ic| ic.length() < MAX_ROLL_CENTRE_IC_M),
            side_view_angle_rad,
        })
    }

    fn solve_upper(&self, lower: Vec3) -> Option<Vec3> {
        let f = |angle: f32| {
            let upper = rotate_about(self.upper_rest, self.upper_origin, self.upper_axis, angle);
            (upper - lower).length_squared() - self.upper_separation_m * self.upper_separation_m
        };
        let mut best: Option<(f32, f32, f32, f32)> = None;
        let samples = 96u32;
        let mut previous_angle = -MAX_ARM_ANGLE;
        let mut previous = f(previous_angle);
        for index in 1..=samples {
            let angle = -MAX_ARM_ANGLE + 2.0 * MAX_ARM_ANGLE * index as f32 / samples as f32;
            let value = f(angle);
            if value == 0.0 {
                return Some(rotate_about(
                    self.upper_rest,
                    self.upper_origin,
                    self.upper_axis,
                    angle,
                ));
            }
            if previous == 0.0 || previous.signum() != value.signum() {
                let midpoint = 0.5 * (previous_angle + angle);
                if best.is_none_or(|(best_mid, ..)| midpoint.abs() < best_mid.abs()) {
                    best = Some((midpoint, previous_angle, previous, angle));
                }
            }
            previous_angle = angle;
            previous = value;
        }
        let (_, mut low, mut f_low, mut high) = best?;
        if f_low == 0.0 {
            return Some(rotate_about(
                self.upper_rest,
                self.upper_origin,
                self.upper_axis,
                low,
            ));
        }
        for _ in 0..BISECTION_STEPS {
            let mid = 0.5 * (low + high);
            let f_mid = f(mid);
            if f_mid == 0.0 {
                return Some(rotate_about(
                    self.upper_rest,
                    self.upper_origin,
                    self.upper_axis,
                    mid,
                ));
            }
            if f_mid.signum() == f_low.signum() {
                low = mid;
                f_low = f_mid;
            } else {
                high = mid;
            }
        }
        Some(rotate_about(
            self.upper_rest,
            self.upper_origin,
            self.upper_axis,
            0.5 * (low + high),
        ))
    }

    fn solve_tie_rod(&self, lower: Vec3, kingpin: Vec3, align: Quat) -> Option<f32> {
        let (inner, outer, length) = self.tie_rod?;
        let offset = align * (outer - self.lower_rest);
        let f = |angle: f32| {
            let point = lower + Quat::from_axis_angle(kingpin, angle) * offset;
            (point - inner).length_squared() - length * length
        };
        let mut best: Option<(f32, f32, f32, f32)> = None;
        let samples = 96u32;
        let mut previous_angle = -MAX_ARM_ANGLE;
        let mut previous = f(previous_angle);
        for index in 1..=samples {
            let angle = -MAX_ARM_ANGLE + 2.0 * MAX_ARM_ANGLE * index as f32 / samples as f32;
            let value = f(angle);
            if value == 0.0 {
                return Some(angle);
            }
            if previous == 0.0 || previous.signum() != value.signum() {
                let midpoint = 0.5 * (previous_angle + angle);
                if best.is_none_or(|(best_mid, ..)| midpoint.abs() < best_mid.abs()) {
                    best = Some((midpoint, previous_angle, previous, angle));
                }
            }
            previous_angle = angle;
            previous = value;
        }
        let (_, mut low, mut f_low, mut high) = best?;
        for _ in 0..BISECTION_STEPS {
            let mid = 0.5 * (low + high);
            let value = f(mid);
            if value == 0.0 {
                return Some(mid);
            }
            if value.signum() == f_low.signum() {
                low = mid;
                f_low = value;
            } else {
                high = mid;
            }
        }
        Some(0.5 * (low + high))
    }

    /// 前视 / 侧视瞬心（相对轮心）。
    ///
    /// 两个视图用的不是同一条线，这是教科书里的两份画法：
    ///
    /// * **前视**（侧倾中心）：把摆臂画成「车身铰点 → 轮端球头」的直线，两条
    ///   延长线的交点就是瞬心（Milliken《Race Car Vehicle Dynamics》第 17 章）。
    ///   车身两个铰点在视图里几乎重合（AC 常见：只差 Z），取前铰点投影即可。
    /// * **侧视**（anti-dive / anti-squat）：用摆臂**铰轴**（两个车身铰点的连
    ///   线）在侧视里的投影。纵向铰轴不产生抗俯仰——轴水平时两条线平行，瞬心
    ///   在无穷远，份额为 0；只有前铰点比后铰点高/低时才有几何抗俯仰。
    fn instant_centre(&self, view: View) -> Option<Vec2> {
        match view {
            View::Front => {
                let lower = swing_line(self.hardpoints.car_bottom_front, self.lower_rest)?;
                let upper = swing_line(self.hardpoints.car_top_front, self.upper_rest)?;
                intersect(lower, upper, MAX_ROLL_CENTRE_IC_M)
            }
            View::Side => {
                let lower = axis_line(
                    self.hardpoints.car_bottom_front,
                    self.hardpoints.car_bottom_rear,
                )?;
                let upper = axis_line(self.hardpoints.car_top_front, self.hardpoints.car_top_rear)?;
                intersect(lower, upper, MAX_SIDE_VIEW_IC_M)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum View {
    Front,
    Side,
}

fn project(point: Vec3, view: View) -> Vec2 {
    match view {
        View::Front => Vec2::new(point.x, point.y),
        View::Side => Vec2::new(point.z, point.y),
    }
}

fn swing_line(pivot: Vec3, joint: Vec3) -> Option<(Vec2, Vec2)> {
    let direction = (project(joint, View::Front) - project(pivot, View::Front)).normalize_or_zero();
    if direction == Vec2::ZERO {
        return None;
    }
    Some((project(joint, View::Front), direction))
}

fn axis_line(front: Vec3, rear: Vec3) -> Option<(Vec2, Vec2)> {
    let direction = (project(rear, View::Side) - project(front, View::Side)).normalize_or_zero();
    if direction == Vec2::ZERO {
        return None;
    }
    Some((project(front, View::Side), direction))
}

fn intersect(first: (Vec2, Vec2), second: (Vec2, Vec2), max_distance_m: f32) -> Option<Vec2> {
    let determinant = first.1.perp_dot(second.1);
    if determinant.abs() < 1.0e-6 {
        return None;
    }
    let t = (second.0 - first.0).perp_dot(second.1) / determinant;
    let point = first.0 + first.1 * t;
    (point.is_finite() && point.length() < max_distance_m).then_some(point)
}

fn arm(front: Vec3, rear: Vec3, joint: Vec3) -> Option<(Vec3, Vec3, Vec3)> {
    let axis = rear - front;
    if axis.length() < MIN_LINK_M {
        return None;
    }
    if (joint - front).length() < MIN_LINK_M {
        return None;
    }
    Some((front, axis.normalize(), joint))
}

fn rotate_about(point: Vec3, origin: Vec3, axis: Vec3, angle: f32) -> Vec3 {
    if angle.abs() < 1.0e-9 {
        return point;
    }
    origin + Quat::from_axis_angle(axis, angle) * (point - origin)
}

/// 静置时的车轮自转轴：指向车外，带 `static_camber_rad` 的外倾。
///
/// 不强行对主销正交——真实转向节的自转轴与主销本来就有一个小夹角（由转向节
/// 设计决定）。把它钉成垂直会把 KPI 折进外倾，静置外倾就不再是作者给的值。
fn rest_spin_axis(side: CornerSide, static_camber_rad: f32) -> Option<Vec3> {
    let outboard = side.outboard();
    let tilted = outboard * static_camber_rad.cos() - Vec3::Y * static_camber_rad.sin();
    let spin = tilted.normalize_or_zero();
    (spin.length_squared() > 0.5).then_some(spin)
}

/// 车轮前向：与自转轴垂直，取 +Z 一侧。
fn perpendicular_forward(spin: Vec3) -> Option<Vec3> {
    let candidate = Vec3::Z - spin * spin.z;
    let forward = candidate.normalize_or_zero();
    (forward.length_squared() > 0.5).then_some(forward)
}

/// 主销轴与地面的交点相对接触点的纵向/横向偏移。
fn kingpin_ground_offsets(
    lower: Vec3,
    kingpin: Vec3,
    contact: Vec3,
    inboard_sign: f32,
) -> (f32, f32) {
    if kingpin.y.abs() < 1.0e-4 {
        return (0.0, 0.0);
    }
    let t = (contact.y - lower.y) / kingpin.y;
    let ground = lower + kingpin * t;
    let trail = ground.z - contact.z;
    let scrub = (ground.x - contact.x) * inboard_sign;
    (
        if trail.is_finite() { trail } else { 0.0 },
        if scrub.is_finite() { scrub } else { 0.0 },
    )
}
