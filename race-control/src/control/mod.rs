//! 求值器：把每 tick 的事实喂进来，产出旗帜、罚单和名次。
//!
//! # 一个 tick 里发生什么
//!
//! ```text
//! ingest   吸收帧 → 更新每车历史（慢速持续、出界段、进站过程、跨圈、退赛）
//! phase    推进 VSC/红旗状态机（到点进入 ENDING、到点恢复）
//! detect   读「上一 tick 末」的状态 + 本 tick 事实 → 检出事故
//! reconcile 新事故建档 / 旧事故刷新 / 条件消失的关闭并撤旗
//! stages   逐级判定，命中就记下来（effect 请求）
//! apply    统一执行：旗帜、阶段、指令、作废圈、罚单
//! ```
//!
//! 关键设计是**检测读旧状态、结果在末尾统一应用**（双缓冲）。这样：
//!
//! - 同一 tick 里事件的判定顺序不影响结果，配置里挪动事件不会改变判罚；
//! - 事件之间不会形成环——`yellow → double yellow → vsc` 这条链每秒只前进一步；
//! - 客户端和服务端只要喂同样的帧序列，就必然得到同样的判罚。

mod detect;

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use detect::{DetectCtx, Measures};

use crate::frame::{CarId, TickFrame};
use crate::penalty::{PenaltyKind, PenaltyLedger};
use crate::ruleset::{
    ClassificationMode, Condition, Effect, EventRules, FlagKind, OrderKind, PhaseKind, RuleSet,
    RulesetError, SessionKind,
};
use crate::view::{CarView, EventKind, RaceEvent, RaceView, SessionPhase, SessionView, Standing};

/// 事件日志保留条数。HUD 只需要最近几条，服务端另行落库。
const EVENT_CAP: usize = 256;

/// 接触类事故的观察窗，秒。期间「对方是否退赛」会被持续刷新，
/// 用来触发「撞到退赛 → 停走罚」这类升级。取值来自常见退赛判定延迟（撞车后
/// 车辆还要减速、停稳、判定 DNF），10 秒足够且不会把两次独立接触并成一条。
const CONTACT_OBSERVE_S: f64 = 10.0;

/// 这一场比赛的参数。**不属于赛规**——同一份赛规可以跑 10 圈也可以跑 3 小时。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SessionConfig {
    /// 会话类型。判罚力度按它分流（排位删圈时、正赛罚时）。
    pub kind: SessionKind,
    /// 总圈数。`0` = 不限（练习/测试）。
    pub total_laps: u32,
    /// 时长上限，秒。`None` = 不限。
    ///
    /// 计时类会话（练习/排位）用它结束：绿旗起算，到点挥格旗。圈数和时长同时
    /// 写就是「先到先算」——耐力赛 6 小时或 200 圈，哪个先到都算跑完。
    pub duration_s: Option<f64>,
    /// 静止发车。滚动发车不判抢跑。
    pub standing_start: bool,
}

impl Default for SessionConfig {
    fn default() -> Self {
        Self {
            kind: SessionKind::Race,
            total_laps: 0,
            duration_s: None,
            standing_start: true,
        }
    }
}

impl SessionConfig {
    /// 正赛：跑完 `laps` 圈。
    pub fn race(laps: u32) -> Self {
        Self {
            kind: SessionKind::Race,
            total_laps: laps,
            ..Self::default()
        }
    }

    /// 计时会话：到点挥格旗。练习/排位/自由练习都用它。
    pub fn timed(kind: SessionKind, duration_s: f64) -> Self {
        Self {
            kind,
            total_laps: 0,
            duration_s: (duration_s > 0.0).then_some(duration_s),
            standing_start: true,
        }
    }

    /// 改成滚动发车（不判抢跑）。
    pub fn rolling(mut self) -> Self {
        self.standing_start = false;
        self
    }

    /// 是否按时间结束。
    pub fn is_timed(&self) -> bool {
        self.duration_s.is_some_and(|seconds| seconds > 0.0)
    }
}

/// 一辆车的历史。这些量都是「检测需要、但从单帧算不出来」的。
#[derive(Clone, Debug, Default)]
pub(crate) struct CarTrack {
    pub(crate) car: CarId,
    pub(crate) lap: u32,
    pub(crate) last_progress_m: f64,
    pub(crate) lateral_m: f64,
    /// 横向速度的指数平滑，m/s（正 = 向左）。
    pub(crate) lateral_rate: f64,
    /// 在赛道上的速度平滑，出界得利的参考节奏。
    pub(crate) on_track_speed_mps: f64,
    /// `(阈值, 低于阈值起始 tick)`，按规则集里的 `stopped.speed_mps` 预置。
    pub(crate) slow: Vec<(f64, Option<u64>)>,
    /// 最近一次碰撞 `(tick, 严重度)`。
    pub(crate) last_impact: Option<(u64, f64)>,
    pub(crate) off: Option<OffTrack>,
    pub(crate) pit: PitState,
    pub(crate) start_progress_m: Option<f64>,
    pub(crate) lap_invalid: bool,
    pub(crate) retired: bool,
    pub(crate) finish_tick: Option<u64>,
    pub(crate) finish_order: Option<u32>,
    /// 上一次跨圈的 tick，用来算圈速。
    pub(crate) last_lap_tick: u64,
    pub(crate) last_lap_s: Option<f64>,
    pub(crate) last_lap_valid: bool,
    pub(crate) best_lap_s: Option<f64>,
}

