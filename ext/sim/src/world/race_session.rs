//! 赛会胶水层：把模拟侧的采样翻译成 `vettura-race-control` 的帧，再把结论翻译成
//! HUD 认的 `race_info` 字典。
//!
//! 这一层存在的理由只有一个：**引擎只认事实和 tick，模拟侧只有位置和速度**。
//! 中间那些换算（进度累计、圈数、进站进度、接触配对）必须有人做，而且只能在
//! 这里做——引擎里一旦掺进 `dt` 或 Godot 类型，服务端就用不了了。
//!
//! 三件事刻意留在这一层：
//!
//! - **圈速**：引擎记的是「跨圈 tick 差」，转成秒是显示问题；
//! - **进站流程**：进站线投影、车位停留、换胎完成的时序属于模拟侧；
//! - **HUD 文案**：引擎只给结构化事件，拼成句子是客户端的事（`TODO(P3)` 里
//!   再交给 GDScript 的 `I18n`）。

use godot::prelude::*;
use vettura_race_control::{
    CarFrame, CarId, Contact, EventKind, FlagKind, LimitZones, PenaltyStatus, RaceControl,
    RaceEvent, RaceView, RuleSet, SessionClass, SessionConfig, SessionPhase, TickFrame,
};

/// 格旗之后等多久才结算。给 HUD 显示 CHEQUERED 的时间，也给最后一台车冲线的余量。
const SETTLE_S: f32 = 5.0;

/// 起步方式。与编队圈正交，判罚口径由 `SessionConfig.standing_start` 决定。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StartMode {
    Standing,
    Rolling,
    PitLane,
}

/// 起步程序参数。合成一个结构，避免 `RaceSession::new` 参数爆炸。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StartConfig {
    pub mode: StartMode,
    pub formation_laps: u32,
    pub lights_delay_s: f32,
    /// 本节是否启用围场锁定。
    pub setup_lock: bool,
}

/// 绿旗之前的起步子状态。
///
/// `arm()` 之后不是直接开跑，而是先走编队圈 → 灯光延迟。
/// 这段期间 `race-control` 完全不推进（不计时、不判罚、不记圈），
/// 物理照常跑——车真的在赛道上绕圈。
#[derive(Clone, Copy, Debug, PartialEq)]
enum StartPhase {
    /// 还没 arm，格上待命。
    Pending,
    /// 编队圈进行中：`remaining` 是还剩几圈。
    Formation { remaining: u32 },
    /// 回格停稳，等灯光延迟（秒）。
    LightsOut { wait_s: f32 },
    /// 绿旗，赛会开始推进。
    Racing,
}

impl StartPhase {
    /// 一辆车跨过起点线：若已完成 `needed` 圈就记一次。
    fn note_lap(&mut self, done: &mut u32, needed: u32) {
        if let Self::Formation { remaining } = *self
            && *done < remaining
        {
            *done = done.saturating_add(1).min(needed);
        }
    }

    /// 所有车都跑完所需圈数 → 进入灯光等待。
    /// `min_done` 是全场完成圈数的最小值，小于 `needed` 就还得等。
    fn all_formation_done(&mut self, min_done: u32, needed: u32, lights_delay_s: f32) {
        if matches!(self, Self::Formation { .. }) && needed > 0 && min_done >= needed {
            *self = Self::LightsOut {
                wait_s: lights_delay_s,
            };
        }
    }

    /// 推进灯光倒计时；返回是否已经绿旗。
    fn tick_lights(&mut self, dt: f32) -> bool {
        if let Self::LightsOut { wait_s } = *self {
            let wait = wait_s - dt.max(0.0);
            if wait <= 0.0 {
                *self = Self::Racing;
                true
            } else {
                *self = Self::LightsOut { wait_s: wait };
                false
            }
        } else {
            matches!(self, Self::Racing)
        }
    }
}

/// 模拟侧一辆车在本帧的采样。字段都是「引擎要什么就给什么」，不做判断。
pub(super) struct Sample {
    pub position: glam::Vec3,
    pub forward: glam::Vec3,
    pub speed_mps: f32,
    /// 车身半宽（米），并排/接触判定用。
    pub half_width_m: f32,
    /// 沿 AI 线的位置（米，圈内）。
    pub along_m: f32,
    /// 相对中心线的横向偏移（米）。
    pub lateral_m: f32,
    pub wheels_off: u8,
    /// 进站线进度 `0..=1`；不在进站线上为 `None`。
    pub pit_progress: Option<f32>,
    /// 离出生点的水平距离，米。用于判定"驶出车库"。
    pub from_spawn_m: f32,
    pub tyre_wear: f32,
}

