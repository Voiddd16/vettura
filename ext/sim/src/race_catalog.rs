//! 设置页要用的"有什么可选"清单：赛规包与周末清单。
//!
//! 为什么要单独开一个类，而不是让设置弹窗去问 `WorldBody`：
//!
//! - 设置弹窗在大厅、展厅、驾驶页都能打开，**手边不一定有 `WorldBody` 节点**；
//!   为了列两个下拉去 new 一个 `Node3D` 是不必要的（而且要记得 free）。
//! - 这两个清单是**磁盘上的事实**，不依赖任何世界状态——本来就不该挂在 `WorldBody` 上。
//!
//! `availability()` 会真的把包装一遍（含编译 Lua 脚本），所以设置页能把"装了但
//! 跑不了"的条目标出来并给出原因，而不是等玩家选中后才发现。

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
