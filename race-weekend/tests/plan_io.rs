//! 清单的导入/导出：文件读写、外来清单的摘要校验。
//!
//! 这些是「玩家把自己的清单发给别人」和「服务端下发赛程」的基础——坏了就会
//! 变成「名单读不出来但不知道哪坏」，所以错误信息也要在这层守住。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use vettura_race_weekend::{WeekendError, WeekendPlan, preset_toml};

const PLAN: &str = r#"
schema = 1
id = "io-test"
revision = 2
name = "导入导出测试"
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 120

[[session]]
id = "r"
kind = "race"
laps = 5
grid = "q"
"#;

fn scratch(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("时钟正常")
        .as_nanos();
    std::env::temp_dir().join(format!("vettura-weekend-{name}-{nanos}"))
}

#[test]
fn save_then_load_round_trips() {
    let plan = WeekendPlan::from_toml(PLAN).expect("清单合法");
    let path = scratch("roundtrip").join("nested").join("io-test.toml");

    plan.save(&path).expect("保存");
    assert!(path.exists(), "父目录应该自动建出来");

    let loaded = WeekendPlan::load(&path).expect("读回来");
    assert_eq!(loaded.digest(), plan.digest(), "摘要必须一致");
    assert_eq!(loaded, plan, "语义字段不能丢");
    assert_eq!(loaded.digest_hex().len(), 16, "摘要十六进制固定 16 位");

    std::fs::remove_dir_all(path.parent().and_then(|p| p.parent()).expect("临时目录"))
        .expect("清理");
}

#[test]
fn save_refuses_an_invalid_plan_and_writes_nothing() {
    let mut plan = WeekendPlan::from_toml(PLAN).expect("清单合法");
    plan.sessions.clear();
    let path = scratch("invalid").join("bad.toml");

    let error = plan.save(&path).expect_err("空清单不该落盘");
    assert!(matches!(error, WeekendError::Invalid { .. }), "{error}");
    assert!(!path.exists(), "校验失败不能留下半个文件");
}

#[test]
fn load_reports_the_path_when_the_file_is_missing() {
    let path = scratch("missing").join("nope.toml");
    let error = WeekendPlan::load(&path).expect_err("文件不存在");
    let text = error.to_string();
    assert!(matches!(error, WeekendError::Io { .. }), "{text}");
    assert!(text.contains("nope.toml"), "错误里要有路径：{text}");
}

#[test]
fn shared_plan_must_match_the_digest_the_server_sent() {
    let plan = WeekendPlan::from_toml(PLAN).expect("清单合法");
    let digest = plan.digest();

    let accepted = WeekendPlan::from_shared(PLAN, Some(digest)).expect("摘要一致应接受");
    assert_eq!(accepted.digest(), digest);

    // 服务端下发 5 圈、客户端收到 6 圈：摘要对不上必须拒绝，而不是照跑。
    let tampered = PLAN.replace("laps = 5", "laps = 6");
    let error = WeekendPlan::from_shared(&tampered, Some(digest)).expect_err("内容变了要拒绝");
    assert!(
        matches!(error, WeekendError::DigestMismatch { .. }),
        "{error}"
    );
    assert!(error.to_string().contains("摘要不匹配"), "{error}");
}

#[test]
fn shared_plan_without_a_digest_is_just_a_parse() {
    let plan = WeekendPlan::from_shared(PLAN, None).expect("没有摘要就只校验内容");
    assert_eq!(plan.id, "io-test");
}

#[test]
fn builtin_presets_can_be_exported_verbatim() {
    let toml = preset_toml("f1-standard").expect("内置清单");
    assert!(toml.contains("#"), "导出要保留注释，方便人改");
    let plan = WeekendPlan::from_toml(toml).expect("导出的内容本身合法");
    assert_eq!(plan.id, "f1-standard");
    assert_eq!(plan.digest_hex(), plan.digest_hex());
}
