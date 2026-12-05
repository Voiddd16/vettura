//! 事实 → 事故：每种 `detect.kind` 一个函数，只产出「发生了什么」，不产出罚则。
//!
//! 这一层是**代码**，不是配置。配置能改的是阈值、阶梯、开关；要新增一种「以前没判过的
//! 行为」必须在这里加一个 kind（见 `RULESET.md` §9 的边界说明）。
//!
//! 三条纪律：
//!
//! 1. 只看本 tick 的 `TickFrame` 和 `CarTrack` 里的历史，**不看**判罚结果——
//!    否则事件之间会形成环，误配一次能把比赛卡死；
//! 2. 同一个 `(event, car, other)` 在 detector 里只产出一条，去重靠控制层的 key，
//!    不靠这里做状态；
//! 3. 分不清的情况**不判**（碰撞责任尤其如此）。误判比漏判更伤。

use std::collections::{BTreeMap, BTreeSet};

use super::CarTrack;
use super::Flags;
use crate::frame::{CarFrame, CarId, TickFrame, direction, distance_m, dot2};
use crate::ruleset::{DetectKind, EventRules, FaultKind, FlagKind, RuleSet};

/// 检出量。控制层会保留 `blocking_s` 的累计，其余每 tick 刷新。
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Measures {
    /// 出界期间估算的净收益，秒（正数 = 赚了）。
    pub gain_s: f64,
    /// 此刻是否挡在对方线上。
    pub blocking: bool,
    /// 已经连续挡了多久（控制层累加）。
    pub blocking_s: f64,
    /// 已经让开（还在这台车附近，但不在线上）。
    pub gave_way: bool,
    /// 碰撞对方已退赛。
    pub other_retired: bool,
    /// 责任判定成立。
    pub fault: bool,
    /// 碰撞严重度（`0..=1`）。
    pub severity: f64,
}

/// 一条检出结果。`key` 由控制层拼成 `(event, car, other)`。
#[derive(Clone, Debug)]
pub(crate) struct Hit {
    pub event: String,
    pub car: Option<CarId>,
    pub other: Option<CarId>,
    pub measures: Measures,
}

pub(crate) struct DetectCtx<'a> {
    pub rules: &'a RuleSet,
    pub frame: &'a TickFrame,
    pub tick: u64,
    pub hz: u32,
    pub cars: &'a BTreeMap<CarId, CarTrack>,
    pub flags: &'a Flags,
    pub standing_start: bool,
    /// 脚本宿主；赛规没用到 Lua 时是 `None`（绝大多数情况，零开销）。
    pub scripts: Option<&'a crate::script::ScriptHost>,
}

impl DetectCtx<'_> {
    fn seconds_to_ticks(&self, seconds: f64) -> u64 {
        (seconds.max(0.0) * f64::from(self.hz)).round() as u64
    }

    fn elapsed_ticks(&self, since: u64) -> u64 {
        self.tick.saturating_sub(since)
    }
}

pub(crate) fn run(ctx: &DetectCtx<'_>) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (id, event) in &ctx.rules.events {
        if !event.enabled {
            continue;
        }
        match event.detect.kind {
            DetectKind::Stopped => stopped(ctx, id, event, &mut hits),
            DetectKind::Impact => impact(ctx, id, event, &mut hits),
            DetectKind::OffTrack => off_track(ctx, id, event, &mut hits),
            DetectKind::YellowSustained => {
                yellow_sustained(ctx, id, event, FlagKind::Yellow, &mut hits)
            }
            DetectKind::DoubleYellowSustained => {
                yellow_sustained(ctx, id, event, FlagKind::DoubleYellow, &mut hits)
            }
            DetectKind::SectorsWithHazard => sectors_with_hazard(ctx, id, event, &mut hits),
            DetectKind::CarBehindWithin => car_behind(ctx, id, event, &mut hits),
            DetectKind::PitSpeeding => pit_speeding(ctx, id, &mut hits),
            DetectKind::PitUnsafeRelease => pit_unsafe_release(ctx, id, event, &mut hits),
            DetectKind::Contact => contact(ctx, id, event, &mut hits),
            DetectKind::MovedBeforeStart => moved_before_start(ctx, id, event, &mut hits),
            DetectKind::RetirementsAtLeast => retirements(ctx, id, event, &mut hits),
            DetectKind::Lua => scripted(ctx, id, event, &mut hits),
        }
    }
    hits
}

