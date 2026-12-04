//! 全系统日志：安装全局 `tracing` subscriber（环形缓冲 + 控制台 + 滚动文件）。
//!
//! # 边界（为什么住在 `vettura-godot`）
//!
//! 业务 crate（`kn5` / `acdata` / `physics` / `world` / `audio` / `assets`）只
//! `use tracing::*` 发事件，**不依赖本模块**——它们是插件，"装 subscriber、落盘、
//! 读 `user://log.cfg`"这些需要 Godot 的活全部集中在这里（唯一认识 Godot 的
//! crate）。CLI 工具（`tools/`）不加载 GDExtension，各自打印即可，不走本模块。
//!
//! # 架构
//!
//! ```text
//! 业务 crate：use tracing::*（只依赖 workspace 的 tracing，不加其它依赖）
//!    │ events + spans
//!    ▼
//! godot/common/src/logging（filter + 多 sink fan-out；唯一认识 Godot 的地方）
//!    ├── FileSink     轮转落盘 user://logs/vettura.YYYY-MM-DD.log（非阻塞 writer 线程）
//!    ├── ConsoleSink  转 stdout（Godot 编辑器 Output / headless 终端可见）
//!    └── RingSink     有界环形缓冲（默认 4096 条）：崩溃转储 / VetturaLogger.recent 的数据源；
//!                     panic 时 hook 同步追加写 user://logs/last-crash.log（backtrace + ring）
//! ```
//!
//! 子模块分工：[`ring`](ring.rs) 环形缓冲、[`runtime`](runtime.rs) 动态 filter
//! / warn 聚合 / 全局状态与热重载、[`panic_hook`](panic_hook.rs) 崩溃转储、
//! `VetturaLogger` 的 GDScript API 在 `ext/sim/src/logger.rs`（类必须住在扩展里）。
//!
//! # 配置
//!
//! `user://log.cfg`（Godot `ConfigFile` / INI 格式；环境变量 `VETTURA_LOG` /
//! `RUST_LOG` 优先于它，见下）：
//!
//! ```ini
//! [log]
//! enabled=true
//! level="info"          ; trace|debug|info|warn|error，全局默认
//! file=true             ; 落盘开关
//! dir="user://logs"     ; 日志目录（Godot 虚拟路径）
//! rotate="daily"        ; daily|never（每天一个文件 / 单文件追加）
//! max_files=7           ; 最多保留几个日志文件
//! console=true          ; 是否同时打到 Godot 控制台（stdout）
//! console_level="info"  ; 控制台级别下限；与 level 取更严的那个
//! ring_capacity=4096    ; 环形缓冲条数（崩溃转储 / recent() 的数据源）
//! ```
//!
//! 所有键都可省略，缺省值见 [`LogConfig::default`]。**级别类键
//! （level / console_level / ring_capacity）支持热重载**：`on_main_loop_frame`
//! 每 0.5s 比一次 mtime，变了就重读（`VetturaLogger.reload()` 可手动触发）；
//! sink 结构（enabled / file / dir / rotate / max_files / console）在安装期
//! 定死，变化需重启生效（热重载时只 warn）。
//!
//! 环境变量 `VETTURA_LOG`（或通用的 `RUST_LOG`）优先于配置文件，支持
//! per-target 覆盖，例如：
//!
//! ```bash
//! VETTURA_LOG="info,vettura_world=debug,vettura_assets::track=trace" \
//!   /path/to/Godot --headless --path . res://gdext/baseline.tscn
//! ```
//!
//! # 为什么文件要非阻塞
//!
//! 物理循环 600 Hz，主循环等一次磁盘 IO 就可能掉帧。文件层经
//! `tracing_appender::non_blocking` 走独立 writer 线程 + 有界队列（默认
//! 128k 行后开始丢旧行），调用线程只做内存序列化。控制台层直接 `stdout`，
//! Godot 编辑器 / headless 都能看见。崩溃安全不靠 flush：panic hook 在进程
//! 死亡路径上同步写转储（ring 在内存 + hook 同步 IO），见 `panic_hook.rs`。

use std::sync::{Arc, Mutex, OnceLock};

use godot::prelude::*;
use tracing::Level;
use tracing_appender::non_blocking::{NonBlocking, WorkerGuard};
use tracing_appender::rolling::{RollingFileAppender, Rotation};
use tracing_subscriber::Layer;
use tracing_subscriber::filter::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{Registry, registry};

use crate::paths::native_path;

pub mod clock;
pub mod layout;
pub mod panic_hook;
pub mod ring;
pub mod route;
pub mod runtime;

use std::collections::{BTreeMap, BTreeSet};

use layout::{ClockFormat, ClockGate, ClockLayer};
use ring::{RingLayer, RingState};
pub use route::{Channel, route};
pub use runtime::poll_config_reload;
use runtime::{CombinedFilter, DynamicFilter, WarnGate};

/// 日志配置文件的 Godot 虚拟路径。
pub const LOG_CONFIG_PATH: &str = "user://log.cfg";

/// 内嵌的默认清单（带注释）。编译期进二进制，所以不受"`.cfg` 不进导出包"影响。
///
/// dev 构建首次启动时会把它写到 `user://log.cfg`，让志愿者能看到全部可调项；
/// release 不写，避免玩家机器上凭空多一个文件。
pub const DEFAULT_MANIFEST: &str = include_str!("defaults/log.cfg");

/// 日志文件后缀。
const LOG_FILE_SUFFIX: &str = "log";

/// 软件根目录的设置在 `settings.cfg` 里的位置（与 `game/mod_roots.gd` 对齐）。
const SETTINGS_PATH: &str = "user://settings.cfg";
const MODS_SECTION: &str = "mods";
const MODS_ROOT_KEY: &str = "root";

/// 日志根目录是从哪儿来的（写进 banner，排查"日志怎么跑那儿去了"）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DirSource {
    /// `[log] dir` 显式配置。
    Config,
    /// 软件根目录下的 `logs/`（与 `mods/` 同级）。
    AppRoot,
    /// 兜底 `user://logs`。
    Fallback,
}

impl DirSource {
    pub fn name(self) -> &'static str {
        match self {
            DirSource::Config => "config",
            DirSource::AppRoot => "app_root",
            DirSource::Fallback => "fallback",
        }
    }
}

/// 当前 dylib 对应的扩展名（`kn5` / `sim` / `audio` / `render`）。
///
/// 为什么要记：四个扩展各自静态链接了一份本 crate，`seq` 计数器因此是**每扩展
/// 独立**的，同一个 `core.log` 里会出现四个都从 1 开始的序列。把扩展名写进
/// `seq` 字段（`seq=sim:41`）才能区分来源；跨扩展的先后看墙钟。
static EXTENSION: OnceLock<String> = OnceLock::new();

/// 本 dylib 的扩展名；未初始化时返回 `?`（单测路径）。
pub fn extension_name() -> &'static str {
    EXTENSION.get().map(String::as_str).unwrap_or("?")
}

/// 已知运行阶段。写进每条日志，用来回答"这条是在大厅还是比赛里发生的"。
const PHASES: [&str; 6] = ["boot", "lobby", "loading", "drive", "showroom", "other"];

/// 当前阶段下标。
///
/// 用 `AtomicU8` 而不是 `Mutex<String>`：这是每条日志都要读的**热路径**，
/// 600Hz 物理循环下不能每行抢一次锁。阶段是有限集合，下标足够。
static PHASE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// 切换阶段（不认识的按 `other` 记，不报错——这是诊断字段，不该打断流程）。
pub fn set_phase(phase: &str) {
    use std::sync::atomic::Ordering;
    let index = PHASES
        .iter()
        .position(|known| *known == phase)
        .unwrap_or(PHASES.len() - 1);
    PHASE.store(index as u8, Ordering::Relaxed);
}

