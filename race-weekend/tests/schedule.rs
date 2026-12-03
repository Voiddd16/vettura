//! 开赛时机：固定间隔、预约时刻、两者叠加、服务端覆盖。
//!
//! 这里全是**时间语义**的合同。判罚、发车格那些在 `weekend.rs` 里，不重复。

use vettura_race_control::{CarView, RaceView};
use vettura_race_weekend::{Progress, Runner, WeekendPlan, format_rfc3339, parse_rfc3339};

/// 一份两节的清单：排位 → 正赛，`suffix` 拼在正赛后面。
fn plan_text(race_extra: &str) -> String {
    format!(
        r#"
schema = 1
id = "gap-cup"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 600

[[session]]
id = "race"
kind = "race"
laps = 10
grid = "q"
{race_extra}
"#
    )
}

fn plan(race_extra: &str) -> WeekendPlan {
    WeekendPlan::from_toml(&plan_text(race_extra)).expect("清单应合法")
}

/// 名次按传入顺序，造一份最小视图。
fn view(order: &[u16]) -> RaceView {
    RaceView {
        tick: 1,
        session: Default::default(),
        cars: order
            .iter()
            .enumerate()
            .map(|(index, car)| CarView {
                car: *car,
                position: index as u32 + 1,
                ..CarView::default()
            })
            .collect(),
    }
}

/// 跑完一节并推进到下一节，返回新节。
fn run_to_next(run: &mut Runner, order: &[u16], now_unix: i64) -> Option<()> {
    run.finish_view_at(&view(order), now_unix).expect("结算");
    run.advance().expect("推进").map(|_| ())
}

// ------------------------------------------------------------ 固定间隔

#[test]
fn a_fixed_gap_counts_from_the_end_of_the_previous_session() {
    let mut run = Runner::new_at(
        plan("[session.start]\nafter_s = 600"),
        vec![0, 1, 2],
        1_000_000,
    )
    .expect("可以开工");

    // 第一节没写 start：随时能开。
    assert_eq!(run.opens_at(), None);
    assert!(run.is_open(1_000_000));

    run_to_next(&mut run, &[0, 1, 2], 1_000_500).expect("进正赛");

    assert_eq!(run.setup().session, "race");
    assert_eq!(run.opens_at(), Some(1_001_100), "排位结束 + 10 分钟");
    assert_eq!(run.opens_in(1_000_500), Some(600));
    assert!(!run.is_open(1_001_099), "差一秒都不行");
    assert!(run.is_open(1_001_100), "到点放行");
}

#[test]
fn without_any_rule_the_next_session_opens_immediately() {
    let mut run = Runner::new_at(plan(""), vec![0, 1], 1_000_000).expect("可以开工");
    run_to_next(&mut run, &[0, 1], 1_000_500).expect("进正赛");

    assert_eq!(run.opens_at(), None);
    assert!(run.is_open(1_000_500));
    assert_eq!(run.opens_in(1_000_500), None, "没有约束就没有倒计时");
}

// ------------------------------------------------------------ 预约时刻

#[test]
fn a_scheduled_clock_holds_the_session_until_that_moment() {
    let at = parse_rfc3339("2026-12-05T14:00:00+08:00").expect("合法时间");
    let mut run = Runner::new_at(
        plan("[session.start]\nat = \"2026-12-05T14:00:00+08:00\""),
        vec![0, 1],
        at - 3_600,
    )
    .expect("可以开工");

    // 排位 13:00 就结束了，正赛还是要等到 14:00。
    run_to_next(&mut run, &[1, 0], at - 3_600).expect("进正赛");
    assert_eq!(run.opens_at(), Some(at));
    assert_eq!(run.opens_in(at - 3_600), Some(3_600));
    assert!(!run.is_open(at - 1));
    assert!(run.is_open(at));
}

// ------------------------------------------------------------ 两者叠加

