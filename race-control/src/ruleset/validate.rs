//! 语义校验：类型对了不代表规则说得通。
//!
//! 这里只报「一定是错的」（缺必填参数、拼错的判定名、空阶梯、倒置区间）；
//! 阈值激不激进是赛事方的自由，不进校验。
//!
//! 一次收集**全部**问题（[`RuleIssue`]），路径形如
//! `events[blue-flag].detect.gap_m`，可以直接在规则文件里搜到。

use std::collections::BTreeSet;

use super::*;

/// 判定词表：`all` / `any` / `not` 里只能出现这些名字。
///
/// 加新判定 = 改这里 + 在求值器里实现；配置只能引用，不能发明。
pub const PREDICATES: &[&str] = &[
    "gained_time",   // 出界期间净赚到时间
    "blocking",      // 正在挡路（横向带重叠、未让线）
    "blocking_long", // 阻挡已超过阈值时长
    "gave_way",      // 已经让开
    "other_retired", // 对方退赛
    "fault_found",   // 接触责任成立
];

/// 一条校验问题。`path` 是点分字段路径，可以直接对照 `RULESET.md`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuleIssue {
    pub path: String,
    pub message: String,
}

pub(crate) fn collect(rules: &RuleSet) -> Vec<RuleIssue> {
    let mut issues = Vec::new();

    if rules.schema != SCHEMA_VERSION {
        push(
            &mut issues,
            "schema",
            format!("应为 {SCHEMA_VERSION}，实际 {}", rules.schema),
        );
    }
    if rules.id.is_empty() || rules.id.len() > 32 {
        push(&mut issues, "id", "长度必须在 1..=32");
    } else if !rules
        .id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        push(&mut issues, "id", "只允许小写字母、数字、`-`、`_`");
    }
    if rules.revision == 0 {
        push(&mut issues, "revision", "从 1 开始");
    }
    if rules.name.len() > 80 {
        push(&mut issues, "name", "不超过 80 字符");
    }

    range_u32(&mut issues, "clock.tick_hz", rules.clock.tick_hz, 30, 480);

    let pit = &rules.pit;
    range_f64(&mut issues, "pit.limit_kmh", pit.limit_kmh, 20.0, 120.0);
    range_f64(&mut issues, "pit.service_s", pit.service_s, 0.0, 60.0);
    for (index, value) in pit.box_window.iter().enumerate() {
        range_f64(
            &mut issues,
            &format!("pit.box_window[{index}]"),
            *value,
            0.0,
            1.0,
        );
    }
    if pit.box_window[0] >= pit.box_window[1] {
        push(
            &mut issues,
            "pit.box_window",
            "起点必须小于终点，否则车位区间为空",
        );
    }

    range_u32(
        &mut issues,
        "penalty.serving.window_laps",
        rules.penalty.serving.window_laps,
        0,
        20,
    );
    range_f64(
        &mut issues,
        "penalty.serving.unserved_extra_s",
        rules.penalty.serving.unserved_extra_s,
        0.0,
        60.0,
    );

    if rules.events.is_empty() {
        push(
            &mut issues,
            "event",
            "至少要有一个事件；什么都不判的赛规没有意义",
        );
    }
    for (id, event) in &rules.events {
        check_event(&mut issues, id, event);
    }

    issues
}

fn check_event(issues: &mut Vec<RuleIssue>, id: &str, event: &EventRules) {
    let at = format!("event[{id}]");
    if id.is_empty() || id.len() > 32 {
        push(issues, &format!("{at}.id"), "事件名长度必须在 1..=32");
    } else if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
    {
        push(
            issues,
            &format!("{at}.id"),
            "事件名只允许小写字母、数字、`-`、`_`",
        );
    }
    if event.name.trim().is_empty() {
        push(issues, &format!("{at}.name"), "不能为空");
    } else if event.name.len() > 40 {
        push(issues, &format!("{at}.name"), "不超过 40 字符");
    }

    check_detect(issues, id, event);

    if event.stages.is_empty() {
        push(issues, &at, "至少要有一个 stage（结果写在哪？）");
    }
    for (index, stage) in event.stages.iter().enumerate() {
        check_stage(issues, &at, index, stage);
    }
}