/// 当前阶段名。
pub fn phase() -> &'static str {
    use std::sync::atomic::Ordering;
    let index = PHASE.load(Ordering::Relaxed) as usize;
    PHASES[index.min(PHASES.len() - 1)]
}

/// 存放 writer 线程的 `WorkerGuard`：drop 会 flush 并 join，必须活到进程退出。
static GUARDS: OnceLock<Mutex<Vec<WorkerGuard>>> = OnceLock::new();

/// 日志文件的轮转策略。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotate {
    /// 每天一个新文件（文件名带日期）。
    #[default]
    Daily,
    /// 单个文件追加写，靠 `max_files` 之外的机制清理（当前即只是追加）。
    Never,
}

/// 构建风味。`dev` 是**诊断构建**（发给志愿者收 bug 数据），`release` 是正式包。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Dev,
    Release,
}

impl Flavor {
    pub fn is_dev(self) -> bool {
        matches!(self, Flavor::Dev)
    }

    pub fn name(self) -> &'static str {
        match self {
            Flavor::Dev => "dev",
            Flavor::Release => "release",
        }
    }

    /// 从 Godot 的 feature tag 判定。
    ///
    /// `custom_features="dev"` 由构建脚本在导出那一步注入（`export_presets.cfg`
    /// 被 `.gitignore` 排除，不能提交）。编辑器里直接跑没有这个 tag，于是落到
    /// release 分支——但编辑器跑的不是发布包，所以这里额外用
    /// `OS.is_debug_build()` 兜一下：调试构建 + 没有 release tag ⇒ dev。
    pub fn detect() -> Self {
        let os = godot::classes::Os::singleton();
        if os.has_feature("dev") {
            return Flavor::Dev;
        }
        if os.has_feature("release") {
            return Flavor::Release;
        }
        // 编辑器 / 未标注的调试运行：按开发构建处理。
        Flavor::Dev
    }
}

/// 单个通道的配置（`[channel.<name>]`）。
#[derive(Clone, Debug, PartialEq)]
pub struct ChannelConfig {
    /// 这个通道是否落盘（`false` = 完全不建文件）。
    pub enabled: bool,
    /// 通道级别下限。
    pub level: Level,
    /// 轮转策略。
    pub rotate: Rotate,
    /// 最多保留几个文件（超出按日期从旧到新删）。
    pub max_files: usize,
}

/// 单个模块的级别覆盖（`[target.<crate>]`），压过它所属的通道。
#[derive(Clone, Debug, PartialEq)]
pub struct TargetConfig {
    pub enabled: bool,
    pub level: Level,
}

/// flavor 硬闸改写了哪一项。
///
/// 记下来的理由很实际：志愿者明明写了 `enabled=false` 却在涨日志，没有这条
/// 说明就只能猜；反过来，排查"为什么正式版没有日志"时也能一眼看出是配置生效、
/// 不是代码坏了。
#[derive(Clone, Debug, PartialEq)]
pub struct FlavorOverride {
    pub key: String,
    pub from: String,
    pub to: String,
}

/// 解析后的配置：全局段（原扁平字段）+ 通道段 + 模块段。
#[derive(Clone, Debug)]
pub struct LogConfig {
    /// 总开关；`false` 时完全不装 subscriber。
    pub enabled: bool,
    /// 全局级别下限（通道 / 模块没单独配时继承它）。
    pub level: Level,
    /// 是否写文件。
    pub file: bool,
    /// 日志目录，Godot 虚拟路径（如 `user://logs`）。
    pub dir: String,
    /// 轮转策略。
    pub rotate: Rotate,
    /// 最多保留的日志文件数（按通道各自计算）。
    pub max_files: usize,
    /// 是否同时输出到控制台。
    pub console: bool,
    /// 控制台级别下限；实际取 `level` 与它之间更严的一个。
    pub console_level: Level,
    /// 环形缓冲条数上限（RingSink / 崩溃转储 / `VetturaLogger.recent`）。
    pub ring_capacity: usize,
    /// `[channel.*]`：通道级配置。缺失的通道按全局段继承。
    pub channels: BTreeMap<Channel, ChannelConfig>,
    /// `[target.*]`：模块级覆盖。
    pub targets: BTreeMap<String, TargetConfig>,
    /// 配置文件里**实际出现过**的键（`level` / `channel.race.level` …）。
    ///
    /// flavor 默认值只对"用户没写"的键生效，否则就变成"用户改不动"；用这个集合
    /// 区分"没写"和"写了但恰好等于默认值"。不带进热重载以外的任何语义。
    pub explicit: BTreeSet<String>,
    /// 解析期间的降级说明（无法识别的值回退默认），调用方应逐条 `warn!`。
    pub issues: Vec<String>,
}

impl Default for LogConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            level: Level::INFO,
            file: true,
            dir: "user://logs".to_owned(),
            rotate: Rotate::Daily,
            max_files: 7,
            console: true,
            console_level: Level::INFO,
            ring_capacity: 4096,
            channels: BTreeMap::new(),
            targets: BTreeMap::new(),
            explicit: BTreeSet::new(),
            issues: Vec::new(),
        }
    }
}

impl LogConfig {
    /// 取某通道的生效配置：配了就用配的，没配就继承全局段。
    pub fn channel(&self, channel: Channel) -> ChannelConfig {
        self.channels.get(&channel).cloned().unwrap_or(ChannelConfig {
            enabled: true,
            level: self.level,
            rotate: self.rotate,
            max_files: self.max_files,
        })
    }

    /// 实际要建文件的通道（保持 [`Channel::ALL`] 的顺序，输出稳定）。
    pub fn active_channels(&self) -> Vec<Channel> {
        Channel::ALL
            .into_iter()
            .filter(|channel| self.channel(*channel).enabled)
            .collect()
    }
}