impl Sample {
    /// 车辆还没接上物理时的占位采样：位置在原点、速度为 0，引擎会当成「停住」，
    /// 所以调用方应当在接上之前不要开赛（`start_race` 已经保证有车）。
    pub(super) fn empty() -> Self {
        Self {
            position: glam::Vec3::ZERO,
            forward: glam::Vec3::new(0.0, 0.0, -1.0),
            speed_mps: 0.0,
            half_width_m: 1.0,
            along_m: 0.0,
            lateral_m: 0.0,
            wheels_off: 0,
            pit_progress: None,
            from_spawn_m: 0.0,
            tyre_wear: 0.0,
        }
    }
}

/// 一辆车的进站流程状态（HUD 与 AI 都要读）。
#[derive(Clone, Copy, Debug, Default)]
struct PitState {
    inside: bool,
    progress: f32,
    stop_s: f32,
    in_box: bool,
    serviced: bool,
    requested: bool,
}

pub(super) struct RaceSession {
    control: RaceControl,
    rules: RuleSet,
    config: SessionConfig,
    /// 绿旗之前整场挂起：不推进 tick，赛会停在 `Formation`。
    /// 发车倒计时、换节摆格都靠它——车还没停稳就开始判「停在赛道上」很难解释。
    armed: bool,
    hz: u32,
    tick: u64,
    /// 不足一个 tick 的余量，按时间累加（引擎只认整数 tick）。
    accum_s: f32,
    elapsed_s: f32,
    length_m: f32,
    sector_count: u8,
    /// 赛道的「白线区」；空表示全圈都判（或该赛规不用 authored）。
    limit_zones: Vec<(f32, f32)>,
    /// 每车已完成圈数与上一帧的圈内位置，用于跨圈检测。
    laps: Vec<u32>,
    prev_along: Vec<f32>,
    pit: Vec<PitState>,
    /// 本帧完成的进站服务（WorldBody 负责换胎加油）。
    services: Vec<usize>,
    message: Option<(String, &'static str)>,
    message_until_s: f32,
    ruleset_id: String,
    /// 第一次看到格旗的会话时刻，用来给「冲线后等几秒再结算」计时。
    checkered_at_s: Option<f32>,
    /// 绿旗前的起步子状态。
    start_phase: StartPhase,
    /// 起步方式。
    start_mode: StartMode,
    /// 灯光延迟秒数。
    lights_delay_s: f32,
    /// 编队圈跨线计数：每车 `prev_along` 回绕一次记一圈。
    formation_laps_done: Vec<u32>,
    /// 编队圈总圈数。
    formation_total: u32,
    /// 围场锁定：每车一张调校快照。`None` = 还没出库。
    locked_setups: Vec<Option<vettura_physics::CarSetup>>,
    /// 围场锁定的枚举项（配方），与数值表分开。
    locked_enums: Vec<Option<vettura_physics::CarSetupEnums>>,
    /// 本节是否启用围场锁定（`lock_at != never`）。
    setup_lock_enabled: bool,
    /// 已经上报过几条脚本失效（增量上报用）。
    reported_script_failures: usize,
}

impl RaceSession {
    pub(super) fn new(
        ruleset_id: &str,
        config: SessionConfig,
        car_count: usize,
        length_m: f32,
        sector_count: u8,
        start: StartConfig,
        // 赛道的「白线区」（圈内归一化区间）；空表示赛道没有 `limit_zones.ini`。
        limit_zones: Vec<(f32, f32)>,
    ) -> Result<Self, String> {
        // 走包感知的加载器：`config/rulesets/<id>/` 里的 `.lua` 会挂到
        // `RuleSet::scripts` 上，并因此进入摘要。
        let rules = super::ruleset::load(ruleset_id)?;
        let hz = rules.clock.tick_hz.max(1);
        // `zones = "authored"` 必须有赛道分区数据；没有就拒绝开局，而不是
        // 悄悄按全圈处理。加数据的方法见 track 的 `limit_zones.ini`。
        let uses_authored_zones = rules
            .events
            .values()
            .any(|event| event.enabled && event.detect.zones == Some(LimitZones::Authored));
        if uses_authored_zones && limit_zones.is_empty() {
            return Err(format!(
                "赛规 {ruleset_id} 使用 zones=\"authored\"，但赛道没有 \
                 <layout>/data/limit_zones.ini；请补分区文件或把 zones 改成 \"all\""
            ));
        }
        let control = RaceControl::new(rules.clone(), config).map_err(|error| error.to_string())?;
        Ok(Self {
            control,
            rules,
            config,
            armed: false,
            hz,
            tick: 0,
            accum_s: 0.0,
            elapsed_s: 0.0,
            length_m: length_m.max(1.0),
            sector_count: sector_count.max(1),
            limit_zones,
            reported_script_failures: 0,
            laps: vec![0; car_count],
            prev_along: vec![0.0; car_count],
            pit: vec![PitState::default(); car_count],
            services: Vec::new(),
            message: None,
            message_until_s: 0.0,
            ruleset_id: ruleset_id.to_owned(),
            checkered_at_s: None,
            start_phase: StartPhase::Pending,
            start_mode: start.mode,
            lights_delay_s: start.lights_delay_s.max(0.0),
            formation_laps_done: vec![0; car_count],
            formation_total: start.formation_laps,
            locked_setups: vec![None; car_count],
            locked_enums: vec![None; car_count],
            setup_lock_enabled: start.setup_lock,
        })
    }