/// 脚本判定：对每台车调一次脚本，`true` 即触发。
///
/// 与其它 detector 的区别只有"谁做的判断"，纪律一样：只看本 tick 的事实，
/// 不读判罚结果，同一个 `(event, car)` 只产出一条。
///
/// 脚本已失效（运行时出过错）就直接跳过——原因由控制层上报一次，不在这里刷屏。
fn scripted(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let Some(scripts) = ctx.scripts else {
        return;
    };
    let Some(function) = event.detect.script.as_deref() else {
        return;
    };
    if scripts.is_failed(function).is_some() {
        return;
    }
    let flag = flag_name(ctx.flags);
    for car in ctx.cars.keys() {
        let Some(frame) = ctx.frame.car(*car) else {
            continue;
        };
        // 按 `CarId` 升序（`BTreeMap` 保证），Lua 侧拿到的数组顺序稳定。
        let others: Vec<&CarFrame> = ctx
            .cars
            .keys()
            .filter(|other| *other != car)
            .filter_map(|other| ctx.frame.car(*other))
            .collect();
        let sample = crate::script::ScriptCtx {
            tick: ctx.tick,
            hz: ctx.hz,
            car: frame,
            others: &others,
            flag,
            standing_start: ctx.standing_start,
        };
        match scripts.check(function, &sample) {
            Ok(true) => hits.push(Hit {
                event: id.to_owned(),
                car: Some(*car),
                other: None,
                measures: Measures::default(),
            }),
            Ok(false) => {}
            // 出错不写 hit：该事件本场已失效，下一次循环第一行就会短路。
            Err(_) => break,
        }
    }
}

/// 当前全场旗的脚本文本。没有旗 = 绿旗。
fn flag_name(flags: &Flags) -> &'static str {
    match flags.top() {
        None => "green",
        Some(FlagKind::Yellow) => "yellow",
        Some(FlagKind::DoubleYellow) => "double_yellow",
        Some(FlagKind::Blue) => "blue",
        Some(FlagKind::Red) => "red",
    }
}

/// 车停住：速度持续低于阈值。
fn stopped(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let threshold = event.detect.speed_mps.unwrap_or(4.0);
    let min_ticks = ctx.seconds_to_ticks(event.detect.min_s.unwrap_or(2.5));
    for (car, track) in ctx.cars {
        if ctx.frame.car(*car).is_none() {
            continue;
        }
        let Some(since) = track.slow_since(threshold) else {
            continue;
        };
        if ctx.elapsed_ticks(since) < min_ticks {
            continue;
        }
        hits.push(Hit {
            event: id.to_owned(),
            car: Some(*car),
            other: None,
            measures: Measures::default(),
        });
    }
}

/// 重撞：本车（或任意车）最近 `hold_s` 内有过超阈值碰撞。会话级事件，`car = None`。
fn impact(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let threshold = event.detect.severity_at_least.unwrap_or(0.5);
    let hold = ctx.seconds_to_ticks(event.detect.hold_s.unwrap_or(0.0));
    let mut severity = 0.0_f64;
    for track in ctx.cars.values() {
        let Some((tick, value)) = track.last_impact else {
            continue;
        };
        if value >= threshold && ctx.elapsed_ticks(tick) <= hold {
            severity = severity.max(value);
        }
    }
    if severity > 0.0 {
        hits.push(Hit {
            event: id.to_owned(),
            car: None,
            other: None,
            measures: Measures {
                severity,
                ..Measures::default()
            },
        });
    }
}

/// 四轮出界。收益是**估算**：出界期间跑完的距离，按出界前的自身节奏折成时间，
/// 与实际用时的差就是净赚。这比「数次数」更难糊弄，也不需要赛道参考线。
fn off_track(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let min_ticks = ctx.seconds_to_ticks(event.detect.min_s.unwrap_or(0.15));
    for (car, track) in ctx.cars {
        let Some(off) = &track.off else {
            continue;
        };
        if ctx.elapsed_ticks(off.since) < min_ticks {
            continue;
        }
        let Some(frame) = ctx.frame.car(*car) else {
            continue;
        };
        // `zones = "authored"` 只在赛道标注过的区间里判；赛道没数据时
        // `RaceSession::new` 会拒绝开局，不会走到这里。
        if event.detect.zones == Some(crate::ruleset::LimitZones::Authored) && !frame.limit_zone {
            continue;
        }
        let (end_tick, end_progress) = off
            .exit
            .unwrap_or((ctx.tick, frame.progress_m.max(off.entry_progress_m)));
        let elapsed_s = (end_tick.saturating_sub(off.since)) as f64 / f64::from(ctx.hz);
        let covered_m = (end_progress - off.entry_progress_m).max(0.0);
        let reference = off.ref_speed_mps.max(1.0);
        let gain_s = covered_m / reference - elapsed_s;
        hits.push(Hit {
            event: id.to_owned(),
            car: Some(*car),
            other: None,
            measures: Measures {
                gain_s,
                ..Measures::default()
            },
        });
    }
}