#[test]
fn gap_and_clock_take_the_later_one() {
    let at = parse_rfc3339("2026-12-05T14:00:00+08:00").expect("合法时间");
    let rules = "[session.start]\nafter_s = 600\nat = \"2026-12-05T14:00:00+08:00\"";

    // 情况一：排位提前结束（13:40），间隔早就满足，但要等 14:00。
    let mut early = Runner::new_at(plan(rules), vec![0, 1], at - 7_200).expect("开工");
    run_to_next(&mut early, &[0, 1], at - 1_200).expect("进正赛");
    assert_eq!(early.opens_at(), Some(at), "13:50 + 10 分钟 = 14:00");
    assert!(!early.is_open(at - 1));

    // 情况二：排位拖到 14:10，预约时刻已过，间隔把它推到 14:20。
    let mut late = Runner::new_at(plan(rules), vec![0, 1], at - 7_200).expect("开工");
    run_to_next(&mut late, &[0, 1], at + 600).expect("进正赛");
    assert_eq!(late.opens_at(), Some(at + 1_200), "14:10 + 10 分钟");
    assert!(!late.is_open(at + 1_199), "预约时刻已过也不代表立刻能开");
    assert!(late.is_open(at + 1_200));
}

// ------------------------------------------------------------ 分段不重置基准

#[test]
fn qualifying_segments_do_not_reset_the_gap_anchor() {
    let text = r#"
schema = 1
id = "segmented"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session.segment]]
duration_s = 300
advance = 1

[[session.segment]]
duration_s = 300

[[session]]
id = "race"
kind = "race"
laps = 10
grid = "q"

[session.start]
after_s = 600
"#;
    let mut run = Runner::new_at(
        WeekendPlan::from_toml(text).expect("清单合法"),
        vec![0, 1],
        1_000,
    )
    .expect("开工");

    // Q1 在 t=1300 结束：只是段的推进，不该动时间基准。
    run.finish_view_at(&view(&[0, 1]), 1_300).expect("Q1");
    let progress = run.advance().expect("推进").expect("还有 Q2");
    assert_eq!(progress.segment, 1);
    assert_eq!(run.anchor_unix(), Some(1_000), "段结束不改基准");

    // Q2 在 t=1600 结束，整节结束 → 正赛从 1600 起算 10 分钟。
    run.finish_view_at(&view(&[1, 0]), 1_600).expect("Q2");
    run.advance().expect("推进").expect("正赛");
    assert_eq!(run.setup().session, "race");
    assert_eq!(run.anchor_unix(), Some(1_600));
    assert_eq!(run.opens_at(), Some(2_200));
}

// ------------------------------------------------------------ 服务端覆盖

#[test]
fn the_server_can_override_the_opening_time() {
    let mut run = Runner::new_at(
        plan("[session.start]\nafter_s = 600"),
        vec![0, 1],
        1_000_000,
    )
    .expect("开工");
    run_to_next(&mut run, &[0, 1], 1_000_500).expect("进正赛");
    assert_eq!(run.opens_at(), Some(1_001_100));

    // 服务端说「统一 15:00 开」，客户端照抄。
    run.set_opens_at(Some(1_500_000));
    assert_eq!(run.opens_at(), Some(1_500_000));
    assert_eq!(
        run.status().opens_at,
        Some(1_500_000),
        "广播里也要是服务端的值"
    );

    // 撤销覆盖 → 回到清单规则。
    run.set_opens_at(None);
    assert_eq!(run.opens_at(), Some(1_001_100));
}

#[test]
fn advancing_clears_the_override_for_the_next_session() {
    let text = r#"
schema = 1
id = "three"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 600

[[session]]
id = "sprint"
kind = "sprint"
laps = 5
grid = "q"

[[session]]
id = "race"
kind = "race"
laps = 10
grid = "sprint"
"#;
    let mut run = Runner::new_at(
        WeekendPlan::from_toml(text).expect("合法"),
        vec![0, 1],
        1_000,
    )
    .expect("开工");
    run.set_opens_at(Some(9_999));

    run.finish_view_at(&view(&[0, 1]), 1_100).expect("Q");
    assert_eq!(run.status().opens_at, Some(9_999));

    run.advance().expect("推进").expect("冲刺赛");
    assert_eq!(run.opens_at(), None, "新的一节不该继承上一节的覆盖值");
}

// ------------------------------------------------------------ 清单解析

#[test]
fn start_time_accepts_both_spellings_of_the_same_moment() {
    let utc = plan("[session.start]\nat = \"2026-12-05T06:00:00Z\"");
    let shanghai = plan("[session.start]\nat = \"2026-12-05T14:00:00+08:00\"");
    let expected = parse_rfc3339("2026-12-05T06:00:00Z").expect("合法");

    let read = |plan: &WeekendPlan| plan.session("race").expect("正赛").start.at;
    assert_eq!(read(&utc), Some(expected));
    assert_eq!(read(&shanghai), Some(expected), "换时区写，同一时刻");

    // 摘要也要一致：同一个时刻不该因为写法不同而握手失败。
    let mut utc_plan = utc.clone();
    let mut shanghai_plan = shanghai.clone();
    utc_plan.id = "x".to_owned();
    shanghai_plan.id = "x".to_owned();
    assert_eq!(utc_plan.digest(), shanghai_plan.digest());
}

