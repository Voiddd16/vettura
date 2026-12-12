//! 设置页要用的"有什么可选"清单：赛规包与周末清单。
//!
//! 清单是磁盘事实，不依赖世界状态；设置弹窗在大厅、展厅、驾驶页都能打开，
//! 手边不一定有 `WorldBody`，不必为列两个下拉去 new 一个 `Node3D`。
//! `availability()` 会完整加载（含编译 Lua 脚本），设置页可提前标出
//! "装了但跑不了"的条目及原因。

use godot::prelude::*;

use super::world::{ruleset, weekend};

/// 赛规 / 周末清单的目录查询。无状态，每次 `new()` 都可以。
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct VetturaRaceCatalog {
    base: Base<RefCounted>,
}

#[godot_api]
impl VetturaRaceCatalog {
    /// 全部赛规 id：内置在前，自定义按名字排序。
    #[func]
    pub fn rulesets(&self) -> PackedStringArray {
        PackedStringArray::from(
            ruleset::ids()
                .iter()
                .map(|id| GString::from(id.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    /// 赛规能不能用。空字符串 = 可用；否则是**给人看的原因**（可直接显示在设置页）。
    ///
    /// 会编译脚本，所以偶尔会慢几十毫秒；只在打开设置页时调，不要每帧调。
    #[func]
    pub fn ruleset_error(&self, id: GString) -> GString {
        match ruleset::availability(&id.to_string()) {
            Ok(()) => GString::new(),
            Err(error) => GString::from(error.as_str()),
        }
    }

    /// 全部周末清单 id：内置在前，自定义按名字排序。
    #[func]
    pub fn weekends(&self) -> PackedStringArray {
        PackedStringArray::from(
            weekend::plan_ids()
                .iter()
                .map(|id| GString::from(id.as_str()))
                .collect::<Vec<_>>(),
        )
    }

    /// 清单能不能用。空字符串 = 可用。
    #[func]
    pub fn weekend_error(&self, id: GString) -> GString {
        match weekend::availability(&id.to_string()) {
            Ok(()) => GString::new(),
            Err(error) => GString::from(error.as_str()),
        }
    }
}
