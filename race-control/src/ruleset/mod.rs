//! `RuleSet` 的定义、加载、摘要与内置预设。
//!
//! 结构体字段就是规则文件的 schema（`RULESET.md` 是给人看的参考手册）。
//!
//! # 组织方式：一个事件一块，块名就是事件 id
//!
//! ```toml
//! [event.blue_flag]     # ← 事件名即键
//! name = "被套圈"
//!
//! [event.blue_flag.detect]      # 判定子节 1：事件怎么被检出（阈值只写一次）
//! kind = "car_behind_within"
//! gap_m = 90.0
//! laps_ahead = 1
//!
//! [[event.blue_flag.stage]]     # 阶段 1：检出即执行
//! [event.blue_flag.stage.then]
//! flag = "blue"
//! order = "give_way"
//!
//! [[event.blue_flag.stage]]     # 阶段 2：满足额外判定才升级
//! [event.blue_flag.stage.when]
//! all = ["blocking_long"]
//! [event.blue_flag.stage.then]
//! ladder = ["warning", "time:5"]
//! ```
//!
//! 为什么用表键而不是 `[[event]]` + `id`：键名就是 id，少一个字段、不可能对不上；
//! 同名事件也不可能写两遍（TOML 重复键直接报错）。代价是**顺序由键名决定**
//! （`BTreeMap` 按字典序），所以事件规则必须彼此独立——这本来就是我们对规则的要求，
//! 顺带让「在文件里挪一段」不再改变摘要。
//!
//! 约定：
//!
//! - 每个结构体都 `deny_unknown_fields`——拼错字段名必须当场报错；
//! - 触发阈值全部带单位后缀（`_s` / `_m` / `_mps` / `_kmh`）；
//! - 判定名（`all` / `any` / `not` 里的字符串）来自固定词表，加载期校验；
//! - 判定组合只支持 `all` / `any` / `not` 的平铺列表，不嵌套、不写表达式。

mod presets;
mod validate;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::hash::fnv1a64;
use crate::penalty::PenaltyKind;

pub use presets::{PRESETS, Preset, preset, preset_ids};
pub use validate::RuleIssue;

/// 规则文件的结构版本。
pub const SCHEMA_VERSION: u32 = 1;

/// 一条完整的赛事赛规。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuleSet {
    /// 结构版本。必填，缺失会被当作 v0 旧格式尝试迁移。
    pub schema: u32,
    /// 赛规标识，`a-z0-9-_`，长度 1..=32。摘要的一部分。
    pub id: String,
    /// 内容修订号，从 1 开始。改任何阈值都该 +1。
    pub revision: u32,
    /// 展示名（不参与摘要、不参与判定）。
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub clock: ClockRules,
    /// 维修区物理参数（限速、服务用时、车位区间），被维修区相关事件共用。
    #[serde(default)]
    pub pit: PitRules,
    #[serde(default)]
    pub penalty: PenaltyRules,
    #[serde(default)]
    pub result: ResultRules,
    /// 全部事件规则。**块名即事件 id**，按字典序存放，因此与文件里的书写顺序无关。
    #[serde(default, rename = "event")]
    pub events: BTreeMap<String, EventRules>,
    /// Lua 脚本源码：脚本名 → 文本。
    ///
    /// **不来自 TOML**（TOML 里只有 `detect.script` 的引用），由加载方从赛规包目录
    /// 读出来挂上。`#[serde(skip)]` 保证解析/序列化不受影响；但**摘要必须看到它**，
    /// 否则改了脚本摘要不变，联机握手会放过两份不同的规则（见 [`RuleSet::digest`]）。
    #[serde(skip)]
    pub scripts: BTreeMap<String, String>,
}

/// 会话级时钟。圈数、赛道、参赛车属于 `SessionConfig`，不在赛规里。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ClockRules {
    /// 固定步进频率，双端必须一致（本地由 `update(dt)` 折算，服务端逐 tick）。
    pub tick_hz: u32,
}

impl Default for ClockRules {
    fn default() -> Self {
        Self { tick_hz: 120 }
    }
}

/// 维修区物理参数。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PitRules {
    pub limit_kmh: f64,
    /// 停稳多久完成换胎/加油，秒。
    pub service_s: f64,
    /// 车位在进站线长度的区间，`0..=1`，起点必须小于终点。
    pub box_window: [f64; 2],
}