    /// 赛程窗口到点：提前挥格旗，按当时的名次结算。
    ///
    /// 若还在起步程序（编队圈/灯光等待），先快进到绿旗——否则 `RaceControl`
    /// 在 Formation 阶段会忽略格旗，窗口永远到不了点。快进只是让判罚生效，
    /// 车的物理位置不动；此时按当时的名次结算是合理的（还没真正开跑）。
    pub(super) fn force_checkered(&mut self) {
        if !matches!(self.start_phase, StartPhase::Racing) {
            self.start_phase = StartPhase::Racing;
        }
        self.control.force_checkered();
    }

    /// 放行起步程序：有编队圈就先跑编队圈，否则直接进灯光延迟。
    /// 重复调用无害。
    pub(super) fn arm(&mut self) {
        self.armed = true;
        if self.start_phase != StartPhase::Pending {
            return;
        }
        self.start_phase = if self.formation_total > 0 {
            StartPhase::Formation {
                remaining: self.formation_total,
            }
        } else {
            StartPhase::LightsOut {
                wait_s: self.lights_delay_s,
            }
        };
    }

    /// 当前起步阶段：`0` = 还没放行；`1..=N` = 编队圈第几圈；`-1` = 灯光等待；
    /// `-2` = 已经绿旗。给 HUD 显示。
    pub(super) fn formation_lap(&self) -> i32 {
        match self.start_phase {
            StartPhase::Pending => 0,
            StartPhase::Formation { remaining } => {
                (self.formation_total - remaining + 1).max(1) as i32
            }
            StartPhase::LightsOut { .. } => -1,
            StartPhase::Racing => -2,
        }
    }

    pub(super) fn formation_total(&self) -> u32 {
        self.formation_total
    }

    /// 当前起步方式，给 HUD 显示（pit_lane 要提示"依次放出"）。
    pub(super) fn start_mode(&self) -> StartMode {
        self.start_mode
    }

    /// 会话时钟（绿旗起算）。编队圈不算，HUD 的倒计时读它。
    pub(super) fn elapsed_s(&self) -> f64 {
        self.control.elapsed_s()
    }

    /// 计时会话剩余秒数；圈赛为 `None`。
    pub(super) fn time_left_s(&self) -> Option<f64> {
        self.control.remaining_s()
    }

    /// 会话是否该结算了：格旗之后留 `SETTLE_S` 秒给 HUD 显示，也给最后一台车冲线。
    pub(super) fn is_over(&self) -> bool {
        self.checkered_at_s
            .is_some_and(|at| self.elapsed_s - at >= SETTLE_S)
    }

    /// 赛会视图（名次、罚单、阶段）。周末交结果时直接用。
    pub(super) fn view(&self) -> RaceView {
        self.control.view()
    }

    /// 会话存在即「赛会在跑」——`stop_race` 会把整个 `RaceSession` 丢掉。
    pub(super) fn is_active(&self) -> bool {
        true
    }

    pub(super) fn total_laps(&self) -> u32 {
        self.control.total_laps()
    }

    pub(super) fn request_pit(&mut self, index: usize) {
        if let Some(pit) = self.pit.get_mut(index) {
            pit.requested = true;
        }
    }

    pub(super) fn pit_requested(&self, index: usize) -> bool {
        self.pit.get(index).is_some_and(|pit| pit.requested)
    }

    pub(super) fn pit_serviced(&self, index: usize) -> bool {
        self.pit.get(index).is_some_and(|pit| pit.serviced)
    }

    pub(super) fn pit_progress(&self, index: usize) -> f32 {
        self.pit.get(index).map_or(0.0, |pit| pit.progress)
    }

    pub(super) fn in_pit(&self, index: usize) -> bool {
        self.pit.get(index).is_some_and(|pit| pit.inside)
    }

    /// 取走本帧完成的进站服务。
    pub(super) fn take_services(&mut self) -> Vec<usize> {
        std::mem::take(&mut self.services)
    }