#[test]
fn unix_seconds_are_accepted_for_generated_plans() {
    let at = parse_rfc3339("2026-12-05T06:00:00Z").expect("合法");
    let plan = plan(&format!("[session.start]\nat = {at}"));
    assert_eq!(plan.session("race").unwrap().start.at, Some(at));
}

#[test]
fn a_missing_timezone_is_rejected_with_a_reason() {
    let text = plan_text("[session.start]\nat = \"2026-12-05T14:00:00\"");
    let error = WeekendPlan::from_toml(&text).expect_err("缺时区必须拒绝");
    let message = error.to_string();
    assert!(message.contains("时区"), "{message}");
}

#[test]
fn a_millisecond_timestamp_is_caught_by_range_check() {
    let text = plan_text("[session.start]\nat = 1796450400000");
    let error = WeekendPlan::from_toml(&text).expect_err("毫秒当秒必须拦下");
    let message = error.to_string();
    assert!(
        message.contains("毫秒") || message.contains("2100"),
        "{message}"
    );
}

#[test]
fn start_cannot_be_put_between_segments() {
    let text = r#"
schema = 1
id = "bad"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session.segment]]
duration_s = 300
advance = 10

[[session.segment]]
duration_s = 300

[session.start]
after_s = 60
"#;
    // 注意：`[session.start]` 写在分段后面，仍然是「节」的属性——语义上说不通，
    // 因为段是连着的。
    let error = WeekendPlan::from_toml(text).expect_err("分段会话不该有时间约束");
    assert!(error.to_string().contains("段是连着的"), "{error}");
}

#[test]
fn digest_changes_when_the_opening_time_changes() {
    let a = plan("[session.start]\nafter_s = 600");
    let b = plan("[session.start]\nafter_s = 900");
    assert_ne!(a.digest(), b.digest(), "改开赛间隔就是改赛程");

    let c = plan("");
    assert_ne!(a.digest(), c.digest(), "加不加时间约束也要区分");
}

// ------------------------------------------------------------ 往返

#[test]
fn start_rule_survives_a_toml_round_trip() {
    let original = plan("[session.start]\nafter_s = 900\nat = \"2026-12-05T14:00:00+08:00\"");
    let text = original.to_toml().expect("能写回 TOML");

    assert!(text.contains("after_s = 900"), "{text}");
    assert!(
        text.contains("2026-12-05T06:00:00Z"),
        "绝对时刻统一写成 UTC：{text}"
    );

    let reparsed = WeekendPlan::from_toml(&text).expect("写得回就读得回");
    assert_eq!(reparsed, original);
    assert_eq!(reparsed.digest(), original.digest());
}

#[test]
fn sessions_without_a_rule_do_not_grow_an_empty_table() {
    let text = plan("").to_toml().expect("能写回");
    assert!(
        !text.contains("[session.start]"),
        "没写时间就不该序列化出来：{text}"
    );
}

#[test]
fn progress_reports_the_next_session_so_ui_can_prefetch_the_clock() {
    let at = parse_rfc3339("2026-12-05T14:00:00+08:00").expect("合法");
    let mut run = Runner::new_at(
        plan("[session.start]\nat = \"2026-12-05T14:00:00+08:00\""),
        vec![0, 1],
        at - 3_600,
    )
    .expect("开工");

    run.finish_view_at(&view(&[0, 1]), at - 3_000).expect("Q");
    // 结算了但还没推进：界面问的是「下一节（正赛）几点开」，不是「排位几点开的」。
    assert_eq!(run.opens_at(), Some(at), "结算后就该读到下一节的时刻");
    assert!(run.opens_in(at - 3_000) == Some(3_000));

    match run.status().next.as_deref() {
        Some("race") => {}
        other => panic!("下一节应该是 race，实际 {other:?}"),
    }
    run.advance().expect("推进").expect("正赛");
    assert_eq!(run.opens_at(), Some(at));

    // 顺手确认 Progress 的形态没被改坏。
    let _ = Progress::NextSession {
        session: "q".to_owned(),
        next: Some("race".to_owned()),
    };
    assert_eq!(format_rfc3339(at), "2026-12-05T06:00:00Z");
}

