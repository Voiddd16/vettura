//! 自定义赛规包：`<根>/config/rulesets/<id>/`。
//!
//! # 一个赛规 = 一个文件夹
//!
//! 完整赛规不只是 `.toml`：判定逻辑可能带 Lua 脚本（第三方赛事要写"我们没想到的
//! 判定"时，声明式表达不出来）。所以**目录才是单位**：
//!
//! ```text
//! config/rulesets/<id>/
//!     ruleset.toml      ← 声明式部分（必需，schema 同内置赛规）
//!     *.lua             ← 脚本部分（可选；放根目录或 scripts/ 下都认）
//! ```
//!
//! 目录名就是赛规 id，必须与 `ruleset.toml` 里声明的 `id` 一致——不一致时下拉
//! 显示 A、实际跑的是 B，这种错最难查。
//!
//! # 带脚本的包现在会被**拒绝加载**
//!
//! 项目还没接入嵌入解释器（`mlua` 自带 `lua54`/`luajit`/`luau` 后端，`vendored`
//! 会把 Lua 编进二进制——所以"解释器"不是难点；难的是沙箱、指令数上限、确定性、
//! 摘要口径这一层宿主契约）。在此之前，只加载 TOML、静默忽略脚本是最坏的失败
//! 模式：判定少了一半，玩家看到的是"罚则莫名其妙不生效"，而且是在**比赛中**才
//! 暴露。宁可在开局前报错，也不要跑一个残缺的赛规。
//!
//! 等宿主契约定了，[`Package::scripts`] 就是接入口（它已经收集好了脚本路径）。
//!
//! # 兼容
//!
//! 摊平的 `config/rulesets/<id>.toml` 仍然认（只想改阈值的人不必建目录），
//! 老位置 `user://rulesets/*.toml` 只读兼容。

use std::path::{Path, PathBuf};

use godot::prelude::GString;
use vettura_godot_common::{paths::native_path, userdata};
use vettura_race_control::RuleSet;

/// 自定义赛规目录（相对软件根目录），与 `mods/` 同级。
const RULESET_SUBDIR: &str = "config/rulesets";

/// 老位置。**只读不写**：以前放这儿的文件还要能用，新建一律落新位置。
const LEGACY_RULESET_DIR: &str = "user://rulesets";

/// 包内清单的标准文件名。没有它时接受"目录里唯一的那一个 `.toml`"。
const MANIFEST_NAME: &str = "ruleset.toml";

/// 脚本子目录（`scripts/`）。放包根目录也认——两种都见过，没必要强迫。
const SCRIPTS_SUBDIR: &str = "scripts";

/// 一个自定义赛规包。`scripts` 现在只用于"拒绝加载"和报错信息；
/// 包目录本身用 `manifest.parent()` 取。
pub(super) struct Package {
    pub id: String,
    pub manifest: PathBuf,
    pub scripts: Vec<String>,
}

fn ruleset_dir() -> PathBuf {
    PathBuf::from(userdata::native_dir(RULESET_SUBDIR))
}

fn legacy_dir() -> PathBuf {
    PathBuf::from(native_path(&GString::from(LEGACY_RULESET_DIR)))
}

/// 赛规 id 的字符集：和 `RuleSet` 的校验保持一致。
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 32
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 收集包里的 `*.lua`（根目录 + `scripts/` 一层），返回相对包根目录的路径。
fn scripts_in(dir: &Path) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    // `None` = 包根目录；顺序无所谓，最后会排序。
    for sub in [None, Some(SCRIPTS_SUBDIR)] {
        let scan_dir = match sub {
            Some(name) => dir.join(name),
            None => dir.to_path_buf(),
        };
        let Ok(entries) = std::fs::read_dir(&scan_dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("lua") || !path.is_file() {
                continue;
            }
            let Some(file) = path.file_name().map(|name| name.to_string_lossy().into_owned())
            else {
                continue;
            };
            found.push(match sub {
                Some(name) => format!("{name}/{file}"),
                None => file,
            });
        }
    }
    found.sort();
    found
}

