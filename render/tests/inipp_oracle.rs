//! 官方 INIpp（MIT，`ac-custom-shaders-patch/inipp`）`tests/auto` 精选用例对照。
//!
//! 这些输入与期望输出文件来自上游 MIT 许可测试集，用于验证展平结果不是「自写测试自证」。
//! 含 `$"..."` Lua 表达式的官方用例不在本集合中——项目安全边界不执行任意 Lua。
//!
//! 比较方式：把双方展平结果按 section / key 规范化（忽略官方 CLI 的自然排序与空行），
//! 专注语义等价，而不是格式化细节。

use std::collections::BTreeMap;
use std::path::Path;
use vettura_render::inipp::{Options, preprocess_file};

fn normalize(text: &str) -> BTreeMap<String, BTreeMap<String, String>> {
    let mut sections: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with("//") {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].trim().to_owned();
            sections.entry(current.clone()).or_default();
        } else if let Some((k, v)) = line.split_once('=') {
            sections
                .entry(current.clone())
                .or_default()
                .insert(k.trim().to_owned(), v.trim().to_owned());
        }
    }
    sections.retain(|name, entries| !name.is_empty() && !entries.is_empty());
    sections
}

#[test]
fn official_inipp_auto_cases_match() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/inipp_oracle");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    paths.sort();

    let mut checked = 0;
    let mut mismatches = Vec::new();
    for path in paths {
        let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if !name.ends_with(".ini") || name.ends_with("__result.ini") {
            continue;
        }
        let stem = path.file_stem().unwrap().to_str().unwrap();
        let expected_path = path.with_file_name(format!("{stem}__result.ini"));
        let expected = normalize(&std::fs::read_to_string(&expected_path).unwrap());

        // 官方 CLI 的 erase_referenced 默认为 false；对齐它以逐项核对展平语义。
        let options = Options {
            erase_referenced: false,
            ..Default::default()
        };
        let pre = preprocess_file(&path, &options).unwrap();
        let got = normalize(&pre.text);
        if got != expected {
            mismatches.push(format!("--- {name}\nEXPECTED: {expected:?}\nGOT:      {got:?}"));
        }
        checked += 1;
    }
    assert_eq!(checked, 10, "应覆盖 10 组官方 oracle 用例");
    assert!(
        mismatches.is_empty(),
        "以下官方用例与展平结果不一致:\n{}",
        mismatches.join("\n")
    );
}