impl Default for PitRules {
    fn default() -> Self {
        Self {
            limit_kmh: 80.0,
            service_s: 3.0,
            box_window: [0.40, 0.75],
        }
    }
}

/// 罚单生命周期（全局机制，不属于任何单个事件）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PenaltyRules {
    pub serving: PenaltyServingRules,
}

/// 罚单怎么服、服不完怎么办。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PenaltyServingRules {
    /// 必须在多少圈内服完，圈；`0` = 不限期。
    pub window_laps: u32,
    /// 超期未服时额外加的秒数。
    pub unserved_extra_s: f64,
    /// 结算时把未服的加时计入完赛时间。
    pub apply_at_finish: bool,
    /// 没有服刑环节的会话（排位/练习）里，一次通过维修区折算成多少秒罚时。
    ///
    /// 排位赛没有维修区服刑这件事，所以开了 `drive_through` 也必须当场折算，
    /// 否则那张单永远是 pending。真实赛事里 DT 大约值 10-15 秒（含进出站损失）。
    pub drive_through_as_time_s: f64,
}

impl Default for PenaltyServingRules {
    fn default() -> Self {
        Self {
            window_laps: 3,
            unserved_extra_s: 5.0,
            apply_at_finish: true,
            drive_through_as_time_s: 10.0,
        }
    }
}

/// 判罚口径：会话的**唯一硬行为分界**。
///
/// 赛制名字有近二十种，能落到判罚上的只有这四组。同一组里的赛制共用一套后果
/// ——名次依据、出界怎么判、有没有服刑——差别只在时长、圈数和编排。
///
/// 之所以把「口径」和「赛制名」分成两层：配置里写 `scope.session = ["qualifying"]`
/// 时，想表达的是「所有排位性质的环节」，而不是逐个穷举 SQ1/SQ2/Hyperpole。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionClass {
    /// 练习：只有圈速，判罚最松。
    Practice,
    /// 排位：名次就是圈速榜，出界只删圈时。
    Qualifying,
    /// 比赛：完整判罚，有服刑。
    #[default]
    Race,
    /// 冲刺赛：判罚同比赛，但没有强制进站。
    Sprint,
}

impl SessionClass {
    pub const ALL: &'static [Self] = &[Self::Practice, Self::Qualifying, Self::Race, Self::Sprint];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Practice => "practice",
            Self::Qualifying => "qualifying",
            Self::Race => "race",
            Self::Sprint => "sprint",
        }
    }

    /// 这类会话有没有「进站服刑」这件事。
    ///
    /// 排位赛没有维修区服刑环节，`drive_through` / `stop_go` 开出来也没人执行，
    /// 所以开单时就要折算成罚时，而不是留一张永远 pending 的单。
    pub fn can_serve_penalty(self) -> bool {
        matches!(self, Self::Race | Self::Sprint)
    }
}

impl std::str::FromStr for SessionClass {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let normalized = text.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .iter()
            .copied()
            .find(|class| class.as_str() == normalized)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|class| class.as_str()).collect();
                format!(
                    "未知判罚口径 `{text}`；可用：{}。\
                     要限定到某个具体赛制（比如只对 Hyperpole 生效）请写 scope.kind",
                    names.join(" / ")
                )
            })
    }
}

impl<'de> Deserialize<'de> for SessionClass {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// 赛制：一场比赛周末里具体的一节。
///
/// 这是**完整清单**，覆盖场地赛（多车同场、按圈或按时间跑）里真实存在的会话。
/// 边界很明确：拉力赛段、直线竞速、漂移、绕桩不进这张表——它们的「违规」和
/// 赛道边界、蓝旗、维修区根本不是一回事，塞进来会污染整个模型。
///
/// 每个变体只决定「判罚口径」（[`SessionClass`]），时长、圈数、淘汰方式这些
/// 是 [`SessionConfig`](crate::SessionConfig) 的事，不进枚举。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    // ---------------------------------------------------------------- 练习
    /// 自由练习（FP1 / FP2 / FP3 通用）。
    Practice,
    /// 热身（WEC 赛前 warm-up、旧版 F1 的 Sunday warm-up）。
    WarmUp,
    /// 试车（WRC 的 shakedown、新车出厂测试）。
    Shakedown,
    /// 预排位（GTWC Europe 等，排在正式排位之前的一节）。
    PreQualifying,

