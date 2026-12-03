//! 规则集的用法示例，也是一个能直接用的**校验工具**。
//!
//! ```bash
//! # 列出内置预设与它们的摘要
//! cargo run --example ruleset
//!
//! # 打印某份预设「生效后」的完整规则（默认值也展开）
//! cargo run --example ruleset -- gt3
//!
//! # 加载任意规则文件；语法/校验错误会带字段路径打印出来
//! cargo run --example ruleset -- examples/rulesets/weekend-cup.toml
//!
//! # 演示：一次报出全部校验问题（给 UI/CI 用的接入方式）
//! cargo run --example ruleset -- broken
//! ```
//!
//! 这个 example 同时是「crate 不依赖 Godot / Jolt」的编译期守门人：
//! 它能独立跑起来，就说明服务端也能只用这一个 crate。

use std::process::ExitCode;

use vettura_race_control::{RuleSet, preset_ids};

/// 文档里那份完整示例，编进示例程序，避免「文档说能跑、实际跑不了」。
const DOC_EXAMPLE: &str = include_str!("rulesets/weekend-cup.toml");

fn main() -> ExitCode {
    match std::env::args().nth(1).as_deref() {
        None => list_presets(),
        Some("broken") => show_all_issues(),
        Some("doc") => show(DOC_EXAMPLE, "examples/rulesets/weekend-cup.toml"),
        Some(target) if looks_like_path(target) => match std::fs::read_to_string(target) {
            Ok(text) => show(&text, target),
            Err(error) => {
                eprintln!("读不到 `{target}`：{error}");
                ExitCode::FAILURE
            }
        },
        Some(id) => match RuleSet::preset(id) {
            Ok(rules) => print_rules(&rules),
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        },
    }
}

fn looks_like_path(target: &str) -> bool {
    target.ends_with(".toml") || target.contains('/')
}

fn list_presets() -> ExitCode {
    println!("内置预设（编进二进制，双端摘要必然一致）：\n");
    println!(
        "{:<10} {:<5} {:<7} {:<18} name",
        "id", "rev", "schema", "digest"
    );
    for id in preset_ids() {
        match RuleSet::preset(id) {
            Ok(rules) => {
                let stamp = rules.stamp();
                println!(
                    "{:<10} {:<5} {:<7} #{:016x}  {}",
                    stamp.id, stamp.revision, stamp.schema, stamp.digest, rules.name
                );
            }
            Err(error) => {
                eprintln!("{id} 加载失败：{error}");
                return ExitCode::FAILURE;
            }
        }
    }
    println!("\n再看某一份的生效值：cargo run --example ruleset -- gt3");
    println!("校验自己的文件：cargo run --example ruleset -- ./my-series.toml");
    ExitCode::SUCCESS
}

fn show(text: &str, label: &str) -> ExitCode {
    match RuleSet::from_toml(text) {
        Ok(rules) => {
            eprintln!("== {label} 解析成功 ==");
            print_rules(&rules)
        }
        Err(error) => {
            eprintln!("== {label} 解析失败 ==");
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn print_rules(rules: &RuleSet) -> ExitCode {
    let stamp = rules.stamp();
    eprintln!(
        "id={} revision={} schema={} digest=#{:016x}",
        stamp.id, stamp.revision, stamp.schema, stamp.digest
    );
    match rules.to_toml() {
        Ok(text) => {
            print!("{text}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

/// 校验失败时不要只报第一条：规则作者应该一次看到所有要改的地方。
fn show_all_issues() -> ExitCode {
    let mut rules = RuleSet::preset("gt3").expect("gt3 是内置预设，必须存在");
    rules.clock.tick_hz = 5;
    rules.pit.box_window = [0.9, 0.4];
    if let Some((_, event)) = rules.events.iter_mut().next() {
        event.name.clear();
    }

    let issues = rules.issues();
    println!("故意改坏 gt3，得到 {} 条问题：", issues.len());
    for issue in &issues {
        println!("  {}: {}", issue.path, issue.message);
    }
    println!("\n如果走 `from_toml`，这些会被汇总成一条 RulesetError::Invalid 抛出。");
    ExitCode::FAILURE
}