    /// 单车视图；索引越界或赛会还没跑过时返回 `None`。
    fn car(&self, index: usize) -> Option<vettura_race_control::CarView> {
        let view = self.control.view();
        view.cars
            .iter()
            .find(|car| car.car == index as CarId)
            .cloned()
    }

    pub(super) fn lap(&self, index: usize) -> u32 {
        self.car(index).map_or(0, |car| car.lap)
    }

    pub(super) fn finished(&self, index: usize) -> bool {
        self.car(index)
            .is_some_and(|car| car.finish_time_s.is_some())
    }

    pub(super) fn retired(&self, index: usize) -> bool {
        self.car(index).is_some_and(|car| car.retired)
    }

    pub(super) fn lap_invalid(&self, index: usize) -> bool {
        self.car(index).is_some_and(|car| car.lap_invalid)
    }

    /// 赛会给这辆车的限速（m/s）：全场限速与单车限速取更慢的。
    pub(super) fn speed_limit_mps(&self, index: usize) -> Option<f64> {
        let view = self.control.view();
        let global = view.session.speed_limit_mps;
        let car_limit = self.rules.pit.limit_kmh / 3.6;
        if self.in_pit(index) {
            return Some(global.map_or(car_limit, |value| value.min(car_limit)));
        }
        global
    }

    // ------------------------------------------------------------ 围场锁定

    /// 每帧检测"驶出车库"：车在赛道上（`pit_progress` 为 None）且离出生点
    /// 超过 `threshold_m` 时，返回需要锁定的车索引。锁定后不再检测该车。
    ///
    /// 这条判据对两种出生位置都成立：维修区起步的车过出口线后 pit_progress
    /// 变 None；格位出生的车一开始就是 None，动起来就算出库。
    pub(super) fn detect_garage_exits(
        &mut self,
        samples: &[Sample],
        threshold_m: f32,
    ) -> Vec<usize> {
        if !self.setup_lock_enabled {
            return Vec::new();
        }
        samples
            .iter()
            .enumerate()
            .filter(|(index, sample)| {
                *index < self.locked_setups.len()
                    && !self.setup_locked(*index)
                    && sample.pit_progress.is_none()
                    && sample.from_spawn_m >= threshold_m
            })
            .map(|(index, _)| index)
            .collect()
    }

    /// 该车是否已经锁定（`lock_at != never` 且已出库）。
    pub(super) fn setup_locked(&self, index: usize) -> bool {
        self.setup_lock_enabled && self.locked_setups.get(index).is_some_and(Option::is_some)
    }

    /// 出库：把当前调校快照进锁定表。已经锁过就不再覆盖——
    /// 同一节多次进出维修区，只锁第一次出库的值。
    pub(super) fn lock_setup(
        &mut self,
        index: usize,
        setup: &vettura_physics::CarSetup,
        enums: &vettura_physics::CarSetupEnums,
    ) -> bool {
        if !self.setup_lock_enabled || self.setup_locked(index) {
            return false;
        }
        if index >= self.locked_setups.len() {
            return false;
        }
        self.locked_setups[index] = Some(setup.clone());
        self.locked_enums[index] = Some(enums.clone());
        true
    }

    /// 读取锁定快照（供跨节继承与联机 digest）。
    pub(super) fn locked_setup(
        &self,
        index: usize,
    ) -> Option<(&vettura_physics::CarSetup, &vettura_physics::CarSetupEnums)> {
        let setup = self.locked_setups.get(index)?.as_ref()?;
        let enums = self.locked_enums.get(index)?.as_ref()?;
        Some((setup, enums))
    }

    /// 编队圈期间的限速（m/s）。非编队圈为 `None`。
    /// 限速让 AI 只能跟车，不会在编队圈里超车。
    pub(super) fn formation_speed_limit_mps(&self) -> Option<f64> {
        matches!(self.start_phase, StartPhase::Formation { .. }).then_some(22.0)
    }

    /// AI 的节奏系数：黄旗/VSC 收油，完赛/退赛停车。
    pub(super) fn pace_scale(&self, index: usize) -> f32 {
        let view = self.control.view();
        let Some(car) = view.car(index as CarId) else {
            return 1.0;
        };
        if car.retired || car.finish_time_s.is_some() {
            return 0.0;
        }
        match view.session.phase {
            SessionPhase::Vsc | SessionPhase::VscEnding => 0.55,
            // 格旗之后收油回场：别在结算窗口里继续刷圈速。
            SessionPhase::Chequered => 0.3,
            SessionPhase::Red => 0.0,
            _ => match view.session.flag {
                Some(FlagKind::Red) => 0.0,
                Some(FlagKind::DoubleYellow) => 0.6,
                Some(FlagKind::Yellow) => 0.72,
                _ => 1.0,
            },
        }
    }

