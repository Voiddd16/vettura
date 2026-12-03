//! 规则集规范的回归测试：加载、校验、摘要、往返。
//!
//! 这些测试是「配置规范」的合同——任何让它们变红的改动，都是规范变更，
//! 必须在 PR 里说清楚（见 `RULESET.md` 的升级手册）。

use vettura_race_control::{
    ClassificationMode, PenaltyKind, RuleSet, RulesetError, SCHEMA_VERSION, ScopeRules,
    SessionClass, SessionKind, SessionPhase, preset_ids,
};

#[test]
fn every_builtin_preset_loads_and_validates() {
    let ids = preset_ids();
    assert_eq!(ids, ["arcade", "gt3", "f1-2026"]);
    let mut digests = Vec::new();
    for id in ids {
        let rules = RuleSet::preset(id).unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(rules.schema, SCHEMA_VERSION);
        assert_eq!(rules.id, id, "预设文件名与 id 必须一致");
        assert!(!rules.events.is_empty(), "{id} 至少要有一个事件");
        rules
            .validate()
            .unwrap_or_else(|error| panic!("{id}: {error}"));
        digests.push(rules.digest());
    }
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), 3, "三份预设不应算出相同摘要");
}

#[test]
fn unknown_preset_lists_the_available_ids() {
    let error = RuleSet::preset("nascar").expect_err("unknown preset must fail");
    let message = error.to_string();
    assert!(message.contains("nascar"), "{message}");
    assert!(message.contains("gt3"), "{message}");
}

#[test]
fn unknown_fields_are_rejected_instead_of_ignored() {
    let text = r#"
schema = 1
id = "typo"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "stopped"
speed_mps = 4.0
min_s = 2.5
gap_mm = 10.0
[[event.x.stage]]
[event.x.stage.then]
flag = "yellow"
"#;
    let error = RuleSet::from_toml(text).expect_err("typo must fail");
    assert!(matches!(error, RulesetError::Syntax { .. }), "{error}");
    assert!(
        error.to_string().contains("gap_mm"),
        "报错应点名拼错的字段：{error}"
    );
}

#[test]
fn schema_versions_are_checked_both_ways() {
    let too_new = "schema = 99\nid = \"future\"\nrevision = 1\n";
    let error = RuleSet::from_toml(too_new).expect_err("future schema must fail");
    assert!(
        matches!(
            error,
            RulesetError::TooNew {
                found: 99,
                supported: SCHEMA_VERSION
            }
        ),
        "{error}"
    );

    let no_schema = "id = \"legacy\"\nrevision = 1\n";
    let error = RuleSet::from_toml(no_schema).expect_err("missing schema must fail");
    assert!(
        matches!(error, RulesetError::TooOld { found: 0, .. }),
        "{error}"
    );
}

#[test]
fn event_keys_are_the_ids() {
    let rules = RuleSet::preset("gt3").expect("preset");
    assert!(
        rules.events.contains_key("blue-flag"),
        "块名应当就是事件 id：{:?}",
        rules.events.keys().collect::<Vec<_>>()
    );
    let mut sorted: Vec<String> = rules.events.keys().cloned().collect();
    sorted.sort();
    assert_eq!(
        rules.events.keys().cloned().collect::<Vec<_>>(),
        sorted,
        "BTreeMap 必须按字典序，保证与书写顺序无关"
    );
}

#[test]
fn an_illegal_event_key_is_rejected() {
    let text = r#"
schema = 1
id = "bad-key"
revision = 1

[event."Blue Flag"]
name = "x"
[event."Blue Flag".detect]
kind = "pit_speeding"
[[event."Blue Flag".stage]]
[event."Blue Flag".stage.then]
ladder = ["time:5"]
"#;
    let error = RuleSet::from_toml(text).expect_err("illegal key must fail");
    assert!(
        error.to_string().contains("事件名只允许"),
        "应指出键名规则：{error}"
    );
}

#[test]
fn unknown_predicates_are_rejected_with_the_vocabulary() {
    let text = r#"
schema = 1
id = "bad-predicate"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "off_track"
min_s = 0.15
[[event.x.stage]]
[event.x.stage.when]
all = ["gained_tyme"]
[event.x.stage.then]
ladder = ["time:5"]
"#;
    let error = RuleSet::from_toml(text).expect_err("unknown predicate must fail");
    let message = error.to_string();
    assert!(message.contains("gained_tyme"), "{message}");
    assert!(message.contains("gained_time"), "应列出可用判定：{message}");
}

