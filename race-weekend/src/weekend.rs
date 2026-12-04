//! 周末状态机：按清单推进，负责发车格、分段收窄和跨会话结果。
//!
//! 这个模块**不跑比赛**——它只回答三个问题：
//!
//! 1. 现在该跑哪一节、用什么配置（[`Weekend::begin`]）；
//! 2. 这一节跑完了，接下来是什么（[`Weekend::finish`]）；
//! 3. 这一节的发车格是谁（由 `begin` 一并给出）。
//!
//! 真正的判罚在 `vettura-race-control` 里。两边共享同一个 `SessionKind`，
//! 所以「排位删圈、正赛罚时」这条规则不用在这里重复一遍。

use vettura_race_control::{CarId, RaceView, SessionConfig, SessionKind};

use crate::format::{StartMode, format_for};
use crate::outcome::{OutcomeRow, SessionOutcome, reverse_grid};
use crate::plan::{GridRef, SegmentPlan, SessionPlan, WeekendError, WeekendPlan};

/// 一节的运行状态。快照模块要读写它，所以是 `pub(crate)`。
#[derive(Clone, Debug)]
pub(crate) enum SessionState {
    Pending,
    Running {
        /// 当前跑到第几段，0 起。
        segment: usize,
        /// 本段参赛车（上一段晋级后收窄）。
        entrants: Vec<CarId>,
        /// 已完成的段结果。
        history: Vec<SessionOutcome>,
    },
    Done {
        /// 合并后的完整结果：最后一段在前，被淘汰的车按淘汰顺序排在后面。
        merged: SessionOutcome,
        history: Vec<SessionOutcome>,
    },
}

/// 周末编排器。
#[derive(Clone, Debug)]
pub struct Weekend {
    plan: WeekendPlan,
    entries: Vec<CarId>,
    states: Vec<SessionState>,
    /// 下一个要开始的节；等于 `sessions.len()` 表示跑完了。
    cursor: usize,
}

impl Weekend {
    /// 从拆开的零件拼一个实例：只给快照恢复用，跳过 `new` 的参赛名单推断。
    pub(crate) fn assemble(
        plan: WeekendPlan,
        entries: Vec<CarId>,
        states: Vec<SessionState>,
        cursor: usize,
    ) -> Self {
        Self {
            plan,
            entries,
            states,
            cursor,
        }
    }
}

/// 调用方拿它去构造 `RaceControl`。
#[derive(Clone, Debug, PartialEq)]
pub struct SessionSetup {
    /// 清单里的节 id。
    pub session: String,
    pub kind: SessionKind,
    pub ruleset: String,
    /// 第几段，0 起。单段会话恒为 0。
    pub segment: u32,
    /// 本节共几段。
    pub segments: u32,
    /// 本段的时长/圈数/晋级规则。
    pub lane: SegmentPlan,
    /// 直接喂给 `RaceControl::new` 的配置。
    pub config: SessionConfig,
    /// 发车顺序：正序、倒序、或报名顺序。
    pub grid: Vec<CarId>,
    /// 编队圈数（已按赛制默认值解析）。
    pub formation_laps: u32,
    /// 起步方式（已按赛制默认值解析）。
    pub start_mode: StartMode,
    /// 绿灯前灯光延迟，秒。
    pub lights_delay_s: u32,
    /// `pit_lane` 起步的放出间隔，秒。
    pub release_gap_s: u32,
    /// 本节围场锁定策略。
    pub setup_policy: crate::plan::SetupPolicy,
    /// 锁定时机。
    pub lock_at: crate::plan::LockAt,
    /// 调校继承来源节 id。
    pub inherit_from: Option<String>,
}

impl SessionSetup {
    /// 是否计时类会话（练习/排位）。
    ///
    /// 计时类没有「跑完 N 圈」，名次按最快圈；比赛类才谈罚时服刑和冲线顺序。
    pub fn is_timed(&self) -> bool {
        !self.kind.class().can_serve_penalty()
    }
}

/// `finish` 之后往哪走。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Progress {
    /// 本节还有下一段（Q1 → Q2）。调用 `begin()` 继续。
    NextSegment { session: String, segment: u32 },
    /// 本节跑完，进入下一节；`next` 是下一节 id，`None` 表示周末结束。
    NextSession {
        session: String,
        next: Option<String>,
    },
}

