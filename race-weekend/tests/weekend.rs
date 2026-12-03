//! 周末编排的行为合同。
//!
//! 这些测试不碰物理、不碰赛会求值器——只用合成结果驱动状态机。想改编排语义，
//! 先改这里的期望。

use vettura_race_control::{CarId, SessionKind};
use vettura_race_weekend::{
    OutcomeRow, Progress, SessionOutcome, Weekend, WeekendPlan, preset, preset_ids, reverse_grid,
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