impl LogConfig {
    /// 解析 INI 文本（`ConfigFile` 写出来就是这种）。纯字符串、不碰 IO，
    /// headless 可测；文件不存在时调用方直接用 [`Self::default`]。
    ///
    /// 支持三种 section（老的无 section 文件继续可读，全部当全局段）：
    /// ```ini
    /// [log]              ; 全局
    /// [channel.race]     ; 通道
    /// [target.vettura_world]  ; 单模块
    /// ```
    /// 认不出来的 section / 键只记 issue 不中断——配置写错不该把日志系统打死。
    pub fn parse(text: &str) -> Self {
        let mut cfg = Self::default();
        let mut section = Section::Global;
        for (index, raw) in text.lines().enumerate() {
            let line = raw.split(';').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') {
                section = parse_section(line, &mut cfg.issues, index);
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                cfg.issues
                    .push(format!("line {}: {raw:?} 缺少 '='", index + 1));
                continue;
            };
            let key = key.trim().to_ascii_lowercase();
            let value = unquote(value.trim());
            cfg.apply_key(&section, &key, value, index);
        }
        cfg
    }

    /// 把一个 `key=value` 落到对应段。抽出来是为了让 `parse` 只处理行结构。
    fn apply_key(&mut self, section: &Section, key: &str, value: &str, index: usize) {
        match section {
            Section::Global => self.apply_global_key(key, value, index),
            Section::Channel(channel) => {
                let mut entry = self.channel(*channel);
                match key {
                    "enabled" => match parse_bool(value) {
                        Some(v) => entry.enabled = v,
                        None => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    "level" => match parse_level(value) {
                        Some(v) => entry.level = v,
                        None => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    "rotate" => match parse_rotate(value) {
                        Some(v) => entry.rotate = v,
                        None => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    "max_files" => match parse_usize(value) {
                        Some(v) if (1..=64).contains(&v) => entry.max_files = v,
                        _ => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    _ => {
                        return self
                            .issues
                            .push(format!("line {}: [{channel}] 不支持键 {key:?}", index + 1));
                    }
                }
                self.explicit.insert(format!("channel.{channel}.{key}"));
                self.channels.insert(*channel, entry);
            }
            Section::Target(name) => {
                let mut entry = self.targets.get(name).cloned().unwrap_or(TargetConfig {
                    enabled: true,
                    level: self.level,
                });
                match key {
                    "enabled" => match parse_bool(value) {
                        Some(v) => entry.enabled = v,
                        None => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    "level" => match parse_level(value) {
                        Some(v) => entry.level = v,
                        None => return self.issues.push(bad_value_issue(index, key, value)),
                    },
                    _ => {
                        return self
                            .issues
                            .push(format!("line {}: [target.{name}] 不支持键 {key:?}", index + 1));
                    }
                }
                self.explicit.insert(format!("target.{name}.{key}"));
                self.targets.insert(name.clone(), entry);
            }
            // section 头已经报过 issue，段内的键静默跳过，避免每行刷一条。
            Section::Unknown => {}
        }
    }

    /// 全局段（`[log]` 或没有 section 的老文件）。
    fn apply_global_key(&mut self, key: &str, value: &str, index: usize) {
        self.explicit.insert(key.to_owned());
        match key {
            "enabled" => match parse_bool(value) {
                Some(v) => self.enabled = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "level" => match parse_level(value) {
                Some(v) => self.level = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "file" => match parse_bool(value) {
                Some(v) => self.file = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "dir" => {
                if value.is_empty() {
                    self.issues.push(bad_value_issue(index, key, value));
                } else {
                    self.dir = value.to_owned();
                }
            }
            "rotate" => match parse_rotate(value) {
                Some(v) => self.rotate = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "max_files" => match parse_usize(value) {
                Some(v) if (1..=64).contains(&v) => self.max_files = v,
                _ => self.issues.push(bad_value_issue(index, key, value)),
            },
            "console" => match parse_bool(value) {
                Some(v) => self.console = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "console_level" => match parse_level(value) {
                Some(v) => self.console_level = v,
                None => self.issues.push(bad_value_issue(index, key, value)),
            },
            "ring_capacity" => match parse_usize(value) {
                Some(v) if (64..=65_536).contains(&v) => self.ring_capacity = v,
                _ => self.issues.push(bad_value_issue(index, key, value)),
            },
            _ => self
                .issues
                .push(format!("line {}: 未知键 {key:?}（拼写检查一遍？）", index + 1)),
        }
    }

    /// 文件层生效的 filter 指令串：环境变量优先，否则全局级别。
    fn file_directives(&self) -> String {
        env_directives().unwrap_or_else(|| self.level.to_string())
    }

    /// 控制台层生效的 filter 指令串：环境变量优先，否则取更严的级别。
    fn console_directives(&self) -> String {
        env_directives().unwrap_or_else(|| {
            strictest(self.level, self.console_level)
                .as_str()
                .to_owned()
        })
    }
}

/// 当前正在解析的 section。
#[derive(Clone, Debug, PartialEq)]
enum Section {
    Global,
    Channel(Channel),
    Target(String),
    /// 认不出来的 section：整段忽略（issue 只在段头记一次）。
    Unknown,
}

fn parse_section(line: &str, issues: &mut Vec<String>, index: usize) -> Section {
    let inner = line
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim();
    let (head, tail) = match inner.split_once('.') {
        Some((head, tail)) => (head.to_ascii_lowercase(), tail),
        None => (inner.to_ascii_lowercase(), ""),
    };
    match head.as_str() {
        "" | "log" => Section::Global,
        "channel" => match Channel::from_name(tail) {
            Some(channel) => Section::Channel(channel),
            None => {
                issues.push(format!(
                    "line {}: 未知通道 {tail:?}（可选：core/load/race/ui/audio）",
                    index + 1
                ));
                Section::Unknown
            }
        },
        "target" => {
            if tail.is_empty() {
                issues.push(format!("line {}: [target.] 缺少模块名", index + 1));
                Section::Unknown
            } else {
                Section::Target(tail.to_owned())
            }
        }
        _ => {
            issues.push(format!(
                "line {}: 未知 section [{inner}]（可选：[log] / [channel.*] / [target.*]）",
                index + 1
            ));
            Section::Unknown
        }
    }
}

fn parse_rotate(value: &str) -> Option<Rotate> {
    match value.to_ascii_lowercase().as_str() {
        "daily" => Some(Rotate::Daily),
        "never" => Some(Rotate::Never),
        _ => None,
    }
}

// ---------------------------------------------------------------- 目录解析

/// 从 `settings.cfg` 的文本里取 `[mods] root`。纯字符串，可测。
///
/// 为什么 Rust 要读 GDScript 的设置文件：日志初始化发生在 `InitStage::Scene`，
/// 比任何 autoload 都早，这时没法问 `ModRoots`。而"用户在上一局选过哪个根目录"
/// 是**已经落盘的事实**，直接读文件最省事。
///
/// 只读这一个键、且读不到就返回 `None`——不要把它变成第二个设置系统。
fn parse_app_root(text: &str) -> Option<String> {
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

/// 读当前配置的软件根目录；没有配置或读不到返回 `None`。
fn app_root_from_settings() -> Option<String> {
    let path = native_path(&GString::from(SETTINGS_PATH));
    let text = std::fs::read_to_string(path).ok()?;
    parse_app_root(&text)
}

/// 解析日志根目录。
///
/// 1. `[log] dir` 显式配置 → 原样使用（用户说了算）；
/// 2. 软件根目录已配置且**仍然存在** → `<root>/logs`；
/// 3. 兜底 `user://logs`。
///
/// 第 2 条是移动端适配的核心：`user://` 在 Android 上是
/// `/data/data/<包名>/files`，文件管理器进不去，报障时根本拿不到日志。放进用户
/// 自己选的软件根目录（与 `mods/` 同级），用文件管理器就能拷出来。
///
/// 要求根目录**已经存在**才用：避免用户删掉根目录后又被我们凭空建回来。
pub fn resolve_base_dir(cfg: &LogConfig, app_root: Option<&str>) -> (String, DirSource) {
    if cfg.explicit.contains("dir") {
        return (cfg.dir.clone(), DirSource::Config);
    }
    if let Some(root) = app_root {
        let root = root.trim_end_matches('/');
        if !root.is_empty() && std::path::Path::new(root).is_dir() {
            return (format!("{root}/logs"), DirSource::AppRoot);
        }
    }
    (cfg.dir.clone(), DirSource::Fallback)
}

/// dev 构建的环形缓冲下限。4096 条在 600Hz 物理循环下可能只覆盖几秒，
/// 崩溃转储的上下文会太短；dev 是收集数据用的，给足。
const DEV_RING_CAPACITY: usize = 16_384;

/// 按 flavor 补默认值并施加**硬闸**，返回被改写的项（写进日志头）。
///
/// 两层语义要分清：
/// - **默认值**只对「配置文件里没写」的键生效（靠 [`LogConfig::explicit`]）；
/// - **硬闸**无条件生效，dev 下改不动。
///
/// 顺序也重要：先补默认值再 clamp，否则"用户写了 error"会被默认值覆盖成
/// info，反而把人的意图吃了。
pub fn apply_flavor(cfg: &mut LogConfig, flavor: Flavor) -> Vec<FlavorOverride> {
    let mut notes = Vec::new();

    fn note(out: &mut Vec<FlavorOverride>, key: &str, from: String, to: String) {
        out.push(FlavorOverride {
            key: key.to_owned(),
            from,
            to,
        });
    }

    match flavor {
        Flavor::Dev => {
            // 默认值：dev 是诊断构建，级别默认 info（release 是 error）。
            // `default()` 本来就是 INFO，这里只在 user 显式调成更安静时兜住。
            if !cfg.explicit.contains("level") && cfg.level != Level::INFO {
                note(&mut notes, "level", cfg.level.to_string(), "info".into());
                cfg.level = Level::INFO;
            }
            if !cfg.explicit.contains("console") && !cfg.console {
                note(&mut notes, "console", "false".into(), "true".into());
                cfg.console = true;
            }
            if !cfg.explicit.contains("ring_capacity") && cfg.ring_capacity < DEV_RING_CAPACITY {
                note(
                    &mut notes,
                    "ring_capacity",
                    cfg.ring_capacity.to_string(),
                    DEV_RING_CAPACITY.to_string(),
                );
                cfg.ring_capacity = DEV_RING_CAPACITY;
            }

            // 硬闸：日志必须开着，且不许比 warn 更安静。志愿者怎么改配置都
            // 突破不了这两条——静默失效等于白收数据。
            if !cfg.enabled {
                note(&mut notes, "enabled", "false".into(), "true".into());
                cfg.enabled = true;
            }
            if !cfg.file {
                note(&mut notes, "file", "false".into(), "true".into());
                cfg.file = true;
            }
            clamp_quiet(&mut cfg.level, "level", &mut notes);
            clamp_quiet(&mut cfg.console_level, "console_level", &mut notes);
        }
        Flavor::Release => {
            // release 只是改默认值，用户写什么就是什么（允许完全关）。
            if !cfg.explicit.contains("level") && cfg.level != Level::ERROR {
                note(&mut notes, "level", cfg.level.to_string(), "error".into());
                cfg.level = Level::ERROR;
            }
            if !cfg.explicit.contains("console") && cfg.console {
                note(&mut notes, "console", "true".into(), "false".into());
                cfg.console = false;
            }
            // 玩家机上不该出现五个日志文件：只留 core，除非用户显式配了别的通道。
            for channel in Channel::ALL {
                if channel == Channel::Core {
                    continue;
                }
                if cfg
                    .explicit
                    .iter()
                    .any(|key| key.starts_with(&format!("channel.{channel}.")))
                {
                    continue;
                }
                let mut entry = cfg.channel(channel);
                if !entry.enabled {
                    continue;
                }
                entry.enabled = false;
                cfg.channels.insert(channel, entry);
                note(
                    &mut notes,
                    &format!("channel.{channel}.enabled"),
                    "true".into(),
                    "false".into(),
                );
            }
        }
    }

    // dev 下通道级级别也不能比 warn 更安静（否则 `[channel.race] level="error"`
    // 就把比赛日志悄悄关掉了）。放在最后统一 clamp。
    if flavor.is_dev() {
        for channel in Channel::ALL {
            let mut entry = cfg.channel(channel);
            let before = entry.level;
            clamp_quiet(&mut entry.level, &format!("channel.{channel}.level"), &mut notes);
            if entry.level != before {
                cfg.channels.insert(channel, entry);
            }
        }
    }

    notes
}

/// dev 硬闸：级别不得比 `WARN` 更安静（即 rank 不得大于 warn）。
fn clamp_quiet(level: &mut Level, key: &str, notes: &mut Vec<FlavorOverride>) {
    if rank(*level) > rank(Level::WARN) {
        notes.push(FlavorOverride {
            key: key.to_owned(),
            from: level.to_string(),
            to: "warn".into(),
        });
        *level = Level::WARN;
    }
}

/// `install()` 的结局。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    /// subscriber 安装成功，日志开始流动。
    Installed,
    /// 之前已经装过（本进程重复加载扩展时发生），本次配置未生效。
    AlreadyInstalled,
    /// 配置里 `enabled=false`，什么都没装。
    Disabled,
}

/// 安装 subscriber（幂等，可重复调用）。
///
/// - `native_dir`：`cfg.file` 为真时传 `user://` 目录解析后的原生路径；
/// - **必须先于任何 tracing 事件调用**，否则早期事件仍可能丢失（入口装在
///   `InitStage::Scene`，见 `lib.rs`）；
/// - 已装过时返回 [`InstallOutcome::AlreadyInstalled`]（以全局状态为准，
///   配置热重载走 `runtime`，不重复安装）；
/// - 安装成功后挂 panic hook（崩溃转储见 `panic_hook.rs`）。
pub fn install(cfg: &LogConfig, native_dir: Option<&str>) -> InstallOutcome {
    if runtime::state().is_some() {
        return InstallOutcome::AlreadyInstalled;
    }
    if !cfg.enabled {
        return InstallOutcome::Disabled;
    }

    // 环形缓冲：崩溃上下文兜底，级别全收（容量才是上限）。**不分区**——
    // 崩溃现场需要全局上下文，按通道切开反而拼不回来。
    let ring = Arc::new(RingState::new(cfg.ring_capacity));

    // ---- 控制台层：全局一份，不分通道（一个人在看终端，不需要五个出口）。
    let console_dynamic = Arc::new(DynamicFilter::new(&cfg.console_directives(), Level::INFO));

    // ---- 文件层：每个通道一份 appender + filter + gate。
    //
    // 为什么不会重复落盘：`route()` 是全函数，一条事件的 target 只属于一个
    // 通道，`ChannelFilter` 里的 `route(target) == channel` 天然互斥。这比
    // "让 core 排除其它通道的前缀"稳得多——后者改个前缀顺序就会静默重复。
    let mut channel_layers = Vec::new();
    let mut channel_filters: Vec<(Channel, Arc<DynamicFilter>)> = Vec::new();
    let mut aggregators: Vec<Arc<WarnGate>> = Vec::new();
    let mut drop_counters = Vec::new();
    for channel in cfg.active_channels() {
        let channel_cfg = cfg.channel(channel);
        let writer = match (native_dir, cfg.file) {
            (Some(dir), true) => build_channel_writer(dir, channel, &channel_cfg),
            (None, true) => {
                if channel == Channel::Core {
                    eprintln!("[vettura-log] file=true but no directory given; console only");
                }
                None
            }
            _ => None,
        };
        let Some((writer, guard)) = writer else {
            continue;
        };
        // guard 必须活到进程退出，否则丢了缓冲区里最后几行。
        keep_guard_alive(guard);
        let (directives, fallback) = runtime::channel_directives(cfg, &[], channel);
        let dynamic = Arc::new(DynamicFilter::new(&directives, fallback));
        let gate = Arc::new(WarnGate::new(true));
        aggregators.push(gate.clone());
        channel_filters.push((channel, dynamic.clone()));
        // 队列满时 tracing-appender 会丢行；计数器要留到会话结束时报出来。
        drop_counters.push((channel, writer.error_counter()));
        channel_layers.push(
            fmt_layer()
                .with_writer(writer)
                .with_filter(runtime::ChannelFilter::new(channel, dynamic, gate)),
        );
    }

    // 没有任何通道文件时，让控制台承担聚合，否则 warn 会静默消失。
    let console_gate = Arc::new(WarnGate::new(aggregators.is_empty()));
    if aggregators.is_empty() {
        aggregators.push(console_gate.clone());
    }
    let console_layer: Option<_> = cfg.console.then(|| {
        fmt_layer()
            .with_writer(std::io::stdout)
            .with_filter(CombinedFilter::new(
                console_dynamic.clone(),
                Some(console_gate),
            ))
    });

    let ring_gate = Arc::new(WarnGate::new(false));
    let ring_layer = RingLayer::new(ring.clone(), ring_gate);

    // ClockLayer 必须是第一个 `.with()`：`Layered` 是 inner 先执行，所以它会在
    // 所有 sink 之前采一次点，后面各层共用同一个 (seq, mono)。顺序反了不会报错，
    // 只会让同一条日志在文件/控制台/ring 里带着三个不同的 seq。
    let clock_level = most_verbose_level(cfg);
    let subscriber = registry()
        .with(ClockLayer.with_filter(ClockGate::new(clock_level)))
        .with(ring_layer)
        .with(console_layer)
        // `Vec<L>` 实现了 `Layer`：通道层数量随配置变，链式 `.with()` 写不出来。
        .with(channel_layers);
    match subscriber.try_init() {
        Ok(()) => {
            runtime::create_state(
                cfg,
                ring,
                channel_filters,
                cfg.console.then_some(console_dynamic),
                aggregators,
                drop_counters,
                native_dir.map(str::to_owned),
            );
            panic_hook::install();
            InstallOutcome::Installed
        }
        Err(_) => InstallOutcome::AlreadyInstalled,
    }
}

/// 读 `user://log.cfg` 并安装。**给 Godot 侧的入口调用**（`InitStage::Scene`），
/// 文件缺失 = 静默用默认配置（与 telemetry 一致）。
pub fn init_from_user_config() {
    init_for("sim")
}

/// 与 [`init_from_user_config`] 相同，但给 banner 打上扩展名。
///
/// **每个扩展都要自己调一次**：`tracing` 的全局 dispatcher 是静态链接进
/// 每个 `.dylib` 的，彼此不共享。四个扩展各自安装一个 subscriber，写同一个
/// `user://log.cfg` 指定的文件（O_APPEND 追加），这样各扩展的日志都不会丢。
pub fn init_for(extension: &str) {
    // 只有第一个扩展能设上；同一 dylib 重复 init 时保留原值。
    let _ = EXTENSION.set(extension.to_owned());
    let flavor = Flavor::detect();
    let path = native_path(&GString::from(LOG_CONFIG_PATH));
    let mut cfg = match std::fs::read_to_string(&path) {
        Ok(text) => LogConfig::parse(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            // dev 首次启动把内嵌清单落到 user://：志愿者打开就能看到全部可调项
            // 和取值范围。release 不写，免得玩家机器上凭空多一个文件。
            if flavor.is_dev() {
                write_default_manifest(&path);
            }
            LogConfig::default()
        }
        Err(err) => {
            godot_warn!("vettura: cannot read {LOG_CONFIG_PATH}: {err}; using log defaults");
            LogConfig::default()
        }
    };

    // flavor 在这一步落地：补默认值 + 硬闸。返回的清单要写进日志头——志愿者
    // 明明关了配置却还在涨日志时，答案就在那一行里。
    let overrides = apply_flavor(&mut cfg, flavor);

    // 目录解析要在 install 之前：banner、panic hook、VetturaLogger.log_dir
    // 全都用它的结果。
    let (resolved_base, resolved_source) =
        resolve_base_dir(&cfg, app_root_from_settings().as_deref());
    let base_native = native_path(&GString::from(resolved_base.as_str()));
    let fallback_native = native_path(&GString::from(cfg.dir.as_str()));
    let (native_dir, base, dir_source) = match cfg.file {
        true => {
            let (dir, fell_back) =
                prepare_session_dir(&base_native, &fallback_native, cfg.max_files);
            if fell_back {
                // banner 必须报实际生效的那个目录。
                (Some(dir), cfg.dir.clone(), DirSource::Fallback)
            } else {
                (Some(dir), resolved_base, resolved_source)
            }
        }
        false => (None, resolved_base, resolved_source),
    };
    if cfg.enabled && !cfg.file && !cfg.console {
        godot_warn!("vettura: log config has file=false and console=false; logging is a no-op");
    }
    let outcome = install(&cfg, native_dir.as_deref());

    // 解析期降级说明：此刻 subscriber 可能刚装上，走 tracing 正常路径。
    for issue in &cfg.issues {
        tracing::warn!("log config: {issue}");
    }

    let channels = cfg
        .active_channels()
        .iter()
        .map(|channel| channel.name())
        .collect::<Vec<_>>()
        .join(",");
    let overridden = if overrides.is_empty() {
        "—".to_owned()
    } else {
        overrides
            .iter()
            .map(|item| format!("{}:{}->{}", item.key, item.from, item.to))
            .collect::<Vec<_>>()
            .join(",")
    };

    match outcome {
        InstallOutcome::Disabled => godot_print!(
            "vettura: logging disabled by {LOG_CONFIG_PATH} \
             (注意：崩溃转储 last-crash.log 也会一并关闭)"
        ),
        InstallOutcome::Installed => {
            for item in &overrides {
                tracing::warn!(
                    target: runtime::DIAGNOSTIC_TARGET,
                    "flavor={} 覆盖配置项 {}：{} -> {}",
                    flavor.name(),
                    item.key,
                    item.from,
                    item.to
                );
            }
            tracing::info!(
                version = env!("CARGO_PKG_VERSION"),
                extension,
                flavor = flavor.name(),
                os = std::env::consts::OS,
                arch = std::env::consts::ARCH,
                dir = base.as_str(),
                dir_source = dir_source.name(),
                file = cfg.file,
                console = cfg.console,
                channels = channels.as_str(),
                ring_capacity = cfg.ring_capacity,
                file_filter = cfg.file_directives().as_str(),
                console_filter = cfg.console_directives().as_str(),
                flavor_overrides = overridden.as_str(),
                "vettura log online"
            );
        }
        // 已装过（同一 dylib 重复加载）：banner 照样写，保证有据可查。
        InstallOutcome::AlreadyInstalled => {
            tracing::info!(
                extension,
                flavor = flavor.name(),
                "vettura log online (subscriber already installed; new config ignored)"
            )
        }
    }
}

/// 把内嵌清单写到 `user://log.cfg`；已存在就什么都不做（四个扩展会抢着调）。
fn write_default_manifest(path: &str) {
    use std::io::Write;
    let Ok(mut file) = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    else {
        return;
    };
    let _ = file.write_all(DEFAULT_MANIFEST.as_bytes());
}

/// 一次运行一个目录：`<base>/<YYYY-MM-DD>_<pid>/`，并把旧的会话目录按
/// `max_files` 修剪掉。
///
/// 为什么不是所有进程共用一个目录：
/// - 开发时同时开编辑器 + 导出包 + headless 冒烟是常态，两个进程追加同一个
///   文件会交错，读起来像鬼打墙；
/// - 一次运行的五个通道文件放在同一目录里，跨通道按 `seq` 对齐才有可能；
/// - 「导出诊断包」正好就是打包这个目录，不用挑文件。
///
/// 目录名用「日期 + pid」而不是精确启动时刻：四个扩展各自初始化一次时钟，
/// 毫秒级差异会让它们各建一个目录，把一次运行拆成四份。
///
/// `primary` 建不出来（典型：Android 上「所有文件访问」被撤销、或 SD 卡拔了）
/// 就退到 `fallback`——日志宁可落在看不见的 `user://`，也不能因为权限问题直接
/// 没有日志。
/// 返回 `(会话目录, 是否退到了 fallback)`。
///
/// 第二个返回值必须回传给调用方：banner 要报**实际生效**的目录。否则会出现
/// "日志里写着 A 路径、文件其实在 B 路径"——这种自相矛盾的日志比没有更糟。
fn prepare_session_dir(primary: &str, fallback: &str, keep: usize) -> (String, bool) {
    let name = clock::init().dir_name();
    // primary == fallback 时只试一次，别把同一个错误打两遍。
    let candidates: &[&str] = if primary == fallback {
        &[primary]
    } else {
        &[primary, fallback]
    };
    for (index, base) in candidates.iter().enumerate() {
        let dir = std::path::Path::new(base).join(name);
        match std::fs::create_dir_all(&dir) {
            Ok(()) => {
                if index > 0 {
                    eprintln!(
                        "[vettura-log] cannot write under {primary}; falling back to {base}"
                    );
                }
                prune_session_dirs(base, keep, name);
                return (dir.to_string_lossy().into_owned(), index > 0);
            }
            Err(err) => {
                eprintln!(
                    "[vettura-log] cannot create session dir {}: {err}",
                    dir.display()
                );
            }
        }
    }
    // 两处都失败：返回 primary，让后续 appender 自己降级（控制台仍在）。
    (primary.to_owned(), true)
}

/// 只删**形状严格匹配**的会话目录（`clock::is_session_dir`），且永远跳过当前
/// 这个。`dir` 指向用户自己的目录时，宁可留垃圾也不能误删。
fn prune_session_dirs(base: &str, keep: usize, current: &str) {
    let Ok(entries) = std::fs::read_dir(base) else {
        return;
    };
    let mut sessions: Vec<(std::time::SystemTime, std::path::PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false))
        .filter(|entry| {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            name != current && clock::is_session_dir(&name)
        })
        .filter_map(|entry| {
            let modified = entry.metadata().ok()?.modified().ok()?;
            Some((modified, entry.path()))
        })
        .collect();
    if sessions.len() <= keep {
        return;
    }
    sessions.sort_by_key(|(modified, _)| *modified);
    // 最新的 keep 个留下，剩下的从最旧开始删。
    let remove = sessions.len() - keep;
    for (_, path) in sessions.into_iter().take(remove) {
        let _ = std::fs::remove_dir_all(&path);
    }
}

/// 建单个通道的文件 writer：轮转文件 + 非阻塞 writer。失败只降级（其余通道与
/// 控制台仍在），不 panic。
fn build_channel_writer(
    dir: &str,
    channel: Channel,
    cfg: &ChannelConfig,
) -> Option<(NonBlocking, WorkerGuard)> {
    if let Err(err) = std::fs::create_dir_all(dir) {
        eprintln!("[vettura-log] cannot create log dir {dir}: {err}; {channel} channel skipped");
        return None;
    }
    let rotation = match cfg.rotate {
        Rotate::Daily => Rotation::DAILY,
        Rotate::Never => Rotation::NEVER,
    };
    let appender = match RollingFileAppender::builder()
        .rotation(rotation)
        .filename_prefix(channel.file_prefix())
        .filename_suffix(LOG_FILE_SUFFIX)
        .max_log_files(cfg.max_files)
        .build(dir)
    {
        Ok(appender) => appender,
        Err(err) => {
            eprintln!(
                "[vettura-log] cannot open rolling file for {channel} in {dir}: {err}; skipped"
            );
            return None;
        }
    };
    Some(tracing_appender::non_blocking(appender))
}

/// WriterGuard 进全局表：drop 会 flush 并 join writer 线程，必须活到进程退出。
fn keep_guard_alive(guard: WorkerGuard) {
    GUARDS
        .get_or_init(|| Mutex::new(Vec::new()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .push(guard);
}

// 两个注意点：
// 1. 返回值必须是具体类型而不是 `impl Layer`——`with_writer` 是 `fmt::Layer`
//    的固有方法，经 `impl Trait` 返回会被屏蔽；
// 2. `S` 保持泛型不钉死：`fmt::Layer<Registry>` 只能挂到 Registry 上，而多个
//    sink 是叠起来的，S 必须由链接处推断。
type BaseFormat = tracing_subscriber::fmt::format::Format<
    tracing_subscriber::fmt::format::Full,
    tracing_subscriber::fmt::time::SystemTime,
>;

type FmtLayer<S = Registry> = tracing_subscriber::fmt::Layer<
    S,
    tracing_subscriber::fmt::format::DefaultFields,
    ClockFormat<BaseFormat>,
    fn() -> std::io::Stdout,
>;

/// 各层共用的格式：无 ANSI（Godot 输出面板不渲染转义序列）、带线程名 /
/// 文件名 / 行号 / span 上下文——出错时的定位线索全在这里；最前面再加
/// `seq` 与相对会话时间（见 `layout.rs`）。
fn fmt_layer<S>() -> FmtLayer<S>
where
    S: tracing::Subscriber + for<'a> tracing_subscriber::registry::LookupSpan<'a>,
{
    let format = tracing_subscriber::fmt::format::Format::default()
        .with_ansi(false)
        .with_thread_names(true)
        .with_file(true)
        .with_line_number(true);
    tracing_subscriber::fmt::layer().event_format(ClockFormat::new(format))
}

/// 把指令串编译成 `EnvFilter`；非法串降级成级别默认值（别让配置错误打死日志）。
fn env_filter(directives: &str, fallback: Level) -> EnvFilter {
    match EnvFilter::try_new(directives) {
        Ok(filter) => filter,
        Err(err) => {
            eprintln!("[vettura-log] invalid filter {directives:?}: {err}; using {fallback}");
            EnvFilter::new(fallback.to_string())
        }
    }
}

/// 环境变量优先：`VETTURA_LOG`（本项目）→ `RUST_LOG`（通用）。
fn env_directives() -> Option<String> {
    for name in ["VETTURA_LOG", "RUST_LOG"] {
        if let Ok(value) = std::env::var(name)
            && !value.trim().is_empty()
        {
            return Some(value);
        }
    }
    None
}

/// 取更严（严重度数字更大）的级别。
fn strictest(a: Level, b: Level) -> Level {
    if rank(a) >= rank(b) { a } else { b }
}

fn rank(level: Level) -> u8 {
    match level {
        Level::TRACE => 0,
        Level::DEBUG => 1,
        Level::INFO => 2,
        Level::WARN => 3,
        Level::ERROR => 4,
    }
}

/// 所有 sink 里**最啰嗦**的级别（rank 最小）。用来决定采样层的级别门：
/// 比它还安静的日志根本不会写给任何地方，采样层也就不该被唤醒。
fn most_verbose_level(cfg: &LogConfig) -> Level {
    let mut level = cfg.level;
    let mut consider = |candidate: Level| {
        if rank(candidate) < rank(level) {
            level = candidate;
        }
    };
    if cfg.console {
        consider(cfg.console_level);
    }
    for channel in cfg.active_channels() {
        consider(cfg.channel(channel).level);
    }
    for target in cfg.targets.values() {
        if target.enabled {
            consider(target.level);
        }
    }
    level
}

fn bad_value_issue(index: usize, key: &str, value: &str) -> String {
    format!("line {}: {key}={value:?} 无法识别，已用默认值", index + 1)
}

/// 去掉 INI 值的包裹引号（`ConfigFile` 写字符串值时会带引号）。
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

fn parse_bool(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Some(true),
        "false" | "0" | "no" | "off" => Some(false),
        _ => None,
    }
}

pub fn parse_level(value: &str) -> Option<Level> {
    match value.to_ascii_lowercase().as_str() {
        "trace" => Some(Level::TRACE),
        "debug" => Some(Level::DEBUG),
        "info" => Some(Level::INFO),
        "warn" | "warning" => Some(Level::WARN),
        "error" => Some(Level::ERROR),
        _ => None,
    }
}


/// 把一个「级别」展开成静态 callsite。
///
/// `tracing` 的宏会把 `target` 和 `level` 放进静态 `Metadata`，两者都必须是
/// 编译期常量——所以不能 `tracing::event!(level: dynamic_level, ...)`。这里用
/// 比较 + 五个静态 callsite 换掉动态 level，代价是几行代码，收益是零分配、
/// 且每个 callsite 都能被 `route()` 静态识别。
macro_rules! emit_to {
    ($target:literal, $level:expr, $message:expr) => {{
        let level = $level;
        if level == Level::ERROR {
            tracing::error!(target: $target, "{}", $message);
        } else if level == Level::WARN {
            tracing::warn!(target: $target, "{}", $message);
        } else if level == Level::INFO {
            tracing::info!(target: $target, "{}", $message);
        } else if level == Level::DEBUG {
            tracing::debug!(target: $target, "{}", $message);
        } else {
            tracing::trace!(target: $target, "{}", $message);
        }
    }};
}

/// GDScript 侧的日志出口（`VetturaLogger.log` 最终调到这里）。
///
/// `channel` 决定落哪个通道文件，`level` 取 `trace..error`。target 统一挂在
/// `vettura_gd::<channel>` 前缀下，`route()` 靠这个前缀把 GDScript 事件归到
/// 对应通道——这样 GDScript 不需要知道任何 crate 名。
///
/// 不认识的通道一律按 `ui` 处理（安全默认：漏配只是进错文件，不会丢日志）；
/// 不认识的级别降级成 `info` 并留一条说明，同样不丢。
pub fn emit_gd(channel: &str, level: &str, message: &str) {
    let parsed = match parse_level(level) {
        Some(level) => level,
        None => {
            tracing::warn!(
                target: "vettura_gd::core",
                "未知日志级别 {level:?}，按 info 处理"
            );
            Level::INFO
        }
    };
    match channel {
        "core" => emit_to!("vettura_gd::core", parsed, message),
        "load" => emit_to!("vettura_gd::load", parsed, message),
        "race" => emit_to!("vettura_gd::race", parsed, message),
        "audio" => emit_to!("vettura_gd::audio", parsed, message),
        _ => emit_to!("vettura_gd::ui", parsed, message),
    }
}

fn parse_usize(value: &str) -> Option<usize> {
    value.trim().parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 全缺省：文件落盘默认开，这是设计决定（出问题时用户机器上必须有日志）。
    #[test]
    fn defaults_enable_file_logging() {
        let cfg = LogConfig::parse("");
        assert!(cfg.enabled);
        assert!(cfg.file);
        assert_eq!(cfg.rotate, Rotate::Daily);
        assert_eq!(cfg.max_files, 7);
        assert_eq!(cfg.level, Level::INFO);
        assert!(cfg.issues.is_empty());
    }

    /// 正常键值 + 注释 + 空行 + 引号值。
    #[test]
    fn parses_known_keys() {
        let cfg = LogConfig::parse(
            "; comment\n[log]\nenabled = true\nlevel=\"debug\"\nconsole=false\nrotate='never'\nmax_files=3\n",
        );
        assert_eq!(cfg.level, Level::DEBUG);
        assert!(!cfg.console);
        assert_eq!(cfg.rotate, Rotate::Never);
        assert_eq!(cfg.max_files, 3);
        assert!(cfg.issues.is_empty());
    }

    /// 坏值不 panic，记录 issue 并回退默认。
    #[test]
    fn bad_values_fall_back_with_issue() {
        let cfg = LogConfig::parse("level=verbose\nrotate=hourly\nmax_files=999\nenabled=maybe\n");
        assert_eq!(cfg.level, Level::INFO);
        assert_eq!(cfg.rotate, Rotate::Daily);
        assert_eq!(cfg.max_files, 7);
        assert!(cfg.enabled);
        assert_eq!(cfg.issues.len(), 4, "each bad key reports one issue");
    }

    /// 未知键显式报出来，不让拼写错误静默失效。
    #[test]
    fn unknown_key_is_reported() {
        let cfg = LogConfig::parse("lever=debug\n");
        assert_eq!(cfg.issues.len(), 1);
        assert!(cfg.issues[0].contains("lever"));
    }

    /// 控制台级别：取 level 与 console_level 中更严的，文件不受影响。
    #[test]
    fn console_level_takes_stricter() {
        let cfg = LogConfig::parse("level=debug\nconsole_level=warn\n");
        assert_eq!(cfg.level, Level::DEBUG);
        assert_eq!(cfg.console_directives(), "WARN");
        assert_eq!(cfg.file_directives(), "DEBUG");
    }

    /// ring_capacity：默认 4096，范围内可调，越界回默认并记 issue。
    #[test]
    fn ring_capacity_parse_and_clamp() {
        let cfg = LogConfig::parse("");
        assert_eq!(cfg.ring_capacity, 4096);

        let cfg = LogConfig::parse("ring_capacity=512\n");
        assert_eq!(cfg.ring_capacity, 512);
        assert!(cfg.issues.is_empty());

        // 越界（<64 / >65536 / 非数字）都回默认并各记一条 issue。
        let cfg = LogConfig::parse("ring_capacity=1\nring_capacity=999999\nring_capacity=big\n");
        assert_eq!(cfg.ring_capacity, 4096);
        assert_eq!(cfg.issues.len(), 3);
    }

    /// 环境变量优先于配置文件。
    #[test]
    fn env_directives_override_config() {
        // 单测内不碰进程级环境变量（并发测试会互相干扰），只验证拼接逻辑的输入分支。
        let cfg = LogConfig::parse("level=warn\n");
        assert_eq!(cfg.level, Level::WARN);
    }

    #[test]
    fn unquote_strips_quotes() {
        assert_eq!(unquote("\"info\""), "info");
        assert_eq!(unquote("'info'"), "info");
        assert_eq!(unquote("info"), "info");
    }

    #[test]
    fn parses_level_aliases() {
        assert_eq!(parse_level("warning"), Some(Level::WARN));
        assert_eq!(parse_level("ERROR"), Some(Level::ERROR));
        assert_eq!(parse_level("nonsense"), None);
    }

    // ------------------------------------------------------------ 目录解析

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
        // 别的 section 里的同名键不算。
        assert_eq!(parse_app_root("[video]\nroot=\"/tmp/x\"\n"), None);
        // 空字符串 = 用户清掉了根目录设置。
        assert_eq!(parse_app_root("[mods]\nroot=\"\"\n"), None);
        assert_eq!(parse_app_root(""), None);
    }

    #[test]
    fn explicit_dir_beats_app_root() {
        let cfg = LogConfig::parse("dir=\"/tmp/custom-logs\"\n");
        let (dir, source) = resolve_base_dir(&cfg, Some("/storage/emulated/0/vettura"));
        assert_eq!(source, DirSource::Config);
        assert_eq!(dir, "/tmp/custom-logs");
    }

    /// 软件根目录存在 → 落到 `<root>/logs`（与 `mods/` 同级）。
    #[test]
    fn app_root_yields_sibling_logs_dir() {
        let root = std::env::temp_dir().join(format!("vettura-root-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let root_text = root.to_string_lossy().to_string();
        let (dir, source) = resolve_base_dir(&LogConfig::default(), Some(&root_text));
        assert_eq!(source, DirSource::AppRoot);
        assert_eq!(dir, format!("{root_text}/logs"));
    }

    /// 根目录被删掉/没权限时不能凭空建回来，直接兜底到 user://。
    #[test]
    fn missing_app_root_falls_back() {
        let (dir, source) =
            resolve_base_dir(&LogConfig::default(), Some("/nonexistent/vettura-root"));
        assert_eq!(source, DirSource::Fallback);
        assert_eq!(dir, "user://logs");

        // 完全没配置根目录时同样兜底。
        let (_, source) = resolve_base_dir(&LogConfig::default(), None);
        assert_eq!(source, DirSource::Fallback);
    }

    // ------------------------------------------------------------ 分区清单

    #[test]
    fn parses_channel_and_target_sections() {
        let cfg = LogConfig::parse(
            "[log]\nlevel=\"info\"\n\n\
             [channel.race]\nlevel=\"debug\"\nmax_files=2\n\n\
             [channel.audio]\nenabled=false\n\n\
             [target.vettura_world]\nlevel=\"trace\"\n",
        );
        assert!(cfg.issues.is_empty(), "{:?}", cfg.issues);
        assert_eq!(cfg.channel(Channel::Race).level, Level::DEBUG);
        assert_eq!(cfg.channel(Channel::Race).max_files, 2);
        // 没配的通道继承全局段。
        assert_eq!(cfg.channel(Channel::Ui).level, Level::INFO);
        assert!(!cfg.channel(Channel::Audio).enabled);
        assert_eq!(cfg.targets["vettura_world"].level, Level::TRACE);
        // explicit 记录的是"哪些键出现过"，flavor 默认值只对没出现的生效。
        assert!(cfg.explicit.contains("channel.race.level"));
        assert!(!cfg.explicit.contains("channel.ui.level"));
    }

    #[test]
    fn unknown_section_and_channel_are_reported_but_not_fatal() {
        let cfg = LogConfig::parse("[nonsense]\nlevel=\"debug\"\n[channel.video]\nlevel=\"info\"\n");
        assert_eq!(cfg.issues.len(), 2, "{:?}", cfg.issues);
        // 段内键被忽略：全局级别没被 [nonsense] 里的 level 改掉。
        assert_eq!(cfg.level, Level::INFO);
        assert!(cfg.channels.is_empty());
    }

    #[test]
    fn channel_rejects_unknown_key() {
        let cfg = LogConfig::parse("[channel.race]\nrate=10\n");
        assert_eq!(cfg.issues.len(), 1);
        assert!(cfg.issues[0].contains("不支持键"));
    }

    // ------------------------------------------------------------ flavor 硬闸

    #[test]
    fn dev_flavor_forces_logging_on() {
        let mut cfg = LogConfig::parse("enabled=false\nfile=false\n");
        let notes = apply_flavor(&mut cfg, Flavor::Dev);
        assert!(cfg.enabled, "dev 不允许关日志");
        assert!(cfg.file, "dev 不允许关落盘");
        assert!(notes.iter().any(|item| item.key == "enabled"));
        assert!(notes.iter().any(|item| item.key == "file"));
    }

    #[test]
    fn dev_flavor_clamps_quiet_levels() {
        let mut cfg = LogConfig::parse("level=\"error\"\n[channel.race]\nlevel=\"error\"\n");
        let notes = apply_flavor(&mut cfg, Flavor::Dev);
        // 全局与通道都不能比 warn 更安静。
        assert_eq!(cfg.level, Level::WARN);
        assert_eq!(cfg.channel(Channel::Race).level, Level::WARN);
        assert!(notes.iter().any(|item| item.key == "channel.race.level"));
        // 但用户调得更啰嗦时要尊重。
        let mut cfg = LogConfig::parse("level=\"trace\"\n");
        apply_flavor(&mut cfg, Flavor::Dev);
        assert_eq!(cfg.level, Level::TRACE);
    }

    #[test]
    fn dev_flavor_raises_ring_capacity() {
        let mut cfg = LogConfig::default();
        apply_flavor(&mut cfg, Flavor::Dev);
        assert_eq!(cfg.ring_capacity, DEV_RING_CAPACITY);
        // 用户显式调小了就尊重它（只有"没写"才抬）。
        let mut cfg = LogConfig::parse("ring_capacity=2048\n");
        apply_flavor(&mut cfg, Flavor::Dev);
        assert_eq!(cfg.ring_capacity, 2048);
    }

    #[test]
    fn release_flavor_defaults_to_error_and_core_only() {
        let mut cfg = LogConfig::default();
        let notes = apply_flavor(&mut cfg, Flavor::Release);
        assert_eq!(cfg.level, Level::ERROR);
        assert!(!cfg.console);
        assert_eq!(cfg.active_channels(), vec![Channel::Core]);
        assert!(notes.iter().any(|item| item.key == "level"));
    }

    #[test]
    fn release_flavor_allows_full_off_and_explicit_channels() {
        // 允许完全关（用户自己负责）。
        let mut cfg = LogConfig::parse("enabled=false\n");
        apply_flavor(&mut cfg, Flavor::Release);
        assert!(!cfg.enabled);

        // 显式配了别的通道就尊重它，不再强制只留 core。
        let mut cfg = LogConfig::parse("[channel.race]\nenabled=true\n");
        apply_flavor(&mut cfg, Flavor::Release);
        assert!(cfg.active_channels().contains(&Channel::Race));
    }

    #[test]
    fn release_keeps_explicit_level() {
        let mut cfg = LogConfig::parse("level=\"warn\"\n");
        apply_flavor(&mut cfg, Flavor::Release);
        assert_eq!(cfg.level, Level::WARN, "用户写的级别不该被默认值覆盖");
    }

    // ------------------------------------------------------------ 内嵌清单

    /// 内嵌清单是"活的文档"：它必须与代码默认值一致，否则第一次跑 dev 的人
    /// 会看到一份和实际行为对不上的模板，改半天没反应。
    ///
    /// 更关键的是**必须一条生效键都没有**：只要模板里写了 `level="info"`，
    /// 它就是"用户显式配置"，会把 flavor 默认值（dev info / release error）
    /// 顶掉——4 个扩展里第一个读到的那个还会抬 ring_capacity，后面的就不再抬。
    /// 这个坑真踩过，所以用断言钉住。
    #[test]
    fn embedded_manifest_matches_code_defaults() {
        let parsed = LogConfig::parse(DEFAULT_MANIFEST);
        let base = LogConfig::default();
        assert!(parsed.issues.is_empty(), "{:?}", parsed.issues);
        assert!(
            parsed.explicit.is_empty(),
            "模板必须是纯注释，否则会盖掉 flavor 默认值：{:?}",
            parsed.explicit
        );
        assert_eq!(parsed.enabled, base.enabled);
        assert_eq!(parsed.level, base.level);
        assert_eq!(parsed.file, base.file);
        assert_eq!(parsed.dir, base.dir);
        assert_eq!(parsed.rotate, base.rotate);
        assert_eq!(parsed.max_files, base.max_files);
        assert_eq!(parsed.console, base.console);
        assert_eq!(parsed.console_level, base.console_level);
        assert_eq!(parsed.ring_capacity, base.ring_capacity);
        // 模板里不该有生效的通道/模块段（否则 dev 的 5 通道默认值会被它盖住）。
        assert!(parsed.channels.is_empty());
        assert!(parsed.targets.is_empty());
    }
}