/// 旗帜已经挂了多少秒。读的是**上一 tick 末**的旗帜状态，因此不存在同 tick 自激。
fn yellow_sustained(
    ctx: &DetectCtx<'_>,
    id: &str,
    event: &EventRules,
    flag: FlagKind,
    hits: &mut Vec<Hit>,
) {
    let min_ticks = ctx.seconds_to_ticks(event.detect.min_s.unwrap_or(4.0));
    let Some(since) = ctx.flags.since(flag) else {
        return;
    };
    if ctx.elapsed_ticks(since) < min_ticks {
        return;
    }
    hits.push(Hit {
        event: id.to_owned(),
        car: None,
        other: None,
        measures: Measures::default(),
    });
}

/// 同时有事故的区段数达到阈值（VSC 的另一种触发方式）。
fn sectors_with_hazard(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let required = event.detect.count.unwrap_or(2) as usize;
    let mut sectors = BTreeSet::new();
    for car in ctx.cars.keys() {
        let Some(frame) = ctx.frame.car(*car) else {
            continue;
        };
        if frame.in_pit || frame.retired || frame.speed_mps >= 4.0 {
            continue;
        }
        sectors.insert(frame.sector);
    }
    if sectors.len() >= required {
        hits.push(Hit {
            event: id.to_owned(),
            car: None,
            other: None,
            measures: Measures::default(),
        });
    }
}

/// 后方有套圈车靠近。事件挂在**被套圈的车**上，因为蓝旗是给它的。
///
/// 这里只回答「有没有一台套圈车在 X 米内」，不管它有没有挡路——
/// `require_blocking` 是**创建事故时**的门槛，由控制层判断。这样事故一旦成立，
/// 就能继续观察「让开之后还挡不挡」，`gave_way` 才有意义。
fn car_behind(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let gap_m = event.detect.gap_m.unwrap_or(90.0);
    let laps_required = i64::from(event.detect.laps_ahead.unwrap_or(1));

    for car in ctx.cars.keys() {
        let Some(ego) = ctx.frame.car(*car) else {
            continue;
        };
        if ego.in_pit || ego.retired {
            continue;
        }
        // 只保留最近的一台，避免同一台慢车对一串快车各开一条事故。
        let mut nearest: Option<(f64, CarId, bool)> = None;
        for other in ctx.cars.keys() {
            if other == car {
                continue;
            }
            let Some(pursuer) = ctx.frame.car(*other) else {
                continue;
            };
            if pursuer.retired || pursuer.in_pit {
                continue;
            }
            // ego 是被套圈的慢车：追上来的是**圈数更多**的那台。
            if i64::from(pursuer.lap) - i64::from(ego.lap) < laps_required {
                continue;
            }
            let gap = ego.progress_m - pursuer.progress_m;
            if gap <= 0.0 || gap > gap_m {
                continue;
            }
            let blocking =
                (ego.lateral_m - pursuer.lateral_m).abs() < ego.half_width_m + pursuer.half_width_m;
            if nearest.is_none_or(|(best, _, _)| gap < best) {
                nearest = Some((gap, *other, blocking));
            }
        }
        if let Some((_, other, blocking)) = nearest {
            hits.push(Hit {
                event: id.to_owned(),
                car: Some(*car),
                other: Some(other),
                measures: Measures {
                    blocking,
                    gave_way: !blocking,
                    ..Measures::default()
                },
            });
        }
    }
}

/// 维修区超速。整个进站过程只报一次（`overspeed` 在进站期间是粘性的）。
fn pit_speeding(ctx: &DetectCtx<'_>, id: &str, hits: &mut Vec<Hit>) {
    for (car, track) in ctx.cars {
        if !track.pit.overspeed || ctx.frame.car(*car).is_none() {
            continue;
        }
        hits.push(Hit {
            event: id.to_owned(),
            car: Some(*car),
            other: None,
            measures: Measures::default(),
        });
    }
}

/// 维修区不安全放行：两台车在维修区里并排且距离过近，判**后出来那台**。
fn pit_unsafe_release(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let gap_m = event.detect.gap_m.unwrap_or(3.0);
    let near_exit = 0.85;
    for car in ctx.cars.keys() {
        let Some(ego) = ctx.frame.car(*car) else {
            continue;
        };
        if !ego.in_pit || ego.pit_progress < near_exit {
            continue;
        }
        for other in ctx.cars.keys() {
            if other == car {
                continue;
            }
            let Some(pursuer) = ctx.frame.car(*other) else {
                continue;
            };
            if !pursuer.in_pit || pursuer.pit_progress < ego.pit_progress {
                continue;
            }
            if distance_m(ego.position_m, pursuer.position_m) > gap_m {
                continue;
            }
            hits.push(Hit {
                event: id.to_owned(),
                car: Some(*car),
                other: Some(*other),
                measures: Measures::default(),
            });
            break;
        }
    }
}

