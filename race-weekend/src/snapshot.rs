//! 周末运行到一半的快照：服务端落库、客户端重连、录像回放都用它。
//!
//! 只存**编排状态**——跑到第几节、谁晋级了、各段结果。比赛中的圈速和罚单不在这里，
//! 它们随每一段的 `SessionOutcome` 落进 `history`，而 `SessionOutcome` 本身就是
//! `serde` 的。这样快照不会变成「第三套真相」。
//!
//! 恢复要校验三件事：**同一份清单**（`digest`）、**节的数量与 id 对得上**、
//! **每节的状态自洽**（`history.len() == segment`）。任一条不满足就拒绝——
//! 半个周末比没有周末更难查。

use serde::{Deserialize, Serialize};

use vettura_race_control::CarId;

use crate::outcome::SessionOutcome;
use crate::plan::{WeekendError, WeekendPlan};
use crate::weekend::{SessionState, Weekend, merge_segments};

/// 编排快照。跨端传输时和 `WeekendStamp` 一起发，收到先比摘要再恢复。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeekendSnapshot {
    /// 清单 schema，跟着清单走（不是运行时状态）。
    pub schema: u32,
    /// 清单 id，给人看的；真正的一致性靠 `digest`。
    pub plan: String,
    pub revision: u32,
    /// [`WeekendPlan::digest`]，不匹配就不是同一份赛程。
    pub digest: u64,
    /// 报名名单，也是第一节的发车格来源。
    pub entries: Vec<CarId>,
    /// 下一个要开始的节；等于节数表示周末跑完。
    pub cursor: usize,
    #[serde(default, rename = "session")]
    pub sessions: Vec<SessionSnapshot>,
}

/// 一节在快照里的样子。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionSnapshot {
    /// 清单里的节 id；恢复时按顺序逐个核对，不靠它定位。
    pub id: String,
    pub status: SessionStatus,
    /// 当前段号，0 起。`Done` 时是最後一段的段号。
    #[serde(default)]
    pub segment: u32,
    /// 本段参赛车。`Pending` 时为空。
    #[serde(default)]
    pub entrants: Vec<CarId>,
    /// 已完成的各段结果。`Done` 时就是完整历史。
    #[serde(default, rename = "segment_result")]
    pub history: Vec<SessionOutcome>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Pending,
    Running,
    Done,
}

impl Weekend {
    /// 抓一份可以落库的快照。价格是克隆整段历史——一周最多几十条结果，值得。
    pub fn snapshot(&self) -> WeekendSnapshot {
        WeekendSnapshot {
            schema: self.plan().schema,
            plan: self.plan().id.clone(),
            revision: self.plan().revision,
            digest: self.plan().digest(),
            entries: self.entries().to_vec(),
            cursor: self.cursor(),
            sessions: self
                .plan()
                .sessions
                .iter()
                .zip(self.states())
                .map(|(plan, state)| match state {
                    SessionState::Pending => SessionSnapshot {
                        id: plan.id.clone(),
                        status: SessionStatus::Pending,
                        segment: 0,
                        entrants: Vec::new(),
                        history: Vec::new(),
                    },
                    SessionState::Running {
                        segment,
                        entrants,
                        history,
                    } => SessionSnapshot {
                        id: plan.id.clone(),
                        status: SessionStatus::Running,
                        segment: *segment as u32,
                        entrants: entrants.clone(),
                        history: history.clone(),
                    },
                    SessionState::Done { history, .. } => SessionSnapshot {
                        id: plan.id.clone(),
                        status: SessionStatus::Done,
                        segment: history.len().saturating_sub(1) as u32,
                        entrants: Vec::new(),
                        history: history.clone(),
                    },
                })
                .collect(),
        }
    }

