//! 比赛周末清单：静态定义、加载、校验。
//!
//! 清单只描述「跑哪些节、每节什么赛制、发车格从哪来」，不描述判罚——
//! 判罚在 `vettura-race-control` 的赛规里，两者的版本号各管各的。
//!
//! ```toml
//! schema = 1
//! id = "f1-standard"
//! revision = 1
//! ruleset = "f1-2026"
//!
//! [[session]]
//! id = "fp1"
//! kind = "practice"
//! duration_s = 3600
//!
//! [[session]]
//! id = "race"
//! kind = "race"
//! laps = 57
//! grid = "qualifying"
//!
//! [session.start]
//! after_s = 900                     # 排位结束后至少 15 分钟
//! at = "2026-12-05T14:00:00+08:00"  # 且不早于这个时刻
//!
//! [session.window]
//! close = "2026-12-05T16:00:00+08:00"   # 到点必须结束（转播/日落）
//! ```

use std::fmt;

use serde::de::{self, Deserializer, Visitor};
use serde::ser::{SerializeStruct, Serializer};
use serde::{Deserialize, Serialize};

use vettura_race_control::SessionKind;
use vettura_race_control::preset_ids;

use crate::format::StartMode;
use crate::time::{MAX_UNIX, MIN_UNIX, format_rfc3339, parse_rfc3339};

/// 清单结构版本。加字段不升，改语义才升——规则与 `race-control` 的 `SCHEMA_VERSION` 相同。
pub const SCHEMA_VERSION: u32 = 1;

/// 一个比赛周末的流程清单。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WeekendPlan {
    pub schema: u32,
    /// 清单标识，`a-z0-9-_`，进摘要，用于双端握手。
    pub id: String,
    pub revision: u32,
    /// 展示名（不参与摘要）。
    #[serde(default)]
    pub name: String,
    /// 默认赛规 id（`RuleSet::preset` 的键）；单节可用 `ruleset` 覆盖。
    pub ruleset: String,
    #[serde(default, rename = "session")]
    pub sessions: Vec<SessionPlan>,
}

/// 周末里的一节。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionPlan {
    /// 本节标识，清单内唯一；`grid` 用它引用。
    pub id: String,
    /// 展示名；缺省由客户端按 `kind` 决定。
    #[serde(default)]
    pub name: Option<String>,
    /// 赛制（[`SessionKind`] 的 19 种之一）。
    pub kind: SessionKind,
    /// 覆盖清单默认赛规。
    #[serde(default)]
    pub ruleset: Option<String>,
    /// 圈数。比赛类用它；练习/排位用 `duration_s` 或都不写（不限）。
    #[serde(default)]
    pub laps: Option<u32>,
    /// 时长，秒。计时类用它。
    #[serde(default)]
    pub duration_s: Option<u32>,
    /// 发车格来源。默认「上一节的结果」，第一节退回报名顺序。
    #[serde(default)]
    pub grid: GridSource,
    /// 分段（Q1/Q2/Q3、H1/H2）。空 = 单段。
    #[serde(default, rename = "segment")]
    pub segments: Vec<SegmentPlan>,
    /// 是否静止发车。滚动发车不判抢跑。
    #[serde(default = "default_true")]
    pub standing_start: bool,
    /// 本节最早什么时候能开始。默认「上一节一结束就开」。
    #[serde(default, skip_serializing_if = "StartRule::is_empty")]
    pub start: StartRule,
    /// 本节必须在什么窗口里跑完。默认「想跑多久跑多久」。
    #[serde(default, skip_serializing_if = "WindowRule::is_empty")]
    pub window: WindowRule,
    /// 起步程序：编队圈、静止/动态发车、灯光延迟。
    #[serde(default, skip_serializing_if = "ProcedurePlan::is_empty")]
    pub procedure: ProcedurePlan,
    /// 车况策略：调校从哪来、何时锁定。
    #[serde(default, skip_serializing_if = "SetupPlan::is_empty")]
    pub setup: SetupPlan,
}

