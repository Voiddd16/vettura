//! 周末编排的行为合同。
//!
//! 这些测试不碰物理、不碰赛会求值器——只用合成结果驱动状态机。想改编排语义，
//! 先改这里的期望。

use vettura_race_control::{CarId, SessionKind};
use vettura_race_weekend::{
    OutcomeRow, Progress, Runner, SessionOutcome, SessionSetup, SessionStatus, Weekend,
    WeekendPlan, WeekendSnapshot, preset, preset_ids, reverse_grid,
};

fn entries(count: u16) -> Vec<CarId> {
    (1..=count).collect()
}

fn outcome(session: &str, segment: u32, order: &[CarId]) -> SessionOutcome {
    SessionOutcome {
        session: session.to_owned(),
        segment,
        kind: SessionKind::Race,
        rows: order
            .iter()
            .enumerate()
            .map(|(index, car)| OutcomeRow {
                car: *car,
                position: index as u32 + 1,
                best_lap_s: Some(90.0 + index as f64),
                total_time_s: None,
                retired: false,
            })
            .collect(),
    }
}

#[test]
fn every_builtin_plan_loads_and_matches_its_id() {
    assert_eq!(
        preset_ids(),
        vec!["f1-standard", "f1-sprint", "gt3-double", "kart-club"]
    );
    for id in preset_ids() {
        let plan = preset(id).unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(plan.id, id, "清单里的 id 要和文件名一致");
        assert!(!plan.sessions.is_empty(), "{id} 没有节");
    }
}

/// 一整场 F1 标准周末：三节练习 → 排位三段 → 正赛。
///
/// 顺便守住「排位赛被淘汰的车仍然在正赛发车格里」——这是分段合并的核心，
/// 漏了的话正赛只有 10 台车起跑。
#[test]
fn f1_weekend_walks_through_and_keeps_eliminated_cars_on_the_grid() {
    let plan = preset("f1-standard").expect("f1-standard");
    let mut weekend = Weekend::new(plan, entries(20)).expect("可以开工");

    for id in ["fp1", "fp2", "fp3"] {
        let setup = weekend.begin().expect("begin");
        assert_eq!(setup.session, id);
        assert_eq!(setup.kind, SessionKind::Practice);
        assert_eq!(setup.grid, entries(20), "第一节起都是报名顺序");
        let progress = weekend
            .finish(outcome(id, 0, &entries(20)))
            .expect("finish");
        assert_eq!(
            progress,
            Progress::NextSession {
                session: id.to_owned(),
                next: Some(match id {
                    "fp1" => "fp2".to_owned(),
                    "fp2" => "fp3".to_owned(),
                    _ => "qualifying".to_owned(),
                }),
            }
        );
    }

    // Q1：20 台，晋级 15。
    let q1 = weekend.begin().expect("Q1");
    assert_eq!(q1.segment, 0);
    assert_eq!(q1.segments, 3);
    let q1_order: Vec<CarId> = vec![
        16, 1, 17, 2, 18, 3, 19, 4, 20, 5, 11, 6, 12, 7, 13, 8, 14, 9, 15, 10,
    ];
    let progress = weekend
        .finish(outcome("qualifying", 0, &q1_order))
        .expect("finish Q1");
    assert_eq!(
        progress,
        Progress::NextSegment {
            session: "qualifying".to_owned(),
            segment: 1,
        }
    );

    // Q2：只剩前 15，且 begin 幂等（重连/重试不会把段推进两次）。
    let q2 = weekend.begin().expect("Q2");
    assert_eq!(q2.segment, 1);
    assert_eq!(q2.grid, q1_order[..15].to_vec());
    assert_eq!(weekend.begin().expect("重复 begin"), q2);
    let q2_order: Vec<CarId> = vec![5, 16, 1, 17, 2, 18, 3, 19, 4, 20, 11, 6, 12, 7, 13];
    let progress = weekend
        .finish(outcome("qualifying", 1, &q2_order))
        .expect("finish Q2");
    assert_eq!(
        progress,
        Progress::NextSegment {
            session: "qualifying".to_owned(),
            segment: 2,
        }
    );

    // Q3：只剩前 10。
    let q3 = weekend.begin().expect("Q3");
    assert_eq!(q3.segment, 2);
    assert_eq!(q3.grid, q2_order[..10].to_vec());
    assert_eq!(q3.lane.advance, None, "最后一段不该有晋级");
    let q3_order: Vec<CarId> = vec![20, 5, 16, 1, 17, 2, 18, 3, 19, 4];
    let progress = weekend
        .finish(outcome("qualifying", 2, &q3_order))
        .expect("finish Q3");
    assert_eq!(
        progress,
        Progress::NextSession {
            session: "qualifying".to_owned(),
            next: Some("race".to_owned()),
        }
    );

    // 合并后的排位榜：Q3 十台 + Q2 淘汰五台 + Q1 淘汰五台。
    let merged = weekend.outcome("qualifying").expect("排位结果").order();
    assert_eq!(
        merged,
        vec![
            20, 5, 16, 1, 17, 2, 18, 3, 19, 4, // Q3
            11, 6, 12, 7, 13, // Q2 淘汰
            8, 14, 9, 15, 10, // Q1 淘汰
        ]
    );
    assert_eq!(merged.len(), 20, "正赛发车格必须还是 20 台车");

    // 正赛发车格 = 排位合并结果。
    let race = weekend.begin().expect("正赛");
    assert_eq!(race.session, "race");
    assert_eq!(race.kind, SessionKind::Race);
    assert_eq!(race.config.total_laps, 57);
    assert_eq!(race.grid, merged);
    assert_eq!(race.segments, 1);
    assert!(!race.is_timed(), "比赛类不是计时赛");
}

