//! 判罚种类与它的文本写法。
//!
//! 规则文件里写成字符串（`"time:5"`、`"drive_through"`），代码里是枚举。
//! 文本形式是**稳定的对外契约**：它是规则文件的语法，也是摘要的输入，
//! 所以 `Display` 与 `FromStr` 必须严格互逆（有测试守着）。

use std::fmt;
use std::str::FromStr;

use serde::de::{self, Deserializer};
use serde::ser::Serializer;
use serde::{Deserialize, Serialize};

use crate::frame::CarId;
use crate::ruleset::PenaltyServingRules;
use crate::view::PenaltyView;

/// 一条判罚的「种类」，不含生命周期（服刑状态在后续的 `PenaltyTicket` 里）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PenaltyKind {
    /// 这一档不罚（用于在某个赛事里关掉阶梯的某一级）。
    None,
    /// 只计数并提示，不加时。
    Warning,
    /// 加时，秒。
    Time(f32),
    /// 下一次经过维修区即消费。
    DriveThrough,
    /// 维修区车位停稳 N 秒。
    StopGo(f32),
    /// 发车格后退 N 位（排位赛，预留）。
    GridDrop(u8),
    /// 取消资格（预留）。
    Disqualify,
}

impl PenaltyKind {
    /// 结算时真正加到完赛时间上的秒数；其它种类返回 0。
    pub fn time_seconds(self) -> f32 {
        match self {
            Self::Time(seconds) => seconds.max(0.0),
            _ => 0.0,
        }
    }

    /// 是否需要在赛道上/维修区「服刑」，而不是直接结算。
    pub fn needs_serving(self) -> bool {
        matches!(self, Self::DriveThrough | Self::StopGo(_))
    }

    pub fn is_none(self) -> bool {
        matches!(self, Self::None)
    }
}

impl fmt::Display for PenaltyKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::None => f.write_str("none"),
            Self::Warning => f.write_str("warning"),
            Self::Time(seconds) => write!(f, "time:{seconds}"),
            Self::DriveThrough => f.write_str("drive_through"),
            Self::StopGo(seconds) => write!(f, "stop_go:{seconds}"),
            Self::GridDrop(places) => write!(f, "grid_drop:{places}"),
            Self::Disqualify => f.write_str("disqualify"),
        }
    }
}

impl FromStr for PenaltyKind {
    type Err = ParsePenaltyError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let text = text.trim();
        let (head, value) = match text.split_once(':') {
            Some((head, value)) => (head.trim(), Some(value.trim())),
            None => (text, None),
        };
        let head = head.to_ascii_lowercase();
        match head.as_str() {
            "none" => no_value(text, value, Self::None),
            "warning" => no_value(text, value, Self::Warning),
            "drive_through" | "drive-through" | "drivethrough" | "dt" => {
                no_value(text, value, Self::DriveThrough)
            }
            "disqualify" | "dsq" => no_value(text, value, Self::Disqualify),
            "time" => Ok(Self::Time(seconds(text, value)?)),
            "stop_go" | "stop-go" | "stopgo" => Ok(Self::StopGo(seconds(text, value)?)),
            "grid_drop" | "grid-drop" | "griddrop" => Ok(Self::GridDrop(places(text, value)?)),
            _ => Err(ParsePenaltyError::Unknown(text.to_owned())),
        }
    }
}

fn no_value(
    text: &str,
    value: Option<&str>,
    kind: PenaltyKind,
) -> Result<PenaltyKind, ParsePenaltyError> {
    if value.is_some() {
        return Err(ParsePenaltyError::UnexpectedValue(text.to_owned()));
    }
    Ok(kind)
}

fn seconds(text: &str, value: Option<&str>) -> Result<f32, ParsePenaltyError> {
    let value = value.ok_or_else(|| ParsePenaltyError::MissingValue(text.to_owned()))?;
    let parsed: f32 = value
        .parse()
        .map_err(|_| ParsePenaltyError::BadValue(text.to_owned()))?;
    if !parsed.is_finite() || parsed < 0.0 {
        return Err(ParsePenaltyError::BadValue(text.to_owned()));
    }
    Ok(parsed)
}

fn places(text: &str, value: Option<&str>) -> Result<u8, ParsePenaltyError> {
    let value = value.ok_or_else(|| ParsePenaltyError::MissingValue(text.to_owned()))?;
    value
        .parse()
        .map_err(|_| ParsePenaltyError::BadValue(text.to_owned()))
}

/// 一条罚单的状态。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PenaltyStatus {
    /// 已开单，尚未完成（加时罚单在结算时才算完成，所以会一直停在这里）。
    Pending,
    /// 已经在维修区服完（drive-through / stop-go）。
    Served,
    /// 超过期限没服，已转成加时。
    Expired,
    /// 警告：只计数，不需要服。
    Noted,
}