/// 起步程序：编队圈数与起步方式。
///
/// `formation_laps` 与 `start_mode` 是正交的——F1 是「编队圈 1 + 静止发车」，
/// 卡丁车是「编队圈 0 + 动态发车」。缺省时由 `format.rs` 按赛制取默认值。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProcedurePlan {
    /// 编队圈数。`Some(0)` = 明确不跑；`None` = 用赛制默认。
    #[serde(default)]
    pub formation_laps: Option<u32>,
    /// 起步方式。`None` = 用赛制默认。
    #[serde(default)]
    pub start_mode: Option<StartMode>,
    /// 绿灯前的灯光延迟，秒。0 = 用默认（3 秒）。
    #[serde(default)]
    pub lights_delay_s: u32,
    /// `pit_lane` 起步时逐车放出的间隔，秒。0 = 用默认（2 秒）。
    #[serde(default)]
    pub release_gap_s: u32,
}

impl ProcedurePlan {
    pub fn is_empty(&self) -> bool {
        self.formation_laps.is_none()
            && self.start_mode.is_none()
            && self.lights_delay_s == 0
            && self.release_gap_s == 0
    }
}

/// 围场策略：本节调校从哪来、什么时候锁定。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SetupPlan {
    /// `free` 随便改 / `inherit` 从指定节继承 / `locked` 继承且锁定。
    #[serde(default)]
    pub policy: SetupPolicy,
    /// 继承来源节的 id；`policy != free` 时必填。
    #[serde(default)]
    pub inherit_from: Option<String>,
    /// 何时锁定调校。
    #[serde(default)]
    pub lock_at: LockAt,
    /// 锁定期间仍可改的模组 key 白名单。
    #[serde(default)]
    pub allow_edit: Vec<String>,
}

impl SetupPlan {
    pub fn is_empty(&self) -> bool {
        self.policy == SetupPolicy::Free
            && self.inherit_from.is_none()
            && self.lock_at == LockAt::default()
            && self.allow_edit.is_empty()
    }
}

/// 调校来源策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupPolicy {
    #[default]
    Free,
    Inherit,
    Locked,
}

impl SetupPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Inherit => "inherit",
            Self::Locked => "locked",
        }
    }
}

/// 锁定时机。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockAt {
    /// 车首次驶出车库、驶上赛道（排位赛默认）。
    #[default]
    GarageExit,
    /// 本节结算时。
    SessionEnd,
    /// 绿旗亮起时。
    Green,
    /// 不锁。
    Never,
}

impl LockAt {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::GarageExit => "garage_exit",
            Self::SessionEnd => "session_end",
            Self::Green => "green",
            Self::Never => "never",
        }
    }
}

/// 一段（一节里的一个子环节）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SegmentPlan {
    pub laps: Option<u32>,
    pub duration_s: Option<u32>,
    /// 前 N 名晋级下一段。最后一段必须不写。
    pub advance: Option<u32>,
}

/// 一节最早什么时候能开始。
///
/// 两个字段都是**下界**，同时写就是「两个都满足」：
///
/// | 写法 | 含义 |
/// | --- | --- |
/// | 都不写 | 上一节一结算就开始 |
/// | `after_s = 600` | 上一节结束后至少 600 秒 |
/// | `at = "..."` | 不早于某个绝对时刻（预约开赛） |
/// | 两个都写 | 取**较晚**的那个 |
///
/// 「较晚的那个」是有意的：真实赛程里正赛预约 14:00，前面排位拖了 10 分钟，
/// 正赛跟着顺延到 14:10；反过来排位提前结束，也不会在 14:00 之前开赛。
///
/// ```toml
/// [session.start]
/// after_s = 900                     # 排位结束后歇 15 分钟
/// at = "2026-12-05T14:00:00+08:00"  # 但也不早于 14:00
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StartRule {
    /// 距上一个时间基准至少多少秒。
    ///
    /// 基准是**上一节结算的时刻**；第一节没有上一节，基准是周末开始的时刻。
    pub after_s: u32,
    /// 不早于这个绝对时刻，Unix 秒（UTC）。
    ///
    /// 清单里写成 RFC3339 字符串（**必须带时区**）；也接受整数，方便程序生成清单。
    pub at: Option<i64>,
}

