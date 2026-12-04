//! 比赛周末编排：按一份清单跑完整个周末的会话序列。
//!
//! 这个 crate 只做三件事：**解析清单、推进状态、算发车格**。判罚在
//! [`vettura_race_control`] 里，两边通过同一个 [`SessionKind`] 对齐，所以
//! 「排位删圈、正赛罚时」这条规则不需要在这里重写一遍。
//!
//! # 为什么单独一个 crate
//!
//! 本机单人对战和服务端联机要跑**同一套**流程：哪一节、几名晋级、倒序发车、
//! 发车格从哪来。这些是「赛程」，不是「判罚」，也不该塞进物理层。
//!
//! ```
//! use vettura_race_weekend::{Weekend, WeekendPlan};
//!
//! let plan = WeekendPlan::from_toml(
//!     r#"
//! schema = 1
//! id = "demo"
//! revision = 1
//! ruleset = "gt3"
//!
//! [[session]]
//! id = "q"
//! kind = "qualifying"
//!
//! [[session]]
//! id = "r"
//! kind = "race"
//! laps = 10
//! "#,
//! )
//! .expect("清单合法");
//!
//! let mut weekend = Weekend::new(plan, vec![7, 3, 5]).expect("可以开工");
//! let first = weekend.begin().expect("第一节");
//! assert_eq!(first.session, "q");
//! // 第一节没有上一节，发车格退回报名顺序。
//! assert_eq!(first.grid, vec![7, 3, 5]);
//! ```
//!
//! # 三个版本号
//!
//! | 号 | 管什么 | 不匹配时 |
//! | --- | --- | --- |
//! | [`SCHEMA_VERSION`] | 清单的 TOML 结构 | 旧程序读新清单 → 拒绝 |
//! | `revision` | 清单内容（改圈数、换赛制） | 摘要变化，握手失败 |
//! | crate 版本 | API 或默认行为 | 语义变化 |
//!
//! [`WeekendPlan::digest`] 覆盖语义字段、排除展示名，算法与 `race-control`
//! 的 `RuleSet::digest` 相同（FNV-1a 64）。两个摘要一起进握手：规则一致但
//! 赛程不一致，同样不能开局。

mod format;
mod outcome;
mod plan;
mod presets;
mod runner;
mod snapshot;
mod time;
mod weekend;

pub use format::{SessionFormat, StartMode, TIME_SCALE, format_for, laps_for, min_laps};
pub use outcome::{OutcomeRow, SessionOutcome, reverse_grid};
pub use plan::{
    GridRef, GridSource, LockAt, ProcedurePlan, ReversedGrid, SCHEMA_VERSION, SegmentPlan,
    SessionPlan, SetupPlan, SetupPolicy, StartRule, WeekendError, WeekendPlan, WeekendStamp,
    WindowRule,
};
pub use presets::{PRESETS, Preset, preset, preset_ids, preset_toml};
pub use runner::{Runner, RunnerStatus};
pub use snapshot::{SessionSnapshot, SessionStatus, WeekendSnapshot};
pub use time::{MAX_UNIX, MIN_UNIX, format_rfc3339, parse_rfc3339};
pub use weekend::{Progress, SessionSetup, Weekend};
