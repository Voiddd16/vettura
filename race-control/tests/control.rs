//! 求值器的行为合同。
//!
//! 这些测试全部用**合成帧**驱动，不碰物理、不碰 Godot——这是「一套代码两端用」的
//! 前提：同样的帧序列必须产出同样的判罚。想改行为，先改这里的期望。

use vettura_race_control::{
    CarFrame, CarId, Contact, EventKind, FlagKind, PenaltyKind, PenaltyStatus, RaceControl,
    RaceEvent, RuleSet, SessionConfig, SessionKind, SessionPhase, TickFrame,
};

const HZ: u32 = 120;

fn control(session: SessionConfig) -> RaceControl {
    RaceControl::new(RuleSet::preset("gt3").expect("gt3 预设"), session).expect("规则集合法")
}

fn car(id: CarId) -> CarFrame {
    CarFrame {
        car: id,
        half_width_m: 1.0,
        ..CarFrame::default()
    }
}

fn frame(tick: u64, cars: Vec<CarFrame>) -> TickFrame {
    TickFrame {
        tick,
        racing: true,
        cars,
        contacts: Vec::new(),
    }
}

fn penalties(control: &RaceControl, car: CarId) -> Vec<PenaltyKind> {
    control
        .ledger()
        .for_car(car)
        .into_iter()
        .map(|view| view.kind)
        .collect()
}

fn has_event(events: &[RaceEvent], wanted: impl Fn(&EventKind) -> bool) -> bool {
    events.iter().any(|event| wanted(&event.kind))
}