impl StartRule {
    /// 没有任何时间约束：上一节结算完就能开。
    pub fn immediate() -> Self {
        Self::default()
    }

    /// 只约束间隔。
    pub fn after(seconds: u32) -> Self {
        Self {
            after_s: seconds,
            at: None,
        }
    }

    /// 只约束绝对时刻（预约开赛）。
    pub fn on(unix: i64) -> Self {
        Self {
            after_s: 0,
            at: Some(unix),
        }
    }

    /// 两个字段都没写。
    pub fn is_empty(&self) -> bool {
        self.after_s == 0 && self.at.is_none()
    }

    /// 结合「上一个时间基准」算最早开始时刻。
    ///
    /// `anchor` 是上一节结算的时刻（第一节是周末开始的时刻）；`None` 表示调用方
    /// 没给时间——此时只有 `at` 还能生效，`after_s` 无从算起。
    pub fn opens_at(&self, anchor: Option<i64>) -> Option<i64> {
        let delayed = match (self.after_s, anchor) {
            (0, _) | (_, None) => None,
            (after, Some(anchor)) => Some(anchor + i64::from(after)),
        };
        match (self.at, delayed) {
            (Some(at), Some(delayed)) => Some(at.max(delayed)),
            (Some(at), None) => Some(at),
            (None, delayed) => delayed,
        }
    }
}

/// 一节的运行窗口（**上界**）。
///
/// [`StartRule`] 说的是「最早什么时候能开」，这里说「最晚什么时候必须结束」。
/// 两个合起来才是完整的时刻表：
///
/// ```toml
/// [session.start]
/// at = "2026-12-05T14:00:00+08:00"      # 14:00 开赛
///
/// [session.window]
/// close = "2026-12-05T16:00:00+08:00"   # 16:00 前必须结束
/// ```
///
/// 到点由赛会挥格旗，按**当时**的名次结算——这也是真实赛事的做法（转播窗口
/// 到了、天要黑了、赛道要关闭，比赛就提前结束）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WindowRule {
    /// 必须在这个时刻之前结束，Unix 秒（UTC）。
    ///
    /// 写法同 [`StartRule::at`]：RFC3339 字符串（必须带时区）或整数。
    pub close: Option<i64>,
}

impl WindowRule {
    /// 没有上界。
    pub fn open() -> Self {
        Self::default()
    }

    /// 到这个时刻必须结束。
    pub fn close_at(unix: i64) -> Self {
        Self { close: Some(unix) }
    }

    pub fn is_empty(&self) -> bool {
        self.close.is_none()
    }

    /// 窗口还剩多少秒（负数 = 已经过了）。
    pub fn remaining(&self, now_unix: i64) -> Option<i64> {
        self.close.map(|close| close - now_unix)
    }
}

/// 序列化成 `{ close }`，`close` 写成 RFC3339。
impl Serialize for WindowRule {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("WindowRule", 1)?;
        if let Some(close) = self.close {
            out.serialize_field("close", &format_rfc3339(close))?;
        }
        out.end()
    }
}

impl<'de> Deserialize<'de> for WindowRule {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            close: Option<AtTime>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Self {
            close: raw.close.map(|time| time.0),
        })
    }
}

/// 序列化成 `{ after_s, at }`，`at` 写成 RFC3339，跟手写清单一个样子。
impl Serialize for StartRule {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut out = serializer.serialize_struct("StartRule", 2)?;
        if self.after_s > 0 {
            out.serialize_field("after_s", &self.after_s)?;
        }
        if let Some(at) = self.at {
            out.serialize_field("at", &format_rfc3339(at))?;
        }
        out.end()
    }
}

impl<'de> Deserialize<'de> for StartRule {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Raw {
            #[serde(default)]
            after_s: u32,
            #[serde(default)]
            at: Option<AtTime>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Self {
            after_s: raw.after_s,
            at: raw.at.map(|time| time.0),
        })
    }
}

/// 清单里的 `at`：RFC3339 字符串或 Unix 秒，统一收成 i64。
struct AtTime(i64);