/// 找出包里的清单：`ruleset.toml` 优先，否则要求目录里只有一个 `.toml`。
///
/// 有 `ruleset.toml` 时**不管**旁边的其它 `.toml`（它们可以是用例、备注、旧版本）；
/// 没有它且存在多个 `.toml` 才报错——那种情况下"挑第一个"就是静默跑错赛规。
fn manifest_of(dir: &Path) -> Result<PathBuf, String> {
    let preferred = dir.join(MANIFEST_NAME);
    if preferred.is_file() {
        return Ok(preferred);
    }
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|error| format!("读不了赛规目录 {}：{error}", dir.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.extension().and_then(|ext| ext.to_str()) == Some("toml") && path.is_file()
        })
        .collect();
    match candidates.len() {
        0 => Err(format!(
            "赛规目录 {} 里没有清单：需要 {MANIFEST_NAME}",
            dir.display()
        )),
        1 => Ok(candidates.remove(0)),
        _ => {
            candidates.sort();
            let names: Vec<String> = candidates
                .iter()
                .filter_map(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .collect();
            Err(format!(
                "赛规目录 {} 里有多个 .toml（{}），不知道该用哪个；请只留一个或改名为 {MANIFEST_NAME}",
                dir.display(),
                names.join(", ")
            ))
        }
    }
}

/// 读一个包（目录）的结构。不校验 id 与目录名是否一致——导入时目标目录名还没定。
fn package_at(dir: &Path, id: &str) -> Result<Package, String> {
    Ok(Package {
        id: id.to_owned(),
        manifest: manifest_of(dir)?,
        scripts: scripts_in(dir),
    })
}

/// 扫描目录下的赛规包（子目录）。目录名不是合法 id 的直接跳过。
fn packages_in(base: &Path) -> Vec<Package> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let id = entry.file_name().to_string_lossy().into_owned();
            if !valid_id(&id) {
                return None;
            }
            package_at(&entry.path(), &id).ok()
        })
        .collect()
}

/// 扫描目录下摊平的 `<id>.toml`。
fn flat_ids_in(base: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") || !path.is_file() {
                return None;
            }
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .filter(|id| valid_id(id))
                .map(str::to_owned)
        })
        .collect()
}

/// 全部可用赛规 id：内置在前，自定义按名字排序。重复以内置为准。
pub(super) fn ids() -> Vec<String> {
    let mut ids: Vec<String> = vettura_race_control::preset_ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut seen: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
    let mut custom: Vec<String> = Vec::new();
    for base in [ruleset_dir(), legacy_dir()] {
        for package in packages_in(&base) {
            if seen.insert(package.id.clone()) {
                custom.push(package.id);
            }
        }
        for id in flat_ids_in(&base) {
            if seen.insert(id.clone()) {
                custom.push(id);
            }
        }
    }
    custom.sort();
    ids.extend(custom);
    ids
}

/// 按 id 找到清单（包优先，其次摊平文件；新位置优先，其次老位置）。
fn find(id: &str) -> Result<(PathBuf, Vec<String>), String> {
    let mut searched: Vec<String> = Vec::new();
    for base in [ruleset_dir(), legacy_dir()] {
        let dir = base.join(id);
        if dir.is_dir() {
            // 包在但结构不对：直接报，不要退回摊平文件——那会掩盖真正的问题。
            let package = package_at(&dir, id)?;
            return Ok((package.manifest, package.scripts));
        }
        let flat = base.join(format!("{id}.toml"));
        if flat.is_file() {
            return Ok((flat, Vec::new()));
        }
        searched.push(base.display().to_string());
    }
    Err(format!("这些位置都没有：{}", searched.join("、")))
}

/// 按 id 加载赛规：内置优先，其次 `config/rulesets`，最后老的 `user://rulesets`。
pub(super) fn load(id: &str) -> Result<RuleSet, String> {
    if let Ok(ruleset) = RuleSet::preset(id) {
        return Ok(ruleset);
    }
    if !valid_id(id) {
        return Err(format!(
            "赛规 id `{id}` 只能用字母、数字、`-`、`_`，且不超过 32 字符"
        ));
    }
    let (manifest, scripts) = find(id).map_err(|error| {
        let available = vettura_race_control::preset_ids().join(", ");
        format!("未知赛规 `{id}`：内置的有 {available}；{error}")
    })?;
    if !scripts.is_empty() {
        return Err(format!(
            "赛规 `{id}` 带 {} 个 Lua 脚本（{}），当前版本还没有脚本运行时；\
             只加载声明式部分会得到与作者意图不同的判罚，所以拒绝加载",
            scripts.len(),
            scripts.join(", ")
        ));
    }
    let text = std::fs::read_to_string(&manifest)
        .map_err(|error| format!("读不到 {}：{error}", manifest.display()))?;
    let ruleset =
        RuleSet::from_toml(&text).map_err(|error| format!("{error}（{}）", manifest.display()))?;
    if ruleset.id != id {
        return Err(format!(
            "赛规清单 {} 里声明的 id 是 `{}`，与目录/文件名 `{id}` 不一致；\
             要么改名，要么改文件里的 id",
            manifest.display(),
            ruleset.id
        ));
    }
    Ok(ruleset)
}

