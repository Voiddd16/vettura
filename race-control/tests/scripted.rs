//! Lua 逃生舱的行为合同：**只替换"判定是否触发"**，其余一切照旧。
//!
//! 这些测试和 `control.rs` 一样用合成帧驱动，不碰物理、不碰 Godot。它们要钉住
//! 四件事：脚本能触发、脚本坏了不炸场、预算能掐断死循环、摘要能识别脚本改动。

use vettura_race_control::{CarFrame, CarId, FlagKind, RaceControl, RuleSet, SessionConfig, TickFrame};

const HZ: u32 = 120;

/// 一份"用脚本判定超速"的赛规：脚本返回 true 就亮黄旗。
fn scripted_ruleset(function: &str, script: &str) -> RuleSet {
    let toml = format!(
        r#"
schema = 1
id = "scripted"
revision = 1

[event.scripted]
name = "脚本判定"
[event.scripted.detect]
kind = "lua"
script = "{function}"
[[event.scripted.stage]]
[event.scripted.stage.then]
flag = "yellow"
"#
    );
    let mut rules = RuleSet::from_toml(&toml).expect("最小赛规应当合法");
    rules.scripts.insert("scripts/probe.lua".to_owned(), script.to_owned());
    rules
}

fn car(id: CarId, speed: f64) -> CarFrame {
    CarFrame {
        car: id,
        speed_mps: speed,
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

/// 脚本说成立就成立：同样的帧，声明式规则判不出来，脚本判得出来。
#[test]
fn script_can_trigger_a_declarative_response() {
    let rules = scripted_ruleset(
        "probe",
        "function probe(ctx) return ctx.car.speed_mps > 50.0 end",
    );
    let mut control = RaceControl::new(rules, SessionConfig::default()).expect("规则集+脚本合法");
    assert_eq!(control.view().session.flag, None);

    let mut tick = 0;
    for _ in 0..(HZ * 2) {
        control.update(&frame(tick, vec![car(0, 60.0)]));
        tick += 1;
    }
    assert_eq!(
        control.view().session.flag,
        Some(FlagKind::Yellow),
        "超过 50 m/s 时脚本应当触发黄旗"
    );

    // 降回阈值以下：脚本不再成立，旗也不该一直挂着。
    for _ in 0..(HZ * 6) {
        control.update(&frame(tick, vec![car(0, 20.0)]));
        tick += 1;
    }
    assert_eq!(control.view().session.flag, None, "条件消失后旗应当收掉");
}

/// 脚本死循环：不能卡死比赛，只能让该判定本场停用，并把原因报出来。
#[test]
fn runaway_script_does_not_kill_the_session() {
    let rules = scripted_ruleset("probe", "function probe(ctx) while true do end end");
    let mut control = RaceControl::new(rules, SessionConfig::default()).expect("语法本身合法");

    // 跑一秒：脚本在第一次调用就会被预算掐断。
    for tick in 0..HZ {
        control.update(&frame(tick as u64, vec![car(0, 60.0)]));
    }
    let failures = control.script_failures();
    assert_eq!(failures.len(), 1, "应当记下一条失效");
    assert!(
        failures[0].1.contains("指令预算"),
        "原因应当说明预算用尽：{}",
        failures[0].1
    );
    // 赛会本身还在跑（tick 在推进、没有 panic）。
    assert!(control.is_active());
    assert_eq!(control.view().session.flag, None, "失效的判定不该再亮旗");
}

/// 运行期抛错：同样是"本场停用"，只报一次，不每帧刷。
#[test]
fn runtime_error_is_reported_once() {
    let rules = scripted_ruleset(
        "probe",
        r#"function probe(ctx) if ctx.t > 0.1 then error("boom") end return false end"#,
    );
    let mut control = RaceControl::new(rules, SessionConfig::default()).expect("语法本身合法");
    for tick in 0..(HZ * 2) {
        control.update(&frame(tick as u64, vec![car(0, 60.0)]));
    }
    let failures = control.script_failures();
    assert_eq!(failures.len(), 1, "同一个脚本只记一条");
    assert!(failures[0].1.contains("boom"), "实际：{}", failures[0].1);
}

/// 脚本引用了不存在的函数 / 语法错误：**开局前**就失败，不进比赛。
#[test]
fn broken_script_fails_before_the_session_starts() {
    let rules = scripted_ruleset("probe", "function other(ctx) return false end");
    let Err(error) = RaceControl::new(rules, SessionConfig::default()) else {
        panic!("引用了不存在的函数，应当开局前失败");
    };
    let text = error.to_string();
    assert!(text.contains("probe"), "实际：{text}");
}
