//! 一次周末运行：`Weekend` + 「当前这一节的配置」+ 「本节是否已结算」。
//!
//! [`Weekend`] 本身是纯状态机，回答「下一节是什么」；但真正跑的时候，调用方还要
//! 记住**正在跑的那一节**是哪个 `SessionSetup`，否则冲线时不知道该给结果贴哪个
//! 标签。这个薄壳就是干这个的，同时把「跑完到推进」的两步收成三个方法：
//!
//! ```text
//! Runner::new ──► setup() ──► （跑比赛）──► finish_view() ──► advance() ──► setup()
//! ```
//!
//! 它不碰物理、不碰 Godot，服务端可以直接用它推进一整个周末；客户端只在外面
//! 加一层 `Dictionary` 给 HUD 看。
//!
//! ```no_run
//! # use vettura_race_weekend::{Runner, preset};
//! let plan = preset("kart-club").unwrap();
//! let mut run = Runner::new(plan, vec![0, 1, 2]).unwrap();
//! assert_eq!(run.setup().session, "practice");
//! ```

use vettura_race_control::{CarId, RaceView};

use crate::outcome::SessionOutcome;
use crate::plan::{SessionPlan, WeekendError, WeekendPlan};
use crate::weekend::{Progress, SessionSetup, Weekend};

/// 周末运行器。
#[derive(Clone, Debug)]
pub struct Runner {
    weekend: Weekend,
    setup: SessionSetup,
    index: usize,
    total: usize,
    progress: Option<Progress>,
}

/// 给 UI / 联机广播的进度快照。字段是结构化的，文案由客户端拼。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunnerStatus {
    pub plan: String,
    pub name: String,
    pub session: String,
    pub session_name: Option<String>,
    pub kind: vettura_race_control::SessionKind,
    pub ruleset: String,
    /// 第几节，1 起。
    pub index: usize,
    pub total: usize,
    /// 第几段，0 起；`segments` 是本节共几段。
    pub segment: u32,
    pub segments: u32,
    /// 本节已结算：`next` 是下一节 id（`None` = 这个周末跑完了）。
    pub ready: bool,
    pub next: Option<String>,
    /// 下一段（分段会话的 Q2/Q3）；单段会话为 `None`。
    pub next_segment: Option<u32>,
    /// 周末整体跑完（最后一节也结算了）。
    pub complete: bool,
}

impl Runner {
    /// 用一份清单开工，`entries` 是报名顺序。
    pub fn new(plan: WeekendPlan, entries: Vec<CarId>) -> Result<Self, WeekendError> {
        let total = plan.sessions.len();
        let mut weekend = Weekend::new(plan, entries)?;
        let setup = weekend.begin()?;
        Ok(Self {
            weekend,
            setup,
            index: 1,
            total,
            progress: None,
        })
    }

    /// 用内置清单 id 开工。
    pub fn from_preset(id: &str, entries: Vec<CarId>) -> Result<Self, WeekendError> {
        Self::new(crate::preset(id)?, entries)
    }

    pub fn plan(&self) -> &WeekendPlan {
        self.weekend.plan()
    }

    /// 当前这一节的配置。调用方拿它去建 `RaceControl`。
    pub fn setup(&self) -> &SessionSetup {
        &self.setup
    }

    /// 本节是否已经结算。`true` 时只能 `advance()`。
    pub fn is_ready(&self) -> bool {
        self.progress.is_some()
    }

    /// 周末是否整体跑完。
    pub fn is_complete(&self) -> bool {
        self.weekend.is_complete() && self.progress.is_none()
    }

    /// 登记本节结果。重复调用返回错误，不会推进两次。
    pub fn finish_view(&mut self, view: &RaceView) -> Result<Progress, WeekendError> {
        if self.progress.is_some() {
            return Err(WeekendError::Invalid {
                issues: vec![format!(
                    "session[{}]: 本节已经结算过了，等 advance()",
                    self.setup.session
                )],
            });
        }
        let progress = self.weekend.finish_view(view)?;
        self.progress = Some(progress.clone());
        Ok(progress)
    }

    /// 跳过本节：按当前发车格顺序记一份结果，不跑。
    ///
    /// 还没发车（`RaceControl` 一帧都没收到，`view.cars` 为空）时也能用——「跳过
    /// 练习赛」按钮通常就按在这个时刻。已经开跑的话调用方应该用 `finish_view`，
    /// 让名次来自真实成绩。
    pub fn skip(&mut self) -> Result<Progress, WeekendError> {
        if self.progress.is_some() {
            return Err(WeekendError::Invalid {
                issues: vec![format!(
                    "session[{}]: 本节已经结算过了，等 advance()",
                    self.setup.session
                )],
            });
        }
        let rows = self
            .setup
            .grid
            .iter()
            .enumerate()
            .map(|(index, car)| crate::outcome::OutcomeRow {
                car: *car,
                position: index as u32 + 1,
                best_lap_s: None,
                total_time_s: None,
                retired: false,
            })
            .collect();
        let outcome = SessionOutcome {
            session: self.setup.session.clone(),
            segment: self.setup.segment,
            kind: self.setup.kind,
            rows,
        };
        let progress = self.weekend.finish(outcome)?;
        self.progress = Some(progress.clone());
        Ok(progress)
    }

    /// 推进到下一节/下一段。`Ok(None)` = 整个周末跑完了。
    pub fn advance(&mut self) -> Result<Option<SessionSetup>, WeekendError> {
        if self.progress.take().is_none() {
            return Err(WeekendError::Invalid {
                issues: vec![format!(
                    "session[{}]: 还没结算，不能推进",
                    self.setup.session
                )],
            });
        }
        if self.weekend.is_complete() {
            return Ok(None);
        }
        let setup = self.weekend.begin()?;
        self.index = self
            .weekend
            .position()
            .map_or(self.total, |(index, _)| index);
        self.setup = setup.clone();
        Ok(Some(setup))
    }

    /// 当前节在清单里的定义（展示名等）。
    fn plan_session(&self) -> Option<&SessionPlan> {
        self.plan().session(&self.setup.session)
    }

    /// 进度快照。`next` / `next_segment` 只在 `ready` 时有值。
    pub fn status(&self) -> RunnerStatus {
        let (next, next_segment) = match &self.progress {
            Some(Progress::NextSegment { session, segment }) => {
                (Some(session.clone()), Some(*segment))
            }
            Some(Progress::NextSession { next, .. }) => (next.clone(), None),
            None => (None, None),
        };
        RunnerStatus {
            plan: self.plan().id.clone(),
            name: if self.plan().name.is_empty() {
                self.plan().id.clone()
            } else {
                self.plan().name.clone()
            },
            session: self.setup.session.clone(),
            session_name: self.plan_session().and_then(|plan| plan.name.clone()),
            kind: self.setup.kind,
            ruleset: self.setup.ruleset.clone(),
            index: self.index,
            total: self.total,
            segment: self.setup.segment,
            segments: self.setup.segments,
            ready: self.progress.is_some(),
            next,
            next_segment,
            complete: self.progress.is_some() && self.weekend.is_complete(),
        }
    }
}