impl CarTrack {
    fn new(thresholds: &[f64], car: &crate::frame::CarFrame) -> Self {
        Self {
            car: car.car,
            last_progress_m: car.progress_m,
            last_lap_tick: 0,
            on_track_speed_mps: car.speed_mps.max(1.0),
            slow: thresholds.iter().map(|value| (*value, None)).collect(),
            ..Self::default()
        }
    }

    pub(crate) fn slow_since(&self, threshold: f64) -> Option<u64> {
        self.slow
            .iter()
            .find(|(value, _)| (*value - threshold).abs() < 1e-9)
            .and_then(|(_, since)| *since)
    }
}

/// 一次出界。退出后仍保留 1 秒，让最后一段收益还能被判定——
/// 否则「出界最后一刻切回赛道」正好躲开罚单。
#[derive(Clone, Copy, Debug)]
pub(crate) struct OffTrack {
    pub(crate) since: u64,
    pub(crate) entry_progress_m: f64,
    pub(crate) ref_speed_mps: f64,
    pub(crate) exit: Option<(u64, f64)>,
}

/// 一次进站过程。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct PitState {
    pub(crate) inside: bool,
    pub(crate) entry_tick: u64,
    /// 本次进站曾经超速（粘性，避免压线来回穿越重复开单）。
    pub(crate) overspeed: bool,
    pub(crate) stop_s: f64,
    pub(crate) max_stop_s: f64,
}

/// 一面旗帜的持有者。
#[derive(Clone, Copy, Debug)]
struct Holder {
    /// `Some` = 只对这一台车有效（蓝旗）。
    car: Option<CarId>,
    flag: FlagKind,
    since: u64,
    /// 这面旗建议的限速（黄旗区限速）。同一时刻挂多面旗时取**最慢**的那个。
    speed_limit_mps: Option<f64>,
}

/// 旗帜板。按**事故 id** 记账：事故关闭就撤旗，不需要另写一套超时逻辑。
#[derive(Clone, Debug, Default)]
pub(crate) struct Flags {
    holders: BTreeMap<u64, Holder>,
}

impl Flags {
    /// 全场旗从什么时候开始挂的（取最早的那个持有者）。
    pub(crate) fn since(&self, flag: FlagKind) -> Option<u64> {
        self.holders
            .values()
            .filter(|holder| holder.car.is_none() && holder.flag == flag)
            .map(|holder| holder.since)
            .min()
    }

    /// 当前最高级别的全场旗。
    pub(crate) fn top(&self) -> Option<FlagKind> {
        self.holders
            .values()
            .filter(|holder| holder.car.is_none())
            .map(|holder| holder.flag)
            .max_by_key(|flag| precedence(*flag))
    }

    pub(crate) fn blue(&self, car: CarId) -> Option<FlagKind> {
        self.holders
            .values()
            .find(|holder| holder.car == Some(car))
            .map(|holder| holder.flag)
    }

    /// 全场限速建议：所有**全场旗**里最慢的那个。
    ///
    /// 黄旗 40、双黄没写限速时仍然是 40——多挂一面旗不会把限速放宽。
    pub(crate) fn speed_limit(&self) -> Option<f64> {
        self.holders
            .values()
            .filter(|holder| holder.car.is_none())
            .filter_map(|holder| holder.speed_limit_mps)
            .fold(None, |slowest: Option<f64>, limit| {
                Some(slowest.map_or(limit, |value| value.min(limit)))
            })
    }

    fn raise(
        &mut self,
        incident: u64,
        car: Option<CarId>,
        flag: FlagKind,
        tick: u64,
        speed_limit_mps: Option<f64>,
    ) {
        self.holders.insert(
            incident,
            Holder {
                car,
                flag,
                since: tick,
                speed_limit_mps,
            },
        );
    }

    fn release(&mut self, incident: u64) -> Option<Holder> {
        self.holders.remove(&incident)
    }

    fn release_car(&mut self, car: CarId) {
        self.holders.retain(|_, holder| holder.car != Some(car));
    }
}

fn precedence(flag: FlagKind) -> u8 {
    match flag {
        FlagKind::Red => 4,
        FlagKind::DoubleYellow => 3,
        FlagKind::Yellow => 2,
        FlagKind::Blue => 1,
    }
}

/// 事故的身份 = `(事件, 当事车, 对方车)`。会话级事故两个车都是 `None`。
type IncidentKey = (String, Option<CarId>, Option<CarId>);

/// 阶梯计数的历史：每次违规记下 `(tick, lap)`，按 `window_laps` 裁剪。
type LadderLog = BTreeMap<(String, Option<CarId>), Vec<(u64, u32)>>;

struct Incident {
    id: u64,
    since: u64,
    measures: Measures,
    /// 每个 stage 最近一次触发的 tick；`None` = 还没触发。
    fired: Vec<Option<u64>>,
}

/// 一次阶段命中的执行请求。先收集、后统一应用，避免「边遍历边改」。
struct EffectRequest {
    incident: u64,
    event: String,
    car: Option<CarId>,
    other: Option<CarId>,
    effect: Effect,
}

struct PhaseState {
    kind: SessionPhase,
    /// 本阶段最早什么时候能结束。
    until: Option<u64>,
    ending_ticks: u64,
    cooldown_ticks: u64,
    last_end: Option<u64>,
    speed_limit_mps: Option<f64>,
}

