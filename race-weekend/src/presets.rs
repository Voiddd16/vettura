//! 内置周末清单，`include_str!` 编进二进制。
//!
//! 和 `race-control` 的预设同一个理由：`export_presets.cfg` 是 `all_resources` +
//! 空 `include_filter`，普通 `.toml` 不会进 APK。编进二进制还能保证同 commit
//! 的双端摘要必然一致。

use crate::plan::{WeekendError, WeekendPlan};

/// 一份内置清单。
pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    /// 原始 TOML。测试会拿它验证「文件本身合法」。
    pub toml: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "f1-standard",
        name: "F1 标准周末",
        toml: include_str!("../plans/f1-standard.toml"),
    },
    Preset {
        id: "f1-sprint",
        name: "F1 冲刺周末",
        toml: include_str!("../plans/f1-sprint.toml"),
    },
    Preset {
        id: "gt3-double",
        name: "GT3 双回合",
        toml: include_str!("../plans/gt3-double.toml"),
    },
    Preset {
        id: "kart-club",
        name: "俱乐部卡丁车",
        toml: include_str!("../plans/kart-club.toml"),
    },
];

/// 全部内置清单的 id。
pub fn preset_ids() -> Vec<&'static str> {
    PRESETS.iter().map(|preset| preset.id).collect()
}

/// 内置清单的原始 TOML（保留注释）。导出/上传给服务端时用它，别用 `to_toml()`
/// 的规范化结果——注释和顺序是给人看的。
pub fn preset_toml(id: &str) -> Option<&'static str> {
    PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .map(|preset| preset.toml)
}

/// 按 id 加载内置清单。未知 id 的报错会列出可用项。
pub fn preset(id: &str) -> Result<WeekendPlan, WeekendError> {
    let found = PRESETS
        .iter()
        .find(|preset| preset.id == id)
        .ok_or_else(|| WeekendError::UnknownPlan {
            id: id.to_owned(),
            available: preset_ids().join(" / "),
        })?;
    WeekendPlan::from_toml(found.toml)
}