/// 递归复制目录（先删目标再复制，语义是"覆盖导入"）。
fn copy_tree(source: &Path, target: &Path) -> Result<(), String> {
    if target.exists() {
        std::fs::remove_dir_all(target)
            .map_err(|error| format!("清理旧赛规 {} 失败：{error}", target.display()))?;
    }
    std::fs::create_dir_all(target)
        .map_err(|error| format!("创建 {} 失败：{error}", target.display()))?;
    let mut stack = vec![(source.to_path_buf(), target.to_path_buf())];
    while let Some((from, to)) = stack.pop() {
        let entries = std::fs::read_dir(&from)
            .map_err(|error| format!("读不了 {}：{error}", from.display()))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let destination = to.join(entry.file_name());
            if path.is_dir() {
                std::fs::create_dir_all(&destination)
                    .map_err(|error| format!("创建 {} 失败：{error}", destination.display()))?;
                stack.push((path, destination));
            } else {
                std::fs::copy(&path, &destination).map_err(|error| {
                    format!(
                        "复制 {} → {} 失败：{error}",
                        path.display(),
                        destination.display()
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// 导入一份赛规：接受**整个包目录**或单个 `.toml`，落到
/// `<根>/config/rulesets/<id>/`（包目录原样复制，脚本一起带过来）。
///
/// 带 Lua 的包也允许导入（先存起来），但会返回说明——选中它会被拒绝加载。
pub(super) fn install_from_path(source: &GString) -> Result<String, String> {
    let path = PathBuf::from(native_path(source));
    let (manifest, scripts) = if path.is_dir() {
        let scripts = scripts_in(&path);
        (manifest_of(&path)?, scripts)
    } else if path.is_file() {
        (path.clone(), Vec::new())
    } else {
        return Err(format!("{} 不存在", path.display()));
    };

    let text = std::fs::read_to_string(&manifest)
        .map_err(|error| format!("读不到 {}：{error}", manifest.display()))?;
    let ruleset = RuleSet::from_toml(&text).map_err(|error| error.to_string())?;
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
    let target = ruleset_dir().join(&ruleset.id);
    if path.is_dir() {
        copy_tree(&path, &target)?;
    } else {
        std::fs::create_dir_all(&target)
            .map_err(|error| format!("创建 {} 失败：{error}", target.display()))?;
        std::fs::write(target.join(MANIFEST_NAME), &text)
            .map_err(|error| format!("写入赛规 `{}` 失败：{error}", ruleset.id))?;
    }
    if !scripts.is_empty() {
        return Err(format!(
            "赛规 `{}` 已导入，但它带 {} 个 Lua 脚本（{}）；当前版本还没有脚本运行时，\
             选中它会被拒绝加载",
            ruleset.id,
            scripts.len(),
            scripts.join(", ")
        ));
    }
    Ok(ruleset.id)
}

/// 删掉一份自定义赛规（整个包目录 / 摊平文件 / 老位置文件都删）。
pub(super) fn remove(id: &str) -> Result<bool, String> {
    if vettura_race_control::preset_ids().contains(&id) {
        return Err(format!("`{id}` 是内置赛规，不能删除"));
    }
    if !valid_id(id) {
        return Err(format!(
            "赛规 id `{id}` 只能用字母、数字、`-`、`_`，且不超过 32 字符"
        ));
    }
    let mut removed = false;
    for base in [ruleset_dir(), legacy_dir()] {
        let dir = base.join(id);
        if dir.is_dir() {
            std::fs::remove_dir_all(&dir)
                .map_err(|error| format!("删除 {} 失败：{error}", dir.display()))?;
            removed = true;
        }
        let flat = base.join(format!("{id}.toml"));
        match std::fs::remove_file(&flat) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("删除 {} 失败：{error}", flat.display())),
        }
    }
    Ok(removed)
}