#[test]
fn stopped_car_raises_yellow_and_clearing_it_clears_the_flag() {
    let mut control = control(SessionConfig::default());
    let mut ego = car(0);
    let mut tick = 0;

    // 先正常跑 1 秒，建立「在赛道上」的历史。
    for _ in 0..HZ {
        ego.speed_mps = 30.0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert_eq!(control.view().session.flag, None);

    // 停住 2.5 秒才成立（`stopped.min_s = 2.5`），第 300 个 tick 那天亮黄旗。
    let mut raised_after = None;
    for step in 0..(HZ * 4) {
        ego.speed_mps = 0.0;
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
        if control.view().session.flag == Some(FlagKind::Yellow) {
            raised_after = Some(step);
            break;
        }
    }
    let raised_after = raised_after.expect("停住 2.5 秒后应出黄旗");
    assert!(
        (299..=302).contains(&raised_after),
        "黄旗应在 2.5 秒（300 tick）时点亮，实际 {raised_after}"
    );

    // 车重新跑起来 → 事故关闭 → 撤旗。
    for _ in 0..HZ {
        ego.speed_mps = 20.0;
        ego.progress_m += 20.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert_eq!(
        control.view().session.flag,
        None,
        "车重新动起来后黄旗应撤销"
    );
}

#[test]
fn cutting_the_track_escalates_warning_to_time_penalty() {
    let mut control = control(SessionConfig::default());
    let mut ego = car(0);
    let mut tick = 0;

    // 以 30 m/s 巡航 2 秒：这既是参考节奏，也让「出界前速度」有值。
    for _ in 0..(HZ * 2) {
        ego.speed_mps = 30.0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }

    // 出界切弯：四轮出界，实际跑 60 m/s（相对参考节奏净赚时间）。
    for _ in 0..(HZ / 2) {
        ego.speed_mps = 60.0;
        ego.wheels_off = 4;
        ego.progress_m += 60.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert_eq!(
        penalties(&control, 0),
        vec![PenaltyKind::Warning],
        "第一次出界得利应只警告"
    );
    assert!(
        control.view().car(0).expect("car view").lap_invalid,
        "得利的圈应被作废"
    );

    // 回到赛道待够 1 秒，让出界段关闭。
    ego.wheels_off = 0;
    for _ in 0..(HZ * 2) {
        ego.speed_mps = 30.0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }

    // 第二次同样的切弯 → 阶梯升到 +5s。
    for _ in 0..(HZ / 2) {
        ego.speed_mps = 60.0;
        ego.wheels_off = 4;
        ego.progress_m += 60.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert_eq!(
        penalties(&control, 0),
        vec![PenaltyKind::Warning, PenaltyKind::Time(5.0)],
        "第二次出界应升到 +5 秒"
    );
}

#[test]
fn blue_flag_shows_up_then_escalates_when_the_car_keeps_blocking() {
    let mut control = control(SessionConfig::default());

    // 0 号慢车（1 圈），1 号快车（2 圈）压在它后面 40 m，且在同一横向位置。
    let mut slow = car(0);
    slow.lap = 1;
    slow.progress_m = 100.0;
    slow.speed_mps = 40.0;
    let mut fast = car(1);
    fast.lap = 2;
    fast.progress_m = 60.0;
    fast.speed_mps = 40.0;

    control.update(&frame(0, vec![slow.clone(), fast.clone()]));
    let view = control.view();
    let slow_view = view.car(0).expect("慢车");
    assert_eq!(slow_view.flag, Some(FlagKind::Blue), "被套圈车应看到蓝旗");
    assert!(slow_view.order.is_some(), "同时应下让车指令");
    assert_eq!(view.session.flag, None, "蓝旗不是全场旗");

    // 继续挡 5 秒（`blocking_s = 5.0`）→ 第二级罚时。
    let mut got_penalty_at = None;
    for (step, tick) in (0..(HZ * 8)).zip(1u64..) {
        control.update(&frame(tick, vec![slow.clone(), fast.clone()]));
        if !penalties(&control, 0).is_empty() {
            got_penalty_at = Some(step);
            break;
        }
    }
    let got = got_penalty_at.expect("持续挡路应吃罚");
    assert!(
        (HZ * 5 - 2..=HZ * 5 + 2).contains(&got),
        "应在挡满 5 秒时罚，实际第 {got} tick"
    );
    assert_eq!(penalties(&control, 0), vec![PenaltyKind::Warning]);
}

#[test]
fn pit_speeding_costs_five_seconds() {
    let mut control = control(SessionConfig::default());
    let mut ego = car(0);
    ego.in_pit = true;
    ego.pit_progress = 0.5;
    ego.speed_mps = 20.0; // 72 km/h > gt3 的 60 km/h

    control.update(&frame(0, vec![ego]));
    assert_eq!(penalties(&control, 0), vec![PenaltyKind::Time(5.0)]);
}

#[test]
fn rear_end_punishes_the_car_behind() {
    let mut control = control(SessionConfig::default());
    let mut behind = car(0);
    behind.position_m = [0.0, 0.0, 0.0];
    behind.forward = [0.0, -1.0];
    behind.speed_mps = 50.0;
    let mut ahead = car(1);
    ahead.position_m = [0.0, 0.0, -6.0];
    ahead.forward = [0.0, -1.0];
    ahead.speed_mps = 45.0;

    let mut tick_frame = frame(0, vec![behind.clone(), ahead.clone()]);
    tick_frame.contacts.push(Contact {
        a: 0,
        b: 1,
        severity: 0.6,
    });
    control.update(&tick_frame);

    assert_eq!(
        penalties(&control, 0),
        vec![PenaltyKind::Time(5.0)],
        "追尾应由后车承担"
    );
    assert!(penalties(&control, 1).is_empty(), "被追尾的车不该被罚");
}

#[test]
fn causing_a_retirement_escalates_to_stop_go() {
    let mut control = control(SessionConfig::default());
    let mut behind = car(0);
    behind.position_m = [0.0, 0.0, 0.0];
    behind.forward = [0.0, -1.0];
    behind.speed_mps = 50.0;
    let mut ahead = car(1);
    ahead.position_m = [0.0, 0.0, -6.0];
    ahead.forward = [0.0, -1.0];

    let mut tick_frame = frame(0, vec![behind.clone(), ahead.clone()]);
    tick_frame.contacts.push(Contact {
        a: 0,
        b: 1,
        severity: 0.7,
    });
    control.update(&tick_frame);
    assert_eq!(penalties(&control, 0), vec![PenaltyKind::Time(5.0)]);

    // 对方退赛：接触事故仍在观察窗内，第二级应升级为停走罚。
    ahead.retired = true;
    for tick in 1..10 {
        control.update(&frame(tick, vec![behind.clone(), ahead.clone()]));
    }
    assert_eq!(
        penalties(&control, 0),
        vec![PenaltyKind::Time(5.0), PenaltyKind::StopGo(10.0)],
        "把对方撞退赛应升级为 stop-go"
    );
}

#[test]
fn unserved_drive_through_turns_into_time_penalty() {
    let mut control = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 10,
        duration_s: None,
        standing_start: true,
    });
    let mut ego = car(0);
    ego.lap = 0;
    ego.progress_m = 0.0;

    let mut start = frame(0, vec![ego.clone()]);
    start.racing = false;
    control.update(&start);

    ego.progress_m = 5.0; // 发车前移动 5 m > moved_m = 1.0
    let mut tick_frame = frame(1, vec![ego.clone()]);
    tick_frame.racing = false;
    control.update(&tick_frame);
    assert_eq!(
        penalties(&control, 0),
        vec![PenaltyKind::DriveThrough],
        "抢跑应判通过维修区"
    );

    // 3 圈内没进站服刑 → 转成 +5 秒。
    for (lap, tick) in (1..=3u32).zip(2u64..) {
        ego.lap = lap;
        let mut tick_frame = frame(tick, vec![ego.clone()]);
        tick_frame.racing = true;
        control.update(&tick_frame);
    }

    let ledger = control.ledger();
    let tickets: Vec<_> = ledger.all().iter().filter(|t| t.car == 0).collect();
    assert_eq!(tickets[0].status, PenaltyStatus::Expired, "原单应作废");
    assert_eq!(tickets[1].kind, PenaltyKind::Time(5.0), "应转成加时");
}

#[test]
fn a_pit_visit_serves_the_drive_through() {
    let mut control = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 10,
        duration_s: None,
        standing_start: true,
    });
    let mut ego = car(0);
    ego.progress_m = 0.0;

    let mut start = frame(0, vec![ego.clone()]);
    start.racing = false;
    control.update(&start);

    ego.progress_m = 5.0;
    let mut rolling = frame(1, vec![ego.clone()]);
    rolling.racing = false;
    control.update(&rolling);
    assert_eq!(penalties(&control, 0), vec![PenaltyKind::DriveThrough]);

    // 进站、沿进站线走一趟、出站。
    let mut tick = 2;
    for step in 0..HZ {
        ego.in_pit = true;
        ego.pit_progress = 0.3 + 0.4 * (step as f64 / f64::from(HZ));
        ego.speed_mps = 12.0;
        ego.progress_m += 0.1;
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    ego.in_pit = false;
    control.update(&frame(tick, vec![ego.clone()]));

    let ticket = control
        .ledger()
        .all()
        .iter()
        .find(|ticket| ticket.kind == PenaltyKind::DriveThrough)
        .expect("罚单还在");
    assert_eq!(ticket.status, PenaltyStatus::Served, "跑完进站线即算服完");
    assert!(control.ledger().pending_time_s(0) < 1e-9, "不应再有加时");
}

#[test]
fn corrected_time_reorders_the_finish() {
    let mut control = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 1,
        duration_s: None,
        standing_start: true,
    });
    let mut penalised = car(0);
    penalised.in_pit = true;
    penalised.pit_progress = 0.5;
    penalised.speed_mps = 20.0; // 维修区超速 → +5s
    let mut clean = car(1);
    clean.speed_mps = 40.0;

    control.update(&frame(0, vec![penalised.clone(), clean.clone()]));
    assert_eq!(penalties(&control, 0), vec![PenaltyKind::Time(5.0)]);

    penalised.in_pit = false;
    penalised.lap = 1;
    clean.lap = 1;
    control.update(&frame(1, vec![penalised.clone(), clean.clone()]));

    let standings = control.standings();
    assert_eq!(standings[0].car, 1, "无罚时的车应排第一");
    assert_eq!(standings[0].position, 1);
    assert_eq!(standings[1].car, 0);
    assert!(standings[1].corrected_time_s().expect("已冲线") > 5.0);
}