impl<'de> Deserialize<'de> for AtTime {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct AtVisitor;

        impl Visitor<'_> for AtVisitor {
            type Value = AtTime;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str(
                    "带时区的 RFC3339 时间（如 \"2026-12-05T14:00:00+08:00\"）或 Unix 秒",
                )
            }

            fn visit_str<E: de::Error>(self, value: &str) -> Result<AtTime, E> {
                parse_rfc3339(value).map(AtTime).map_err(de::Error::custom)
            }

            fn visit_i64<E: de::Error>(self, value: i64) -> Result<AtTime, E> {
                Ok(AtTime(value))
            }

            fn visit_u64<E: de::Error>(self, value: u64) -> Result<AtTime, E> {
                i64::try_from(value)
                    .map(AtTime)
                    .map_err(|_| E::custom("时间戳超出 i64 范围"))
            }
        }

        deserializer.deserialize_any(AtVisitor)
    }
}

/// 发车格的来源。
///
/// 两种写法：字符串（`"previous"` / `"entry"` / 某一节的 id），
/// 或表（`{ from = "race-1", reverse = 10 }`）表示倒序。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GridSource {
    /// 字符串形式。
    Named(String),
    /// 倒序形式：取 `from` 结果的前 `reverse` 名倒过来排。
    Reversed(ReversedGrid),
}

/// 倒序发车的参数。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReversedGrid {
    pub from: String,
    /// 倒序的车数。F2 是 10，BTCC 是 6-12（按赛事）。
    pub reverse: u32,
}

impl Default for GridSource {
    fn default() -> Self {
        Self::Named("previous".to_owned())
    }
}

/// 解析后的发车格来源，校验期就确定，运行期不再猜字符串。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GridRef {
    /// 按报名顺序（第一节的默认）。
    Entry,
    /// 上一节的结果。
    Previous,
    /// 指定某一节的结果，正序。
    Session(String),
}

impl GridSource {
    /// 把配置里的写法解析成确定引用。
    ///
    /// `index` 是本节在清单里的下标：`"previous"` 指向 `index - 1`，
    /// 第一节没有上一节，退回 [`GridRef::Entry`]。
    pub fn resolve(&self, sessions: &[SessionPlan], index: usize) -> Result<GridRef, String> {
        match self {
            Self::Named(name) if name == "entry" => Ok(GridRef::Entry),
            Self::Named(name) if name == "previous" => {
                if index == 0 {
                    Ok(GridRef::Entry)
                } else {
                    Ok(GridRef::Previous)
                }
            }
            Self::Named(name) => {
                let position = sessions
                    .iter()
                    .position(|session| &session.id == name)
                    .ok_or_else(|| format!("grid 引用了不存在的节 `{name}`"))?;
                if position >= index {
                    return Err(format!(
                        "grid 只能引用**已经跑完**的节，`{name}` 排在当前节之后"
                    ));
                }
                Ok(GridRef::Session(name.clone()))
            }
            Self::Reversed(grid) => {
                let position = sessions
                    .iter()
                    .position(|session| session.id == grid.from)
                    .ok_or_else(|| format!("grid 引用了不存在的节 `{}`", grid.from))?;
                if position >= index {
                    return Err(format!(
                        "倒序发车只能引用已经跑完的节，`{}` 排在当前节之后",
                        grid.from
                    ));
                }
                if grid.reverse == 0 {
                    return Err("倒序车数必须大于 0".to_owned());
                }
                Ok(GridRef::Session(grid.from.clone()))
            }
        }
    }

    /// 倒序车数；正序为 `None`。
    pub fn reverse_count(&self) -> Option<u32> {
        match self {
            Self::Reversed(grid) => Some(grid.reverse),
            Self::Named(_) => None,
        }
    }
}

fn default_true() -> bool {
    true
}

