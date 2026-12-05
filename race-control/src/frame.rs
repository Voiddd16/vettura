//! 求值器的输入：**事实**，不含任何结论。
//!
//! 客户端和服务端喂同一份 `TickFrame`，必须得到同一份判罚。因此这里只有裸数据：
//! 位置、速度、出界轮数、进站线进度、碰撞冲量。凡是「怎么解释」都在 `detect` 里，
//! 凡是「怎么判」都在规则集里。
//!
//! 两条约定，改之前先想清楚：
//!
//! 1. **时间只有 tick**。`speed * dt` 这种累加会让变帧长和固定步进算出不同的罚单；
//!    这里唯一的时间来源是 `tick`，秒数一律 `tick / tick_hz` 现算。
//! 2. **单位带后缀**。`_m` / `_mps` / `_kmh` / `_s`，不写裸数字。

/// 车辆编号。用 `u16` 而不是 `usize`，因为快照和上传都要紧凑。
pub type CarId = u16;

/// 一辆车在一个 tick 的事实。
#[derive(Clone, Debug, PartialEq)]
pub struct CarFrame {
    pub car: CarId,
    /// 已完成圈数。
    pub lap: u32,
    /// **自起跑起累计**行驶距离，米。单调递增，所以两车相减就是真实间距，
    /// 跨圈也不用特殊处理。
    pub progress_m: f64,
    /// 世界坐标，米（只用到水平面）。
    pub position_m: [f64; 3],
    /// 车头朝向，水平单位向量 `(x, z)`。
    pub forward: [f64; 2],
    /// 速度标量，m/s。
    pub speed_mps: f64,
    /// 相对中心线横向偏移，米（左正右负）。
    pub lateral_m: f64,
    /// 车道半宽，米。两车半宽之和就是「并排」的横向门槛。
    pub half_width_m: f64,
    /// 四轮里有几个不在赛道上（`0..=4`）。判定用的是「四轮出界」。
    pub wheels_off: u8,
    pub in_pit: bool,
    /// 进站线进度，`0..=1`。不在维修区时无意义。
    pub pit_progress: f64,
    /// 赛道分段编号，用于「多个区段同时有事故」。
    pub sector: u8,
    pub retired: bool,
    /// 当前位置是否在赛道的「白线区」内（`zones = "authored"` 时才看它）。
    ///
    /// 由调用方按 `<layout>/data/limit_zones.ini` 填；没有分区数据的赛道
    /// 不允许使用 `authored`。
    ///
    /// 赛道没标注时调用方保持默认 `true`，等价于「全程判」——不会因为缺数据
    /// 变成「一律不判」。
    pub limit_zone: bool,
}

impl Default for CarFrame {
    fn default() -> Self {
        Self {
            car: 0,
            lap: 0,
            progress_m: 0.0,
            position_m: [0.0; 3],
            forward: [0.0, -1.0],
            speed_mps: 0.0,
            lateral_m: 0.0,
            half_width_m: 1.0,
            wheels_off: 0,
            in_pit: false,
            pit_progress: 0.0,
            sector: 0,
            retired: false,
            limit_zone: true,
        }
    }
}

impl CarFrame {
    pub fn new(car: CarId) -> Self {
        Self {
            car,
            ..Self::default()
        }
    }

    pub fn kmh(&self) -> f64 {
        self.speed_mps * 3.6
    }

    pub fn all_wheels_off(&self) -> bool {
        self.wheels_off >= 4
    }
}

/// 一次车辆之间的接触，由物理层给出。
///
/// 只报「碰到了、有多重」，**不报谁的责任**——责任在 `detect` 里按 `fault` 规则归因，
/// 因为同一份碰撞在不同赛规下可能是后车全责，也可能不判。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    pub a: CarId,
    pub b: CarId,
    /// 严重度 `0..=1`（相对速度与冲量归一化）。
    pub severity: f64,
}

/// 一个 tick 的全部输入。
#[derive(Clone, Debug, Default)]
pub struct TickFrame {
    /// 单调递增的 tick 序号，从 0 开始。回退的帧会被忽略。
    pub tick: u64,
    /// 是否已过发车信号。抢跑判定只在 `false` 时生效。
    pub racing: bool,
    pub cars: Vec<CarFrame>,
    pub contacts: Vec<Contact>,
}

impl TickFrame {
    pub fn time_s(&self, tick_hz: u32) -> f64 {
        self.tick as f64 / f64::from(tick_hz)
    }

    pub fn car(&self, car: CarId) -> Option<&CarFrame> {
        self.cars.iter().find(|frame| frame.car == car)
    }
}

/// 水平面距离，米。
pub(crate) fn distance_m(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dx = a[0] - b[0];
    let dz = a[2] - b[2];
    (dx * dx + dz * dz).sqrt()
}

/// 水平面内 `from → to` 的单位方向；重合时返回零向量。
pub(crate) fn direction(from: [f64; 3], to: [f64; 3]) -> [f64; 2] {
    let dx = to[0] - from[0];
    let dz = to[2] - from[2];
    let length = (dx * dx + dz * dz).sqrt();
    if length < 1e-6 {
        [0.0, 0.0]
    } else {
        [dx / length, dz / length]
    }
}

pub(crate) fn dot2(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