/// 倒序发车只翻前 N 名，第 N+1 名起保持原序。
#[test]
fn reversed_grid_flips_only_the_first_n() {
    let plan = preset("gt3-double").expect("gt3-double");
    let mut weekend = Weekend::new(plan, entries(20)).expect("可以开工");

    for id in ["fp1", "fp2"] {
        weekend.begin().expect("begin");
        weekend
            .finish(outcome(id, 0, &entries(20)))
            .expect("finish");
    }
    weekend.begin().expect("qualifying");
    weekend
        .finish(outcome("qualifying", 0, &entries(20)))
        .expect("finish");

    let first = weekend.begin().expect("race-1");
    assert_eq!(first.session, "race-1");
    assert_eq!(first.grid, entries(20), "第一回合按排位正序");
    assert!(!first.config.standing_start, "滚动发车");

    // 第一回合的完赛顺序故意打乱。
    let race1: Vec<CarId> = vec![
        7, 3, 11, 1, 19, 2, 14, 5, 8, 20, 4, 6, 9, 10, 12, 13, 15, 16, 17, 18,
    ];
    weekend
        .finish(outcome("race-1", 0, &race1))
        .expect("finish");

    let second = weekend.begin().expect("race-2");
    assert_eq!(second.session, "race-2");
    assert_eq!(
        second.grid[..10],
        vec![20, 8, 5, 14, 2, 19, 1, 11, 3, 7],
        "前 10 名倒序"
    );
    assert_eq!(
        second.grid[10..],
        race1[10..].to_vec(),
        "第 11 名起保持原序"
    );
    assert_eq!(second.grid.len(), 20);
}

#[test]
fn reverse_grid_handles_short_fields() {
    assert_eq!(reverse_grid(&[1, 2, 3], 10), vec![3, 2, 1]);
    assert_eq!(reverse_grid(&[1, 2, 3], 2), vec![2, 1, 3]);
    assert_eq!(reverse_grid(&[1, 2, 3], 0), vec![1, 2, 3]);
}

/// 发车格只能引用已经跑完的节，指向后面的节必须在加载期就拒绝。
#[test]
fn grid_cannot_reference_a_later_session() {
    let text = r#"
schema = 1
id = "bad"
revision = 1
ruleset = "gt3"

[[session]]
id = "r1"
kind = "race"
laps = 10
grid = "r2"

[[session]]
id = "r2"
kind = "race"
laps = 10
"#;
    let error = WeekendPlan::from_toml(text)
        .expect_err("引用后面的节必须报错")
        .to_string();
    assert!(error.contains("已经跑完"), "{error}");
}