impl Weekend {
    /// 用一份清单和参赛名单开工。
    ///
    /// 参赛名单是**报名顺序**，也是第一节的默认发车格；之后就由各节的
    /// `grid` 决定。
    ///
    /// 分段里的 `advance` 是**上限**：4 台车跑一份写着「前 15 进 Q2」的 F1 清单
    /// 时，所有人晋级，而不是直接报错——小场次不该被大场次的清单挡住。
    pub fn new(plan: WeekendPlan, entries: Vec<CarId>) -> Result<Self, WeekendError> {
        plan.validate()?;
        if entries.is_empty() {
            return Err(WeekendError::Invalid {
                issues: vec!["entries: 参赛名单不能为空".to_owned()],
            });
        }
        let mut seen = std::collections::BTreeSet::new();
        for car in &entries {
            if !seen.insert(*car) {
                return Err(WeekendError::Invalid {
                    issues: vec![format!("entries: 车号 {car} 重复")],
                });
            }
        }
        Ok(Self {
            states: (0..plan.sessions.len())
                .map(|_| SessionState::Pending)
                .collect(),
            entries,
            cursor: 0,
            plan,
        })
    }

    pub fn plan(&self) -> &WeekendPlan {
        &self.plan
    }

    /// 快照模块读它。外部想知道「跑到第几节」用 [`Self::position`]。
    pub(crate) fn cursor(&self) -> usize {
        self.cursor
    }

    pub(crate) fn states(&self) -> &[SessionState] {
        &self.states
    }

    pub fn entries(&self) -> &[CarId] {
        &self.entries
    }

    /// 周末是否已经跑完。
    pub fn is_complete(&self) -> bool {
        self.cursor >= self.plan.sessions.len()
    }

    /// 下一节（或当前节）的 id。
    pub fn current_id(&self) -> Option<&str> {
        self.plan.sessions.get(self.cursor).map(|s| s.id.as_str())
    }

    /// 当前节的清单项。
    pub fn current(&self) -> Option<&SessionPlan> {
        self.plan.sessions.get(self.cursor)
    }

    /// 当前是第几节（1 起）与总节数。HUD 的「第 3/5 节」用它，不必自己数。
    pub fn position(&self) -> Option<(usize, usize)> {
        (!self.is_complete()).then_some((self.cursor + 1, self.plan.sessions.len()))
    }

    /// 当前节的 `(id, 段号)`。还没 `begin()` 时段号按 0 算。
    ///
    /// 比「先 `begin()` 再读 `SessionSetup`」轻——给 `finish_view` 和 HUD 用。
    pub fn current_session(&self) -> Option<(&str, u32)> {
        let session = self.current()?;
        let segment = match self.states.get(self.cursor) {
            Some(SessionState::Running { segment, .. }) => *segment as u32,
            _ => 0,
        };
        Some((session.id.as_str(), segment))
    }

    /// 当前节是否已经 `begin()` 过（还在跑，或刚跑完一段等下一段）。
    pub fn is_running(&self) -> bool {
        matches!(
            self.states.get(self.cursor),
            Some(SessionState::Running { .. })
        )
    }