    // ---------------------------------------------------------------- 排位
    /// 常规排位，含 Q1/Q2/Q3 分段淘汰。
    Qualifying,
    /// 冲刺排位（F1 Sprint Qualifying，SQ1/SQ2/SQ3）。
    SprintQualifying,
    /// 超级杆位（WEC / 勒芒，H1→H2 两段）。
    Hyperpole,
    /// 单节杆位（WSBK Superpole 这类限时一节）。
    Superpole,
    /// 单圈淘汰制（Supercars Top Ten Shootout、IndyCar Fast Six）。
    Shootout,
    /// 一对一淘汰（Formula E 排位的 duels）。
    Duel,

    // ---------------------------------------------------------------- 比赛
    /// 正赛。
    #[default]
    Race,
    /// 主赛（F2 / F3 的 Feature Race，与 Sprint Race 配对）。
    FeatureRace,
    /// 预赛（卡丁车、Rallycross 的 heat，多组取晋级）。
    Heat,
    /// 半决赛前一轮（卡丁车的 Pre-Final / Last Chance）。
    PreFinal,
    /// 半决赛。
    SemiFinal,
    /// 决赛。
    Final,
    /// 用一场短赛决定发车格（部分房车赛）：判罚按比赛，产出是发车格。
    QualifyingRace,
    /// 耐力赛（WEC / IMSA）：判罚同比赛，另有 FCY / Code 80 / Slow Zone 等程序。
    Endurance,

    // ---------------------------------------------------------------- 冲刺
    /// 冲刺赛（F1 / MotoGP / F2）：短程、无强制进站。
    Sprint,
}

impl SessionKind {
    /// 全部变体，按分组顺序。给报错、设置页下拉、文档生成用。
    pub const ALL: &'static [Self] = &[
        Self::Practice,
        Self::WarmUp,
        Self::Shakedown,
        Self::PreQualifying,
        Self::Qualifying,
        Self::SprintQualifying,
        Self::Hyperpole,
        Self::Superpole,
        Self::Shootout,
        Self::Duel,
        Self::Race,
        Self::FeatureRace,
        Self::Heat,
        Self::PreFinal,
        Self::SemiFinal,
        Self::Final,
        Self::QualifyingRace,
        Self::Endurance,
        Self::Sprint,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Practice => "practice",
            Self::WarmUp => "warm_up",
            Self::Shakedown => "shakedown",
            Self::PreQualifying => "pre_qualifying",
            Self::Qualifying => "qualifying",
            Self::SprintQualifying => "sprint_qualifying",
            Self::Hyperpole => "hyperpole",
            Self::Superpole => "superpole",
            Self::Shootout => "shootout",
            Self::Duel => "duel",
            Self::Race => "race",
            Self::FeatureRace => "feature_race",
            Self::Heat => "heat",
            Self::PreFinal => "pre_final",
            Self::SemiFinal => "semi_final",
            Self::Final => "final",
            Self::QualifyingRace => "qualifying_race",
            Self::Endurance => "endurance",
            Self::Sprint => "sprint",
        }
    }

    /// 判罚口径。这是配置 `scope.session` 匹配的依据。
    pub fn class(self) -> SessionClass {
        match self {
            Self::Practice | Self::WarmUp | Self::Shakedown | Self::PreQualifying => {
                SessionClass::Practice
            }
            Self::Qualifying
            | Self::SprintQualifying
            | Self::Hyperpole
            | Self::Superpole
            | Self::Shootout
            | Self::Duel => SessionClass::Qualifying,
            Self::Sprint => SessionClass::Sprint,
            Self::Race
            | Self::FeatureRace
            | Self::Heat
            | Self::PreFinal
            | Self::SemiFinal
            | Self::Final
            | Self::QualifyingRace
            | Self::Endurance => SessionClass::Race,
        }
    }
}

impl std::str::FromStr for SessionKind {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let normalized = text.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .iter()
            .copied()
            .find(|kind| kind.as_str() == normalized)
            .ok_or_else(|| {
                let names: Vec<&str> = Self::ALL.iter().map(|kind| kind.as_str()).collect();
                format!("未知赛制 `{text}`；可用：{}", names.join(" / "))
            })
    }
}