/// 一条罚单。`PenaltyKind` 只描述「罚什么」，这里补上「什么时候开的、什么时候到期」。
#[derive(Clone, Debug, PartialEq)]
pub struct PenaltyTicket {
    pub id: u32,
    pub car: CarId,
    /// 规则集里的事件 id，用于回溯「为什么罚」。
    pub event: String,
    pub kind: PenaltyKind,
    pub issued_tick: u64,
    pub issued_lap: u32,
    /// 必须在这一圈之前服完（`None` = 不限期）。
    pub deadline_lap: Option<u32>,
    pub status: PenaltyStatus,
    pub served_tick: Option<u64>,
}

impl PenaltyTicket {
    pub fn view(&self) -> PenaltyView {
        PenaltyView {
            kind: self.kind,
            event: self.event.clone(),
            issued_lap: self.issued_lap,
            deadline_lap: self.deadline_lap,
            status: self.status,
        }
    }
}

/// 罚单账本。**只增不改**：改判是再开一张，不是覆盖。
#[derive(Clone, Debug, Default)]
pub struct PenaltyLedger {
    tickets: Vec<PenaltyTicket>,
    next_id: u32,
}

impl PenaltyLedger {
    /// 开一张罚单。`none` 档不开单（返回 `None`），这样关掉某一级阶梯不需要删规则。
    pub fn issue(
        &mut self,
        car: CarId,
        event: &str,
        kind: PenaltyKind,
        tick: u64,
        lap: u32,
        serving: &PenaltyServingRules,
    ) -> Option<&PenaltyTicket> {
        if kind.is_none() {
            return None;
        }
        let status = if kind.needs_serving() {
            PenaltyStatus::Pending
        } else if matches!(kind, PenaltyKind::Warning) {
            PenaltyStatus::Noted
        } else {
            // 加时罚单没有「服」这个动作，结算时加上即可；保持 Pending 让结算能统计。
            PenaltyStatus::Pending
        };
        let deadline_lap = if kind.needs_serving() && serving.window_laps > 0 {
            Some(lap + serving.window_laps)
        } else {
            None
        };
        self.next_id += 1;
        self.tickets.push(PenaltyTicket {
            id: self.next_id,
            car,
            event: event.to_owned(),
            kind,
            issued_tick: tick,
            issued_lap: lap,
            deadline_lap,
            status,
            served_tick: None,
        });
        self.tickets.last()
    }

    /// 结算时加到完赛时间上的秒数：所有未完成的加时罚单。
    pub fn pending_time_s(&self, car: CarId) -> f64 {
        // 用显式 fold 而不是 `.sum()`：空迭代器的 `Sum` 会返回 `-0.0`，
        // 序列化出去是 `-0.0`，HUD 会显示成「-0.00 秒」。
        self.tickets
            .iter()
            .filter(|ticket| ticket.car == car && ticket.status == PenaltyStatus::Pending)
            .fold(0.0, |total, ticket| {
                total + f64::from(ticket.kind.time_seconds())
            })
    }

    pub fn has_pending_serving(&self, car: CarId) -> bool {
        self.tickets.iter().any(|ticket| {
            ticket.car == car
                && ticket.status == PenaltyStatus::Pending
                && ticket.kind.needs_serving()
        })
    }

    pub fn for_car(&self, car: CarId) -> Vec<PenaltyView> {
        self.tickets
            .iter()
            .filter(|ticket| ticket.car == car)
            .map(PenaltyTicket::view)
            .collect()
    }

    pub fn all(&self) -> &[PenaltyTicket] {
        &self.tickets
    }

    /// 一次完整进站能服掉哪些罚单。
    ///
    /// - `drive_through`：跑完进站线即可；
    /// - `stop_go:n`：车位内停够 `n` 秒。
    ///
    /// 只服**这次进站之前**开的单——刚在维修区里被罚，不能就地算服完。
    pub fn serve_visit(
        &mut self,
        car: CarId,
        entry_tick: u64,
        max_stop_s: f64,
        tick: u64,
    ) -> Vec<PenaltyTicket> {
        let mut served = Vec::new();
        for ticket in &mut self.tickets {
            if ticket.car != car
                || ticket.status != PenaltyStatus::Pending
                || !ticket.kind.needs_serving()
                || ticket.issued_tick >= entry_tick
            {
                continue;
            }
            // 一次进站只处理**最早**的一张：条件不满足就要等下次进站，
            // 不能跳过它去服后面那张（那样罚单顺序可以被进站次数绕过）。
            let done = match ticket.kind {
                PenaltyKind::DriveThrough => true,
                PenaltyKind::StopGo(seconds) => max_stop_s + 1e-9 >= f64::from(seconds),
                _ => false,
            };
            if done {
                ticket.status = PenaltyStatus::Served;
                ticket.served_tick = Some(tick);
                served.push(ticket.clone());
            }
            break;
        }
        served
    }