    /// 开始当前节或当前段。
    ///
    /// 可以重复调用：同一个「段之间」的状态下多调一次只会重新给出同一份配置，
    /// 不会重复推进——这样调用方重连或重试时不会把流程搞乱。
    pub fn begin(&mut self) -> Result<SessionSetup, WeekendError> {
        if self.is_complete() {
            return Err(WeekendError::AlreadyComplete);
        }
        let index = self.cursor;

        // 第一次进入本节：把参赛车设为报名名单。
        if matches!(self.states[index], SessionState::Pending) {
            self.states[index] = SessionState::Running {
                segment: 0,
                entrants: self.entries.clone(),
                history: Vec::new(),
            };
        }

        let (segment, entrants, history) = match &self.states[index] {
            SessionState::Running {
                segment,
                entrants,
                history,
            } => (*segment, entrants.clone(), history.clone()),
            SessionState::Done { .. } => return Err(WeekendError::AlreadyComplete),
            SessionState::Pending => unreachable!("上面刚初始化过"),
        };

        let session = &self.plan.sessions[index];
        let lane = session
            .segments
            .get(segment)
            .cloned()
            .unwrap_or_else(SegmentPlan::default);
        // 发车格：整节的第一段用配置里的来源；后续段用上一段的结果。
        let grid = if segment == 0 {
            self.grid_for(index)?
        } else {
            match history.last() {
                Some(previous) => previous
                    .order()
                    .into_iter()
                    .filter(|car| entrants.contains(car))
                    .collect(),
                None => entrants.clone(),
            }
        };

        let total_laps = lane.laps.or(session.laps).unwrap_or(0);
        // 时长只对计时类有意义：正赛写 `duration_s` 是耐力赛口径，圈数也照旧生效。
        let duration_s = lane
            .duration_s
            .or(session.duration_s)
            .filter(|seconds| *seconds > 0)
            .map(f64::from);

        let defaults = format_for(session.kind);
        Ok(SessionSetup {
            session: session.id.clone(),
            kind: session.kind,
            ruleset: session
                .ruleset
                .clone()
                .unwrap_or_else(|| self.plan.ruleset.clone()),
            segment: segment as u32,
            segments: session.segments.len().max(1) as u32,
            lane,
            config: SessionConfig {
                kind: session.kind,
                total_laps,
                duration_s,
                // 清单里的 standing_start 是旧字段，显式写了就优先；
                // 否则用 start_mode 推断（standing 判抢跑）。
                standing_start: session.standing_start
                    && session
                        .procedure
                        .start_mode
                        .unwrap_or(defaults.start_mode)
                        .is_standing(),
            },
            grid,
            formation_laps: session
                .procedure
                .formation_laps
                .unwrap_or(defaults.formation_laps),
            start_mode: session.procedure.start_mode.unwrap_or(defaults.start_mode),
            lights_delay_s: if session.procedure.lights_delay_s > 0 {
                session.procedure.lights_delay_s
            } else {
                3
            },
            release_gap_s: if session.procedure.release_gap_s > 0 {
                session.procedure.release_gap_s
            } else {
                2
            },
            setup_policy: session.setup.policy,
            lock_at: session.setup.lock_at,
            inherit_from: session.setup.inherit_from.clone(),
        })
    }

    /// 登记当前节（或当前段）的结果。
    pub fn finish(&mut self, outcome: SessionOutcome) -> Result<Progress, WeekendError> {
        if self.is_complete() {
            return Err(WeekendError::AlreadyComplete);
        }
        let index = self.cursor;
        let expected = self.plan.sessions[index].id.clone();
        if outcome.session != expected {
            return Err(WeekendError::OutOfOrder {
                expected,
                actual: outcome.session,
            });
        }

        let (segment, mut history) = match &self.states[index] {
            SessionState::Running {
                segment, history, ..
            } => (*segment, history.clone()),
            _ => {
                return Err(WeekendError::Invalid {
                    issues: vec![format!(
                        "session[{}]: 还没 begin() 就 finish()，调用顺序错了",
                        expected
                    )],
                });
            }
        };
        history.push(outcome.clone());

        let session = &self.plan.sessions[index];
        let has_next_segment = session
            .segments
            .get(segment)
            .and_then(|lane| lane.advance)
            .is_some();

        if has_next_segment {
            let advance = session.segments[segment].advance.unwrap_or(0);
            let survivors = outcome.top(advance);
            if survivors.is_empty() {
                return Err(WeekendError::Invalid {
                    issues: vec![format!(
                        "session[{}].segment[{segment}]: 晋级名单为空，没法继续",
                        session.id
                    )],
                });
            }
            self.states[index] = SessionState::Running {
                segment: segment + 1,
                entrants: survivors,
                history,
            };
            return Ok(Progress::NextSegment {
                session: session.id.clone(),
                segment: (segment + 1) as u32,
            });
        }

        let merged = merge_segments(&history);
        self.states[index] = SessionState::Done { merged, history };
        self.cursor += 1;
        Ok(Progress::NextSession {
            session: session.id.clone(),
            next: self.current_id().map(str::to_owned),
        })
    }