    /// 推进起步程序。返回 `true` 表示已经绿旗，赛会可以开始推进。
    ///
    /// 编队圈期间只更新每车的圈内位置（`prev_along`），不喂赛会、不记比赛圈数。
    /// 这样 `RaceControl` 的计时、圈数、判罚都从绿旗那一帧起算。
    fn advance_start(&mut self, samples: &[Sample], dt: f32) -> bool {
        match self.start_phase {
            StartPhase::Pending => false,
            StartPhase::Formation { remaining } => {
                let total = self.formation_total;
                for (index, sample) in samples.iter().enumerate() {
                    if index >= self.formation_laps_done.len() {
                        continue;
                    }
                    // 与 build_frame 的跨圈检测同一口径：圈内位置回跳超过半圈。
                    // 首次观测只记基准（车出生在格位上，prev_along 还是 0），
                    // 否则会在第一帧误判跨圈。
                    if index < self.prev_along.len()
                        && self.prev_along[index] > 0.0
                        && sample.along_m + self.length_m * 0.5 < self.prev_along[index]
                    {
                        self.start_phase
                            .note_lap(&mut self.formation_laps_done[index], total);
                    }
                    self.prev_along[index] = sample.along_m;
                }
                // 每车都跑满 remaining 圈才放行；慢车不会被落下。
                if !samples.is_empty()
                    && samples.iter().enumerate().all(|(index, _)| {
                        index >= self.formation_laps_done.len()
                            || self.formation_laps_done[index] >= remaining
                    })
                {
                    let min_done = self.formation_laps_done.iter().copied().min().unwrap_or(0);
                    self.start_phase
                        .all_formation_done(min_done, remaining, self.lights_delay_s);
                }
                false
            }
            StartPhase::LightsOut { .. } => self.start_phase.tick_lights(dt),
            StartPhase::Racing => true,
        }
    }

    /// 推进赛会。`contacts` 是 `(a, b, severity)`，索引即车辆下标。
    ///
    /// 未 `arm()` 时整场挂起；`arm()` 后先走编队圈与灯光延迟，绿旗之前
    /// tick 不前进、会话时钟不走、进站流程也不动，但物理照常跑。
    pub(super) fn update(&mut self, samples: &[Sample], contacts: &[(usize, usize, f32)], dt: f32) {
        if !self.armed || !self.advance_start(samples, dt) {
            return;
        }
        let step = 1.0 / f64::from(self.hz);
        // 补 tick 有上限（8 个），时钟也必须用同一个上限，否则卡顿后
        // `elapsed_s` 会跑在 tick 前面，HUD 剩余时间与罚单 tick 互相漂移。
        let dt = dt.clamp(0.0, (step * 8.0) as f32);
        self.accum_s += dt;
        self.elapsed_s += dt;

        // 一次最多补 8 个 tick：卡顿一下不该把整场比赛补成雪崩。
        let mut emitted = 0;
        while f64::from(self.accum_s) >= step && emitted < 8 {
            self.accum_s -= step as f32;
            self.tick += 1;
            emitted += 1;

            let frames: Vec<CarFrame> = samples
                .iter()
                .enumerate()
                .map(|(index, sample)| self.build_frame(index, sample))
                .collect();
            let tick_contacts: Vec<Contact> = if emitted == 1 {
                contacts
                    .iter()
                    .map(|(a, b, severity)| Contact {
                        a: *a as CarId,
                        b: *b as CarId,
                        severity: f64::from(*severity),
                    })
                    .collect()
            } else {
                Vec::new()
            };
            self.control.update(&TickFrame {
                tick: self.tick,
                racing: true,
                cars: frames,
                contacts: tick_contacts,
            });
            self.advance_pit(step as f32, samples);
        }

        if self.control.checkered() && self.checkered_at_s.is_none() {
            self.checkered_at_s = Some(self.elapsed_s() as f32);
        }
        self.report_script_failures();
        self.ingest_events();
    }