impl Default for PhaseState {
    fn default() -> Self {
        Self {
            kind: SessionPhase::Formation,
            until: None,
            ending_ticks: 0,
            cooldown_ticks: 0,
            last_end: None,
            speed_limit_mps: None,
        }
    }
}

pub struct RaceControl {
    rules: RuleSet,
    session: SessionConfig,
    hz: u32,
    tick: u64,
    started: bool,
    cars: BTreeMap<CarId, CarTrack>,
    incidents: BTreeMap<IncidentKey, Incident>,
    next_incident: u64,
    flags: Flags,
    orders: BTreeMap<CarId, (OrderKind, u64)>,
    /// 阶梯计数：`(事件, 车)` → 各次违规的 `(tick, lap)`。
    counters: LadderLog,
    ledger: PenaltyLedger,
    phase: PhaseState,
    events: VecDeque<RaceEvent>,
    stop_thresholds: Vec<f64>,
    finish_count: u32,
    /// 绿旗那一刻的 tick，计时会话的时钟从这里起算。`None` = 还没发车。
    green_tick: Option<u64>,
    /// 脚本宿主；赛规没用到 Lua 时是 `None`（不建解释器）。
    scripts: Option<crate::script::ScriptHost>,
}

impl RaceControl {
    pub fn new(rules: RuleSet, session: SessionConfig) -> Result<Self, RulesetError> {
        rules.validate()?;
        let hz = rules.clock.tick_hz.max(1);

        // 慢速阈值来自规则集，`CarTrack` 每个 tick 只做比较，不做查表。
        let mut thresholds: Vec<f64> = rules
            .events
            .values()
            .filter(|event| event.detect.kind == crate::ruleset::DetectKind::Stopped)
            .filter_map(|event| event.detect.speed_mps)
            .collect();
        thresholds.sort_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));
        thresholds.dedup_by(|a, b| (*a - *b).abs() < 1e-9);

        // 只有真的用到脚本才建解释器：数学上不可能出错的事别让所有赛规都付代价。
        let scripts = if crate::script::uses_scripts(&rules) {
            Some(crate::script::ScriptHost::new(&rules).map_err(|message| {
                RulesetError::Script {
                    id: rules.id.clone(),
                    message,
                }
            })?)
        } else {
            None
        };

        Ok(Self {
            rules,
            session,
            hz,
            tick: 0,
            started: false,
            cars: BTreeMap::new(),
            incidents: BTreeMap::new(),
            next_incident: 0,
            flags: Flags::default(),
            orders: BTreeMap::new(),
            counters: BTreeMap::new(),
            ledger: PenaltyLedger::default(),
            phase: PhaseState::default(),
            events: VecDeque::new(),
            stop_thresholds: thresholds,
            finish_count: 0,
            green_tick: None,
            scripts,
        })
    }

    /// 运行期被判定失效的脚本：`(函数名, 原因)`。
    ///
    /// 调用方（Godot 胶水）负责把它们记进日志；这里只给事实，不打印。
    pub fn script_failures(&self) -> Vec<(String, String)> {
        self.scripts
            .as_ref()
            .map(crate::script::ScriptHost::failures)
            .unwrap_or_default()
    }

    pub fn rules(&self) -> &RuleSet {
        &self.rules
    }

    pub fn session(&self) -> SessionConfig {
        self.session
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn phase(&self) -> SessionPhase {
        self.phase.kind
    }

    /// 赛会是否在运行（`update` 被调用过）。
    pub fn is_active(&self) -> bool {
        self.started
    }

    pub fn total_laps(&self) -> u32 {
        self.session.total_laps
    }

    /// 领先车的圈数。
    pub fn leader_lap(&self) -> u32 {
        self.cars.values().map(|track| track.lap).max().unwrap_or(0)
    }

    /// 是否已经挥过格旗（领先车跑完规定圈数，或阶段就是 `Chequered`）。
    pub fn checkered(&self) -> bool {
        self.phase.kind == SessionPhase::Chequered
            || (self.session.total_laps > 0 && self.leader_lap() >= self.session.total_laps)
    }

    pub fn ledger(&self) -> &PenaltyLedger {
        &self.ledger
    }

    pub fn events(&self) -> &VecDeque<RaceEvent> {
        &self.events
    }

    pub fn time_s(&self) -> f64 {
        self.tick as f64 / f64::from(self.hz)
    }

    /// 绿旗至今的秒数。还没发车（`Formation`）时为 `0`。
    ///
    /// 与 [`Self::time_s`] 的区别：后者是「引擎跑了多久」，前者是「比赛跑了多久」。
    /// 计时会话的倒计时必须用这个，否则编队圈会把练习赛的时间吃掉。
    pub fn elapsed_s(&self) -> f64 {
        self.green_tick.map_or(0.0, |green| {
            self.tick.saturating_sub(green) as f64 / f64::from(self.hz)
        })
    }

    /// 计时会话的剩余秒数。不限时或还没发车时为 `None`。
    pub fn remaining_s(&self) -> Option<f64> {
        self.session
            .duration_s
            .filter(|seconds| *seconds > 0.0)
            .map(|duration| (duration - self.elapsed_s()).max(0.0))
    }

    /// 外部要求结束本节：赛程窗口到点、赛道关闭、转播切走。
    ///
    /// 与「时间到」走同一条路径——挥格旗、记 `Phase` 事件、`checkered()` 从此为
    /// `true`。已经是格旗时什么都不做，重复调用无害；编队圈里调用无效（还没开跑，
    /// 结束没有意义）。
    ///
    /// 判罚不由这里做：本节的最终名次照常由 `view()` 给出，该罚的时已经记在
    /// 罚单上了。
    pub fn force_checkered(&mut self) {
        if matches!(
            self.phase.kind,
            SessionPhase::Chequered | SessionPhase::Formation
        ) {
            return;
        }
        self.finish_session();
    }

    /// 挥格旗并记事件。
    fn finish_session(&mut self) {
        self.set_phase(SessionPhase::Chequered, 0, None);
        self.phase.until = None;
        self.phase.speed_limit_mps = None;
        self.log(
            EventKind::Phase {
                phase: SessionPhase::Chequered,
            },
            None,
            None,
            None,
        );
    }

    /// 绿旗/红旗结束：由会话流程外部调用，不占用规则。
    pub fn resume(&mut self) {
        if matches!(
            self.phase.kind,
            SessionPhase::Red | SessionPhase::Vsc | SessionPhase::VscEnding
        ) {
            self.set_phase(SessionPhase::Racing, 0, None);
            self.green_tick.get_or_insert(self.tick);
            self.phase.last_end = Some(self.tick);
            self.phase.speed_limit_mps = None;
            let phase = self.phase.kind;
            self.log(EventKind::Phase { phase }, None, None, None);
        }
    }

    /// 推进一个 tick。tick 回退的帧被忽略（重放/乱序保护）。
    pub fn update(&mut self, frame: &TickFrame) {
        if self.started && frame.tick <= self.tick {
            return;
        }
        self.started = true;
        self.tick = frame.tick;

        // 发车信号：`Formation` 只由外部事实推进，不由任何规则推进。
        if frame.racing && self.phase.kind == SessionPhase::Formation {
            self.set_phase(SessionPhase::Racing, 0, None);
            // 计时会话的时钟从绿旗起算，编队圈不算时间。
            self.green_tick = Some(self.tick);
            let phase = self.phase.kind;
            self.log(EventKind::Phase { phase }, None, None, None);
        }

        self.ingest(frame);
        self.advance_phase();
        let hits = detect::run(&DetectCtx {
            rules: &self.rules,
            frame,
            tick: self.tick,
            hz: self.hz,
            cars: &self.cars,
            flags: &self.flags,
            standing_start: self.session.standing_start,
            scripts: self.scripts.as_ref(),
        });
        self.reconcile(hits);
        self.fire_stages();
        self.sync_speed_limit();
        // 计时会话到点挥格旗。放在最后：最后一 tick 的违规照样算数。
        self.check_time_limit();
    }

    fn ticks(&self, seconds: f64) -> u64 {
        (seconds.max(0.0) * f64::from(self.hz)).round() as u64
    }

    // ---------------------------------------------------------------- 吸收

    fn ingest(&mut self, frame: &TickFrame) {
        let dt_s = 1.0 / f64::from(self.hz);
        let thresholds = self.stop_thresholds.clone();
        let box_window = self.rules.pit.box_window;
        let pit_kmh = self.rules.pit.limit_kmh;

        let mut exits: Vec<(CarId, PitState)> = Vec::new();
        let mut laps: Vec<(CarId, u32)> = Vec::new();
        let mut retired: Vec<CarId> = Vec::new();

        for car in &frame.cars {
            let tick = self.tick;
            let track = self.cars.entry(car.car).or_insert_with(|| {
                let mut track = CarTrack::new(&thresholds, car);
                track.last_lap_tick = tick;
                track
            });

            if car.retired && !track.retired {
                track.retired = true;
                retired.push(car.car);
            }

            if track.start_progress_m.is_none() {
                track.start_progress_m = Some(car.progress_m);
            }
            let rate = if dt_s > 0.0 {
                (car.lateral_m - track.lateral_m) / dt_s
            } else {
                0.0
            };
            track.lateral_rate = track.lateral_rate * 0.7 + rate * 0.3;
            track.lateral_m = car.lateral_m;
            track.last_progress_m = car.progress_m;

            for (threshold, since) in &mut track.slow {
                if car.speed_mps < *threshold {
                    if since.is_none() {
                        *since = Some(self.tick);
                    }
                } else {
                    *since = None;
                }
            }

            if car.all_wheels_off() {
                if track.off.is_none() {
                    track.off = Some(OffTrack {
                        since: self.tick,
                        entry_progress_m: car.progress_m,
                        ref_speed_mps: track.on_track_speed_mps.max(8.0),
                        exit: None,
                    });
                }
            } else {
                if let Some(off) = &mut track.off
                    && off.exit.is_none()
                {
                    off.exit = Some((self.tick, car.progress_m));
                }
                track.on_track_speed_mps =
                    (track.on_track_speed_mps * 0.95 + car.speed_mps * 0.05).max(1.0);
            }
            if let Some(off) = track.off
                && let Some((exit, _)) = off.exit
                && self.tick.saturating_sub(exit) > u64::from(self.hz)
            {
                track.off = None;
            }

            // 进站过程
            if car.in_pit {
                if !track.pit.inside {
                    track.pit = PitState {
                        inside: true,
                        entry_tick: self.tick,
                        overspeed: car.kmh() > pit_kmh,
                        stop_s: 0.0,
                        max_stop_s: 0.0,
                    };
                } else {
                    if car.kmh() > pit_kmh {
                        track.pit.overspeed = true;
                    }
                    let in_box =
                        car.pit_progress >= box_window[0] && car.pit_progress <= box_window[1];
                    if in_box && car.speed_mps < 0.3 {
                        track.pit.stop_s += dt_s;
                        track.pit.max_stop_s = track.pit.max_stop_s.max(track.pit.stop_s);
                    } else {
                        track.pit.stop_s = 0.0;
                    }
                }
            } else if track.pit.inside {
                exits.push((car.car, std::mem::take(&mut track.pit)));
            }

            if car.lap > track.lap {
                track.lap = car.lap;
                laps.push((car.car, car.lap));
            }
        }

        for contact in &frame.contacts {
            for car in [contact.a, contact.b] {
                if let Some(track) = self.cars.get_mut(&car) {
                    let severity = contact.severity;
                    track.last_impact = Some(match track.last_impact {
                        Some((tick, previous)) if tick == self.tick => {
                            (self.tick, previous.max(severity))
                        }
                        _ => (self.tick, severity),
                    });
                }
            }
        }

        for (car, visit) in exits {
            self.settle_pit_visit(car, &visit);
        }
        for (car, lap) in laps {
            self.on_lap(car, lap);
        }
        for car in retired {
            self.flags.release_car(car);
            self.orders.remove(&car);
            self.log(EventKind::Retired, Some(car), None, None);
        }
    }

    fn settle_pit_visit(&mut self, car: CarId, visit: &PitState) {
        let served = self
            .ledger
            .serve_visit(car, visit.entry_tick, visit.max_stop_s, self.tick);
        for ticket in served {
            let event = ticket.event.clone();
            let kind = ticket.kind;
            self.log(
                EventKind::Served {
                    event,
                    penalty: kind,
                },
                Some(car),
                None,
                None,
            );
        }
    }

    fn on_lap(&mut self, car: CarId, lap: u32) {
        // 圈速：跨圈时刻之差。第一圈从发车算起，所以会包含编队圈的误差——
        // 真赛事也是这么记的（第一圈从绿旗开始）。
        let hz = f64::from(self.hz);
        if let Some(track) = self.cars.get_mut(&car) {
            let lap_s = self.tick.saturating_sub(track.last_lap_tick) as f64 / hz;
            // 有效性要在重置之前读：这一圈被 `invalidates_lap` 标过就不算数。
            let valid = !track.lap_invalid;
            track.last_lap_valid = valid;
            if lap_s > 0.0 && lap_s < 3600.0 {
                track.last_lap_s = Some(lap_s);
                // 排位赛的榜单只收有效圈，所以 `best_lap_s` 也必须只统计有效圈，
                // 否则「最快圈」可能是一圈已经被删掉的成绩。
                if valid {
                    track.best_lap_s = Some(track.best_lap_s.map_or(lap_s, |best| best.min(lap_s)));
                }
            }
            track.last_lap_tick = self.tick;
        }

        if self.session.total_laps > 0 && lap >= self.session.total_laps {
            let finished = self
                .cars
                .get(&car)
                .is_some_and(|track| track.finish_tick.is_some());
            if !finished {
                self.finish_count += 1;
                let order = self.finish_count;
                if let Some(track) = self.cars.get_mut(&car) {
                    track.finish_tick = Some(self.tick);
                    track.finish_order = Some(order);
                }
                self.log(EventKind::Finish { position: order }, Some(car), None, None);
            }
        }

        let extra_s = self.rules.penalty.serving.unserved_extra_s;
        let expired = self.ledger.expire(car, lap, extra_s, self.tick);
        for ticket in expired {
            let event = ticket.event.clone();
            let kind = ticket.kind;
            self.log(
                EventKind::Expired {
                    event,
                    penalty: kind,
                },
                Some(car),
                None,
                None,
            );
        }

        if let Some(track) = self.cars.get_mut(&car) {
            track.lap_invalid = false;
        }
    }

    // ---------------------------------------------------------------- 阶段机

    fn advance_phase(&mut self) {
        let Some(until) = self.phase.until else {
            return;
        };
        if self.tick < until {
            return;
        }
        match self.phase.kind {
            SessionPhase::Vsc => {
                let ending = self.phase.ending_ticks;
                self.phase.until = (ending > 0).then_some(self.tick + ending);
                self.phase.kind = SessionPhase::VscEnding;
                let phase = self.phase.kind;
                self.log(EventKind::Phase { phase }, None, None, None);
            }
            SessionPhase::VscEnding => {
                self.set_phase(SessionPhase::Racing, 0, None);
                self.phase.last_end = Some(self.tick);
                self.phase.speed_limit_mps = None;
                let phase = self.phase.kind;
                self.log(EventKind::Phase { phase }, None, None, None);
            }
            _ => {
                self.phase.until = None;
            }
        }
    }

    fn set_phase(
        &mut self,
        kind: SessionPhase,
        min_duration_ticks: u64,
        speed_limit_mps: Option<f64>,
    ) {
        self.phase.kind = kind;
        self.phase.until = (min_duration_ticks > 0).then_some(self.tick + min_duration_ticks);
        self.phase.speed_limit_mps = speed_limit_mps;
    }

    fn request_phase(&mut self, kind: PhaseKind, effect: &Effect) {
        let target = match kind {
            PhaseKind::Vsc => SessionPhase::Vsc,
            PhaseKind::VscEnding => SessionPhase::VscEnding,
            PhaseKind::Red => SessionPhase::Red,
            PhaseKind::Chequered => SessionPhase::Chequered,
        };
        if self.phase.kind == target {
            return;
        }
        if self.tick < self.ticks(effect.earliest_s.unwrap_or(0.0)) {
            return;
        }
        if let Some(last_end) = self.phase.last_end
            && self.tick
                < last_end
                    + self
                        .phase
                        .cooldown_ticks
                        .max(self.ticks(effect.cooldown_s.unwrap_or(0.0)))
        {
            return;
        }

        let min_ticks = self.ticks(effect.min_duration_s.unwrap_or(0.0));
        let speed_limit = effect.speed_limit_mps;
        self.set_phase(target, min_ticks, speed_limit);
        self.phase.ending_ticks = self.ticks(effect.ending_s.unwrap_or(0.0));
        self.phase.cooldown_ticks = self.ticks(effect.cooldown_s.unwrap_or(0.0));
        if matches!(target, SessionPhase::Red | SessionPhase::Chequered) {
            self.phase.until = None;
            self.phase.ending_ticks = 0;
        }
        self.log(EventKind::Phase { phase: target }, None, None, speed_limit);
    }

    fn sync_speed_limit(&mut self) {
        if !self.phase.kind.limits_speed() {
            self.phase.speed_limit_mps = None;
        }
    }

    /// 计时会话到点：挥格旗。
    ///
    /// 红旗期间时钟照走——真赛事的计时器不会因为出红旗就停（重新起跑后的剩余
    /// 时间仍然按原计划）。这里刻意不实现「红旗停表」，因为那需要一份独立的
    /// 暂停累计，而它属于赛程而不是判罚。
    fn check_time_limit(&mut self) {
        if matches!(
            self.phase.kind,
            SessionPhase::Red | SessionPhase::Chequered | SessionPhase::Formation
        ) {
            return;
        }
        let Some(remaining) = self.remaining_s() else {
            return;
        };
        if remaining > 0.0 {
            return;
        }
        self.finish_session();
    }

    // ---------------------------------------------------------------- 事故台账

    fn reconcile(&mut self, hits: Vec<detect::Hit>) {
        let mut seen: BTreeSet<IncidentKey> = BTreeSet::new();
        let dt_s = 1.0 / f64::from(self.hz);

        for hit in hits {
            let key: IncidentKey = (hit.event.clone(), hit.car, hit.other);
            seen.insert(key.clone());
            if let Some(incident) = self.incidents.get_mut(&key) {
                let blocking_s = if hit.measures.blocking {
                    incident.measures.blocking_s + dt_s
                } else {
                    0.0
                };
                incident.measures = Measures {
                    blocking_s,
                    ..hit.measures
                };
                continue;
            }

            if let Some(event) = self.rules.event(&hit.event)
                && event.detect.require_blocking.unwrap_or(false)
                && !hit.measures.blocking
            {
                continue;
            }

            let stages = self
                .rules
                .event(&hit.event)
                .map_or(0, |event| event.stages.len());
            self.next_incident += 1;
            let id = self.next_incident;
            self.incidents.insert(
                key,
                Incident {
                    id,
                    since: self.tick,
                    measures: hit.measures,
                    fired: vec![None; stages],
                },
            );
            self.log(
                EventKind::Incident {
                    event: hit.event.clone(),
                },
                hit.car,
                hit.other,
                Some(hit.measures.gain_s.max(hit.measures.severity)),
            );
        }

        // 碰撞是**瞬时**的：本 tick 有接触，下一 tick 就没有了。但「把对方撞退赛」
        // 要等对方真的退赛才知道，所以接触类事故要留一段观察窗，期间每 tick 刷新
        // `other_retired`，其余状态冻结。
        let hold = self.ticks(CONTACT_OBSERVE_S);
        let mut closed: Vec<IncidentKey> = Vec::new();
        let mut kept: Vec<(IncidentKey, bool)> = Vec::new();
        for (key, incident) in &self.incidents {
            if seen.contains(key) {
                continue;
            }
            let observing =
                self.is_contact(key) && self.tick.saturating_sub(incident.since) <= hold;
            if observing {
                let retired = key
                    .2
                    .and_then(|other| self.cars.get(&other))
                    .is_some_and(|track| track.retired);
                kept.push((key.clone(), retired));
            } else {
                closed.push(key.clone());
            }
        }
        for (key, retired) in kept {
            if let Some(incident) = self.incidents.get_mut(&key) {
                incident.measures.other_retired |= retired;
            }
        }
        for key in closed {
            if let Some(incident) = self.incidents.remove(&key) {
                self.release_incident(incident.id);
            }
        }
    }

    fn is_contact(&self, key: &IncidentKey) -> bool {
        self.rules
            .events
            .get(&key.0)
            .is_some_and(|event| event.detect.kind == crate::ruleset::DetectKind::Contact)
    }

    /// 事故关闭：撤掉它挂的旗、撤掉它下的指令。
    ///
    /// 只有**最后一个**持有者退出时才记「撤旗」——同一面黄旗可能被多起事故
    /// 同时挂着（停住的车 + 撞车的），先退出的那起不该被记成撤旗。
    fn release_incident(&mut self, incident: u64) {
        if let Some(holder) = self.flags.release(incident) {
            let still_held = match holder.car {
                Some(car) => self.flags.blue(car).is_some(),
                None => self.flags.since(holder.flag).is_some(),
            };
            if !still_held {
                self.log(
                    EventKind::Flag {
                        flag: holder.flag,
                        raised: false,
                    },
                    holder.car,
                    None,
                    None,
                );
            }
        }
        self.orders.retain(|_, (_, owner)| *owner != incident);
    }

    // ---------------------------------------------------------------- 分级判定

    fn fire_stages(&mut self) {
        let mut requests = Vec::new();

        for (key, incident) in self.incidents.iter_mut() {
            let Some(event) = self.rules.events.get(&key.0) else {
                continue;
            };
            for (index, stage) in event.stages.iter().enumerate() {
                if index >= incident.fired.len() {
                    break;
                }
                // 作用域不匹配的 stage 在这场比赛里当作不存在：既不执行，也不占
                // `fired` 槽位——所以正赛里排在排位专用 stage 之后的那一级仍然能
                // 正常首次触发。
                if !stage.scope.allows(self.session.kind, self.phase.kind) {
                    continue;
                }
                if !condition_holds(&incident.measures, &stage.when, event) {
                    continue;
                }
                let repeat = stage
                    .then
                    .repeat_after_s
                    .map(|seconds| (seconds.max(0.0) * f64::from(self.hz)).round() as u64);
                // 同一级可以重复触发（`repeat_after_s`），否则一辈子只触发一次。
                if let Some(at) = incident.fired[index] {
                    match repeat {
                        Some(window) if self.tick >= at + window => {}
                        _ => continue,
                    }
                }
                incident.fired[index] = Some(self.tick);
                requests.push(EffectRequest {
                    incident: incident.id,
                    event: key.0.clone(),
                    car: key.1,
                    other: key.2,
                    effect: stage.then.clone(),
                });
            }
        }

        for request in requests {
            self.apply_effect(request);
        }
    }

    fn apply_effect(&mut self, request: EffectRequest) {
        let effect = request.effect.clone();

        if let Some(flag) = effect.flag {
            match flag {
                FlagKind::Blue => {
                    if let Some(car) = request.car {
                        self.flags
                            .raise(request.incident, Some(car), flag, self.tick, None);
                        self.log(
                            EventKind::Flag { flag, raised: true },
                            Some(car),
                            None,
                            None,
                        );
                    }
                }
                _ => {
                    self.flags.raise(
                        request.incident,
                        None,
                        flag,
                        self.tick,
                        effect.speed_limit_mps,
                    );
                    self.log(
                        EventKind::Flag { flag, raised: true },
                        None,
                        None,
                        effect.speed_limit_mps,
                    );
                }
            }
        }

        if let Some(phase) = effect.phase {
            self.request_phase(phase, &effect);
        }

        if let Some(order) = effect.order
            && let Some(car) = request.car
        {
            self.orders.insert(car, (order, request.incident));
            self.log(EventKind::Order { order }, Some(car), None, None);
        }

        if effect.invalidates_lap == Some(true)
            && let Some(car) = request.car
            && let Some(track) = self.cars.get_mut(&car)
        {
            track.lap_invalid = true;
            self.log(EventKind::LapInvalid, Some(car), None, None);
        }

        if let Some(ladder) = &effect.ladder {
            self.issue_penalty(&request, ladder, &effect);
        }
    }

    fn issue_penalty(&mut self, request: &EffectRequest, ladder: &[PenaltyKind], effect: &Effect) {
        let Some(car) = request.car else {
            return;
        };
        let lap = self.cars.get(&car).map_or(0, |track| track.lap);
        let window = effect.window_laps.unwrap_or(0);
        let key = (request.event.clone(), Some(car));

        let entries = self.counters.entry(key).or_default();
        if window > 0 {
            entries.retain(|(_, entry_lap)| lap.saturating_sub(*entry_lap) < window);
        }
        let index = entries.len();
        let kind = if index < ladder.len() {
            ladder[index]
        } else {
            effect
                .ladder_repeat
                .or_else(|| ladder.last().copied())
                .unwrap_or(PenaltyKind::None)
        };
        entries.push((self.tick, lap));

        let serving = &self.rules.penalty.serving;
        let kind = fit_to_session(kind, self.session.kind, serving.drive_through_as_time_s);
        let issued = self
            .ledger
            .issue(car, &request.event, kind, self.tick, lap, serving)
            .map(|ticket| ticket.kind);
        if let Some(kind) = issued {
            self.log(
                EventKind::Penalty {
                    event: request.event.clone(),
                    penalty: kind,
                },
                Some(car),
                request.other,
                Some(f64::from(kind.time_seconds())),
            );
        }
    }

    // ---------------------------------------------------------------- 输出

    fn log(
        &mut self,
        kind: EventKind,
        car: Option<CarId>,
        other: Option<CarId>,
        value: Option<f64>,
    ) {
        if self.events.len() >= EVENT_CAP {
            self.events.pop_front();
        }
        self.events.push_back(RaceEvent {
            tick: self.tick,
            car,
            other,
            kind,
            value,
        });
    }

    /// 名次表。**唯一**的名次来源——HUD 不该再自己按进度排一遍。
    pub fn standings(&self) -> Vec<Standing> {
        let mut rows: Vec<Standing> = self
            .cars
            .iter()
            .map(|(car, track)| Standing {
                car: *car,
                position: 0,
                lap: track.lap,
                progress_m: track.last_progress_m,
                retired: track.retired,
                finish_time_s: track
                    .finish_tick
                    .map(|tick| tick as f64 / f64::from(self.hz)),
                pending_time_s: self.ledger.pending_time_s(*car),
                finish_order: track.finish_order,
                last_lap_s: track.last_lap_s,
                last_lap_valid: track.last_lap_valid,
                best_lap_s: track.best_lap_s,
            })
            .collect();

        // `auto` 在这里落地：排位/练习排圈速榜，正赛/冲刺排修正时间。
        let mode = self.rules.result.mode.resolve(self.session.kind.class());
        // `apply_at_finish = false` 是「罚时只显示、不改名次」：即使选了
        // `corrected_time`，也退回冲线顺序（街机/新手场的口径）。
        let corrected =
            mode == ClassificationMode::CorrectedTime && self.rules.penalty.serving.apply_at_finish;
        match mode {
            ClassificationMode::FastestLap => rows.sort_by(compare_best_lap),
            _ => rows.sort_by(|a, b| compare(a, b, corrected)),
        }
        for (index, row) in rows.iter_mut().enumerate() {
            row.position = index as u32 + 1;
        }
        rows
    }

    pub fn view(&self) -> RaceView {
        let standings = self.standings();
        let cars = standings
            .iter()
            .map(|standing| {
                let track = self.cars.get(&standing.car);
                CarView {
                    car: standing.car,
                    position: standing.position,
                    lap: standing.lap,
                    last_lap_s: standing.last_lap_s,
                    best_lap_s: standing.best_lap_s,
                    last_lap_valid: standing.last_lap_valid,
                    flag: self.flags.blue(standing.car),
                    order: self.orders.get(&standing.car).map(|(order, _)| *order),
                    pending_time_s: standing.pending_time_s,
                    lap_invalid: track.is_some_and(|track| track.lap_invalid),
                    retired: standing.retired,
                    finish_time_s: standing.finish_time_s,
                    penalties: self.ledger.for_car(standing.car),
                }
            })
            .collect();

        RaceView {
            tick: self.tick,
            session: SessionView {
                kind: self.session.kind,
                phase: self.phase.kind,
                flag: self.flags.top(),
                speed_limit_mps: self
                    .phase
                    .speed_limit_mps
                    .or_else(|| self.flags.speed_limit()),
                elapsed_s: self.elapsed_s(),
                duration_s: self.session.duration_s.filter(|seconds| *seconds > 0.0),
                remaining_s: self.remaining_s(),
            },
            cars,
        }
    }
}