    /// 用快照恢复。清单必须是原来那一份（摘要一致），否则拒绝。
    pub fn restore(plan: WeekendPlan, snapshot: WeekendSnapshot) -> Result<Self, WeekendError> {
        plan.validate()?;
        let digest = plan.digest();
        if snapshot.plan != plan.id
            || snapshot.revision != plan.revision
            || snapshot.digest != digest
        {
            return Err(WeekendError::SnapshotMismatch {
                message: format!(
                    "快照属于 `{}` rev{} #{:016x}，当前清单是 `{}` rev{} #{:016x}",
                    snapshot.plan,
                    snapshot.revision,
                    snapshot.digest,
                    plan.id,
                    plan.revision,
                    digest
                ),
            });
        }
        if snapshot.sessions.len() != plan.sessions.len() {
            return Err(WeekendError::SnapshotMismatch {
                message: format!(
                    "快照有 {} 节，清单有 {} 节",
                    snapshot.sessions.len(),
                    plan.sessions.len()
                ),
            });
        }
        if snapshot.cursor > plan.sessions.len() {
            return Err(WeekendError::SnapshotMismatch {
                message: format!(
                    "cursor = {} 超过节数 {}",
                    snapshot.cursor,
                    plan.sessions.len()
                ),
            });
        }
        if snapshot.entries.is_empty() {
            return Err(WeekendError::SnapshotMismatch {
                message: "entries: 参赛名单为空".to_owned(),
            });
        }

        let mut states = Vec::with_capacity(plan.sessions.len());
        for (index, (session, saved)) in plan.sessions.iter().zip(&snapshot.sessions).enumerate() {
            let at = format!("session[{index}] `{}`", session.id);
            if saved.id != session.id {
                return Err(WeekendError::SnapshotMismatch {
                    message: format!("{at}: 快照里写的是 `{}`", saved.id),
                });
            }
            let expect_done = index < snapshot.cursor;
            let state = match (saved.status, expect_done) {
                (SessionStatus::Done, false)
                | (SessionStatus::Pending, true)
                | (SessionStatus::Running, true) => {
                    return Err(WeekendError::SnapshotMismatch {
                        message: format!(
                            "{at}: 状态是 {:?}，但 cursor = {}",
                            saved.status, snapshot.cursor
                        ),
                    });
                }
                (SessionStatus::Pending, false) => {
                    if saved.segment != 0 || !saved.history.is_empty() {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!("{at}: 还没开始却有段号/结果"),
                        });
                    }
                    SessionState::Pending
                }
                (SessionStatus::Running, false) => {
                    let segments = session.segments.len().max(1) as u32;
                    if saved.segment >= segments {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!("{at}: 段号 {} 超过段数 {segments}", saved.segment),
                        });
                    }
                    if saved.entrants.is_empty() {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!("{at}: 在跑却没有参赛车"),
                        });
                    }
                    if saved.history.len() != saved.segment as usize {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!(
                                "{at}: 第 {} 段应有 {} 份历史，实际 {}",
                                saved.segment,
                                saved.segment,
                                saved.history.len()
                            ),
                        });
                    }
                    for outcome in &saved.history {
                        if outcome.session != session.id {
                            return Err(WeekendError::SnapshotMismatch {
                                message: format!("{at}: 历史里有 `{}` 的结果", outcome.session),
                            });
                        }
                    }
                    SessionState::Running {
                        segment: saved.segment as usize,
                        entrants: saved.entrants.clone(),
                        history: saved.history.clone(),
                    }
                }
                (SessionStatus::Done, true) => {
                    if saved.history.is_empty() {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!("{at}: 已完成却没有结果"),
                        });
                    }
                    for outcome in &saved.history {
                        if outcome.session != session.id {
                            return Err(WeekendError::SnapshotMismatch {
                                message: format!("{at}: 历史里有 `{}` 的结果", outcome.session),
                            });
                        }
                    }
                    let merged = merge_segments(&saved.history);
                    SessionState::Done {
                        merged,
                        history: saved.history.clone(),
                    }
                }
            };
            states.push(state);
        }

        // 名单里的车必须真的存在：历史结果引用到名单外的车，说明快照串了。
        for state in &states {
            let history: &[SessionOutcome] = match state {
                SessionState::Pending => &[],
                SessionState::Running { history, .. } | SessionState::Done { history, .. } => {
                    history
                }
            };
            for outcome in history {
                for row in &outcome.rows {
                    if !snapshot.entries.contains(&row.car) {
                        return Err(WeekendError::SnapshotMismatch {
                            message: format!(
                                "session[{}]: 结果里出现了名单外的车 {}",
                                outcome.session, row.car
                            ),
                        });
                    }
                }
            }
        }

        Ok(Weekend::assemble(
            plan,
            snapshot.entries,
            states,
            snapshot.cursor,
        ))
    }
}