    fn build_frame(&mut self, index: usize, sample: &Sample) -> CarFrame {
        // 跨圈：圈内位置回跳超过半圈。倒车不算（回跳没有那么大）。
        if index < self.prev_along.len() {
            let previous = self.prev_along[index];
            if sample.along_m + self.length_m * 0.5 < previous {
                self.laps[index] += 1;
            }
            self.prev_along[index] = sample.along_m;
        }
        let lap = self.laps.get(index).copied().unwrap_or(0);
        let sector = ((sample.along_m / self.length_m) * f32::from(self.sector_count))
            .clamp(0.0, f32::from(self.sector_count) - 1.0) as u8;
        // 圈内归一化位置：白线区按这个查表。
        let lap_fraction = (sample.along_m / self.length_m).rem_euclid(1.0);
        let limit_zone = self.limit_zones.is_empty()
            || self
                .limit_zones
                .iter()
                .any(|(start, end)| lap_fraction >= *start && lap_fraction <= *end);

        CarFrame {
            car: index as CarId,
            lap,
            progress_m: f64::from(lap) * f64::from(self.length_m) + f64::from(sample.along_m),
            position_m: [
                f64::from(sample.position.x),
                f64::from(sample.position.y),
                f64::from(sample.position.z),
            ],
            forward: [f64::from(sample.forward.x), f64::from(sample.forward.z)],
            speed_mps: f64::from(sample.speed_mps),
            lateral_m: f64::from(sample.lateral_m),
            half_width_m: f64::from(sample.half_width_m.clamp(0.4, 2.0)),
            wheels_off: sample.wheels_off,
            in_pit: sample.pit_progress.is_some(),
            pit_progress: f64::from(sample.pit_progress.unwrap_or(0.0)),
            sector,
            retired: false,
            limit_zone,
        }
    }

    /// 进站流程：车位停留计时、服务完成、离站复位。
    fn advance_pit(&mut self, step: f32, samples: &[Sample]) {
        let window = self.rules.pit.box_window;
        let service_s = self.rules.pit.service_s.max(0.0) as f32;
        let mut finished = Vec::new();
        for index in 0..self.pit.len() {
            let progress = samples.get(index).and_then(|sample| sample.pit_progress);
            let pit = &mut self.pit[index];
            let Some(progress) = progress else {
                // 离开进站线：整套流程复位，下一次进站重新开始。
                *pit = PitState::default();
                continue;
            };
            pit.inside = true;
            pit.progress = progress;
            pit.in_box = progress >= window[0] as f32 && progress <= window[1] as f32;
            if pit.in_box && !pit.serviced && service_s > 0.0 {
                pit.stop_s += step;
                if pit.stop_s >= service_s {
                    pit.serviced = true;
                    pit.requested = false;
                    finished.push(index);
                }
            }
        }
        self.services.extend(finished);
    }

    /// 把本 tick 的事件翻译成 HUD 的一句话 + 事件流条目。
    /// 把运行期失效的脚本报一次。
    ///
    /// **不能静默**：脚本坏了意味着那条判定的罚则从此不再出现，玩家只会看到
    /// "某条规则莫名其妙不生效"。这里按"新出现的"增量上报，不每帧刷屏。
    fn report_script_failures(&mut self) {
        let failures = self.control.script_failures();
        if failures.len() <= self.reported_script_failures {
            return;
        }
        for (function, reason) in &failures[self.reported_script_failures..] {
            tracing::error!(
                target: "vettura_race_control",
                script = function.as_str(),
                "赛规脚本失效，相关判定本场停用：{reason}"
            );
        }
        self.reported_script_failures = failures.len();
    }

    fn ingest_events(&mut self) {
        let now = self.elapsed_s;
        for event in self.control.events().iter().rev().take(1) {
            let tick_s = event.tick as f32 / self.hz as f32;
            if now - tick_s > 0.5 {
                continue;
            }
            if let Some((text, tone)) = describe(event, &self.rules) {
                self.message = Some((text, tone));
                self.message_until_s = now + 4.0;
            }
        }
    }

    // ---------------------------------------------------------------- HUD 视图