    /// 跨圈时结算超期未服的罚单：作废原单，按规则开一张加时单。
    pub fn expire(&mut self, car: CarId, lap: u32, extra_s: f64, tick: u64) -> Vec<PenaltyTicket> {
        let mut expired = Vec::new();
        for index in 0..self.tickets.len() {
            let ticket = &self.tickets[index];
            if ticket.car != car
                || ticket.status != PenaltyStatus::Pending
                || !ticket.kind.needs_serving()
                || ticket.deadline_lap.is_none_or(|deadline| lap < deadline)
            {
                continue;
            }
            let mut closed = ticket.clone();
            closed.status = PenaltyStatus::Expired;
            closed.served_tick = Some(tick);
            let event = closed.event.clone();
            let lap_of_ticket = closed.issued_lap;
            self.tickets[index] = closed.clone();
            expired.push(closed);
            if extra_s > 0.0 {
                self.next_id += 1;
                self.tickets.push(PenaltyTicket {
                    id: self.next_id,
                    car,
                    event,
                    kind: PenaltyKind::Time(extra_s as f32),
                    issued_tick: tick,
                    issued_lap: lap_of_ticket,
                    deadline_lap: None,
                    status: PenaltyStatus::Pending,
                    served_tick: None,
                });
            }
        }
        expired
    }
}

/// 判罚文本解析失败。错误信息直接面向写规则的人，必须能指出「该怎么写」。
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ParsePenaltyError {
    #[error(
        "未知判罚 `{0}`（可用：none / warning / time:<秒> / drive_through / stop_go:<秒> / grid_drop:<位> / disqualify）"
    )]
    Unknown(String),
    #[error("判罚 `{0}` 缺少数值，应写成 `<kind>:<数值>`，如 `time:5`")]
    MissingValue(String),
    #[error("判罚 `{0}` 的数值非法（要求有限的非负数，或整数位次）")]
    BadValue(String),
    #[error("判罚 `{0}` 不接受数值，去掉冒号后的部分")]
    UnexpectedValue(String),
}

impl Serialize for PenaltyKind {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for PenaltyKind {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse::<Self>().map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_form_round_trips() {
        let cases = [
            PenaltyKind::None,
            PenaltyKind::Warning,
            PenaltyKind::Time(5.0),
            PenaltyKind::Time(5.5),
            PenaltyKind::DriveThrough,
            PenaltyKind::StopGo(10.0),
            PenaltyKind::GridDrop(3),
            PenaltyKind::Disqualify,
        ];
        for kind in cases {
            let text = kind.to_string();
            let parsed: PenaltyKind = text.parse().expect("canonical form must parse");
            assert_eq!(parsed, kind, "round trip broke for {text}");
            assert_eq!(parsed.to_string(), text, "display is not stable for {text}");
        }
    }

    #[test]
    fn aliases_parse_to_the_same_kind() {
        assert_eq!(
            "dt".parse::<PenaltyKind>().unwrap(),
            PenaltyKind::DriveThrough
        );
        assert_eq!(
            "drive-through".parse::<PenaltyKind>().unwrap(),
            PenaltyKind::DriveThrough
        );
        assert_eq!(
            "stopgo:10".parse::<PenaltyKind>().unwrap(),
            PenaltyKind::StopGo(10.0)
        );
    }

    #[test]
    fn errors_point_at_the_offending_text() {
        assert!(matches!(
            "time".parse::<PenaltyKind>(),
            Err(ParsePenaltyError::MissingValue(_))
        ));
        assert!(matches!(
            "time:-1".parse::<PenaltyKind>(),
            Err(ParsePenaltyError::BadValue(_))
        ));
        assert!(matches!(
            "warning:3".parse::<PenaltyKind>(),
            Err(ParsePenaltyError::UnexpectedValue(_))
        ));
        assert!(matches!(
            "banana".parse::<PenaltyKind>(),
            Err(ParsePenaltyError::Unknown(_))
        ));
    }

    #[test]
    fn time_seconds_only_counts_time_penalties() {
        assert_eq!(PenaltyKind::Time(3.0).time_seconds(), 3.0);
        assert_eq!(PenaltyKind::StopGo(10.0).time_seconds(), 0.0);
        assert_eq!(PenaltyKind::Warning.time_seconds(), 0.0);
    }
}