// ------------------------------------------------------------ 窗口上界

#[test]
fn a_window_closes_the_session_at_a_fixed_moment() {
    let close = parse_rfc3339("2026-12-05T16:00:00+08:00").expect("合法");
    let mut run = Runner::new_at(
        plan("[session.window]\nclose = \"2026-12-05T16:00:00+08:00\""),
        vec![0, 1],
        1_000,
    )
    .expect("开工");

    // 窗口写在正赛上，第一节（排位）没有。
    assert_eq!(run.closes_at(), None);
    run_to_next(&mut run, &[0, 1], close - 3_600).expect("进正赛");

    assert_eq!(run.closes_at(), Some(close));
    assert_eq!(run.window_left(close - 90), Some(90));
    assert!(!run.window_closed(close - 1), "差一秒还没关");
    assert!(run.window_closed(close), "到点就关");
    assert!(run.window_left(close + 30) == Some(-30), "负数表示已经过了");
}

#[test]
fn a_session_without_a_window_never_closes() {
    let run = Runner::new_at(plan(""), vec![0, 1], 1_000).expect("开工");
    assert_eq!(run.closes_at(), None);
    assert_eq!(run.window_left(9_999_999), None);
    assert!(!run.window_closed(9_999_999), "没有上界就永远不关");
}

#[test]
fn the_window_looks_at_the_next_session_once_this_one_is_done() {
    let close = parse_rfc3339("2026-12-05T16:00:00+08:00").expect("合法");
    let mut run = Runner::new_at(
        plan("[session.window]\nclose = \"2026-12-05T16:00:00+08:00\""),
        vec![0, 1],
        1_000,
    )
    .expect("开工");

    // 排位没写窗口；正赛 16:00 必须结束。
    assert_eq!(run.closes_at(), None, "当前是排位，没有上界");
    run.finish_view_at(&view(&[0, 1]), close - 3_600)
        .expect("Q");
    assert_eq!(run.closes_at(), Some(close), "结算后读到的是正赛的窗口");
    assert!(run.window_closed(close));
}

#[test]
fn a_window_that_closes_before_it_opens_is_rejected() {
    let text = plan_text(
        "[session.start]\nat = \"2026-12-05T16:00:00+08:00\"\n\n[session.window]\nclose = \"2026-12-05T14:00:00+08:00\"",
    );
    let error = WeekendPlan::from_toml(&text).expect_err("窗口为空必须拒绝");
    assert!(error.to_string().contains("窗口为空"), "{error}");
}

#[test]
fn segmented_sessions_cannot_carry_a_window() {
    let text = r#"
schema = 1
id = "seg-window"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session.segment]]
duration_s = 300
advance = 10

[[session.segment]]
duration_s = 300

[session.window]
close = "2026-12-05T16:00:00+08:00"
"#;
    let error = WeekendPlan::from_toml(text).expect_err("分段会话不该写窗口");
    assert!(error.to_string().contains("分段会话"), "{error}");
}

#[test]
fn the_window_is_part_of_the_digest() {
    let a = plan("[session.window]\nclose = \"2026-12-05T16:00:00+08:00\"");
    let b = plan("[session.window]\nclose = \"2026-12-05T17:00:00+08:00\"");
    assert_ne!(a.digest(), b.digest(), "改窗口就是改赛程");
    assert_ne!(a.digest(), plan("").digest());
}

#[test]
fn the_window_survives_a_toml_round_trip() {
    let original = plan("[session.window]\nclose = \"2026-12-05T16:00:00+08:00\"");
    let text = original.to_toml().expect("能写回 TOML");
    assert!(text.contains("[session.window]"), "{text}");
    assert!(text.contains("2026-12-05T08:00:00Z"), "统一写 UTC：{text}");

    let reparsed = WeekendPlan::from_toml(&text).expect("读得回");
    assert_eq!(reparsed, original);
    assert_eq!(reparsed.digest(), original.digest());
}

#[test]
fn status_carries_the_window_for_the_hud() {
    let close = parse_rfc3339("2026-12-05T16:00:00+08:00").expect("合法");
    let mut run = Runner::new_at(
        plan("[session.window]\nclose = \"2026-12-05T16:00:00+08:00\""),
        vec![0, 1],
        1_000,
    )
    .expect("开工");
    run_to_next(&mut run, &[0, 1], close - 3_600).expect("进正赛");
    assert_eq!(run.status().closes_at, Some(close));
}
