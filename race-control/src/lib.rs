//! 赛会规则集（`RuleSet`）：本地与服务端共用的一份「赛事法典」。
//!
//! 这个 crate 的第一阶段只做**规则集**：从 TOML 加载、校验、算摘要、按 schema 迁移。
//! 判罚状态机（`RaceControl`）随后挂在这套规则之上——所以这里刻意不含任何物理、
//! Godot、Jolt 依赖，服务端 `cargo build -p vettura-race-control` 只拉 `serde` / `toml`。
//!
//! # 三个版本号，别混
//!
//! | 名字 | 位置 | 变了意味着 |
//! | --- | --- | --- |
//! | `SCHEMA_VERSION` | 本 crate 常量 | 规则文件的**结构**变了，旧文件要靠 `migrate` 升级 |
//! | `revision` | 规则文件里 | 同一份赛规的**内容**修订（改阈值也升），摘要随之变化 |
//! | crate 版本 | `Cargo.toml` | 代码语义变化，见 `RULESET.md` 的升级手册 |
//!
//! # 摘要（digest）做什么
//!
//! [`RuleSet::digest`] 对**语义字段**做规范化 JSON 再取 FNV-1a 64，`name` 这类展示字段
//! 不参与——改个显示名不该让客户端和服务端握手失败。摘要进 [`RulesetStamp`]，
//! 未来联机时两端不一致直接拒绝开局。
//!
//! ```no_run
//! let rules = vettura_race_control::RuleSet::preset("gt3").unwrap();
//! let stamp = rules.stamp();
//! println!("{} rev{} schema{} #{:016x}", stamp.id, stamp.revision, stamp.schema, stamp.digest);
//! ```

mod control;
mod frame;
mod hash;
mod penalty;
mod ruleset;
mod script;
mod view;

pub use control::{RaceControl, SessionConfig};
pub use frame::{CarFrame, CarId, Contact, TickFrame};
pub use penalty::{ParsePenaltyError, PenaltyKind, PenaltyLedger, PenaltyStatus, PenaltyTicket};
pub use script::{INSTRUCTION_BUDGET, ScriptCtx, ScriptHost, uses_scripts};
pub use ruleset::{
    ClassificationMode, ClockRules, Condition, DetectKind, DetectRules, Effect, EventRules,
    FaultKind, FlagKind, LimitZones, OrderKind, PRESETS, PenaltyRules, PenaltyServingRules,
    PhaseKind, PitRules, Preset, ResultRules, RuleIssue, RuleSet, RulesetError, RulesetStamp,
    SCHEMA_VERSION, ScopeRules, SessionClass, SessionKind, StageRules, preset, preset_ids,
};
pub use view::{
    CarView, EventKind, PenaltyView, RaceEvent, RaceView, SessionPhase, SessionView, Standing,
};

/// 规则集文件的当前结构版本。
///
/// 升级规则（详见 `RULESET.md`）：
/// - **新增字段/小节且带默认值** → 不动 `SCHEMA_VERSION`；
/// - **改名、删字段、改语义、改单位** → `SCHEMA_VERSION + 1`，并在
///   `ruleset/migrate.rs` 里补一步 `migrate_N_to_N+1`。
pub const RULESET_SCHEMA: u32 = SCHEMA_VERSION;