    pub(super) fn info(&self, player_index: Option<usize>) -> Dictionary<Variant, Variant> {
        let mut info = Dictionary::new();
        let view = self.control.view();
        info.set("active", true);
        info.set("ruleset", self.ruleset_id.as_str());
        info.set("session", view.session.kind.as_str());
        // 排位赛的名次就是圈速榜；HUD 据此把「P1」换成「最快圈」的说法。
        info.set("classification", self.classification_word(&view));
        info.set("phase", self.phase_word(&view));
        info.set("total_laps", self.total_laps() as i64);
        info.set("leader_lap", self.control.leader_lap() as i64);
        info.set("checkered", self.control.checkered());
        info.set("armed", self.armed);
        // 起步阶段：0=待命，1..=N=编队圈，-1=灯光等待，-2=已绿旗。
        info.set("formation_lap", self.formation_lap() as i64);
        info.set("formation_total", i64::from(self.formation_total()));
        info.set(
            "start_mode",
            match self.start_mode() {
                StartMode::Standing => "standing",
                StartMode::Rolling => "rolling",
                StartMode::PitLane => "pit_lane",
            },
        );
        info.set("elapsed_s", self.elapsed_s());
        if let Some(left) = self.time_left_s() {
            info.set("time_left_s", left);
        }
        if let Some(duration) = self.config.duration_s.filter(|seconds| *seconds > 0.0) {
            info.set("duration_s", duration);
        }

        let sector_value = match view.session.flag {
            Some(FlagKind::DoubleYellow) => 2,
            Some(FlagKind::Yellow) => 1,
            _ => 0,
        };
        let sectors: Vec<i32> = (0..self.sector_count).map(|_| sector_value).collect();
        info.set("sectors", &PackedInt32Array::from(sectors));

        if self.elapsed_s <= self.message_until_s
            && let Some((text, tone)) = self.message.as_ref()
        {
            info.set("message", text.as_str());
            info.set("tone", *tone);
        }

        let mut standings: Array<Dictionary<Variant, Variant>> = Array::new();
        for row in self.control.standings() {
            let mut entry = Dictionary::new();
            entry.set("car", i64::from(row.car));
            entry.set("position", i64::from(row.position));
            entry.set("laps", i64::from(row.lap));
            entry.set("last_lap_s", row.last_lap_s.unwrap_or(-1.0));
            entry.set("best_lap_s", row.best_lap_s.unwrap_or(-1.0));
            entry.set("penalty_s", row.pending_time_s);
            entry.set("finished", row.finish_time_s.is_some());
            entry.set("retired", row.retired);
            entry.set("gap_leader_s", 0.0);
            entry.set("finish_position", i64::from(row.position));
            entry.set("finish_time_s", row.finish_time_s.unwrap_or(-1.0));
            standings.push(&entry);
        }
        info.set("standings", &standings);

        if let Some(index) = player_index
            && let Some(car) = view.car(index as CarId)
        {
            let pit = self.pit.get(index).copied().unwrap_or_default();
            let service_s = self.rules.pit.service_s.max(0.01) as f32;
            let mut player: Dictionary<Variant, Variant> = Dictionary::new();
            player.set("position", i64::from(car.position));
            player.set("laps", i64::from(car.lap));
            player.set("blue", car.flag == Some(FlagKind::Blue));
            player.set("in_pit", pit.inside);
            player.set("pit_requested", pit.requested);
            player.set("pit_serviced", pit.serviced);
            player.set("pit_elapsed_s", pit.stop_s);
            player.set("pit_progress", pit.progress);
            player.set("pit_in_box", pit.in_box);
            player.set(
                "pit_service_progress",
                (pit.stop_s / service_s).clamp(0.0, 1.0),
            );
            player.set("penalty_s", car.pending_time_s);
            player.set(
                "strikes",
                car.penalties
                    .iter()
                    .filter(|ticket| ticket.status != PenaltyStatus::Served)
                    .count() as i64,
            );
            player.set("lap_invalid", car.lap_invalid);
            player.set("finished", car.finish_time_s.is_some());
            player.set("retired", car.retired);
            player.set("last_lap_s", car.last_lap_s.unwrap_or(-1.0));
            player.set("best_lap_s", car.best_lap_s.unwrap_or(-1.0));
            if let Some(limit) = view.session.speed_limit_mps {
                player.set("speed_limit_kmh", limit * 3.6);
            }
            info.set("player", &player);
        }

        let mut events: Array<Dictionary<Variant, Variant>> = Array::new();
        for event in self.control.events().iter().rev().take(6) {
            let mut entry = Dictionary::new();
            let (text, tone) =
                describe(event, &self.rules).unwrap_or_else(|| (String::new(), "info"));
            entry.set("text", text);
            entry.set("tone", tone);
            entry.set("at_s", event.tick as f64 / f64::from(self.hz));
            entry.set("kind", event_kind(event));
            entry.set("car", event.car.map_or(-1, i64::from));
            events.push(&entry);
        }
        info.set("events", &events);
        info
    }

    /// HUD 读的是 `phase` 字符串，黄旗/双黄在这里折回旧口径（HUD 不再改）。
    /// 名次口径，给 HUD 措辞用。`fastest_lap` 时 HUD 该说「圈速榜」而不是「名次」。
    fn classification_word(&self, view: &vettura_race_control::RaceView) -> &'static str {
        // 按口径判断，新增赛制自动落进正确的一支。
        match view.session.kind.class() {
            SessionClass::Practice | SessionClass::Qualifying => "fastest_lap",
            SessionClass::Race | SessionClass::Sprint => "corrected_time",
        }
    }

    fn phase_word(&self, view: &vettura_race_control::RaceView) -> &'static str {
        match view.session.phase {
            SessionPhase::Red => return "RED",
            SessionPhase::Vsc => return "VSC",
            SessionPhase::VscEnding => return "VSC ENDING",
            SessionPhase::Chequered => return "CHEQUERED",
            SessionPhase::Formation => return "GRID",
            SessionPhase::Racing => {}
        }
        match view.session.flag {
            Some(FlagKind::Red) => "RED",
            Some(FlagKind::DoubleYellow) => "DOUBLE YELLOW",
            Some(FlagKind::Yellow) => "YELLOW",
            _ => "GREEN",
        }
    }
}