impl<'de> Deserialize<'de> for SessionKind {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

/// 名次与结算。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResultRules {
    pub mode: ClassificationMode,
}

/// 冲线之后怎么定名次。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationMode {
    /// 按会话类型自动选：练习/排位看最快圈，正赛/冲刺看修正时间。
    ///
    /// 默认它，是因为「一份赛规跑完整个比赛周末」是常态——同一份文件在排位赛里
    /// 排圈速榜、在正赛里排修正时间，不需要为每个会话各写一份。
    #[default]
    Auto,
    /// 完赛时间 + 未服加时，重排名次（真实赛事）。
    CorrectedTime,
    /// 按冲线顺序（街机，罚时只显示不改名次）。
    CrossingOrder,
    /// 按最快**有效**圈（排位赛的榜单就是这个）。
    FastestLap,
}

impl ClassificationMode {
    /// 把 `auto` 解析成具体模式。显式配置一律原样返回。
    ///
    /// 按**口径**而不是按赛制名解析：将来新增 `feature_race` / `heat` 这类变体，
    /// 不用回来补这张表。
    pub fn resolve(self, class: SessionClass) -> Self {
        match self {
            Self::Auto => match class {
                SessionClass::Practice | SessionClass::Qualifying => Self::FastestLap,
                SessionClass::Race | SessionClass::Sprint => Self::CorrectedTime,
            },
            other => other,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::CorrectedTime => "corrected_time",
            Self::CrossingOrder => "crossing_order",
            Self::FastestLap => "fastest_lap",
        }
    }
}

/// 一个事件的完整规则：怎么检出 → 分几级 → 每级做什么。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventRules {
    /// 展示名，例如「被套圈」。事件 id 由它所在的表键提供。
    pub name: String,
    #[serde(default = "enabled_by_default")]
    pub enabled: bool,
    /// 判定子节：事件怎么被检出。阈值只在这里写一次。
    pub detect: DetectRules,
    /// 阶段子节：按顺序判定，命中即执行；通常第 1 级无条件，后续级别加条件。
    #[serde(default, rename = "stage")]
    pub stages: Vec<StageRules>,
}

fn enabled_by_default() -> bool {
    true
}

/// 事件检出。`kind` 决定用哪些参数，校验会按 kind 检查必填与禁用字段。
///
/// 拍平成一个结构体（而不是带参枚举）是为了让 `deny_unknown_fields` 生效：
/// 内部标记的枚举会静默忽略多余字段，拼错参数名就查不出来了。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DetectRules {
    pub kind: DetectKind,
    /// `stopped`：低于它算停住，m/s。
    pub speed_mps: Option<f64>,
    /// `stopped` / `off_track` / `yellow_sustained` / `double_yellow_sustained`：持续多久成立，秒。
    pub min_s: Option<f64>,
    /// `impact`：重撞严重度阈值，`0..=1`。
    pub severity_at_least: Option<f64>,
    /// `impact`：撞后低速多久内仍算事故，秒。
    pub hold_s: Option<f64>,
    /// `car_behind_within` / `pit_unsafe_release`：距离，米。
    pub gap_m: Option<f64>,
    /// `car_behind_within`：后方车至少多几圈。
    pub laps_ahead: Option<u32>,
    /// `car_behind_within`：必须真的挡路才算（不只看距离）。
    pub require_blocking: Option<bool>,
    /// `contact`：严重度门槛，`0..=1`。
    pub min_severity: Option<f64>,
    /// `contact`：启用哪一种责任判定。
    pub fault: Option<FaultKind>,
    /// `moved_before_start`：发车前移动多少算抢跑，米。
    pub moved_m: Option<f64>,
    /// `sectors_with_hazard` / `retirements_at_least`：数量。
    pub count: Option<u32>,
    /// `off_track`：判定区域。
    pub zones: Option<LimitZones>,
    /// `off_track`：判定 `gained_time` 的净收益阈值，秒。
    pub advantage_s: Option<f64>,
    /// `car_behind_within`：判定 `blocking_long` 的持续时长，秒。
    pub blocking_s: Option<f64>,
    /// `lua`：要调用的脚本函数名（脚本里定义的全局函数）。
    ///
    /// 只回答「这一 tick 成不成立」；罚什么仍由 `[[event.stage]]` 决定。
    pub script: Option<String>,
}