/// 每个 kind 允许与必须出现的字段。
fn detect_fields(kind: DetectKind) -> (&'static [&'static str], &'static [&'static str]) {
    match kind {
        DetectKind::Stopped => (&["speed_mps", "min_s"], &["speed_mps", "min_s"]),
        DetectKind::Impact => (&["severity_at_least", "hold_s"], &["severity_at_least"]),
        DetectKind::OffTrack => (&["min_s", "zones", "advantage_s"], &["min_s"]),
        DetectKind::YellowSustained => (&["min_s"], &["min_s"]),
        DetectKind::DoubleYellowSustained => (&["min_s"], &["min_s"]),
        DetectKind::SectorsWithHazard => (&["count"], &["count"]),
        DetectKind::CarBehindWithin => (
            &["gap_m", "laps_ahead", "require_blocking", "blocking_s"],
            &["gap_m", "laps_ahead"],
        ),
        DetectKind::PitSpeeding => (&[], &[]),
        DetectKind::PitUnsafeRelease => (&["gap_m"], &["gap_m"]),
        DetectKind::Contact => (&["fault", "min_severity"], &["fault", "min_severity"]),
        DetectKind::MovedBeforeStart => (&["moved_m"], &["moved_m"]),
        DetectKind::RetirementsAtLeast => (&["count"], &["count"]),
        // 脚本判定只需要一个函数名；其余阈值字段一律不许写（写了就是配错了）。
        DetectKind::Lua => (&["script"], &["script"]),
    }
}

fn check_detect(issues: &mut Vec<RuleIssue>, id: &str, event: &EventRules) {
    let detect = &event.detect;
    let base = format!("event[{id}].detect");
    let (allowed, required) = detect_fields(detect.kind);

    let provided: [(&str, bool); 15] = [
        ("speed_mps", detect.speed_mps.is_some()),
        ("min_s", detect.min_s.is_some()),
        ("severity_at_least", detect.severity_at_least.is_some()),
        ("hold_s", detect.hold_s.is_some()),
        ("gap_m", detect.gap_m.is_some()),
        ("laps_ahead", detect.laps_ahead.is_some()),
        ("require_blocking", detect.require_blocking.is_some()),
        ("min_severity", detect.min_severity.is_some()),
        ("fault", detect.fault.is_some()),
        ("moved_m", detect.moved_m.is_some()),
        ("count", detect.count.is_some()),
        ("zones", detect.zones.is_some()),
        ("advantage_s", detect.advantage_s.is_some()),
        ("blocking_s", detect.blocking_s.is_some()),
        ("script", detect.script.is_some()),
    ];
    for (name, present) in provided {
        if present && !allowed.contains(&name) {
            push(
                issues,
                &format!("{base}.{name}"),
                format!("kind `{:?}` 不使用这个字段", detect.kind),
            );
        }
    }
    for name in required {
        if !provided
            .iter()
            .any(|(candidate, present)| candidate == name && *present)
        {
            push(
                issues,
                &format!("{base}.{name}"),
                format!("kind `{:?}` 必填", detect.kind),
            );
        }
    }

    // 脚本名必须是**裸标识符**：允许 `foo.bar` 就等于允许脚本用表下标去改全局表，
    // 那已经越过"只回答成不成立"的边界了。
    if let Some(name) = detect.script.as_deref() {
        let mut chars = name.chars();
        let head_ok = chars
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
        let rest_ok = chars.all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !head_ok || !rest_ok || name.len() > 64 {
            push(
                issues,
                &format!("{base}.script"),
                "脚本函数名只能用字母/数字/下划线，且不能以数字开头".to_owned(),
            );
        }
    }

    if let Some(value) = detect.speed_mps {
        range_f64(issues, &format!("{base}.speed_mps"), value, 0.0, 30.0);
    }
    if let Some(value) = detect.min_s {
        range_f64(issues, &format!("{base}.min_s"), value, 0.0, 120.0);
    }
    if let Some(value) = detect.severity_at_least {
        range_f64(
            issues,
            &format!("{base}.severity_at_least"),
            value,
            0.0,
            1.0,
        );
    }
    if let Some(value) = detect.hold_s {
        range_f64(issues, &format!("{base}.hold_s"), value, 0.0, 30.0);
    }
    if let Some(value) = detect.gap_m {
        range_f64(issues, &format!("{base}.gap_m"), value, 0.0, 500.0);
    }
    if let Some(value) = detect.min_severity {
        range_f64(issues, &format!("{base}.min_severity"), value, 0.0, 1.0);
    }
    if let Some(value) = detect.moved_m {
        range_f64(issues, &format!("{base}.moved_m"), value, 0.0, 50.0);
    }
    if let Some(value) = detect.advantage_s {
        range_f64(issues, &format!("{base}.advantage_s"), value, 0.0, 5.0);
    }
    if let Some(value) = detect.blocking_s {
        range_f64(issues, &format!("{base}.blocking_s"), value, 0.0, 120.0);
    }
    if let Some(value) = detect.laps_ahead {
        range_u32(issues, &format!("{base}.laps_ahead"), value, 1, 10);
    }
    if let Some(value) = detect.count {
        range_u32(issues, &format!("{base}.count"), value, 1, 64);
    }
}