impl WeekendPlan {
    /// 从 TOML 文本加载：先看 `schema`，再反序列化，最后做语义校验。
    pub fn from_toml(text: &str) -> Result<Self, WeekendError> {
        let raw: toml::Value = toml::from_str(text).map_err(|error| WeekendError::Syntax {
            message: error.to_string(),
        })?;
        let schema = match raw.get("schema") {
            None => 0,
            Some(value) => value
                .as_integer()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| WeekendError::Syntax {
                    message: "`schema` 必须是非负整数".to_owned(),
                })?,
        };
        if schema > SCHEMA_VERSION {
            return Err(WeekendError::TooNew {
                found: schema,
                supported: SCHEMA_VERSION,
            });
        }
        let plan: Self = toml::from_str(text).map_err(|error| WeekendError::Syntax {
            message: error.to_string(),
        })?;
        plan.validate()?;
        Ok(plan)
    }

    /// 语义校验：一次报**全部**问题，不是遇到第一条就返回。
    pub fn validate(&self) -> Result<(), WeekendError> {
        let mut issues = Vec::new();

        if self.id.trim().is_empty() {
            issues.push("id: 不能为空".to_owned());
        } else if !self
            .id
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
        {
            issues.push("id: 只允许小写字母、数字、`-`、`_`".to_owned());
        }
        if !preset_ids().contains(&self.ruleset.as_str()) {
            issues.push(format!(
                "ruleset: 未知赛规 `{}`；可用：{}",
                self.ruleset,
                preset_ids().join(" / ")
            ));
        }
        if self.sessions.is_empty() {
            issues.push("session: 至少要有一节".to_owned());
        }

        let mut seen = std::collections::BTreeSet::new();
        for (index, session) in self.sessions.iter().enumerate() {
            let at = format!("session[{}]", session.id);
            if session.id.trim().is_empty() {
                issues.push(format!("session[{index}].id: 不能为空"));
            } else if !seen.insert(session.id.clone()) {
                issues.push(format!("{at}.id: 重复了"));
            }
            if let Some(ruleset) = &session.ruleset
                && !preset_ids().contains(&ruleset.as_str())
            {
                issues.push(format!("{at}.ruleset: 未知赛规 `{ruleset}`"));
            }
            if session.laps.is_none() && session.duration_s.is_none() && session.segments.is_empty()
            {
                // 不是错：练习赛可以「不限时」。但要提醒一句，多半是漏写。
                // 这里不进 issues——只在文档里说明。
            }
            if let Err(message) = session.grid.resolve(&self.sessions, index) {
                issues.push(format!("{at}.grid: {message}"));
            }
            // 调校来源与 grid 同理：只能引用已经跑完的节。
            if let Some(from) = &session.setup.inherit_from
                && session.setup.policy != SetupPolicy::Free
            {
                match self.sessions.iter().position(|s| &s.id == from) {
                    None => issues.push(format!(
                        "{at}.setup.inherit_from: 引用了不存在的节 `{from}`"
                    )),
                    Some(position) if position >= index => issues.push(format!(
                        "{at}.setup.inherit_from: 只能引用已经跑完的节，`{from}` 排在当前节之后"
                    )),
                    Some(_) => {}
                }
            }
            issues.extend(check_start(&at, session));
            issues.extend(check_segments(&at, session));
            issues.extend(check_procedure(&at, session));
            issues.extend(check_setup(&at, session));
        }

        if issues.is_empty() {
            Ok(())
        } else {
            Err(WeekendError::Invalid { issues })
        }
    }

    /// 全部节的 id。
    pub fn session_ids(&self) -> Vec<&str> {
        self.sessions.iter().map(|s| s.id.as_str()).collect()
    }

    /// 找一节。
    pub fn session(&self, id: &str) -> Option<&SessionPlan> {
        self.sessions.iter().find(|session| session.id == id)
    }

    /// 语义摘要：改一个圈数、换一个赛制、改发车格来源都会变；改 `name` 不会。
    ///
    /// 算法与 `race-control` 的 `RuleSet::digest` 相同（FNV-1a 64），
    /// 但两个 crate 各自实现——共享 10 行哈希不值得扩大公开 API。
    pub fn digest(&self) -> u64 {
        let mut hash = Fnv1a::new();
        hash.write(self.id.as_bytes());
        hash.write(&self.revision.to_le_bytes());
        hash.write(self.ruleset.as_bytes());
        for session in &self.sessions {
            hash.write(session.id.as_bytes());
            hash.write(session.kind.as_str().as_bytes());
            hash.write(session.ruleset.as_deref().unwrap_or("").as_bytes());
            hash.write(&session.laps.unwrap_or(u32::MAX).to_le_bytes());
            hash.write(&session.duration_s.unwrap_or(u32::MAX).to_le_bytes());
            hash.write(&[u8::from(session.standing_start)]);
            // 开赛时机是语义字段：改开赛时间就是改赛程，双端必须一起变。
            hash.write(&session.start.after_s.to_le_bytes());
            hash.write(&session.start.at.unwrap_or(i64::MIN).to_le_bytes());
            hash.write(&session.window.close.unwrap_or(i64::MIN).to_le_bytes());
            // 起步程序与围场策略是语义字段：改编队圈/起步方式/锁定策略都会变摘要。
            hash.write(
                &session
                    .procedure
                    .formation_laps
                    .unwrap_or(u32::MAX)
                    .to_le_bytes(),
            );
            hash.write(
                session
                    .procedure
                    .start_mode
                    .unwrap_or_default()
                    .as_str()
                    .as_bytes(),
            );
            hash.write(&session.procedure.lights_delay_s.to_le_bytes());
            hash.write(&session.procedure.release_gap_s.to_le_bytes());
            hash.write(session.setup.policy.as_str().as_bytes());
            hash.write(session.setup.lock_at.as_str().as_bytes());
            hash.write(
                session
                    .setup
                    .inherit_from
                    .as_deref()
                    .unwrap_or("")
                    .as_bytes(),
            );
            for key in &session.setup.allow_edit {
                hash.write(key.as_bytes());
            }
            match &session.grid {
                GridSource::Named(name) => {
                    hash.write(b"named");
                    hash.write(name.as_bytes());
                }
                GridSource::Reversed(grid) => {
                    hash.write(b"reverse");
                    hash.write(grid.from.as_bytes());
                    hash.write(&grid.reverse.to_le_bytes());
                }
            }
            for segment in &session.segments {
                hash.write(&segment.laps.unwrap_or(u32::MAX).to_le_bytes());
                hash.write(&segment.duration_s.unwrap_or(u32::MAX).to_le_bytes());
                hash.write(&segment.advance.unwrap_or(u32::MAX).to_le_bytes());
            }
        }
        hash.finish()
    }

    /// 摘要的十六进制形式（16 位小写）。
    ///
    /// 跨进程/跨语言传摘要用这个：GDScript 的 `int` 是有符号 64 位，放不下 u64。
    pub fn digest_hex(&self) -> String {
        format!("{:016x}", self.digest())
    }

    /// 校验一份**外来**清单（导入、服务端下发）。
    ///
    /// `expected_digest` 是服务端给的摘要：`None` = 不比对（本地导入），
    /// `Some` = 必须完全一致。不一致意味着两边内容不同（改过圈数、版本不同），
    /// 直接拒绝比开局后判罚对不上要好查。
    pub fn from_shared(text: &str, expected_digest: Option<u64>) -> Result<Self, WeekendError> {
        let plan = Self::from_toml(text)?;
        if let Some(expected) = expected_digest {
            let actual = plan.digest();
            if actual != expected {
                return Err(WeekendError::DigestMismatch { expected, actual });
            }
        }
        Ok(plan)
    }

    /// 从文件加载（导入用）。错误里带路径，方便告诉玩家哪个文件坏了。
    pub fn load(path: impl AsRef<std::path::Path>) -> Result<Self, WeekendError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|error| WeekendError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })?;
        Self::from_toml(&text)
    }

    /// 落盘。先校验再写，避免把坏清单存进 `user://`；父目录不存在会自动建。
    pub fn save(&self, path: impl AsRef<std::path::Path>) -> Result<(), WeekendError> {
        self.validate()?;
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| WeekendError::Io {
                path: parent.display().to_string(),
                message: error.to_string(),
            })?;
        }
        let mut text = self.to_toml()?;
        if !text.ends_with('\n') {
            text.push('\n');
        }
        std::fs::write(path, text).map_err(|error| WeekendError::Io {
            path: path.display().to_string(),
            message: error.to_string(),
        })
    }

    /// 写回 TOML（给「打印生效值」和测试用）。
    pub fn to_toml(&self) -> Result<String, WeekendError> {
        toml::to_string(self).map_err(|error| WeekendError::Syntax {
            message: error.to_string(),
        })
    }

    pub fn stamp(&self) -> WeekendStamp {
        WeekendStamp {
            schema: self.schema,
            id: self.id.clone(),
            revision: self.revision,
            digest: self.digest(),
        }
    }
}