/// 事件检出的种类（固定词表）。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DetectKind {
    /// 车停住（速度低于阈值并持续）。
    #[default]
    Stopped,
    /// 重撞。
    Impact,
    /// 四轮出界。
    OffTrack,
    /// 黄旗持续。
    YellowSustained,
    /// 双黄持续。
    DoubleYellowSustained,
    /// 同时有事故的区段数达到阈值。
    SectorsWithHazard,
    /// 后方来车靠近（蓝旗前置条件）。
    CarBehindWithin,
    /// 维修区超速（限速取 `[pit] limit_kmh`）。
    PitSpeeding,
    /// 维修区不安全放行。
    PitUnsafeRelease,
    /// 接触（责任判定由 `fault` 指定）。
    Contact,
    /// 发车前移动。
    MovedBeforeStart,
    /// 退赛数达到阈值。
    RetirementsAtLeast,
    /// 自定义判定（Lua 脚本逃生舱，见 `crate::script`）。
    ///
    /// 它只替换**检出**这一步：脚本返回 `true` 之后，旗语与罚则阶梯仍由
    /// `[[event.stage]]` 决定，所以判罚依旧可审计、可回放。
    Lua,
}

/// 碰撞责任种类。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// 后车追尾：后车全责。
    RearEnd,
    /// 并线侧撞：横向速度朝向对方者全责。
    Sideswipe,
    /// 四轮出界后返回赛道撞人：返回方全责。
    Rejoin,
}

/// 赛道边界的判定区域。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LimitZones {
    /// 全程判定。
    All,
    /// 只用赛道文件标注的区间。
    Authored,
}

/// 一个阶段：判定条件 + 结果。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageRules {
    /// 这条 stage 在哪些会话/阶段下存在；空 = 全部。
    ///
    /// 同一事件常常要在不同会话里给不同后果（排位删圈时、正赛罚时），
    /// 写成两条带 `scope` 的 stage 即可，不必拆成两个事件。
    #[serde(default)]
    pub scope: ScopeRules,
    /// 还要满足的判定；留空 = 检出即执行。判定名来自固定词表。
    #[serde(default)]
    pub when: Condition,
    /// 判定成立时做什么；至少要有一种结果。
    pub then: Effect,
}

/// 判定组合：平铺的 `all` / `any` / `not`，不支持嵌套与表达式。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Condition {
    pub all: Vec<String>,
    pub any: Vec<String>,
    pub not: Vec<String>,
}

/// 结果。至少要有一种；不同字段可同时出现（例如「亮蓝旗 + 下让车指令」）。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Effect {
    /// 亮旗：`yellow` / `double_yellow` / `blue` / `red`。
    pub flag: Option<FlagKind>,
    /// 会话阶段：`vsc` / `vsc_ending` / `red` / `chequered`。
    pub phase: Option<PhaseKind>,
    /// 阶段最短持续时间，秒（VSC 至少 12 s）。
    pub min_duration_s: Option<f64>,
    /// `ENDING` 到恢复的时间，秒。
    pub ending_s: Option<f64>,
    /// 两次阶段之间的冷却，秒。
    pub cooldown_s: Option<f64>,
    /// 发车后多久内不触发，秒。
    pub earliest_s: Option<f64>,
    /// 限速，m/s。
    pub speed_limit_mps: Option<f64>,
    /// 对车辆的指令：`give_way` / `serve_penalty`。
    pub order: Option<OrderKind>,
    /// 作废当前圈。
    pub invalidates_lap: Option<bool>,
    /// 罚则阶梯；按该事件的发生次数依次取用。
    pub ladder: Option<Vec<PenaltyKind>>,
    /// 超出阶梯长度后的固定判罚。
    pub ladder_repeat: Option<PenaltyKind>,
    /// 违规计数的滑动窗口，圈；`0` = 整场累计。
    pub window_laps: Option<u32>,
    /// 同一辆车重复触发的最小间隔，秒。
    pub repeat_after_s: Option<f64>,
}