/// 分段晋级人数必须递减，且最后一段不能有 `advance`。
#[test]
fn segment_advance_must_shrink_and_stop_at_the_last_one() {
    let text = |segments: &str| {
        format!(
            r#"
schema = 1
id = "bad"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
{segments}
"#
        )
    };

    let flat = WeekendPlan::from_toml(&text(
        "[[session.segment]]\nduration_s = 60\nadvance = 10\n[[session.segment]]\nduration_s = 60\nadvance = 10\n",
    ))
    .expect_err("不递减必须报错")
    .to_string();
    assert!(flat.contains("必须比上一段少"), "{flat}");

    let last_with_advance = WeekendPlan::from_toml(&text(
        "[[session.segment]]\nduration_s = 60\nadvance = 10\n[[session.segment]]\nduration_s = 60\nadvance = 5\n",
    ))
    .expect_err("最后一段不该有晋级")
    .to_string();
    assert!(
        last_with_advance.contains("最后一段") || last_with_advance.contains("必须比上一段少"),
        "{last_with_advance}"
    );

    let missing = WeekendPlan::from_toml(&text(
        "[[session.segment]]\nduration_s = 60\n[[session.segment]]\nduration_s = 60\n",
    ))
    .expect_err("中间段缺 advance 必须报错")
    .to_string();
    assert!(missing.contains("晋级人数"), "{missing}");
}

/// 摘要要覆盖语义字段，但不该因为改了展示名就变。
#[test]
fn digest_tracks_semantics_not_display_names() {
    let mut plan = preset("gt3-double").expect("gt3-double");
    let before = plan.digest();

    plan.name = "换个名字".to_owned();
    assert_eq!(plan.digest(), before, "展示名不进摘要");

    plan.sessions[0].name = Some("第一次练习".to_owned());
    assert_eq!(plan.digest(), before, "单节展示名也不进摘要");

    plan.sessions.last_mut().expect("正赛").laps = Some(31);
    assert_ne!(plan.digest(), before, "改圈数必须变");
}

/// 未知清单 id 的报错要列出可用项。
#[test]
fn unknown_plan_lists_the_alternatives() {
    let error = preset("nascar-oval").expect_err("未知清单").to_string();
    assert!(error.contains("nascar-oval"), "{error}");
    assert!(error.contains("f1-standard"), "{error}");
}

/// 周末跑完之后再 begin 要明确报错，而不是悄悄重开。
#[test]
fn finished_weekend_refuses_to_restart() {
    let plan = preset("kart-club").expect("kart-club");
    let mut weekend = Weekend::new(plan, entries(6)).expect("可以开工");
    let ids: Vec<String> = season_order(&weekend);
    for id in ids {
        let setup = weekend.begin().expect("begin");
        weekend
            .finish(outcome(&id, setup.segment, &entries(6)))
            .expect("finish");
    }
    assert!(weekend.is_complete());
    assert!(weekend.begin().is_err(), "跑完了不该还能开");
}

fn season_order(weekend: &Weekend) -> Vec<String> {
    weekend
        .plan()
        .sessions
        .iter()
        .map(|session| session.id.clone())
        .collect()
}

// ---------------------------------------------------------------- 计时与接入

/// 清单里写的时长必须原样落到 `SessionConfig`，否则练习赛永远不结束。
#[test]
fn segment_durations_reach_the_session_config() {
    let plan = preset("f1-standard").expect("f1-standard");
    let mut weekend = Weekend::new(plan, entries(20)).expect("可以开工");

    for id in ["fp1", "fp2", "fp3"] {
        let setup = weekend.begin().expect("begin");
        assert_eq!(setup.session, id);
        assert_eq!(setup.config.duration_s, Some(3600.0), "{id} 一小时");
        assert_eq!(setup.config.total_laps, 0, "计时会话不看圈数");
        assert!(setup.config.is_timed());
        assert!(setup.is_timed(), "练习赛按最快圈排名");
        weekend
            .finish(outcome(id, 0, &entries(20)))
            .expect("finish");
    }

    // 排位三段：时长逐段收短。
    for (segment, seconds) in [(0u32, 1080.0), (1, 900.0), (2, 720.0)] {
        let setup = weekend.begin().expect("begin");
        assert_eq!(setup.session, "qualifying");
        assert_eq!(setup.segment, segment);
        assert_eq!(setup.segments, 3);
        assert_eq!(setup.config.duration_s, Some(seconds), "Q{}", segment + 1);
        weekend
            .finish(outcome("qualifying", segment, &entries(20)))
            .expect("finish");
    }

    let race = weekend.begin().expect("正赛");
    assert_eq!(race.config.total_laps, 57);
    assert_eq!(race.config.duration_s, None, "圈赛不该带时长");
    assert!(!race.config.is_timed());
}

