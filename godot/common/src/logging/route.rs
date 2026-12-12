//! 通道路由：把 `tracing` 的 `target` 映射到有限的 5 个通道。
//!
//! 按来源切五份，让说话量差百倍的东西不共用保留策略；再加通道只会把文件
//! 碎成十几份。
//!
//! | 通道 | 谁在用 | 特点 |
//! | --- | --- | --- |
//! | `core` | 日志自身、扩展加载、`godot` 胶水 | 低频但**永不丢** |
//! | `load` | `kn5` / `acdata` / `assets` | 一次启动一批 |
//! | `race` | `world` / `physics` / `race_control` / `race_weekend` / `track` | 高频，比赛中要降噪 |
//! | `ui` | GDScript 页面、`ext/*` 的类 | 中等 |
//! | `audio` | `audio` | 只在异常时说话 |
//!
//! `target` 默认就是 `module_path!()`，所以各 crate 自动带通道标记，纯库不必
//! 依赖 `godot/common`；代价是新增 crate 时更新这张表，漏了会落 `core` 但不丢日志。
//! GDScript 不属于任何 crate，走 `vettura_gd::<channel>` 前缀（见 `emit_gd`）。

use std::fmt;

/// 日志通道。**任何 target 都恰好属于一个通道**（[`route`] 是全函数），
/// 这是「一条日志不会同时进两个文件」的依据。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    Core,
    Load,
    Race,
    Ui,
    Audio,
}

impl Channel {
    /// 全部通道，顺序即文件创建顺序（也是摘要里的展示顺序）。
    pub const ALL: [Channel; 5] = [
        Channel::Core,
        Channel::Load,
        Channel::Race,
        Channel::Ui,
        Channel::Audio,
    ];

    /// 配置与文件名里用的名字（`[channel.race]`、`vettura-race.2026-12-04.log`）。
    pub fn name(self) -> &'static str {
        match self {
            Channel::Core => "core",
            Channel::Load => "load",
            Channel::Race => "race",
            Channel::Ui => "ui",
            Channel::Audio => "audio",
        }
    }

    /// 从配置名解析；不认识返回 `None`（调用方记一条 issue，不中断解析）。
    pub fn from_name(name: &str) -> Option<Channel> {
        match name.trim().to_ascii_lowercase().as_str() {
            "core" => Some(Channel::Core),
            "load" => Some(Channel::Load),
            "race" => Some(Channel::Race),
            "ui" => Some(Channel::Ui),
            "audio" => Some(Channel::Audio),
            _ => None,
        }
    }

    /// 日志文件名前缀（appender 会在它和 `.log` 之间插日期）。
    pub fn file_prefix(self) -> &'static str {
        match self {
            Channel::Core => "vettura-core",
            Channel::Load => "vettura-load",
            Channel::Race => "vettura-race",
            Channel::Ui => "vettura-ui",
            Channel::Audio => "vettura-audio",
        }
    }
}

impl fmt::Display for Channel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// GDScript 日志的 target 前缀；`vettura_gd::race` → [`Channel::Race`]。
const GD_PREFIX: &str = "vettura_gd::";

/// 归到 `race` 的 crate（比赛中说话、量最大的一批）。
const RACE_ROOTS: &[&str] = &[
    "vettura_world",
    "vettura_physics",
    "vettura_race_control",
    "vettura_race_weekend",
    "vettura_track",
];

/// 归到 `load` 的 crate（资产解析与组装）。
const LOAD_ROOTS: &[&str] = &[
    "vettura_kn5",
    "vettura_acdata",
    "vettura_assets",
    "vettura_godot_kn5",
];

/// 把一个 target 映射到通道。
///
/// **安全默认**：认不出来的一律 `core`。这样新增 crate 忘了登记时，日志只是
/// 落进了"大杂烩"文件，而不是凭空消失——漏配可发现，丢日志不可发现。
pub fn route(target: &str) -> Channel {
    if let Some(rest) = target.strip_prefix(GD_PREFIX) {
        let name = rest.split("::").next().unwrap_or(rest);
        return Channel::from_name(name).unwrap_or(Channel::Ui);
    }
    if RACE_ROOTS.iter().any(|root| under(target, root)) {
        return Channel::Race;
    }
    if LOAD_ROOTS.iter().any(|root| under(target, root)) {
        return Channel::Load;
    }
    if under(target, "vettura_audio") {
        return Channel::Audio;
    }
    Channel::Core
}

/// `target` 是否就是 `root`，或位于 `root::` 之下。
///
/// 不能直接用 `starts_with`：`vettura_audio` 会把 `vettura_audio_extra` 也吃掉，
/// 反过来 `vettura_kn5` 会误伤 `vettura_kn5x`。
fn under(target: &str, root: &str) -> bool {
    target == root
        || target
            .strip_prefix(root)
            .is_some_and(|rest| rest.starts_with("::"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_known_crates() {
        assert_eq!(route("vettura_world"), Channel::Race);
        assert_eq!(route("vettura_world::ai"), Channel::Race);
        assert_eq!(route("vettura_physics"), Channel::Race);
        assert_eq!(route("vettura_kn5"), Channel::Load);
        assert_eq!(route("vettura_kn5::mesh"), Channel::Load);
        assert_eq!(route("vettura_assets::track"), Channel::Load);
        assert_eq!(route("vettura_audio"), Channel::Audio);
        assert_eq!(route("vettura_godot_common::logging"), Channel::Core);
    }

    #[test]
    fn gdscript_prefix_wins() {
        assert_eq!(route("vettura_gd::race"), Channel::Race);
        assert_eq!(route("vettura_gd::load"), Channel::Load);
        assert_eq!(route("vettura_gd::core"), Channel::Core);
        assert_eq!(route("vettura_gd::audio"), Channel::Audio);
        assert_eq!(route("vettura_gd::ui"), Channel::Ui);
        // 认不出来 → ui（GDScript 侧的日志基本都是页面事件）。
        assert_eq!(route("vettura_gd::nonsense"), Channel::Ui);
    }

    #[test]
    fn unknown_targets_fall_back_to_core() {
        assert_eq!(route("godot"), Channel::Core);
        assert_eq!(route("vettura_ext_sim"), Channel::Core);
        assert_eq!(route("future_crate"), Channel::Core);
        assert_eq!(route(""), Channel::Core);
    }

    /// 前缀匹配必须是 `::` 边界，不能吃掉名字相近的 crate。
    #[test]
    fn prefix_match_respects_path_boundary() {
        assert_eq!(route("vettura_kn5x"), Channel::Core);
        assert_eq!(route("vettura_audio_extra"), Channel::Core);
        assert_eq!(route("vettura_worldcup"), Channel::Core);
    }

    /// `route` 是全函数：每个通道都能从评估结果里取到，且互斥。
    #[test]
    fn every_channel_is_reachable() {
        let mut seen = std::collections::BTreeSet::new();
        for target in [
            "vettura_gd::core",
            "vettura_kn5",
            "vettura_world",
            "vettura_gd::ui",
            "vettura_audio",
        ] {
            seen.insert(route(target));
        }
        assert_eq!(seen.len(), Channel::ALL.len());
    }
}