impl Effect {
    /// 是否设置了任何一种结果。
    pub fn is_empty(&self) -> bool {
        self.flag.is_none()
            && self.phase.is_none()
            && self.min_duration_s.is_none()
            && self.ending_s.is_none()
            && self.cooldown_s.is_none()
            && self.earliest_s.is_none()
            && self.speed_limit_mps.is_none()
            && self.order.is_none()
            && self.invalidates_lap.is_none()
            && self.ladder.is_none()
            && self.ladder_repeat.is_none()
            && self.window_laps.is_none()
            && self.repeat_after_s.is_none()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FlagKind {
    Yellow,
    DoubleYellow,
    Blue,
    Red,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhaseKind {
    Vsc,
    VscEnding,
    Red,
    Chequered,
}

impl PhaseKind {
    /// 配置里的阶段 → 运行时的阶段。`Formation` / `Racing` 没有配置值，
    /// 所以作用域写 `phase` 时无法指向它们（那是默认状态，不写就是不限制）。
    pub fn session_phase(self) -> crate::view::SessionPhase {
        match self {
            Self::Vsc => crate::view::SessionPhase::Vsc,
            Self::VscEnding => crate::view::SessionPhase::VscEnding,
            Self::Red => crate::view::SessionPhase::Red,
            Self::Chequered => crate::view::SessionPhase::Chequered,
        }
    }
}

/// 阶段的作用域：不满足作用域的 `stage` 在当前会话里当作**不存在**。
///
/// 和 `when` 的分工必须分清，否则文件会越写越难读：
///
/// - `scope` 是**静态**的——整场不变，回答「这是什么比赛、现在什么阶段」；
/// - `when` 是**动态**的——每 tick 重算，回答「这一瞬间得没得利、挡没挡路」。
///
/// 分开写的收益就是这一句能在文件里一眼看出来：「排位赛删圈时，正赛罚时」——
/// 如果两者混在一个条件列表里，读的人得先逐个判断哪个谓词是静态的。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ScopeRules {
    /// 按**判罚口径**匹配（推荐）。空 = 全部。
    ///
    /// 写 `["qualifying"]` 就覆盖 Q1/Q2/Q3、冲刺排位、Hyperpole——不用逐个穷举。
    pub session: Vec<SessionClass>,
    /// 进一步收窄到**具体赛制**。空 = 不限制。
    ///
    /// 只在少数场合需要，例如「Hyperpole 里的阻挡判得更重，但常规排位不变」。
    pub kind: Vec<SessionKind>,
    /// 只在列出的阶段下存在；空 = 全部。
    pub phase: Vec<PhaseKind>,
}

impl ScopeRules {
    pub fn is_empty(&self) -> bool {
        self.session.is_empty() && self.kind.is_empty() && self.phase.is_empty()
    }

    /// 这条 stage 在当前（赛制，阶段）下是否存在。空列表 = 不限制。
    ///
    /// 三层是**与**关系：`session` 说「哪一类」，`kind` 再收窄到「哪一种」，
    /// 两者都空就是「全都要」。
    pub fn allows(&self, kind: SessionKind, phase: crate::view::SessionPhase) -> bool {
        let class_ok = self.session.is_empty() || self.session.contains(&kind.class());
        let kind_ok = self.kind.is_empty() || self.kind.contains(&kind);
        let phase_ok = self.phase.is_empty()
            || self
                .phase
                .iter()
                .any(|configured| configured.session_phase() == phase);
        class_ok && kind_ok && phase_ok
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderKind {
    /// 让车（蓝旗）。
    GiveWay,
    /// 进站服罚。
    ServePenalty,
}

/// 规则集的版本指纹，未来联机握手用。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RulesetStamp {
    pub schema: u32,
    pub id: String,
    pub revision: u32,
    /// [`RuleSet::digest`]。
    pub digest: u64,
}

impl RuleSet {
    /// 从 TOML 文本加载。
    ///
    /// v1 是**第一个落盘格式**，所以没有更旧的迁移；未来升 schema 时在这里接迁移链
    /// （见 `RULESET.md` §7）。
    pub fn from_toml(text: &str) -> Result<Self, RulesetError> {
        let raw: toml::Value = toml::from_str(text).map_err(|error| RulesetError::Syntax {
            message: error.to_string(),
        })?;
        let schema = match raw.get("schema") {
            None => 0,
            Some(value) => value
                .as_integer()
                .and_then(|value| u32::try_from(value).ok())
                .ok_or_else(|| RulesetError::Syntax {
                    message: "`schema` 必须是非负整数".to_owned(),
                })?,
        };
        if schema > SCHEMA_VERSION {
            return Err(RulesetError::TooNew {
                found: schema,
                supported: SCHEMA_VERSION,
            });
        }
        if schema < SCHEMA_VERSION {
            return Err(RulesetError::TooOld {
                found: schema,
                supported: SCHEMA_VERSION,
            });
        }
        let rules = toml::from_str::<Self>(text).map_err(|error| RulesetError::Syntax {
            message: error.to_string(),
        })?;
        rules.validate()?;
        Ok(rules)
    }

    /// 序列化回 TOML（给 `examples/ruleset` 与快照用）。
    pub fn to_toml(&self) -> Result<String, RulesetError> {
        toml::to_string_pretty(self).map_err(|error| RulesetError::Syntax {
            message: error.to_string(),
        })
    }

    /// 加载内置预设。
    pub fn preset(id: &str) -> Result<Self, RulesetError> {
        presets::preset(id)
    }

    /// 全部校验问题；空 = 合法。给工具做「一次报全」，而不是只报第一条。
    pub fn issues(&self) -> Vec<RuleIssue> {
        validate::collect(self)
    }

    /// 校验；任何一条不通过就报错。
    pub fn validate(&self) -> Result<(), RulesetError> {
        let issues = self.issues();
        if issues.is_empty() {
            return Ok(());
        }
        Err(RulesetError::Invalid {
            id: self.id.clone(),
            issues: issues
                .iter()
                .map(|issue| format!("{}: {}", issue.path, issue.message))
                .collect::<Vec<_>>()
                .join("；"),
        })
    }

    /// 按 id 找事件。
    pub fn event(&self, id: &str) -> Option<&EventRules> {
        self.events.get(id)
    }

    /// 语义摘要：与 `name` 这类展示字段无关，与内容、`id`、`revision`、`schema` 有关。
    pub fn digest(&self) -> u64 {
        let semantics = Semantics {
            schema: self.schema,
            id: &self.id,
            revision: self.revision,
            clock: &self.clock,
            pit: &self.pit,
            penalty: &self.penalty,
            result: &self.result,
            events: &self.events,
        };
        let bytes = serde_json::to_vec(&semantics).expect("规则集序列化不会失败");
        // 脚本源码也进摘要，否则「改了 Lua 但摘要不变」会让联机握手放过两份不同的
        // 规则。**只在有脚本时追加**：没脚本的赛规摘要保持原值，不惊动已有握手。
        //
        // `BTreeMap` 的序列化顺序按 key 排序，所以两端拿到的字节流一致。
        if self.scripts.is_empty() {
            fnv1a64(&bytes)
        } else {
            let mut combined = bytes;
            combined.extend_from_slice(b"\0scripts\0");
            combined.extend_from_slice(
                &serde_json::to_vec(&self.scripts).expect("脚本序列化不会失败"),
            );
            fnv1a64(&combined)
        }
    }

    pub fn stamp(&self) -> RulesetStamp {
        RulesetStamp {
            schema: self.schema,
            id: self.id.clone(),
            revision: self.revision,
            digest: self.digest(),
        }
    }
}

/// 摘要的输入：**故意**不含 `name`。
#[derive(Serialize)]
struct Semantics<'a> {
    schema: u32,
    id: &'a str,
    revision: u32,
    clock: &'a ClockRules,
    pit: &'a PitRules,
    penalty: &'a PenaltyRules,
    result: &'a ResultRules,
    events: &'a BTreeMap<String, EventRules>,
}

#[derive(Clone, Debug, thiserror::Error)]
pub enum RulesetError {
    #[error("规则文件错误：{message}")]
    Syntax { message: String },
    #[error("规则文件 schema = {found}，本程序只支持到 {supported}；请升级程序，不要手改 schema")]
    TooNew { found: u32, supported: u32 },
    #[error(
        "规则文件 schema = {found}（或缺少 schema），本程序只支持 {supported}；v1 是第一个落盘格式，没有更旧的迁移"
    )]
    TooOld { found: u32, supported: u32 },
    #[error("规则集 `{id}` 校验失败：{issues}")]
    Invalid { id: String, issues: String },
    #[error("未知内置规则集 `{id}`，可用：{available}")]
    UnknownPreset { id: String, available: String },
    /// 脚本装载/编译失败。**开局前**就报，不留到比赛中。
    #[error("规则集 `{id}` 的脚本有问题：{message}")]
    Script { id: String, message: String },
}