fn event_kind(event: &RaceEvent) -> String {
    match &event.kind {
        EventKind::Incident { event } => format!("incident:{event}"),
        EventKind::Penalty { event, .. } => format!("penalty:{event}"),
        EventKind::Served { event, .. } => format!("served:{event}"),
        EventKind::Expired { event, .. } => format!("expired:{event}"),
        EventKind::Flag { flag, raised } => {
            format!("flag:{:?}:{}", flag, if *raised { "up" } else { "down" })
        }
        EventKind::Phase { phase } => format!("phase:{phase:?}"),
        EventKind::Order { order } => format!("order:{order:?}"),
        EventKind::LapInvalid => "lap_invalid".to_owned(),
        EventKind::Retired => "retired".to_owned(),
        EventKind::Finish { position } => format!("finish:{position}"),
    }
}

/// 结构化事件 → 一句英文提示。**这是临时口径**：等 HUD 改成读 `EventKind` 之后
/// 这层会删掉，文案交给 `game/i18n`。
fn describe(event: &RaceEvent, rules: &RuleSet) -> Option<(String, &'static str)> {
    let name = |id: &str| {
        rules
            .event(id)
            .map_or_else(|| id.to_owned(), |event| event.name.clone())
    };
    match &event.kind {
        EventKind::Flag { flag, raised } => {
            let label = match flag {
                FlagKind::Yellow => "YELLOW FLAG",
                FlagKind::DoubleYellow => "DOUBLE YELLOW",
                FlagKind::Blue => "BLUE FLAG",
                FlagKind::Red => "RED FLAG",
            };
            Some((
                format!("{} {}", label, if *raised { "" } else { "CLEARED" })
                    .trim()
                    .to_owned(),
                "warn",
            ))
        }
        EventKind::Penalty { event, penalty } => {
            Some((format!("{} · {}", name(event), penalty), "bad"))
        }
        EventKind::Served { penalty, .. } => Some((format!("PENALTY SERVED · {penalty}"), "info")),
        EventKind::Expired { penalty, .. } => Some((format!("PENALTY EXPIRED · {penalty}"), "bad")),
        EventKind::Phase { phase } => Some((
            match phase {
                SessionPhase::Vsc => "VSC DEPLOYED".to_owned(),
                SessionPhase::VscEnding => "VSC ENDING".to_owned(),
                SessionPhase::Red => "RED FLAG".to_owned(),
                SessionPhase::Chequered => "CHEQUERED".to_owned(),
                _ => "GREEN FLAG".to_owned(),
            },
            "warn",
        )),
        EventKind::Finish { position } => Some((format!("FINISHED P{position}"), "gain")),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formation_waits_for_every_car_before_lights() {
        let mut phase = StartPhase::Formation { remaining: 1 };
        let mut done = [0u32, 0];
        phase.note_lap(&mut done[0], 1);
        assert_eq!(done, [1, 0]);
        // 第二台车还没跑完，不进灯光。
        phase.all_formation_done(done.iter().copied().min().unwrap_or(0), 1, 3.0);
        assert!(matches!(phase, StartPhase::Formation { .. }));

        phase.note_lap(&mut done[1], 1);
        phase.all_formation_done(done.iter().copied().min().unwrap_or(0), 1, 3.0);
        assert_eq!(phase, StartPhase::LightsOut { wait_s: 3.0 });
    }

    #[test]
    fn lights_count_down_to_racing() {
        let mut phase = StartPhase::LightsOut { wait_s: 3.0 };
        assert!(!phase.tick_lights(1.0));
        assert_eq!(phase, StartPhase::LightsOut { wait_s: 2.0 });
        assert!(!phase.tick_lights(1.9));
        assert!(phase.tick_lights(0.2));
        assert_eq!(phase, StartPhase::Racing);
    }

    #[test]
    fn note_lap_does_not_overflow_past_target() {
        let mut phase = StartPhase::Formation { remaining: 2 };
        let mut done = 0;
        phase.note_lap(&mut done, 2);
        phase.note_lap(&mut done, 2);
        phase.note_lap(&mut done, 2);
        assert_eq!(done, 2, "跑多了也不能超过目标圈数");
    }

    #[test]
    fn start_modes_are_distinct() {
        assert_ne!(StartMode::Standing, StartMode::Rolling);
        assert_ne!(StartMode::Rolling, StartMode::PitLane);
        let config = StartConfig {
            mode: StartMode::PitLane,
            formation_laps: 0,
            lights_delay_s: 2.0,
            setup_lock: false,
        };
        assert_eq!(config.mode, StartMode::PitLane);
    }
}