/// 开赛时机：`at` 必须在合理范围内，分段会话不能只在第一段设时间。
///
/// 第一节写 `after_s` 是合法的——基准是「周末开始」，用来表达「整点开工、留
/// 十分钟热身」。所以这里不报错，只在 `WEEKEND.md` 里说清基准是什么。
fn check_start(at: &str, session: &SessionPlan) -> Vec<String> {
    let mut issues = Vec::new();
    let rule = session.start;
    if let Some(unix) = rule.at {
        if unix < MIN_UNIX {
            issues.push(format!(
                "{at}.start.at: `{}` 早于 2000 年，像是把毫秒当成了秒",
                format_rfc3339(unix)
            ));
        } else if unix > MAX_UNIX {
            issues.push(format!(
                "{at}.start.at: `{}` 晚于 2100 年，确信不是单位写错了？",
                format_rfc3339(unix)
            ));
        }
    }
    if session.segments.len() > 1 && !rule.is_empty() {
        issues.push(format!(
            "{at}.start: 分段会话的段是连着的，时间约束只能写在节上，不能卡在段之间"
        ));
    }
    issues.extend(check_window(at, session));
    issues
}

/// 窗口上界：范围合理、不能比开赛还早、分段会话不能写。
fn check_window(at: &str, session: &SessionPlan) -> Vec<String> {
    let mut issues = Vec::new();
    let close = session.window.close;
    if let Some(close) = close {
        if close < MIN_UNIX {
            issues.push(format!(
                "{at}.window.close: `{}` 早于 2000 年，像是把毫秒当成了秒",
                format_rfc3339(close)
            ));
        } else if close > MAX_UNIX {
            issues.push(format!(
                "{at}.window.close: `{}` 晚于 2100 年，确信不是单位写错了？",
                format_rfc3339(close)
            ));
        }
        if let Some(open) = session.start.at
            && open >= close
        {
            issues.push(format!(
                "{at}.window: 窗口为空——开赛时刻 {} 不早于结束时刻 {}",
                format_rfc3339(open),
                format_rfc3339(close)
            ));
        }
        if session.segments.len() > 1 {
            issues.push(format!(
                "{at}.window: 窗口是整节的，分段会话请写在节的上界上（段之间不重新计时）"
            ));
        }
    }
    issues
}

