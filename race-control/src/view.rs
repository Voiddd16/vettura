//! 求值器的输出：**结论**，给 HUD、给录像、给服务端。
//!
//! 这里是客户端与服务端之间唯一要序列化的形状，所以：
//!
//! - 不含任何自然语言文案。`EventKind` 是结构化的，文案由客户端 `I18n` 组装
//!   （硬编码英文串是旧实现的债，见 `docs/plans/race-control.md` §7）；
//! - 数值都带单位后缀，时间是 tick（客户端自己按 `tick_hz` 换算显示）；
//! - `name` 不进来，展示名在规则集里，客户端按 `event` id 查。
//!
//! `RaceView` 是**派生视图**：每次 `view()` 现算名次，不持有第二份真相。

use serde::{Deserialize, Serialize};

use crate::frame::CarId;
use crate::penalty::{PenaltyKind, PenaltyStatus};
use crate::ruleset::{FlagKind, OrderKind, SessionKind};

/// 会话阶段。`Formation` 是发车前（暖胎圈/编队），`Racing` 是绿旗。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionPhase {
    #[default]
    Formation,
    Racing,
    Vsc,
    VscEnding,
    Red,
    Chequered,
}

impl SessionPhase {
    /// 是否处于全场限速（VSC / 红旗）。
    pub fn limits_speed(self) -> bool {
        matches!(self, Self::Vsc | Self::VscEnding | Self::Red)
    }

    /// 是否已经不再正常比赛。
    pub fn stopped(self) -> bool {
        matches!(self, Self::Red | Self::Chequered)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SessionView {
    /// 会话类型（练习 / 排位 / 正赛 / 冲刺）。
    pub kind: SessionKind,
    pub phase: SessionPhase,
    /// 全场旗（黄/双黄/红）。蓝旗是**按车**的，见 [`CarView::flag`]。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flag: Option<FlagKind>,
    /// 全场限速，m/s。`None` = 不限。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed_limit_mps: Option<f64>,
    /// 绿旗至今的秒数（编队圈不计）。HUD 的计时器用它，不用 tick。
    #[serde(default)]
    pub elapsed_s: f64,
    /// 计时会话的总时长，秒。`None` = 不限时（圈赛）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_s: Option<f64>,
    /// 计时会话剩余秒数。`None` = 不限时或还没发车。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remaining_s: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PenaltyView {
    pub kind: PenaltyKind,
    /// 规则集里的事件 id，客户端据此查展示名。
    pub event: String,
    pub issued_lap: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub deadline_lap: Option<u32>,
    pub status: PenaltyStatus,
}

/// 一辆车对外的赛会状态。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CarView {
    pub car: CarId,
    /// 当前名次，从 1 开始。
    pub position: u32,
    pub lap: u32,
    /// 上一圈用时，秒。跨圈之前为 `None`。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_lap_s: Option<f64>,
    /// 本场最快圈，秒。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best_lap_s: Option<f64>,
    /// 上一圈是否有效（排位赛被删掉的圈要标出来）。
    pub last_lap_valid: bool,
    /// 蓝旗（只对这台车有效）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub flag: Option<FlagKind>,
    /// 赛会指令：让车 / 进站服罚。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<OrderKind>,
    /// 结算时会加到完赛时间上的秒数（含超期未服转成的加时）。
    pub pending_time_s: f64,
    pub lap_invalid: bool,
    pub retired: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub finish_time_s: Option<f64>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub penalties: Vec<PenaltyView>,
}

/// 一条结构化事件。客户端按 `kind` + `event` 组装文案，服务端直接落库。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RaceEvent {
    pub tick: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub car: Option<CarId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub other: Option<CarId>,
    #[serde(flatten)]
    pub kind: EventKind,
    /// 附带数值：出界净收益（秒）、碰撞严重度、限速（m/s）等，按 `kind` 解释。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventKind {
    /// 规则集里某个事件被检出（区别于「被罚」，用于解释判罚依据）。
    Incident {
        event: String,
    },
    Penalty {
        event: String,
        penalty: PenaltyKind,
    },
    Served {
        event: String,
        penalty: PenaltyKind,
    },
    Expired {
        event: String,
        penalty: PenaltyKind,
    },
    Flag {
        flag: FlagKind,
        raised: bool,
    },
    Phase {
        phase: SessionPhase,
    },
    Order {
        order: OrderKind,
    },
    LapInvalid,
    Retired,
    Finish {
        position: u32,
    },
}

/// 名次表的一行。用于分类重排，也用于 HUD 的排行榜。
#[derive(Clone, Debug, PartialEq)]
pub struct Standing {
    pub car: CarId,
    pub position: u32,
    pub lap: u32,
    pub progress_m: f64,
    pub retired: bool,
    /// 冲线时刻，秒（未冲线为 `None`）。
    pub finish_time_s: Option<f64>,
    /// 未服罚时（结算时加到完赛时间上）。
    pub pending_time_s: f64,
    /// 冲线顺序（1 起），未冲线为 `None`。
    pub finish_order: Option<u32>,
    /// 上一圈用时，秒。
    pub last_lap_s: Option<f64>,
    /// 本场最快**有效**圈，秒。
    pub best_lap_s: Option<f64>,
    /// 上一圈是否有效（排位赛删掉的圈要标出来）。
    pub last_lap_valid: bool,
}

impl Standing {
    /// 修正后完赛时间：冲线时间 + 未服罚时。
    pub fn corrected_time_s(&self) -> Option<f64> {
        self.finish_time_s.map(|time| time + self.pending_time_s)
    }
}

/// 一个 tick 的完整对外视图。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RaceView {
    pub tick: u64,
    pub session: SessionView,
    pub cars: Vec<CarView>,
}

impl RaceView {
    pub fn car(&self, car: CarId) -> Option<&CarView> {
        self.cars.iter().find(|view| view.car == car)
    }
}