/// `finish_view` 直接从赛会视图取结果：调用方不用自己拼 `SessionOutcome`。
#[test]
fn finish_view_takes_the_classification_from_race_control() {
    use vettura_race_control::{CarFrame, RaceControl, RuleSet, TickFrame};

    let plan = preset("gt3-double").expect("gt3-double");
    let mut weekend = Weekend::new(plan, entries(4)).expect("可以开工");
    // 连续跳到排位那一节，前面几节用合成结果。
    for id in ["fp1", "fp2"] {
        weekend.begin().expect("begin");
        weekend.finish(outcome(id, 0, &entries(4))).expect("finish");
    }
    let setup = weekend.begin().expect("排位");
    assert_eq!(setup.session, "qualifying");

    let rules = RuleSet::preset("gt3").expect("gt3");
    let mut control = RaceControl::new(rules, setup.config).expect("规则集合法");
    // 车 3 领先、车 1 最后：名次由赛会算，周末只照抄。
    let order = [(3u16, 120.0), (2, 90.0), (4, 60.0), (1, 30.0)];
    let cars = order
        .iter()
        .map(|(car, progress)| CarFrame {
            car: *car,
            progress_m: *progress,
            speed_mps: 40.0,
            half_width_m: 1.0,
            ..CarFrame::default()
        })
        .collect();
    control.update(&TickFrame {
        tick: 1,
        racing: true,
        cars,
        contacts: Vec::new(),
    });

    let progress = weekend
        .finish_view(&control.view())
        .expect("排位结果应被接收");
    assert_eq!(
        progress,
        Progress::NextSession {
            session: "qualifying".to_owned(),
            next: Some("race-1".to_owned()),
        }
    );
    let outcome = weekend.outcome("qualifying").expect("排位结果");
    assert_eq!(outcome.kind, SessionKind::Qualifying);
    assert_eq!(outcome.order(), vec![3, 2, 4, 1], "名次照抄赛会视图");

    // 正赛发车格 = 排位名次。
    let race = weekend.begin().expect("race-1");
    assert_eq!(race.grid, vec![3, 2, 4, 1]);
}

// ---------------------------------------------------------------- 快照

/// 快照要能把「跑到一半」原样搬到另一台机器，接着跑出来的结果必须一致。
#[test]
fn snapshot_restores_the_weekend_and_finishes_identically() {
    let plan = preset("kart-club").expect("kart-club");
    let mut left = Weekend::new(plan.clone(), entries(6)).expect("可以开工");
    let ids = season_order(&left);

    // 先跑两节。
    for id in ids.iter().take(2) {
        let setup = left.begin().expect("begin");
        left.finish(outcome(id, setup.segment, &entries(6)))
            .expect("finish");
    }
    let snapshot = left.snapshot();
    assert_eq!(snapshot.plan, "kart-club");
    assert_eq!(snapshot.cursor, 2);
    assert_eq!(snapshot.sessions[0].status, SessionStatus::Done);
    assert_eq!(snapshot.sessions[2].status, SessionStatus::Pending);

    // 走一遍线上格式：能序列化才算「能落库」。
    let wire = serde_json::to_string(&snapshot).expect("快照要能进 JSON");
    let decoded: WeekendSnapshot = serde_json::from_str(&wire).expect("再读回来");

    let mut right = Weekend::restore(plan, decoded).expect("同一份清单应恢复");
    assert_eq!(right.position(), left.position());
    assert_eq!(right.current_session(), left.current_session());

    // 两边各自跑完，最终结果逐节一致。
    for id in ids.iter().skip(2) {
        let a = left.begin().expect("left begin");
        let b = right.begin().expect("right begin");
        assert_eq!(a, b, "恢复出来的配置必须一致");
        let order: Vec<CarId> = a.grid.clone();
        left.finish(outcome(id, a.segment, &order)).expect("left");
        right.finish(outcome(id, b.segment, &order)).expect("right");
    }
    assert!(left.is_complete() && right.is_complete());
    assert_eq!(left.results(), right.results());
}

/// 清单不一样就拒绝：规则一致但赛程不一致，是最难查的联机故障。
#[test]
fn snapshot_refuses_a_different_plan() {
    let plan = preset("kart-club").expect("kart-club");
    let mut weekend = Weekend::new(plan, entries(6)).expect("可以开工");
    weekend.begin().expect("begin");
    let snapshot = weekend.snapshot();

    let other = preset("gt3-double").expect("gt3-double");
    let error = Weekend::restore(other, snapshot).expect_err("换清单必须拒绝");
    let text = error.to_string();
    assert!(text.contains("快照"), "{text}");
    assert!(text.contains("kart-club"), "{text}");
}

