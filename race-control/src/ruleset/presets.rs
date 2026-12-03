//! 内置预设：**编进二进制**，不依赖导出时把 `.toml` 打进包。
//!
//! Godot 的导出配置是 `all_resources` + 空 `include_filter`，普通 `.toml` 不会被导出，
//! 所以内置赛规走 `include_str!`；玩家的自定义赛规才从 `user://rulesets/` 显式加载。
//! 好处不止是打包：客户端和服务端只要同 commit，内置赛规的摘要必然一致。

use super::{RuleSet, RulesetError};

/// 一份内置赛规。
pub struct Preset {
    pub id: &'static str,
    pub toml: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "arcade",
        toml: include_str!("../../rulesets/arcade.toml"),
    },
    Preset {
        id: "gt3",
        toml: include_str!("../../rulesets/gt3.toml"),
    },
    Preset {
        id: "f1-2026",
        toml: include_str!("../../rulesets/f1-2026.toml"),
    },
];

/// 全部内置赛规 id，按文件顺序。
pub fn preset_ids() -> Vec<&'static str> {
    PRESETS.iter().map(|preset| preset.id).collect()
}

/// 按 id 加载内置赛规。未知 id 的报错会列出可用项。
pub fn preset(id: &str) -> Result<RuleSet, RulesetError> {
    let preset = PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| RulesetError::UnknownPreset {
            id: id.to_owned(),
            available: preset_ids().join(", "),
        })?;
    RuleSet::from_toml(preset.toml)
}
