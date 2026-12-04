//! P0 验收：赛制默认值、起步程序、围场策略、摘要与校验。
//!
//! 这些是清单语义的一部分，坏了就会变成「规则一致但赛程/车况不一致」，
//! 所以摘要覆盖与引用校验在这里守住。

use vettura_race_weekend::{
    LockAt, Runner, SetupPolicy, StartMode, WeekendError, WeekendPlan, preset_toml,
};

const BASE: &str = r#"
schema = 1
id = "format-test"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session]]
id = "r"
kind = "race"
laps = 8
grid = "q"
"#;

#[test]
fn defaults_come_from_the_kind_when_not_written() {
    let plan = WeekendPlan::from_toml(BASE).expect("清单合法");
    let mut run = Runner::new(plan, vec![1, 2, 3]).expect("开工");

    let qualifying = run.setup().clone();
    assert_eq!(qualifying.formation_laps, 0, "排位不跑编队圈");
    assert_eq!(qualifying.start_mode, StartMode::Rolling);
    assert!(!qualifying.config.standing_start, "滚动不判抢跑");

    // 跳过排位，推进到正赛——只关心默认值解析，不需要真实成绩。
    run.skip().expect("跳过排位");
    let race = run.advance().expect("推进").expect("还有正赛");
    assert_eq!(race.session, "r");
    assert_eq!(race.formation_laps, 1, "正赛默认一圈编队圈");
    assert_eq!(race.start_mode, StartMode::Standing);
    assert!(race.config.standing_start, "静止发车判抢跑");
}

#[test]
fn explicit_procedure_parses_from_the_table() {
    let text = r#"
schema = 1
id = "proc-test"
revision = 1
ruleset = "gt3"

[[session]]
id = "r"
kind = "race"
laps = 8

[session.procedure]
formation_laps = 2
start_mode = "pit_lane"
lights_delay_s = 5
release_gap_s = 3
"#;
    let plan = WeekendPlan::from_toml(text).expect("显式起步程序");
    let proc = plan.session("r").expect("正赛").procedure;
    assert_eq!(proc.formation_laps, Some(2));
    assert_eq!(proc.start_mode, Some(StartMode::PitLane));
    assert_eq!(proc.lights_delay_s, 5);
    assert_eq!(proc.release_gap_s, 3);
}

fn with_race_extras(extras: &str) -> String {
    format!(
        r#"
schema = 1
id = "format-test"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session]]
id = "r"
kind = "race"
laps = 8
grid = "q"
{extras}
"#
    )
}

#[test]
fn procedure_is_in_the_digest() {
    let plan = WeekendPlan::from_toml(BASE).expect("清单合法");
    let original = plan.digest();

    let changed = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.procedure]\nformation_laps = 2\n",
    ))
    .expect("改过的清单合法");
    assert_ne!(changed.digest(), original, "编队圈数进摘要");

    let changed_mode = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.procedure]\nstart_mode = \"pit_lane\"\n",
    ))
    .expect("改过的清单合法");
    assert_ne!(changed_mode.digest(), original, "起步方式进摘要");
}

#[test]
fn setup_policy_and_lock_at_are_in_the_digest() {
    let plan = WeekendPlan::from_toml(BASE).expect("清单合法");
    let original = plan.digest();

    let with_setup = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.setup]\npolicy = \"inherit\"\ninherit_from = \"q\"\nlock_at = \"garage_exit\"\n",
    ))
    .expect("带围场策略的清单");
    assert_eq!(
        with_setup.session("r").unwrap().setup.policy,
        SetupPolicy::Inherit
    );
    assert_eq!(
        with_setup.session("r").unwrap().setup.lock_at,
        LockAt::GarageExit
    );
    assert_ne!(with_setup.digest(), original, "围场策略进摘要");
}

#[test]
fn inherit_from_must_reference_an_earlier_session() {
    let bad = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.setup]\npolicy = \"inherit\"\ninherit_from = \"missing\"\n",
    ));
    assert!(matches!(bad, Err(WeekendError::Invalid { .. })), "{bad:?}");

    let forward = WeekendPlan::from_toml(&format!(
        "{BASE}\n[[session]]\nid = \"later\"\nkind = \"race\"\nlaps = 3\n\n[session.setup]\npolicy = \"inherit\"\ninherit_from = \"later\"\n"
    ));
    assert!(
        matches!(forward, Err(WeekendError::Invalid { .. })),
        "{forward:?}"
    );
}

#[test]
fn inherit_requires_a_source_and_free_rejects_one() {
    let no_source = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.setup]\npolicy = \"locked\"\n",
    ));
    assert!(
        matches!(no_source, Err(WeekendError::Invalid { .. })),
        "{no_source:?}"
    );

    let free_with_source = WeekendPlan::from_toml(&with_race_extras(
        "\n[session.setup]\npolicy = \"free\"\ninherit_from = \"q\"\n",
    ));
    assert!(
        matches!(free_with_source, Err(WeekendError::Invalid { .. })),
        "{free_with_source:?}"
    );
}

#[test]
fn builtin_plans_still_load_unchanged() {
    for id in ["f1-standard", "f1-sprint", "gt3-double", "kart-club"] {
        let plan = WeekendPlan::from_toml(preset_toml(id).expect("内置清单"));
        assert!(plan.is_ok(), "{id}: {plan:?}");
    }
}