#[test]
fn detect_params_must_match_the_kind() {
    // 缺必填：impact 没有 severity_at_least
    let missing = r#"
schema = 1
id = "missing-param"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "impact"
hold_s = 4.0
[[event.x.stage]]
[event.x.stage.then]
flag = "yellow"
"#;
    let error = RuleSet::from_toml(missing).expect_err("missing param must fail");
    assert!(error.to_string().contains("severity_at_least"), "{error}");

    // 多写：stopped 不接受 gap_m
    let extra = r#"
schema = 1
id = "extra-param"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "stopped"
speed_mps = 4.0
min_s = 2.5
gap_m = 90.0
[[event.x.stage]]
[event.x.stage.then]
flag = "yellow"
"#;
    let error = RuleSet::from_toml(extra).expect_err("extra param must fail");
    assert!(error.to_string().contains("gap_m"), "{error}");
}

#[test]
fn an_empty_effect_is_rejected() {
    let text = r#"
schema = 1
id = "empty-effect"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "pit_speeding"
[[event.x.stage]]
[event.x.stage.then]
"#;
    let error = RuleSet::from_toml(text).expect_err("empty effect must fail");
    assert!(error.to_string().contains("至少要给一种结果"), "{error}");
}

#[test]
fn contradictory_conditions_are_rejected() {
    let text = r#"
schema = 1
id = "contradiction"
revision = 1

[event.x]
name = "x"
[event.x.detect]
kind = "off_track"
min_s = 0.15
[[event.x.stage]]
[event.x.stage.when]
all = ["gained_time"]
not = ["gained_time"]
[event.x.stage.then]
ladder = ["time:5"]
"#;
    let error = RuleSet::from_toml(text).expect_err("contradiction must fail");
    assert!(error.to_string().contains("永远不成立"), "{error}");
}

#[test]
fn digest_ignores_display_name_and_declaration_order_but_tracks_content() {
    let base = RuleSet::preset("gt3").expect("preset");
    let mut renamed = base.clone();
    renamed.name = "GT3（改了显示名）".to_owned();
    assert_eq!(base.digest(), renamed.digest(), "name 不参与摘要");

    let mut bumped = base.clone();
    bumped.revision += 1;
    assert_ne!(base.digest(), bumped.digest(), "revision 必须参与摘要");

    let mut retuned = base.clone();
    retuned
        .events
        .get_mut("yellow-stopped")
        .expect("event")
        .detect
        .min_s = Some(9.0);
    assert_ne!(base.digest(), retuned.digest(), "语义字段改动必须改变摘要");

    // 同一组事件，书写顺序不同 → 同一份规则（块名排序后一致）。
    let first = r#"
schema = 1
id = "order"
revision = 1

[event.alpha]
name = "a"
[event.alpha.detect]
kind = "pit_speeding"
[[event.alpha.stage]]
[event.alpha.stage.then]
ladder = ["time:5"]

[event.beta]
name = "b"
[event.beta.detect]
kind = "pit_speeding"
[[event.beta.stage]]
[event.beta.stage.then]
ladder = ["time:5"]
"#;
    let second = r#"
schema = 1
id = "order"
revision = 1

[event.beta]
name = "b"
[event.beta.detect]
kind = "pit_speeding"
[[event.beta.stage]]
[event.beta.stage.then]
ladder = ["time:5"]

[event.alpha]
name = "a"
[event.alpha.detect]
kind = "pit_speeding"
[[event.alpha.stage]]
[event.alpha.stage.then]
ladder = ["time:5"]
"#;
    let a = RuleSet::from_toml(first).expect("first");
    let b = RuleSet::from_toml(second).expect("second");
    assert_eq!(a.digest(), b.digest(), "书写顺序不该改变规则");
}

#[test]
fn toml_round_trip_preserves_semantics() {
    for id in preset_ids() {
        let rules = RuleSet::preset(id).expect("preset");
        let text = rules.to_toml().expect("serialize");
        let again = RuleSet::from_toml(&text).unwrap_or_else(|error| panic!("{id}: {error}"));
        assert_eq!(rules, again, "{id} 往返丢了字段");
        assert_eq!(rules.digest(), again.digest(), "{id} 往返摘要变了");
    }
}