/// 判定组合求值。空 `when` = 恒成立。
fn condition_holds(measures: &Measures, condition: &Condition, event: &EventRules) -> bool {
    if condition.all.is_empty() && condition.any.is_empty() && condition.not.is_empty() {
        return true;
    }
    let holds = |name: &String| predicate(name, measures, event);
    condition.all.iter().all(holds)
        && (condition.any.is_empty() || condition.any.iter().any(holds))
        && !condition.not.iter().any(holds)
}

/// 判定词表。加新判定要同时改 `validate::PREDICATES`，否则配置写不出来。
fn predicate(name: &str, measures: &Measures, event: &EventRules) -> bool {
    match name {
        "gained_time" => measures.gain_s >= event.detect.advantage_s.unwrap_or(0.05),
        "blocking" => measures.blocking,
        "blocking_long" => measures.blocking_s >= event.detect.blocking_s.unwrap_or(3.0),
        "gave_way" => measures.gave_way,
        "other_retired" => measures.other_retired,
        "fault_found" => measures.fault,
        // 加载期已校验过，走到这里说明规则集是程序构造的且没校验。
        _ => false,
    }
}

/// 排位赛的排序：最快**有效**圈。没有有效圈的排在最后，退赛的再往后。
fn compare_best_lap(a: &Standing, b: &Standing) -> Ordering {
    if a.retired != b.retired {
        return a.retired.cmp(&b.retired);
    }
    match (a.best_lap_s, b.best_lap_s) {
        (Some(left), Some(right)) => left.partial_cmp(&right).unwrap_or(Ordering::Equal),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => b
            .progress_m
            .partial_cmp(&a.progress_m)
            .unwrap_or(Ordering::Equal),
    }
}