/// 状态自相矛盾（cursor 说跑完了、状态却还在跑）也要拒绝，不能带病恢复。
#[test]
fn snapshot_rejects_inconsistent_state() {
    let plan = preset("kart-club").expect("kart-club");
    let mut weekend = Weekend::new(plan.clone(), entries(6)).expect("可以开工");
    weekend.begin().expect("begin");
    // 跑完第一节，cursor 前进到第二节。
    let first = weekend.current_id().expect("第一节").to_owned();
    weekend
        .finish(outcome(&first, 0, &entries(6)))
        .expect("finish");

    let mut snapshot = weekend.snapshot();
    snapshot.sessions[0].status = SessionStatus::Running;
    assert!(
        Weekend::restore(plan.clone(), snapshot).is_err(),
        "cursor 已越过，却写成还在跑"
    );

    let mut snapshot = weekend.snapshot();
    snapshot.cursor = 0;
    assert!(
        Weekend::restore(plan.clone(), snapshot).is_err(),
        "cursor 退回去，但状态是已完成"
    );

    let mut snapshot = weekend.snapshot();
    snapshot.sessions[0].status = SessionStatus::Running;
    snapshot.sessions[0].segment = 1;
    snapshot.sessions[0].entrants = entries(6);
    snapshot.sessions[0].history = vec![outcome("别的节", 0, &entries(6))];
    assert!(
        Weekend::restore(plan, snapshot).is_err(),
        "历史里混了别的节"
    );
}

// ---------------------------------------------------------------- Runner

const RUNNER_PLAN: &str = r#"
schema = 1
id = "runner-test"
revision = 1
name = "集成测试周末"
ruleset = "gt3"

[[session]]
id = "fp"
kind = "practice"
duration_s = 2

[[session]]
id = "q"
kind = "qualifying"

[[session.segment]]
duration_s = 2
advance = 2

[[session.segment]]
duration_s = 2

[[session]]
id = "race"
kind = "race"
laps = 2
grid = "q"
"#;

/// 用真的 `RaceControl` 跑一节，直到格旗；返回最终视图。
///
/// 帧是合成的，但走的是和游戏里完全一样的入口（`TickFrame` → `RaceControl`），
/// 所以「时长到点结束」「圈数到点结束」这两条都在真代码上验证。
fn drive_session(setup: &SessionSetup) -> vettura_race_control::RaceView {
    use vettura_race_control::{CarFrame, RaceControl, RuleSet, TickFrame};

    let rules = RuleSet::preset(&setup.ruleset).expect("赛规存在");
    let mut control = RaceControl::new(rules, setup.config).expect("会话配置合法");
    let mut tick = 0u64;
    loop {
        tick += 1;
        let cars: Vec<CarFrame> = setup
            .grid
            .iter()
            .map(|car| {
                // 圈赛：每 120 tick 报一圈（模拟 1 秒一圈的短赛道）。
                let lap = if setup.config.total_laps > 0 {
                    (tick / 120) as u32 + 1
                } else {
                    0
                };
                CarFrame {
                    car: *car,
                    lap,
                    progress_m: tick as f64 * 30.0 + f64::from(*car) * 5.0,
                    speed_mps: 40.0,
                    half_width_m: 1.0,
                    ..CarFrame::default()
                }
            })
            .collect();
        control.update(&TickFrame {
            tick,
            racing: true,
            cars,
            contacts: Vec::new(),
        });
        if control.checkered() {
            return control.view();
        }
        assert!(tick < 5_000, "{}: 会话应该在有限帧内结束", setup.session);
    }
}

