//! 用户可写数据的落点：**一律放在软件根目录下，与 `mods/` 同级**。
//!
//! # 为什么不能直接用 `user://`
//!
//! `user://` 在 Android 上是 `/data/data/<包名>/files`，文件管理器进不去。
//! `mods/` 之所以能用，是因为它挂在用户自己选的软件根目录下（见
//! `game/mod_roots.gd`）。日志、自定义赛规、自定义周末清单都该守同一条规则——
//! 否则会出现"玩家看得见 mods、却看不见 rulesets"的荒谬局面。
//!
//! # 解析规则
//!
//! 1. `settings.cfg` 的 `[mods] root` 已配置**且目录仍然存在** → `<root>/<name>`；
//! 2. 否则 → `user://<name>`。
//!
//! 桌面端大多数人不设根目录，所以仍是 `user://`（用户目录里可见）；
//! 移动端设了根目录之后所有东西都落到一起，用文件管理器就能拷。
//!
//! # 为什么读 `settings.cfg` 而不是问 autoload
//!
//! 四个扩展都在 `InitStage::Scene` 初始化，那时 `ModRoots` autoload 还不存在。
//! 而"用户在上一局选过哪个根目录"是**已经落盘的事实**，直接读文件最省事。
//! 只读这一个键，不把这里变成第二套设置系统。

use godot::prelude::*;

use crate::paths::native_path;

/// 软件根目录所在的设置文件（与 `game/game_settings.gd` 对齐）。
pub const SETTINGS_PATH: &str = "user://settings.cfg";
const MODS_SECTION: &str = "mods";
const MODS_ROOT_KEY: &str = "root";

/// 从 `settings.cfg` 的文本里取 `[mods] root`。纯字符串，可测。
pub fn parse_app_root(text: &str) -> Option<String> {
    let mut in_mods = false;
    for raw in text.lines() {
        let line = raw.split(';').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            in_mods = line
                .trim_start_matches('[')
                .trim_end_matches(']')
                .trim()
                .eq_ignore_ascii_case(MODS_SECTION);
            continue;
        }
        if !in_mods {
            continue;
        }
        if let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case(MODS_ROOT_KEY)
        {
            let value = unquote(value.trim());
            if !value.is_empty() {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// 当前的软件根目录；未配置、读不到、或目录已被删掉都返回 `None`。
///
/// 要求目录存在是刻意的：不能让"用户删掉根目录"变成"我们把它凭空建回来"。
pub fn app_root() -> Option<String> {
    let path = native_path(&GString::from(SETTINGS_PATH));
    let text = std::fs::read_to_string(path).ok()?;
    let root = parse_app_root(&text)?;
    std::path::Path::new(&root).is_dir().then_some(root)
}

/// 把 `name` 解析成"软件根目录下的子目录"，返回可能是绝对路径或 `user://`。
///
/// 纯函数（不做 IO）：`root` 为 `None` 时退到 `user://<name>`。
pub fn resolve_into(root: Option<&str>, name: &str) -> String {
    match root {
        Some(root) => {
            let root = root.trim_end_matches('/');
            if root.is_empty() {
                format!("user://{name}")
            } else {
                format!("{root}/{name}")
            }
        }
        None => format!("user://{name}"),
    }
}

/// 某个用户数据子目录（`logs` / `config/weekends` …），Godot 侧可直接用。
pub fn dir(name: &str) -> String {
    resolve_into(app_root().as_deref(), name)
}

/// 同上，但换成 `std::fs` 认的原生路径。
pub fn native_dir(name: &str) -> String {
    native_path(&GString::from(dir(name).as_str()))
}

/// 建好目录并返回原生路径（幂等）。失败只返回路径，由调用方自己处理错误。
pub fn ensure_dir(name: &str) -> String {
    let path = native_dir(name);
    let _ = std::fs::create_dir_all(&path);
    path
}

/// 去掉 INI 值外面的引号（Godot 的 `ConfigFile` 写字符串会带）。
fn unquote(value: &str) -> &str {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && ((bytes[0] == b'"' && bytes[bytes.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[bytes.len() - 1] == b'\''))
    {
        &value[1..value.len() - 1]
    } else {
        value
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_app_root_reads_mods_section() {
        let text = "[audio]\nvolume=0.8\n\n[mods]\nroot=\"/storage/emulated/0/vettura\"\n";
        assert_eq!(
            parse_app_root(text).as_deref(),
            Some("/storage/emulated/0/vettura")
        );
    }

    #[test]
    fn parse_app_root_ignores_other_sections_and_empty_root() {
        assert_eq!(parse_app_root("[video]\nroot=\"/tmp/x\"\n"), None);
        assert_eq!(parse_app_root("[mods]\nroot=\"\"\n"), None);
        assert_eq!(parse_app_root(""), None);
    }

    #[test]
    fn resolve_puts_subdir_under_root() {
        assert_eq!(
            resolve_into(Some("/storage/emulated/0/vettura"), "config/weekends"),
            "/storage/emulated/0/vettura/config/weekends"
        );
        // 末尾斜杠不能产生双斜杠。
        assert_eq!(
            resolve_into(Some("/data/vettura/"), "logs"),
            "/data/vettura/logs"
        );
    }

    #[test]
    fn resolve_falls_back_to_user_dir() {
        assert_eq!(resolve_into(None, "config/rulesets"), "user://config/rulesets");
        assert_eq!(resolve_into(Some(""), "logs"), "user://logs");
    }
}
