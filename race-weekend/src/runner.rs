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
use crate::plan::{SessionPlan, StartRule, WeekendError, WeekendPlan};
use crate::weekend::{Progress, SessionSetup, Weekend};

/// 周末运行器。
#[derive(Clone, Debug)]
pub struct Runner {
    weekend: Weekend,
    setup: SessionSetup,
    index: usize,
    total: usize,
    progress: Option<Progress>,
    /// 上一个时间基准：上一节**整节**结算的时刻，或周末开始的时刻。
    ///
    /// 分段会话里段与段之间不更新它——Q1 到 Q2 是同一节的内部事务，
    /// 节上的 `after_s` 说的是「离上一节结束多久」，不是「离上一段」。
    anchor_unix: Option<i64>,
    /// 服务端权威覆盖：本节最早开始时刻。`advance()` 时清空。
    opens_at_override: Option<i64>,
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
    /// 本节最早开始时刻（Unix 秒）。`None` = 没有时间约束，随时可以开。
    ///
    /// 联机时这是**服务端**的值：客户端只拿它算倒计时，不自己推。
    pub opens_at: Option<i64>,
    /// 窗口关闭时刻（Unix 秒）。`None` = 没有上界。到点该挥格旗。
    pub closes_at: Option<i64>,
}

impl Runner {
    /// 用一份清单开工，`entries` 是报名顺序。
    ///
    /// 不记录开始时刻：清单里写 `after_s` 的节会因此拿不到基准，`opens_at()`
    /// 返回 `None`。需要按时开赛就用 [`Runner::new_at`]。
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
            anchor_unix: None,
            opens_at_override: None,
        })
    }

    /// 同上，但记下周末开始的时刻（Unix 秒）。
    ///
    /// 第一节的 `after_s` 以它为基准：「整点开工，留十分钟热身」。
    pub fn new_at(
        plan: WeekendPlan,
        entries: Vec<CarId>,
        started_unix: i64,
    ) -> Result<Self, WeekendError> {
        let mut runner = Self::new(plan, entries)?;
        runner.anchor_unix = Some(started_unix);
        Ok(runner)
    }

    /// 用内置清单 id 开工。
    pub fn from_preset(id: &str, entries: Vec<CarId>) -> Result<Self, WeekendError> {
        Self::new(crate::preset(id)?, entries)
    }

    /// 用内置清单 id 开工，并记下开始时刻。
    pub fn from_preset_at(
        id: &str,
        entries: Vec<CarId>,
        started_unix: i64,
    ) -> Result<Self, WeekendError> {
        Self::new_at(crate::preset(id)?, entries, started_unix)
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
    ///
    /// 不记录结算时刻——清单里写 `after_s` 的下一节会因此拿不到基准。要按时
    /// 接续就用 [`Runner::finish_view_at`]。
    pub fn finish_view(&mut self, view: &RaceView) -> Result<Progress, WeekendError> {
        self.record_view(view, None)
    }

    /// 登记本节结果，并记下结算时刻（Unix 秒）。
    ///
    /// 这是「排位结束 → 正赛 15 分钟后」这类固定间隔的起点。多人联机时用
    /// 服务端的时刻，别用各自主机的——差 30 秒就是两台机器不同时开赛。
    pub fn finish_view_at(
        &mut self,
        view: &RaceView,
        now_unix: i64,
    ) -> Result<Progress, WeekendError> {
        self.record_view(view, Some(now_unix))
    }

    fn record_view(
        &mut self,
        view: &RaceView,
        now_unix: Option<i64>,
    ) -> Result<Progress, WeekendError> {
        if self.progress.is_some() {
            return Err(self.already_done());
        }
        let progress = self.weekend.finish_view(view)?;
        Ok(self.mark_done(progress, now_unix))
    }

    /// 跳过本节：按当前发车格顺序记一份结果，不跑。
    ///
    /// 还没发车（`RaceControl` 一帧都没收到，`view.cars` 为空）时也能用——「跳过
    /// 练习赛」按钮通常就按在这个时刻。已经开跑的话调用方应该用 `finish_view`，
    /// 让名次来自真实成绩。
    pub fn skip(&mut self) -> Result<Progress, WeekendError> {
        self.skip_at(None)
    }

    /// 跳过本节，并记下结算时刻。UI 的「跳过练习」一般走这个。
    pub fn skip_at(&mut self, now_unix: Option<i64>) -> Result<Progress, WeekendError> {
        if self.progress.is_some() {
            return Err(self.already_done());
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
        Ok(self.mark_done(progress, now_unix))
    }

    fn already_done(&self) -> WeekendError {
        WeekendError::Invalid {
            issues: vec![format!(
                "session[{}]: 本节已经结算过了，等 advance()",
                self.setup.session
            )],
        }
    }

    /// 记下结算结果；**整节**跑完时顺带推进时间基准。
    ///
    /// 段推进（Q1 → Q2）不改基准：节上的 `after_s` 说的是「离上一节结束多久」。
    fn mark_done(&mut self, progress: Progress, now_unix: Option<i64>) -> Progress {
        if let (Some(now), Progress::NextSession { .. }) = (now_unix, &progress) {
            self.anchor_unix = Some(now);
        }
        self.progress = Some(progress.clone());
        progress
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
        // 新的一节：上一节的服务端覆盖值作废，让服务端重新给。
        self.opens_at_override = None;
        Ok(Some(setup))
    }

    // ------------------------------------------------------------ 开赛时机

    /// 当前这一节在清单里的开赛时机规则。
    pub fn start_rule(&self) -> StartRule {
        self.plan_session()
            .map_or(StartRule::default(), |plan| plan.start)
    }

    /// 下一个待开赛的节最早什么时候能开（Unix 秒）。`None` = 没有约束。
    ///
    /// **注意这是「接下来那一节」，不是「正在跑的这一节」**：本节已经结算时，
    /// 界面问的是「正赛还要等多久」，答案必须是正赛的时间。正在跑的时候才回到
    /// 本节自己的规则（用来显示「比原定晚了 N 分钟」）。
    ///
    /// 取值顺序：服务端覆盖值 → `at` 与「基准 + `after_s`」里较晚的那个。
    pub fn opens_at(&self) -> Option<i64> {
        if let Some(at) = self.opens_at_override {
            return Some(at);
        }
        self.target_session()
            .map_or(StartRule::default(), |plan| plan.start)
            .opens_at(self.anchor_unix)
    }

    /// 窗口关闭时刻（Unix 秒）。`None` = 没有上界。语义同 [`Self::opens_at`]：
    /// 结算后给的是**下一节**的窗口。
    pub fn closes_at(&self) -> Option<i64> {
        self.target_session().and_then(|plan| plan.window.close)
    }

    /// 距窗口关闭还有多少秒；负数 = 已经过了，`None` = 没有上界。
    pub fn window_left(&self, now_unix: i64) -> Option<i64> {
        self.closes_at().map(|close| close - now_unix)
    }

    /// 窗口是否已经关闭：到点该挥格旗了。
    ///
    /// 只回答「该不该结束」，不负责结束——`RaceControl` 在调用方手里。
    pub fn window_closed(&self, now_unix: i64) -> bool {
        self.closes_at().is_some_and(|close| now_unix >= close)
    }

    /// 接下来要跑的那一节：正在跑就是本节，结算后是下一节（段推进仍算本节）。
    fn target_session(&self) -> Option<&SessionPlan> {
        match &self.progress {
            // 段推进：还是本节。校验禁止分段会话写时间约束，所以这里拿到的是空规则。
            Some(Progress::NextSegment { session, .. }) => self.plan().session(session),
            Some(Progress::NextSession { next, .. }) => {
                next.as_deref().and_then(|next| self.plan().session(next))
            }
            None => self.plan_session(),
        }
    }

    /// 距离开赛还有多少秒；负数表示已经过了（或没有约束时为 `None`）。
    pub fn opens_in(&self, now_unix: i64) -> Option<i64> {
        self.opens_at().map(|at| at - now_unix)
    }

    /// 现在能不能开这一节。
    ///
    /// 没有时间约束时恒为 `true`。
    pub fn is_open(&self, now_unix: i64) -> bool {
        self.opens_at().is_none_or(|at| now_unix >= at)
    }

    /// 服务端权威地指定本节开赛时刻；`None` = 回到清单里的规则。
    ///
    /// 多人联机必须走这个：`after_s` 的基准是「上一节结束」，而每台机器看到
    /// 的结束时刻差几百毫秒到几十秒，不统一就会出现「有人已经发车、有人还在
    /// 倒计时」。服务端算一次，广播出去。
    pub fn set_opens_at(&mut self, at: Option<i64>) {
        self.opens_at_override = at;
    }

    /// 上一个时间基准（上一节结算时刻 / 周末开始时刻）。
    pub fn anchor_unix(&self) -> Option<i64> {
        self.anchor_unix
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
            opens_at: self.opens_at(),
            closes_at: self.closes_at(),
        }
    }
}