#[test]
fn runner_walks_practice_qualifying_and_race() {
    let plan = WeekendPlan::from_toml(RUNNER_PLAN).expect("清单合法");
    let mut run = Runner::new(plan, vec![0, 1, 2, 3]).expect("开工");

    let mut seen = Vec::new();
    let mut grids = Vec::new();
    loop {
        let setup = run.setup().clone();
        seen.push((setup.session.clone(), setup.segment));
        grids.push((setup.session.clone(), setup.grid.clone()));

        let status = run.status();
        // 段不算节：fp / q（两段）/ race，共 3 节。
        assert_eq!(status.total, 3);
        assert_eq!(
            status.index,
            [1, 2, 2, 3][seen.len() - 1],
            "第几节要跟着走（排位两段算同一节）"
        );
        assert!(!status.ready, "还没跑完不该标记 ready");

        let view = drive_session(&setup);
        run.finish_view(&view).expect("登记结果");
        assert!(run.is_ready());
        let status = run.status();
        assert!(status.ready);
        assert_eq!(status.session, setup.session);

        // 重复结算要报错：不然一次刷新就把周末推过去两节。
        assert!(run.finish_view(&view).is_err(), "重复结算应被拒绝");

        match run.advance().expect("推进") {
            Some(next) => {
                // 分段会话：第二节的参赛车只剩晋级的 2 台。
                if setup.session == "q" && setup.segment == 0 {
                    assert_eq!(next.segment, 1);
                    assert_eq!(next.grid.len(), 2, "Q1 只放行前 2 台");
                }
            }
            None => break,
        }
    }

    assert_eq!(
        seen,
        vec![
            ("fp".to_owned(), 0),
            ("q".to_owned(), 0),
            ("q".to_owned(), 1),
            ("race".to_owned(), 0),
        ],
        "练习 → 排位两段 → 正赛"
    );
    assert!(run.is_complete(), "跑完要能判定结束");

    // 正赛发车格 = 排位合并结果（Q2 的 2 台 + Q1 被淘汰的 2 台），不是只有 2 台。
    let race_grid = grids
        .iter()
        .find(|(id, _)| id == "race")
        .map(|(_, grid)| grid.clone())
        .expect("有正赛");
    assert_eq!(race_grid.len(), 4, "被淘汰的车也得能发车");
}

#[test]
fn runner_refuses_to_advance_before_the_result() {
    let plan = WeekendPlan::from_toml(RUNNER_PLAN).expect("清单合法");
    let mut run = Runner::new(plan, vec![0, 1]).expect("开工");
    assert!(run.advance().is_err(), "没结算就推进应报错");
    assert!(run.advance().is_err(), "报错不能把状态吃掉");
    assert_eq!(run.setup().session, "fp");
}

/// 小场次跑大清单：`advance` 是上限，不是硬性要求。
///
/// 4 台车跑一份「前 15 进 Q2」的清单不该被挡住——否则 F1 清单只能在 20 台车时用，
/// 而本地单机最多 6 台。所有人都晋级就等于这段没有淘汰，公式本身是自洽的。
#[test]
fn a_small_grid_advances_everyone_instead_of_failing() {
    let plan = WeekendPlan::from_toml(
        r#"
schema = 1
id = "small-grid"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session.segment]]
duration_s = 60
advance = 15

[[session.segment]]
duration_s = 60

[[session]]
id = "race"
kind = "race"
laps = 3
grid = "q"
"#,
    )
    .expect("清单本身合法");

    let mut weekend = Weekend::new(plan, vec![0, 1, 2, 3]).expect("小场次也要能开工");
    weekend.begin().expect("begin");
    weekend
        .finish(outcome("q", 0, &[2, 0, 3, 1]))
        .expect("Q1 结果");

    let q2 = weekend.begin().expect("Q2");
    assert_eq!(q2.segment, 1);
    assert_eq!(q2.grid.len(), 4, "4 台车全进 Q2");
    assert_eq!(q2.grid, vec![2, 0, 3, 1], "顺序照抄 Q1 名次");

    weekend
        .finish(outcome("q", 1, &[0, 2, 1, 3]))
        .expect("Q2 结果");
    let race = weekend.begin().expect("正赛");
    assert_eq!(race.grid, vec![0, 2, 1, 3], "正赛格来自合并后的排位");
}

/// 还没发车就跳过：一帧都没有时按发车格顺序记结果，不能崩。
#[test]
fn runner_can_skip_a_session_that_never_started() {
    let plan = WeekendPlan::from_toml(RUNNER_PLAN).expect("清单合法");
    let mut run = Runner::new(plan, vec![0, 1, 2, 3]).expect("开工");

    let progress = run.skip().expect("未发车也能跳过");
    assert!(matches!(progress, Progress::NextSession { .. }));
    assert!(run.is_ready());
    assert!(run.skip().is_err(), "跳过也要防重复");

    let next = run.advance().expect("推进").expect("还有下一节");
    assert_eq!(next.session, "q");
    let status = run.status();
    assert_eq!(status.index, 2);
    assert_eq!(status.session, "q");
}