    /// 直接拿赛会视图交结果。
    ///
    /// 调用方（`ext/sim` / 服务端）不用自己拼 `SessionOutcome`：节 id 和段号都在
    /// 这里，`RaceView` 的名次已经是最终口径。冲线那一刻调一次即可。
    pub fn finish_view(&mut self, view: &RaceView) -> Result<Progress, WeekendError> {
        let Some((session, segment)) = self.current_session() else {
            return Err(WeekendError::AlreadyComplete);
        };
        let outcome = SessionOutcome::from_view_at(session.to_owned(), segment, view);
        self.finish(outcome)
    }

    /// 某一节的最终结果（分段会话取最后一段）。
    pub fn outcome(&self, session: &str) -> Option<&SessionOutcome> {
        let index = self.plan.sessions.iter().position(|s| s.id == session)?;
        match &self.states[index] {
            SessionState::Done { merged, .. } => Some(merged),
            SessionState::Running { history, .. } => history.last(),
            SessionState::Pending => None,
        }
    }

    /// 某一节所有段的结果。
    pub fn segments(&self, session: &str) -> &[SessionOutcome] {
        self.plan
            .sessions
            .iter()
            .position(|s| s.id == session)
            .map(|index| match &self.states[index] {
                SessionState::Done { history, .. } => history.as_slice(),
                SessionState::Running { history, .. } => history.as_slice(),
                SessionState::Pending => &[],
            })
            .unwrap_or(&[])
    }

    /// 已经跑完的节的最终结果，按清单顺序。
    pub fn results(&self) -> Vec<&SessionOutcome> {
        self.plan
            .sessions
            .iter()
            .map(|session| self.outcome(&session.id))
            .collect::<Option<Vec<_>>>()
            .unwrap_or_default()
    }

    /// 某一节的发车格。
    ///
    /// 第一节退回报名顺序；其余按 `grid` 配置解析，倒序就地翻转。
    pub fn grid_for(&self, index: usize) -> Result<Vec<CarId>, WeekendError> {
        let session = &self.plan.sessions[index];
        let grid_ref = session
            .grid
            .resolve(&self.plan.sessions, index)
            .map_err(|message| WeekendError::Invalid {
                issues: vec![format!("session[{}].grid: {message}", session.id)],
            })?;

        let order = match &grid_ref {
            GridRef::Entry => self.entries.clone(),
            GridRef::Previous => self.finished_order(index - 1)?,
            GridRef::Session(id) => {
                let position = self
                    .plan
                    .sessions
                    .iter()
                    .position(|s| &s.id == id)
                    .ok_or_else(|| WeekendError::Invalid {
                        issues: vec![format!("session[{}].grid: 找不到 `{id}`", session.id)],
                    })?;
                self.finished_order(position)?
            }
        };

        Ok(match session.grid.reverse_count() {
            Some(count) => reverse_grid(&order, count),
            None => order,
        })
    }

    fn finished_order(&self, index: usize) -> Result<Vec<CarId>, WeekendError> {
        let session = &self.plan.sessions[index];
        match &self.states[index] {
            SessionState::Done { merged, .. } => Ok(merged.order()),
            _ => Err(WeekendError::Invalid {
                issues: vec![format!(
                    "session[{}]: 还没跑完，不能拿来当发车格来源",
                    session.id
                )],
            }),
        }
    }
}

/// 把分段结果合并成一份完整榜单。
///
/// 排位赛的规则是「后面一段排前面」：Q3 的 10 台占 1-10，Q2 淘汰的 5 台按 Q2
/// 成绩占 11-15，Q1 淘汰的占 16-20。所以从最后一段往前扫，已经出现过的车跳过。
///
/// 单段会话直接返回原结果——不复制一遍，避免 `position` 被无意义地重排。
pub(crate) fn merge_segments(history: &[SessionOutcome]) -> SessionOutcome {
    if history.len() == 1 {
        return history[0].clone();
    }
    let last = history.last().expect("history 至少有一段");
    let mut rows: Vec<OutcomeRow> = Vec::new();
    for outcome in history.iter().rev() {
        for row in &outcome.rows {
            if rows.iter().any(|existing| existing.car == row.car) {
                continue;
            }
            rows.push(row.clone());
        }
    }
    for (index, row) in rows.iter_mut().enumerate() {
        row.position = index as u32 + 1;
    }
    SessionOutcome {
        session: last.session.clone(),
        segment: last.segment,
        kind: last.kind,
        rows,
    }
}