fn check_stage(issues: &mut Vec<RuleIssue>, event: &str, index: usize, stage: &StageRules) {
    let at = format!("{event}.stages[{index}]");
    check_scope(issues, &at, &stage.scope);
    check_condition(issues, &at, &stage.when);

    if stage.then.is_empty() {
        push(
            issues,
            &format!("{at}.then"),
            "至少要给一种结果（flag / phase / ladder / order …）",
        );
    }
    if let Some(ladder) = &stage.then.ladder {
        if ladder.is_empty() {
            push(
                issues,
                &format!("{at}.then.ladder"),
                "不能为空；不想罚就写 [\"none\"]",
            );
        } else if ladder.len() > 8 {
            push(
                issues,
                &format!("{at}.then.ladder"),
                "最多 8 级，再多就该拆事件了",
            );
        }
    }
    if stage.then.ladder_repeat.is_some() && stage.then.ladder.is_none() {
        push(
            issues,
            &format!("{at}.then.ladder_repeat"),
            "只有阶梯里的次数用完才用得上，先写 ladder",
        );
    }
    if let Some(value) = stage.then.speed_limit_mps {
        range_f64(
            issues,
            &format!("{at}.then.speed_limit_mps"),
            value,
            5.0,
            100.0,
        );
    }
    for (name, value) in [
        ("min_duration_s", stage.then.min_duration_s),
        ("ending_s", stage.then.ending_s),
        ("cooldown_s", stage.then.cooldown_s),
        ("earliest_s", stage.then.earliest_s),
    ] {
        if let Some(value) = value {
            range_f64(issues, &format!("{at}.then.{name}"), value, 0.0, 300.0);
        }
    }
    if let Some(value) = stage.then.window_laps {
        range_u32(issues, &format!("{at}.then.window_laps"), value, 0, 50);
    }
    if let Some(value) = stage.then.repeat_after_s {
        range_f64(
            issues,
            &format!("{at}.then.repeat_after_s"),
            value,
            0.0,
            120.0,
        );
    }
}

/// 作用域：只查「有没有重复」和「有没有空转」。
///
/// 不查「这条 stage 是否覆盖了所有会话」——那需要枚举 2^n 种组合，而漏掉的
/// 会话通常正是有意的（例如「只在正赛判抢跑」）。
fn check_scope(issues: &mut Vec<RuleIssue>, at: &str, scope: &ScopeRules) {
    let mut seen = BTreeSet::new();
    for kind in &scope.session {
        if !seen.insert(*kind) {
            push(
                issues,
                &format!("{at}.scope.session"),
                format!("`{}` 重复了", kind.as_str()),
            );
        }
    }
    let mut seen = BTreeSet::new();
    for kind in &scope.kind {
        if !seen.insert(*kind) {
            push(
                issues,
                &format!("{at}.scope.kind"),
                format!("`{}` 重复了", kind.as_str()),
            );
        }
    }
    let mut seen = BTreeSet::new();
    for phase in &scope.phase {
        if !seen.insert(*phase) {
            push(issues, &format!("{at}.scope.phase"), "同一个阶段写了两遍");
        }
    }
}

fn check_condition(issues: &mut Vec<RuleIssue>, at: &str, condition: &Condition) {
    let total = condition.all.len() + condition.any.len() + condition.not.len();
    if total > 8 {
        push(
            issues,
            &format!("{at}.when"),
            "最多 8 个判定，再复杂就该拆事件了",
        );
    }
    for (group, names) in [
        ("all", &condition.all),
        ("any", &condition.any),
        ("not", &condition.not),
    ] {
        for (index, name) in names.iter().enumerate() {
            if !PREDICATES.contains(&name.as_str()) {
                push(
                    issues,
                    &format!("{at}.when.{group}[{index}]"),
                    format!("未知判定 `{name}`；可用：{}", PREDICATES.join(", ")),
                );
            }
        }
    }
    for name in &condition.all {
        if condition.not.contains(name) {
            push(
                issues,
                &format!("{at}.when"),
                format!("`{name}` 同时在 all 和 not 里，永远不成立"),
            );
        }
    }
}

fn push(issues: &mut Vec<RuleIssue>, path: &str, message: impl Into<String>) {
    issues.push(RuleIssue {
        path: path.to_owned(),
        message: message.into(),
    });
}

fn range_f64(issues: &mut Vec<RuleIssue>, path: &str, value: f64, lo: f64, hi: f64) {
    if !value.is_finite() || value < lo || value > hi {
        push(issues, path, format!("{value} 超出范围 {lo}..={hi}"));
    }
}

fn range_u32(issues: &mut Vec<RuleIssue>, path: &str, value: u32, lo: u32, hi: u32) {
    if value < lo || value > hi {
        push(issues, path, format!("{value} 超出范围 {lo}..={hi}"));
    }
}