/// 接触定责。三种口径各自只看**最确定**的那一类，分不清就不开单。
fn contact(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let Some(fault) = event.detect.fault else {
        return;
    };
    let min_severity = event.detect.min_severity.unwrap_or(0.35);
    for contact in &ctx.frame.contacts {
        if contact.severity < min_severity {
            continue;
        }
        let (Some(a), Some(b)) = (ctx.frame.car(contact.a), ctx.frame.car(contact.b)) else {
            continue;
        };
        let (Some(track_a), Some(track_b)) = (ctx.cars.get(&contact.a), ctx.cars.get(&contact.b))
        else {
            continue;
        };
        let culprit = match fault {
            FaultKind::RearEnd => rear_end(a, b),
            FaultKind::Sideswipe => sideswipe(track_a, track_b),
            FaultKind::Rejoin => rejoin(ctx, track_a, track_b),
        };
        let Some((culprit, victim)) = culprit else {
            continue;
        };
        let victim_retired = ctx.cars.get(&victim).is_some_and(|track| track.retired);
        hits.push(Hit {
            event: id.to_owned(),
            car: Some(culprit),
            other: Some(victim),
            measures: Measures {
                fault: true,
                other_retired: victim_retired,
                severity: contact.severity,
                ..Measures::default()
            },
        });
    }
}

/// 追尾：车头更朝向对方的那台是撞人的。
fn rear_end(a: &CarFrame, b: &CarFrame) -> Option<(CarId, CarId)> {
    let into_a = dot2(a.forward, direction(a.position_m, b.position_m));
    let into_b = dot2(b.forward, direction(b.position_m, a.position_m));
    if into_a > into_b + 0.1 {
        Some((a.car, b.car))
    } else if into_b > into_a + 0.1 {
        Some((b.car, a.car))
    } else {
        None
    }
}

/// 并线侧撞：横向正在朝对方靠的那台有责。
fn sideswipe(a: &CarTrack, b: &CarTrack) -> Option<(CarId, CarId)> {
    let toward_a = -(a.lateral_rate) * (a.lateral_m - b.lateral_m).signum();
    let toward_b = -(b.lateral_rate) * (b.lateral_m - a.lateral_m).signum();
    if toward_a > 0.15 && toward_a > toward_b + 0.15 {
        Some((a.car, b.car))
    } else if toward_b > 0.15 && toward_b > toward_a + 0.15 {
        Some((b.car, a.car))
    } else {
        None
    }
}

/// 出界返回撞人：最近出过界的那台有责。
fn rejoin(ctx: &DetectCtx<'_>, a: &CarTrack, b: &CarTrack) -> Option<(CarId, CarId)> {
    let grace = ctx.seconds_to_ticks(3.0);
    let exited_a = a
        .off
        .as_ref()
        .and_then(|off| off.exit)
        .map(|(tick, _)| tick);
    let exited_b = b
        .off
        .as_ref()
        .and_then(|off| off.exit)
        .map(|(tick, _)| tick);
    let recent = |tick: Option<u64>| tick.is_some_and(|tick| ctx.elapsed_ticks(tick) <= grace);
    match (recent(exited_a), recent(exited_b)) {
        (true, false) => Some((a.car, b.car)),
        (false, true) => Some((b.car, a.car)),
        _ => None,
    }
}

/// 抢跑：发车前移动超阈值。滚动发车不判。
fn moved_before_start(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    if ctx.frame.racing || !ctx.standing_start {
        return;
    }
    let allowed_m = event.detect.moved_m.unwrap_or(1.0);
    for (car, track) in ctx.cars {
        let Some(frame) = ctx.frame.car(*car) else {
            continue;
        };
        let Some(start) = track.start_progress_m else {
            continue;
        };
        if frame.progress_m - start <= allowed_m {
            continue;
        }
        hits.push(Hit {
            event: id.to_owned(),
            car: Some(*car),
            other: None,
            measures: Measures {
                gain_s: frame.progress_m - start,
                ..Measures::default()
            },
        });
    }
}

/// 退赛数达到阈值（红旗）。
fn retirements(ctx: &DetectCtx<'_>, id: &str, event: &EventRules, hits: &mut Vec<Hit>) {
    let required = event.detect.count.unwrap_or(3) as usize;
    let retired = ctx.cars.values().filter(|track| track.retired).count();
    if retired >= required {
        hits.push(Hit {
            event: id.to_owned(),
            car: None,
            other: None,
            measures: Measures::default(),
        });
    }
}
