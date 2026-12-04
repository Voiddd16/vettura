//! 赛规（race control）的胶水层：内置三套 + `<根>/config/rulesets/*.toml`。
//!
//! 和周末清单（[`super::weekend`]）守同一套规则，别各写一份：
//!
//! 1. 文件名（去扩展名）就是赛规 id，且**必须与文件里声明的 `id` 一致**——
//!    不一致时下拉显示 A、实际跑的是 B，这种错最难查；
//! 2. id 只允许 `[A-Za-z0-9_-]`（和 `RuleSet` 的约束一致），顺带挡住 `../`；
//! 3. **内置 id 不能被覆盖**：`gt3` 这类名字和客户端版本绑定，被用户文件顶掉会让
//!    联机摘要静默漂移；
//! 4. 新位置是 `<根>/config/rulesets`，老位置 `user://rulesets` 只读兼容。

use std::path::Path;

use godot::prelude::GString;
use vettura_godot_common::{paths::native_path, userdata};
use vettura_race_control::RuleSet;

/// 自定义赛规目录（相对软件根目录），与 `mods/` 同级。
const RULESET_SUBDIR: &str = "config/rulesets";

/// 老位置。**只读不写**：以前放这儿的文件还要能用，新建一律落新位置。
const LEGACY_RULESET_DIR: &str = "user://rulesets";

fn ruleset_dir() -> String {
    userdata::native_dir(RULESET_SUBDIR)
}

fn legacy_dir() -> String {
    native_path(&GString::from(LEGACY_RULESET_DIR))
}

/// 赛规 id 的字符集：和 `RuleSet` 的校验保持一致。
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn scan(dir: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                return None;
            }
            path.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned)
        })
        .collect()
}

/// 全部可用赛规 id：内置在前，自定义按文件名在后。重复以内置为准。
pub(super) fn ids() -> Vec<String> {
    let mut ids: Vec<String> = vettura_race_control::preset_ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut seen: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
    let mut custom: Vec<String> = Vec::new();
    for dir in [ruleset_dir(), legacy_dir()] {
        for id in scan(&dir) {
            if seen.insert(id.clone()) {
                custom.push(id);
            }
        }
    }
    custom.sort();
    ids.extend(custom);
    ids
}

fn path_in(dir: &str, id: &str) -> String {
    Path::new(dir)
        .join(format!("{id}.toml"))
        .to_string_lossy()
        .into_owned()
}

/// 按 id 加载赛规：内置优先，其次 `config/rulesets`，最后老的 `user://rulesets`。
pub(super) fn load(id: &str) -> Result<RuleSet, String> {
    if let Ok(ruleset) = vettura_race_control::RuleSet::preset(id) {
        return Ok(ruleset);
    }
    if !valid_id(id) {
        return Err(format!("赛规 id `{id}` 只能用字母、数字、`-`、`_`，且不超过 32 字符"));
    }
    let mut last_error = String::new();
    for dir in [ruleset_dir(), legacy_dir()] {
        let path = path_in(&dir, id);
        match std::fs::read_to_string(&path) {
            Ok(text) => {
                let ruleset =
                    RuleSet::from_toml(&text).map_err(|error| format!("{error}（{path}）"))?;
                if ruleset.id != id {
                    return Err(format!(
                        "赛规文件 `{path}` 里声明的 id 是 `{}`，与文件名 `{id}` 不一致；\
                         要么改名，要么改文件里的 id",
                        ruleset.id
                    ));
                }
                return Ok(ruleset);
            }
            Err(error) => last_error = format!("{path}（{error}）"),
        }
    }
    let available = vettura_race_control::preset_ids().join(", ");
    Err(format!(
        "未知赛规 `{id}`：内置的有 {available}；{} 里也没有（{last_error}）",
        ruleset_dir()
    ))
}

/// 安装一份外来赛规（导入 / 服务端下发）。返回实际 id。
pub(super) fn install(text: &str) -> Result<String, String> {
    let ruleset = RuleSet::from_toml(text).map_err(|error| error.to_string())?;
    if !valid_id(&ruleset.id) {
        return Err(format!(
            "赛规 id `{}` 只能用字母、数字、`-`、`_`，且不超过 32 字符",
            ruleset.id
        ));
    }
    if vettura_race_control::preset_ids().contains(&ruleset.id.as_str()) {
        return Err(format!(
            "`{}` 是内置赛规 id，不能覆盖；请改成别的 id 再导入",
            ruleset.id
        ));
    }
    userdata::ensure_dir(RULESET_SUBDIR);
    std::fs::write(path_in(&ruleset_dir(), &ruleset.id), text)
        .map_err(|error| format!("写入赛规 `{}` 失败：{error}", ruleset.id))?;
    Ok(ruleset.id)
}

/// 删掉一份自定义赛规。内置的删不掉（返回错误）。
pub(super) fn remove(id: &str) -> Result<bool, String> {
    if vettura_race_control::preset_ids().contains(&id) {
        return Err(format!("`{id}` 是内置赛规，不能删除"));
    }
    if !valid_id(id) {
        return Err(format!("赛规 id `{id}` 只能用字母、数字、`-`、`_`，且不超过 32 字符"));
    }
    let mut removed = false;
    for dir in [ruleset_dir(), legacy_dir()] {
        match std::fs::remove_file(path_in(&dir, id)) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("删除 `{id}` 失败：{error}")),
        }
    }
    Ok(removed)
}