#[test]
fn the_same_frames_produce_the_same_decisions() {
    let run = || {
        let mut control = control(SessionConfig::default());
        let mut ego = car(0);
        let mut events = Vec::new();
        let mut tick = 0;

        for _ in 0..HZ {
            ego.speed_mps = 30.0;
            ego.progress_m += 30.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        for _ in 0..(HZ * 3) {
            ego.speed_mps = 0.0;
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        for _ in 0..(HZ * 2) {
            ego.speed_mps = 60.0;
            ego.wheels_off = 4;
            ego.progress_m += 60.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        events.extend(control.events().iter().cloned());
        assert!(has_event(
            &control.events().iter().cloned().collect::<Vec<_>>(),
            |kind| { matches!(kind, EventKind::Flag { .. }) }
        ));
        events
    };

    assert_eq!(run(), run(), "同一份帧序列必须得到同一份判罚");
}

#[test]
fn stale_frames_are_ignored() {
    let mut control = control(SessionConfig::default());
    let mut ego = car(0);
    control.update(&frame(10, vec![ego.clone()]));
    ego.speed_mps = 0.0;
    control.update(&frame(9, vec![ego.clone()]));
    assert_eq!(control.tick(), 10, "回退的 tick 不应推进状态");
}

#[test]
fn yellow_escalates_to_double_yellow_then_vsc_and_back() {
    let mut control = control(SessionConfig::default());
    let mut ego = car(0);
    let mut tick = 0;

    for _ in 0..HZ {
        ego.speed_mps = 30.0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }

    // 停住不再动：黄旗 → 双黄 → VSC，这条链每秒只前进一步。
    let mut first_yellow = None;
    let mut first_double = None;
    let mut vsc_at = None;
    for _ in 0..(HZ * 20) {
        ego.speed_mps = 0.0;
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
        let view = control.view();
        if first_yellow.is_none() && view.session.flag == Some(FlagKind::Yellow) {
            first_yellow = Some(tick);
        }
        if first_double.is_none() && view.session.flag == Some(FlagKind::DoubleYellow) {
            first_double = Some(tick);
        }
        if vsc_at.is_none() && view.session.phase == vettura_race_control::SessionPhase::Vsc {
            vsc_at = Some(tick);
            assert_eq!(view.session.speed_limit_mps, Some(25.0), "VSC 应有全场限速");
            break;
        }
    }

    let first_yellow = first_yellow.expect("应出黄旗");
    let first_double = first_double.expect("黄旗持续应升双黄");
    let vsc_at = vsc_at.expect("双黄持续应进 VSC");
    assert!(
        first_double - first_yellow >= u64::from(HZ) * 6 - 2,
        "双黄要等黄旗挂满 6 秒"
    );
    assert!(
        vsc_at - first_double >= u64::from(HZ) * 4 - 2,
        "VSC 要等双黄挂满 4 秒"
    );

    // VSC 至少 12 秒，然后 6 秒 ENDING，再回绿旗。
    let mut seen_ending = false;
    for _ in 0..(HZ * 25) {
        ego.speed_mps = 0.0;
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
        if control.view().session.phase == vettura_race_control::SessionPhase::VscEnding {
            seen_ending = true;
        }
        if seen_ending && control.view().session.phase == vettura_race_control::SessionPhase::Racing
        {
            break;
        }
    }
    assert!(seen_ending, "VSC 结束前应先进入 ENDING");
    assert_eq!(
        control.view().session.phase,
        vettura_race_control::SessionPhase::Racing,
        "ENDING 之后应回绿旗"
    );
    // 车还停着，黄旗仍在，所以限速退回到黄旗的 40 m/s，而不是「不限」。
    assert_eq!(
        control.view().session.speed_limit_mps,
        Some(40.0),
        "黄旗未撤时仍应有黄旗区限速"
    );

    // 车重新跑起来 → 事故关闭 → 旗和限速一起消失。
    for _ in 0..(HZ * 2) {
        ego.speed_mps = 20.0;
        ego.progress_m += 20.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert_eq!(control.view().session.flag, None);
    assert_eq!(control.view().session.speed_limit_mps, None);
}

#[test]
fn authored_zones_only_judge_marked_sections() {
    // 预设本身用 `all`（多数赛道没有分区数据）；这里显式改成 authored 来测
    // 「只判标注区间」这条路径。
    let mut rules = RuleSet::preset("f1-2026").expect("f1-2026 预设");
    rules
        .events
        .get_mut("track-limits")
        .expect("事件存在")
        .detect
        .zones = Some(vettura_race_control::LimitZones::Authored);

    let scenario = |marked: bool| {
        let mut control =
            RaceControl::new(rules.clone(), SessionConfig::default()).expect("规则集合法");
        let mut ego = car(0);
        let mut tick = 0;
        for _ in 0..(HZ * 2) {
            ego.speed_mps = 30.0;
            ego.progress_m += 30.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        for _ in 0..(HZ / 2) {
            ego.speed_mps = 80.0;
            ego.wheels_off = 4;
            ego.limit_zone = marked;
            ego.progress_m += 80.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        penalties(&control, 0)
    };

    assert!(scenario(false).is_empty(), "没标注的区段不该判赛道边界");
    assert_eq!(
        scenario(true),
        vec![PenaltyKind::Warning],
        "标注区内的切弯要判"
    );
}

#[test]
fn apply_at_finish_false_keeps_the_crossing_order() {
    let mut rules = RuleSet::preset("gt3").expect("gt3 预设");
    rules.penalty.serving.apply_at_finish = false;
    let mut control = RaceControl::new(
        rules,
        SessionConfig {
            kind: SessionKind::Race,
            total_laps: 1,
            duration_s: None,
            standing_start: true,
        },
    )
    .expect("规则集合法");

    let mut penalised = car(0);
    penalised.in_pit = true;
    penalised.pit_progress = 0.5;
    penalised.speed_mps = 20.0; // 维修区超速 → +5s
    let mut clean = car(1);
    clean.speed_mps = 40.0;

    control.update(&frame(0, vec![penalised.clone(), clean.clone()]));
    penalised.in_pit = false;
    penalised.lap = 1;
    clean.lap = 1;
    control.update(&frame(1, vec![penalised.clone(), clean.clone()]));

    let standings = control.standings();
    assert_eq!(
        standings[0].car, 0,
        "apply_at_finish = false 时罚时只显示，名次仍按冲线顺序"
    );
    assert!(standings[0].pending_time_s >= 5.0, "罚时本身仍然要显示出来");
}

#[test]
fn presets_differ_exactly_where_the_rules_say() {
    // 同一段帧流：维修区里 90 km/h。三份赛规的限速不同（80 / 60 / 80），
    // 但都超了；差别只在后果：街机警告，竞技档 +5 秒。
    let outcome = |id: &str| {
        let mut control =
            RaceControl::new(RuleSet::preset(id).expect("预设"), SessionConfig::default())
                .expect("规则集合法");
        let mut ego = car(0);
        ego.in_pit = true;
        ego.pit_progress = 0.5;
        ego.speed_mps = 25.0;
        control.update(&frame(0, vec![ego]));
        penalties(&control, 0)
    };

    assert_eq!(outcome("arcade"), vec![PenaltyKind::Warning]);
    assert_eq!(outcome("gt3"), vec![PenaltyKind::Time(5.0)]);
    assert_eq!(outcome("f1-2026"), vec![PenaltyKind::Time(5.0)]);
}

#[test]
fn lap_times_are_tick_deltas() {
    let mut control = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 5,
        duration_s: None,
        standing_start: true,
    });
    let mut ego = car(0);
    // 每 120 tick 跨一圈 = 整 1.000 s，没有任何 dt 累加的余地。
    for tick in 0..=(HZ as u64 * 3) {
        ego.lap = (tick / u64::from(HZ)) as u32;
        ego.progress_m = f64::from(ego.lap) * 1000.0;
        control.update(&frame(tick, vec![ego.clone()]));
    }
    let row = control
        .standings()
        .into_iter()
        .find(|row| row.car == 0)
        .expect("名次表里应有这辆车");
    assert_eq!(row.last_lap_s, Some(1.0));
    assert_eq!(row.best_lap_s, Some(1.0));
    assert_eq!(row.lap, 3);
}

/// 同一件事、同一份赛规，只改「这是什么会话」，后果就该不同。
///
/// 这是排位赛最核心的一条：出界删圈时，不看有没有得利，也不罚时。
#[test]
fn track_limits_delete_the_lap_in_qualifying_and_penalise_in_the_race() {
    let run = |kind: SessionKind| {
        let mut control = RaceControl::new(
            RuleSet::preset("gt3").expect("gt3 预设"),
            SessionConfig {
                kind,
                total_laps: 0,
                duration_s: None,
                standing_start: true,
            },
        )
        .expect("规则集合法");
        let mut ego = car(0);
        let mut tick = 0;
        // 先跑 2 秒建立节奏。
        for _ in 0..(HZ * 2) {
            ego.speed_mps = 40.0;
            ego.progress_m += 40.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        // 切弯：四轮出界、速度更高，净得利。
        for _ in 0..(HZ / 2) {
            ego.speed_mps = 90.0;
            ego.wheels_off = 4;
            ego.progress_m += 90.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        // 回到赛道，让出界段收尾。
        for _ in 0..HZ {
            ego.speed_mps = 40.0;
            ego.wheels_off = 0;
            ego.progress_m += 40.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        (
            penalties(&control, 0),
            control.view().cars[0].lap_invalid,
            control.view().session.kind,
        )
    };

    let (quali_penalties, quali_invalid, kind) = run(SessionKind::Qualifying);
    assert_eq!(kind, SessionKind::Qualifying);
    assert!(
        quali_penalties.is_empty(),
        "排位赛出界不该罚时，只删圈时；实际 {quali_penalties:?}"
    );
    assert!(quali_invalid, "排位赛出界必须作废该圈");

    let (race_penalties, race_invalid, _) = run(SessionKind::Race);
    assert!(
        matches!(race_penalties.first(), Some(PenaltyKind::Warning)),
        "正赛第一次得利判警告；实际 {race_penalties:?}"
    );
    assert!(race_invalid, "正赛得利同样作废圈");
}

/// 作用域不匹配的 stage 必须「当作不存在」，连 `fired` 槽位都不能占。
///
/// 否则正赛里第一条（排位专用）被跳过后，第二条会因为索引对不上而永远不触发。
#[test]
fn stages_out_of_scope_do_not_consume_their_slot() {
    let mut control = RaceControl::new(
        RuleSet::preset("gt3").expect("gt3 预设"),
        SessionConfig {
            kind: SessionKind::Race,
            total_laps: 10,
            duration_s: None,
            standing_start: true,
        },
    )
    .expect("规则集合法");

    let mut ego = car(0);
    let mut tick = 0;
    for _ in 0..(HZ * 2) {
        ego.speed_mps = 40.0;
        ego.progress_m += 40.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    for _ in 0..(HZ / 2) {
        ego.speed_mps = 90.0;
        ego.wheels_off = 4;
        ego.progress_m += 90.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    for _ in 0..HZ {
        ego.speed_mps = 40.0;
        ego.wheels_off = 0;
        ego.progress_m += 40.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }

    let kinds = penalties(&control, 0);
    assert_eq!(
        kinds,
        vec![PenaltyKind::Warning],
        "正赛的 stage 是第 2 条，仍必须首次触发"
    );
}

/// 排位赛没有进站服刑这件事，`drive_through` 必须当场折算成罚时。
#[test]
fn drive_through_becomes_time_when_the_session_cannot_serve_it() {
    let mut rules = RuleSet::preset("f1-2026").expect("f1-2026 预设");
    // 只留抢跑这一条，且它开的是 drive_through。
    rules.events.retain(|id, _| id == "false-start");

    let run = |kind: SessionKind| {
        let mut control = RaceControl::new(
            rules.clone(),
            SessionConfig {
                kind,
                total_laps: 0,
                duration_s: None,
                standing_start: true,
            },
        )
        .expect("规则集合法");
        let mut ego = car(0);
        let mut start = frame(0, vec![ego.clone()]);
        start.racing = false;
        control.update(&start);
        ego.progress_m = 5.0;
        let mut rolling = frame(1, vec![ego.clone()]);
        rolling.racing = false;
        control.update(&rolling);
        penalties(&control, 0)
    };

    assert_eq!(
        run(SessionKind::Race),
        vec![PenaltyKind::DriveThrough],
        "正赛里抢跑就是通过维修区"
    );
    assert_eq!(
        run(SessionKind::Qualifying),
        vec![PenaltyKind::Time(12.0)],
        "排位赛没法服刑，折算成 drive_through_as_time_s"
    );
}

/// 排位赛的榜单是圈速榜，而且只收有效圈。
///
/// 「无效圈仍然记圈时、但不进最快圈」这两件事必须同时成立：HUD 要显示
/// 「上一圈 0.5 s（已删除）」，而榜单里的最快圈不能是那一圈。
#[test]
fn invalid_laps_keep_their_time_but_never_become_the_best_lap() {
    let mut control = RaceControl::new(
        RuleSet::preset("gt3").expect("gt3 预设"),
        SessionConfig {
            kind: SessionKind::Qualifying,
            total_laps: 0,
            duration_s: None,
            standing_start: true,
        },
    )
    .expect("规则集合法");

    let mut ego = car(0);
    let mut tick = 0u64;

    // 第 1 圈：120 tick 的干净圈 = 1.000 s。
    for _ in 0..HZ {
        ego.speed_mps = 30.0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    ego.lap = 1;
    ego.progress_m = 400.0;
    control.update(&frame(tick, vec![ego.clone()]));
    tick += 1;
    assert_eq!(control.view().cars[0].last_lap_s, Some(1.0));
    assert!(control.view().cars[0].last_lap_valid);

    // 第 2 圈：40 tick 四轮出界 + 20 tick 回赛道 = 60 tick = 0.500 s。
    // 排位赛不罚时，但这一圈必须被删掉。
    for _ in 0..40 {
        ego.speed_mps = 80.0;
        ego.wheels_off = 4;
        ego.progress_m += 80.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    for _ in 0..20 {
        ego.speed_mps = 30.0;
        ego.wheels_off = 0;
        ego.progress_m += 30.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    ego.lap = 2;
    ego.progress_m = 900.0;
    control.update(&frame(tick, vec![ego.clone()]));

    let row = control
        .standings()
        .into_iter()
        .find(|row| row.car == 0)
        .expect("名次表里应有这辆车");
    assert!(!row.last_lap_valid, "第 2 圈出界，必须标成无效");
    let deleted = row.last_lap_s.expect("无效圈也要记下圈时");
    assert!(
        deleted < 0.6,
        "无效圈仍然要记圈时，HUD 才好显示「已删除」；实际 {deleted}"
    );
    assert_eq!(
        row.best_lap_s,
        Some(1.0),
        "最快圈只能来自有效圈，否则榜单第一名是作弊成绩"
    );
}

/// 排位这一类的名字很多（SQ / Hyperpole / Shootout / Duel），判罚只认口径。
///
/// 这条测试守的是 `SessionKind::class()`：任何新增的排位类赛制只要归组正确，
/// 就自动继承「出界删圈、不罚时」，不需要在预设里再写一遍。
#[test]
fn every_qualifying_like_session_uses_the_same_rules() {
    let run = |kind: SessionKind| {
        let mut control = RaceControl::new(
            RuleSet::preset("gt3").expect("gt3 预设"),
            SessionConfig {
                kind,
                total_laps: 0,
                duration_s: None,
                standing_start: true,
            },
        )
        .expect("规则集合法");
        let mut ego = car(0);
        let mut tick = 0u64;
        for _ in 0..(HZ * 2) {
            ego.speed_mps = 40.0;
            ego.progress_m += 40.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        for _ in 0..(HZ / 2) {
            ego.speed_mps = 90.0;
            ego.wheels_off = 4;
            ego.progress_m += 90.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        for _ in 0..HZ {
            ego.speed_mps = 40.0;
            ego.wheels_off = 0;
            ego.progress_m += 40.0 / f64::from(HZ);
            control.update(&frame(tick, vec![ego.clone()]));
            tick += 1;
        }
        (penalties(&control, 0), control.view().cars[0].lap_invalid)
    };

    for kind in [
        SessionKind::SprintQualifying,
        SessionKind::Hyperpole,
        SessionKind::Superpole,
        SessionKind::Shootout,
        SessionKind::Duel,
        SessionKind::Qualifying,
    ] {
        let (kinds, invalid) = run(kind);
        assert!(
            kinds.is_empty(),
            "{} 属于排位口径，出界不该罚时；实际 {kinds:?}",
            kind.as_str()
        );
        assert!(invalid, "{} 出界必须删圈", kind.as_str());
    }

    // 对照组：冲刺/比赛口径下同一段帧流要罚。
    let (race_kinds, _) = run(SessionKind::Sprint);
    assert!(
        !race_kinds.is_empty(),
        "冲刺赛属于比赛口径，出界得利要罚；实际 {race_kinds:?}"
    );
}

#[test]
fn timed_session_ends_when_the_clock_runs_out() {
    let mut control = control(SessionConfig::timed(SessionKind::Qualifying, 2.0));
    let mut ego = car(0);
    ego.speed_mps = 40.0;
    let mut tick = 0u64;

    // 编队圈不走进度也不能开始计时：绿旗之前 `elapsed_s` 必须是 0。
    for _ in 0..(HZ / 2) {
        let mut f = frame(tick, vec![ego.clone()]);
        f.racing = false;
        control.update(&f);
        tick += 1;
    }
    assert_eq!(control.elapsed_s(), 0.0, "编队圈不该消耗会话时间");
    assert_eq!(control.remaining_s(), Some(2.0), "还没发车，剩余就是全额");
    assert!(!control.checkered());

    // 绿旗：计时从这一 tick 起算。跑满 2 秒还差一 tick。
    for _ in 0..(HZ * 2) {
        ego.progress_m += 40.0 / f64::from(HZ);
        control.update(&frame(tick, vec![ego.clone()]));
        tick += 1;
    }
    assert!(!control.checkered(), "差一 tick 时不该挥格旗");
    assert!(
        control.remaining_s().is_some_and(|left| left > 0.0),
        "剩余时间应大于 0"
    );

    let before = control.events().len();
    ego.progress_m += 40.0 / f64::from(HZ);
    control.update(&frame(tick, vec![ego.clone()]));

    assert!(control.checkered(), "到点必须挥格旗");
    assert_eq!(control.phase(), SessionPhase::Chequered);
    assert_eq!(control.remaining_s(), Some(0.0));
    assert!(
        control
            .events()
            .iter()
            .skip(before)
            .any(|event| matches!(event.kind, EventKind::Phase { phase } if phase == SessionPhase::Chequered)),
        "挥格旗要进事件流，HUD 才知道"
    );

    // 视图里也要能读到，HUD 不自己算倒计时。
    let view = control.view();
    assert_eq!(view.session.duration_s, Some(2.0));
    assert!(view.session.elapsed_s >= 2.0);
    assert_eq!(view.session.remaining_s, Some(0.0));
}

#[test]
fn laps_and_time_are_whichever_comes_first() {
    // 圈数先到：格旗由圈数触发，计时器还剩很多。
    let mut by_laps = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 1,
        duration_s: Some(600.0),
        standing_start: true,
    });
    let mut ego = car(0);
    ego.lap = 1;
    ego.progress_m = 40.0;
    by_laps.update(&frame(0, vec![ego.clone()]));
    assert!(by_laps.checkered(), "跑满圈数就该格旗，不用等时间");
    assert!(by_laps.remaining_s().is_some_and(|left| left > 0.0));

    // 时间先到：圈数没跑完也结束。
    let mut by_time = control(SessionConfig {
        kind: SessionKind::Race,
        total_laps: 100,
        duration_s: Some(1.0),
        standing_start: true,
    });
    let mut ego = car(0);
    for tick in 0..=HZ {
        ego.progress_m += 30.0 / f64::from(HZ);
        by_time.update(&frame(tick as u64, vec![ego.clone()]));
    }
    assert!(by_time.checkered(), "到点就该格旗，不管跑到第几圈");
}

// ---------------------------------------------------------------- 窗口上界

/// 外部要求结束（转播窗口到点、赛道要关）：挥格旗、记事件、名次照常。
#[test]
fn force_checkered_ends_the_session_without_touching_the_classification() {
    let mut control = control(SessionConfig::race(10));
    let mut ego = car(0);
    let mut rival = car(1);
    for tick in 0..(HZ * 3) {
        ego.speed_mps = 40.0;
        ego.progress_m += 40.0 / f64::from(HZ);
        rival.speed_mps = 35.0;
        rival.progress_m += 35.0 / f64::from(HZ);
        control.update(&frame(tick as u64, vec![ego.clone(), rival.clone()]));
    }
    assert!(!control.checkered());

    let before = control.events().len();
    let standings_before: Vec<u16> = control.view().cars.iter().map(|view| view.car).collect();

    control.force_checkered();

    assert!(control.checkered(), "格旗");
    assert_eq!(control.phase(), SessionPhase::Chequered);
    assert!(
        control
            .events()
            .iter()
            .skip(before)
            .any(|event| matches!(event.kind, EventKind::Phase { phase } if phase == SessionPhase::Chequered)),
        "挥格旗要进事件流"
    );
    // 名次不做任何调整：提前结束不等于「重新排名」。
    let standings_after: Vec<u16> = control.view().cars.iter().map(|view| view.car).collect();
    assert_eq!(standings_before, standings_after);

    // 重复调用无害，不会记第二条格旗事件。
    let count = control.events().len();
    control.force_checkered();
    assert_eq!(control.events().len(), count, "重复调用不该再记事件");
}

/// 编队圈里要求结束没有意义：还没开跑。
#[test]
fn force_checkered_is_ignored_before_the_start() {
    let mut control = control(SessionConfig::race(10));
    let mut ego = car(0);
    ego.speed_mps = 0.0;
    let mut f = frame(0, vec![ego]);
    f.racing = false;
    control.update(&f);

    assert_eq!(control.phase(), SessionPhase::Formation);
    control.force_checkered();
    assert_eq!(control.phase(), SessionPhase::Formation, "编队圈不该被结束");
    assert!(!control.checkered());
}

/// 格旗是终态：`resume()` 不能把比赛重新拉回进行中。
#[test]
fn a_checkered_session_cannot_be_resumed() {
    let mut control = control(SessionConfig::race(10));
    let mut ego = car(0);
    for tick in 0..HZ {
        ego.speed_mps = 40.0;
        ego.progress_m += 40.0 / f64::from(HZ);
        control.update(&frame(tick as u64, vec![ego.clone()]));
    }

    control.force_checkered();
    control.resume();
    assert_eq!(
        control.phase(),
        SessionPhase::Chequered,
        "格旗之后不该被 resume 拉回 Racing"
    );
}