/// 没有服刑环节的会话里，服刑单当场折算成罚时。
///
/// 这是**兜底**，不是常规路径：正常的排位赛赛规应该用 `scope.session` 把
/// 开服刑单的那一级排除掉。但赛规是可以跨会话复用的，一旦有人拿正赛赛规
/// 去跑排位，宁可折算成罚时，也不要留一张永远 pending 的单。
fn fit_to_session(kind: PenaltyKind, session: SessionKind, dt_as_time_s: f64) -> PenaltyKind {
    if session.class().can_serve_penalty() {
        return kind;
    }
    match kind {
        PenaltyKind::DriveThrough => PenaltyKind::Time(dt_as_time_s.max(0.0) as f32),
        PenaltyKind::StopGo(seconds) => PenaltyKind::Time(seconds),
        other => other,
    }
}

fn compare(a: &Standing, b: &Standing, corrected: bool) -> Ordering {
    if a.retired != b.retired {
        return a.retired.cmp(&b.retired);
    }
    match (a.finish_time_s, b.finish_time_s) {
        (Some(_), None) => return Ordering::Less,
        (None, Some(_)) => return Ordering::Greater,
        (Some(_), Some(_)) => {
            let ordering = if corrected {
                a.corrected_time_s()
                    .partial_cmp(&b.corrected_time_s())
                    .unwrap_or(Ordering::Equal)
            } else {
                a.finish_order.cmp(&b.finish_order)
            };
            if ordering != Ordering::Equal {
                return ordering;
            }
        }
        (None, None) => {}
    }
    b.progress_m
        .partial_cmp(&a.progress_m)
        .unwrap_or(Ordering::Equal)
}