#[test]
fn ladder_strings_are_parsed_into_kinds() {
    let mut rules = RuleSet::preset("gt3").expect("preset");
    let ladder = vec![
        PenaltyKind::Warning,
        PenaltyKind::Time(5.0),
        PenaltyKind::DriveThrough,
    ];
    {
        let event = rules.events.get_mut("track-limits").expect("track-limits");
        event.stages[0].then.ladder = Some(ladder.clone());
    }
    let text = rules.to_toml().expect("serialize");
    assert!(text.contains("\"time:5\""), "阶梯应写成字符串：{text}");
    let again = RuleSet::from_toml(&text).expect("parse");
    let parsed = again.event("track-limits").expect("event");
    assert_eq!(parsed.stages[0].then.ladder.as_ref(), Some(&ladder));
}

#[test]
fn the_documented_example_parses_and_matches_its_shape() {
    // RULESET.md 引用的那份完整示例：它是给人抄的，也必须始终合法。
    let text = include_str!("../examples/rulesets/weekend-cup.toml");
    let rules = RuleSet::from_toml(text).expect("文档示例必须始终能通过校验");
    assert_eq!(rules.id, "weekend-cup");

    let blue = rules.event("blue-flag").expect("蓝旗事件");
    assert_eq!(blue.stages.len(), 2, "蓝旗要展示「亮旗 → 超时罚时」两级");
    assert!(blue.stages[1].then.ladder.is_some(), "第二级才是罚时");

    // 赛道边界是最能说明「同一件事、不同会话不同后果」的一条：
    // 第 1 级排位删圈时（不看得利），第 2 级正赛才走阶梯。
    let limits = rules.event("track-limits").expect("赛道边界事件");
    assert_eq!(
        limits.stages[0].scope.session,
        vec![SessionClass::Practice, SessionClass::Qualifying],
        "第 1 级是排位/练习专用"
    );
    assert!(limits.stages[0].then.invalidates_lap == Some(true));
    assert!(
        limits.stages[0].then.ladder.is_none(),
        "排位赛删圈时不该同时罚时"
    );
    assert_eq!(
        limits.stages[1].scope.session,
        vec![SessionClass::Race, SessionClass::Sprint],
        "第 2 级是正赛/冲刺专用"
    );
    assert_eq!(limits.stages[1].then.window_laps, Some(3));
    assert!(
        !limits.stages[1].when.all.is_empty(),
        "正赛要展示「得利才罚」的判定"
    );

    assert!(
        rules.event("contact-sideswipe").is_none(),
        "示例要展示：不写这个事件就是不判"
    );
}

#[test]
fn stamp_carries_identity_and_digest() {
    let rules = RuleSet::preset("f1-2026").expect("preset");
    let stamp = rules.stamp();
    assert_eq!(stamp.id, "f1-2026");
    assert_eq!(stamp.schema, SCHEMA_VERSION);
    assert_eq!(stamp.digest, rules.digest());
    assert_eq!(stamp.revision, rules.revision);
    // 预设写的是 `auto`：一场比赛周末同一份文件，正赛排修正时间、排位排圈速榜。
    assert_eq!(rules.result.mode, ClassificationMode::Auto);
    assert_eq!(
        rules.result.mode.resolve(SessionClass::Race),
        ClassificationMode::CorrectedTime
    );
    assert_eq!(
        rules.result.mode.resolve(SessionClass::Qualifying),
        ClassificationMode::FastestLap
    );
}

/// 赛制清单是硬编码的：每个变体都必须能原样往返，且落在唯一一个判罚口径上。
///
/// 这条测试的价值在于「加新赛制时不会忘记三件事」：写 `as_str`、加进 `ALL`、
/// 在 `class()` 里归组。漏掉任何一件都会在这里红。
#[test]
fn every_session_kind_round_trips_and_maps_to_one_class() {
    assert_eq!(
        SessionKind::ALL.len(),
        19,
        "赛制清单变了就要同步改这条断言和 RULESET.md 的映射表"
    );

    let mut names = std::collections::BTreeSet::new();
    let mut classes = std::collections::BTreeMap::new();
    for kind in SessionKind::ALL {
        let name = kind.as_str();
        assert!(names.insert(name), "`{name}` 重复了");
        assert_eq!(
            name.parse::<SessionKind>().expect("必须能解析回来"),
            *kind,
            "`{name}` 的 as_str 与 FromStr 不互逆"
        );
        let class = kind.class();
        assert_eq!(
            class.as_str().parse::<SessionClass>().expect("口径名"),
            class
        );
        *classes.entry(class).or_insert(0) += 1;
    }

    // 四组都必须有成员，否则 `scope.session` 里那一档永远匹配不到东西。
    for class in SessionClass::ALL {
        assert!(
            classes.contains_key(class),
            "判罚口径 `{}` 没有任何赛制归入",
            class.as_str()
        );
    }

    // 几个容易归错组的：冲刺是独立口径，耐力赛归比赛，Hyperpole 归排位。
    assert_eq!(SessionKind::Sprint.class(), SessionClass::Sprint);
    assert_eq!(SessionKind::Endurance.class(), SessionClass::Race);
    assert_eq!(SessionKind::Hyperpole.class(), SessionClass::Qualifying);
    assert_eq!(SessionKind::Shootout.class(), SessionClass::Qualifying);
    assert_eq!(SessionKind::PreQualifying.class(), SessionClass::Practice);
    assert_eq!(SessionKind::QualifyingRace.class(), SessionClass::Race);
}