/// 起步程序：编队圈数合理、灯光/放出间隔在范围内。
fn check_procedure(at: &str, session: &SessionPlan) -> Vec<String> {
    let mut issues = Vec::new();
    let procedure = session.procedure;
    if let Some(laps) = procedure.formation_laps
        && laps > 10
    {
        issues.push(format!(
            "{at}.procedure.formation_laps: {laps} 太多，编队圈最多 10 圈"
        ));
    }
    if procedure.lights_delay_s > 60 {
        issues.push(format!("{at}.procedure.lights_delay_s: 不能超过 60 秒"));
    }
    if procedure.release_gap_s > 30 {
        issues.push(format!("{at}.procedure.release_gap_s: 不能超过 30 秒"));
    }
    if session.kind.class().can_serve_penalty()
        && session.procedure.start_mode == Some(StartMode::PitLane)
        && procedure.formation_laps == Some(0)
    {
        // 这是合法组合（安全车后 pit-lane 起步），不报错，仅文档说明。
    }
    issues
}

/// 围场策略：来源节的格式与策略自洽。引用的存在性在 `validate` 里全局检查。
fn check_setup(at: &str, session: &SessionPlan) -> Vec<String> {
    let mut issues = Vec::new();
    let setup = &session.setup;
    if setup.policy != SetupPolicy::Free && setup.inherit_from.is_none() {
        issues.push(format!(
            "{at}.setup.inherit_from: `{}` 策略必须指定来源节",
            setup.policy.as_str()
        ));
    }
    if setup.policy == SetupPolicy::Free && setup.inherit_from.is_some() {
        issues.push(format!(
            "{at}.setup.inherit_from: free 策略不需要来源节（写了会被忽略）"
        ));
    }
    if let Some(from) = &setup.inherit_from
        && from.trim().is_empty()
    {
        issues.push(format!("{at}.setup.inherit_from: 不能为空"));
    }
    issues
}