/// `scope.session` 按口径匹配，`scope.kind` 再收窄到具体赛制。
#[test]
fn scope_matches_by_class_then_narrows_to_kind() {
    let by_class = ScopeRules {
        session: vec![SessionClass::Qualifying],
        ..ScopeRules::default()
    };
    assert!(by_class.allows(SessionKind::Qualifying, SessionPhase::Racing));
    assert!(by_class.allows(SessionKind::SprintQualifying, SessionPhase::Racing));
    assert!(by_class.allows(SessionKind::Hyperpole, SessionPhase::Racing));
    assert!(!by_class.allows(SessionKind::Race, SessionPhase::Racing));

    let narrowed = ScopeRules {
        session: vec![SessionClass::Qualifying],
        kind: vec![SessionKind::Hyperpole],
        ..ScopeRules::default()
    };
    assert!(narrowed.allows(SessionKind::Hyperpole, SessionPhase::Racing));
    assert!(
        !narrowed.allows(SessionKind::Qualifying, SessionPhase::Racing),
        "kind 收窄之后，同口径下的其它赛制不该再命中"
    );

    // 现实里的写法：预设用「正赛 + 冲刺」两个口径，Feature Race / Heat 自动被覆盖。
    let race_like = ScopeRules {
        session: vec![SessionClass::Race, SessionClass::Sprint],
        ..ScopeRules::default()
    };
    assert!(race_like.allows(SessionKind::FeatureRace, SessionPhase::Racing));
    assert!(race_like.allows(SessionKind::Endurance, SessionPhase::Racing));
    assert!(!race_like.allows(SessionKind::Qualifying, SessionPhase::Racing));
}

/// 会话名是**闭合**的：写错必须在加载期报错，并告诉作者该写什么。
///
/// 这条测试也守着一个实现细节：`SessionClass` / `SessionKind` 的反序列化是手写的
/// （走 `FromStr`），不是 `derive`。改回 derive 会丢掉中文提示和「去写 scope.kind」
/// 那句指路，测试会红。
#[test]
fn unknown_session_names_fail_loudly_and_point_at_the_right_field() {
    let template = |line: &str| {
        format!(
            r#"schema = 1
id = "custom-league"
revision = 1

[event.track-limits]
name = "四轮出界"
[event.track-limits.detect]
kind = "off_track"
min_s = 0.15
[[event.track-limits.stage]]
[event.track-limits.stage.scope]
{line}
[event.track-limits.stage.then]
invalidates_lap = true
"#
        )
    };

    // 口径写错：要提示「具体赛制请写 scope.kind」，因为作者十有八九是想自定义赛制。
    let error = RuleSet::from_toml(&template(r#"session = ["super_sprint"]"#))
        .expect_err("未知口径必须报错")
        .to_string();
    assert!(error.contains("未知判罚口径"), "{error}");
    assert!(error.contains("qualifying"), "报错要列出可用口径：{error}");
    assert!(
        error.contains("scope.kind"),
        "报错要指路到 scope.kind：{error}"
    );

    // 具体赛制写错：要列出全部 19 个名字，作者才好挑一个最近的。
    let error = RuleSet::from_toml(&template(r#"kind = ["rally_stage"]"#))
        .expect_err("未知赛制必须报错")
        .to_string();
    assert!(error.contains("未知赛制"), "{error}");
    for name in ["hyperpole", "feature_race", "endurance"] {
        assert!(error.contains(name), "报错缺少 `{name}`：{error}");
    }

    // 边界外的竞赛形态不该被误认为「差不多能用」，报错里也不该出现它们。
    assert!(
        !error.contains("drift") && !error.contains("drag"),
        "拉力/漂移/直线不是赛制，不该出现在候选里：{error}"
    );
}