/// 分段规则：`advance` 必须逐段递减，最后一段不能有。
fn check_segments(at: &str, session: &SessionPlan) -> Vec<String> {
    let mut issues = Vec::new();
    if session.segments.is_empty() {
        return issues;
    }
    if session.segments.len() > 5 {
        issues.push(format!("{at}.segment: 最多 5 段，再多就该拆成多节了"));
    }
    let last = session.segments.len() - 1;
    for (index, segment) in session.segments.iter().enumerate() {
        let seg_at = format!("{at}.segment[{index}]");
        if index < last && segment.advance.is_none() {
            issues.push(format!(
                "{seg_at}.advance: 中间段必须写晋级人数，否则下一段没法确定谁能跑"
            ));
        }
        if index == last && segment.advance.is_some() {
            issues.push(format!("{seg_at}.advance: 最后一段不该有晋级"));
        }
        if let Some(advance) = segment.advance {
            if advance == 0 {
                issues.push(format!("{seg_at}.advance: 不能为 0"));
            }
            if let Some(previous) = index
                .checked_sub(1)
                .and_then(|i| session.segments[i].advance)
                && advance >= previous
            {
                issues.push(format!(
                    "{seg_at}.advance: 必须比上一段少（{advance} >= {previous}），否则淘汰没有发生"
                ));
            }
        }
    }
    issues
}

/// 清单的版本指纹，联机握手用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeekendStamp {
    pub schema: u32,
    pub id: String,
    pub revision: u32,
    /// [`WeekendPlan::digest`]。
    pub digest: u64,
}

/// FNV-1a 64。行为永不改变——摘要一变，所有握手都失效。
struct Fnv1a(u64);

impl Fnv1a {
    const OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME: u64 = 0x0000_0100_0000_01b3;

    fn new() -> Self {
        Self(Self::OFFSET)
    }

    fn write(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 ^= u64::from(*byte);
            self.0 = self.0.wrapping_mul(Self::PRIME);
        }
    }

    fn finish(self) -> u64 {
        self.0
    }
}

/// 清单加载/校验失败。
#[derive(Debug, thiserror::Error)]
pub enum WeekendError {
    #[error("清单解析失败：{message}")]
    Syntax { message: String },
    #[error("清单 schema = {found}，本程序只支持到 {supported}；请升级程序")]
    TooNew { found: u32, supported: u32 },
    #[error("清单校验未通过：\n  {}", issues.join("\n  "))]
    Invalid { issues: Vec<String> },
    #[error("未知周末清单 `{id}`；可用：{available}")]
    UnknownPlan { id: String, available: String },
    #[error("周末已经跑完了，没有下一节")]
    AlreadyComplete,
    #[error("快照与清单不匹配：{message}")]
    SnapshotMismatch { message: String },
    #[error("清单摘要不匹配：期望 #{expected:016x}，实际 #{actual:016x}（内容被改过或版本不一致）")]
    DigestMismatch { expected: u64, actual: u64 },
    #[error("清单文件读写失败：{path}：{message}")]
    Io { path: String, message: String },
    #[error("当前不是「{expected}」，实际是「{actual}」")]
    OutOfOrder { expected: String, actual: String },
}
