# 赛会系统（Race Control）架构设计

版本：v1.0
日期：2026-12-03
状态：设计稿，待评审
取代：[`race-penalties.md`](race-penalties.md)（那篇只做现状盘点与差距清单，本文是重新设计）

---

## 0. 三个目标与对应的三个决定

用户要求：**Rust 写一套、本地接 Godot、以后上服务端、版本一致、赛规可配置支持不同赛事。**

对应三个结构性决定，后面所有设计都是它们的推论：

| 目标 | 决定 |
| --- | --- |
| 一套代码两边用 | 把 `world::race` 拆成独立 crate `race-control/`（`vettura-race-control`），**不依赖 Jolt / Godot / 资产**，本地与服务端各自只做「喂帧 / 读视图」 |
| 版本一致 | 时间用**整数 tick** 而不是 `f32` 秒累加；规则集**编进二进制**（`include_str!`）+ **digest 校验**；行为用**黄金回放**锁死 |
| 赛规可配置 | 规则集是**纯数据**（`RuleSet`，TOML），检测逻辑固定、后果全数据驱动；`Offence → Penalty` 走可配置阶梯表 |

一句话：**检测用代码，判罚用配置，时钟用整数，版本用摘要。**

---

## 1. 为什么必须从 `world` 里拆出来

现状（`world/src/race.rs`，约 1350 行）本身写得不错——纯状态机、不吃 Jolt、`CarFrame`
里只有标量。**但它在的 crate 不对**：

- `world/Cargo.toml` 依赖 `oxijolt`（Jolt 5.6 的 safe wrapper）和 `vettura-physics`；
- 服务端只想跑规则判定，却被迫编译整个 Jolt + 车辆物理；
- 而且 `world` 是「只吃纯数据、不做解析」的物理世界层，赛会规则和它没有耦合。

拆出来的代价很小：`RaceControl` 对外只有 `CarFrame` 入、`CarRaceStatus`/`Standing` 出，
`world` 里没有任何类型被它引用。**这是一次纯搬运**（见 §9 P0），可以单独提交、单独回归。

拆完之后依赖方向：

```
        race-control/  (纯 Rust：serde + toml + thiserror，无 glam 必需)
       ↑            ↑
 ext/sim          server
 (Godot 胶水)     (未来，可能不止一个进程)
```

`world` 不再知道赛会的存在；`ext/sim` 同时依赖 `world`（物理快照）和 `race`（规则）。

---

## 2. 分层：事实 / 判定 / 处罚 / 视图

这是整个设计的核心，也是「支持不同赛规」能成立的前提。**把「发生了什么」和「该怎么罚」
彻底分开**：

```
CarFrame            每辆车每 tick 的事实（速度、进度、四轮、进站线、碰撞样本）
   │
   ▼
Incident            规则模块识别出的事实（出界得利、维修区超速、追尾…）+ 证据
   │
   ▼
Adjudication        RuleSet 决定这条 Incident 的后果（警告 / 罚时 / DT / StopGo）
   │
   ▼
PenaltyTicket       有生命周期的罚单（待服 → 服刑中 → 已服 / 转罚时）
   │
   ▼
RaceView            对外只读视图（阶段、旗色、每车状态、分类、事件）
```

好处：

1. **换赛规只改第三层**：F1 和 GT3 的「出界怎么罚」不一样，但「四个轮子出界」的检测一样；
2. **服务端要审计**：`stewards_log` 是一条条 `Incident + Adjudication`，可以直接落库，
   比一句 `"TRACK LIMITS +3S"` 有用得多；
3. **测试可以分层**：检测用合成帧测，判罚用配置表测，互不干扰。

---

## 3. Crate 结构

```
race-control/
  Cargo.toml                 # 独立工程（空 [workspace]），deps: serde / toml / thiserror
  README.md                  # 模块地图（仓库约定：每个 crate 一份）
  rulesets/
    f1-2026.toml             # 内置预设，include_str! 编进二进制
    gt3.toml
    arcade.toml
  src/
    lib.rs                   # 导出、版本常量、确定性约束说明
    ids.rs                   # CarId / Tick / Offence / RuleId
    frame.rs                 # CarFrame / ImpactSample
    track.rs                 # TrackProfile / SessionConfig
    incident.rs              # Incident / IncidentKind / Evidence
    penalty.rs               # PenaltyKind / PenaltyTicket / 服刑 / 分类
    ruleset.rs               # RuleSet（serde）+ validate + digest + 预设
    control.rs               # RaceControl：tick 循环、旗帜、模块调度、结算
    rules/
      mod.rs                 # RuleCtx + 固定顺序表
      flags.rs               # 黄旗 / 双黄 / VSC / 红旗
      track_limits.rs        # 出界 + 得利判定
      blue.rs                # 蓝旗与阻挡
      pit.rs                 # 限速 / 不安全放行 / 服务
      contact.rs             # 碰撞责任
      false_start.rs         # 抢跑
      finish.rs              # 完赛、分类、退赛
    view.rs                  # RaceView / CarStatus / Standing / Event（结构化，无文案）
    snapshot.rs              # serde 快照 + restore 校验
  tests/
    replay.rs                # 黄金回放（行为锁）
    fixtures/*.jsonl         # 帧流 + 期望事件
```

`scripts/build/extensions.py` 的 `LIB_CRATES` 加一行 `"race-control"`，`check` / `test` 自动覆盖。

**当前实际落地**（2026-12-03）：`lib.rs` / `penalty.rs` / `hash.rs` / `ruleset/{mod,validate,migrate,presets}.rs`
+ `rulesets/*.toml` + `tests/ruleset_schema.rs` + `README.md` / `RULESET.md`。
`control.rs` / `frame.rs` / `view.rs` / `snapshot.rs` 随 P0 搬迁与 P2 再建。

依赖取舍：`toml` 是新依赖（纯 Rust，无 unsafe）。如果不愿加，`serde_json` 已在 `world` 用过，
但 JSON 对写赛规的人不友好。**推荐 TOML**（完整选型论证见 §5.0）；加载器做成 `RuleSource` trait，
将来要复用 AC 生态的 INI（`vettura_acdata::ini::Ini`）只需再加一个前端，不动规则结构。

---

## 4. 数据模型

### 4.1 事实层

```rust
/// 稳定车号：跨客户端/服务端一致，不是数组下标。
pub struct CarId(pub u16);

pub struct CarFrame {
    pub car: CarId,
    pub progress: f32,            // 0..=1，沿 fast_lane.ai
    pub speed_mps: f32,
    pub forward_speed_mps: f32,
    pub yaw_rad: f32,             // 朝向（接触责任用）
    pub lateral_mps: f32,         // 横向速度（并线判定用）
    pub wheels_off_track: u8,     // 0..=4
    pub pit_along_m: Option<f32>,
    pub pit_lateral_m: f32,
    pub impact: Option<ImpactSample>,
}

pub struct ImpactSample {
    pub severity: f32,            // 0..=1
    pub other: Option<CarId>,     // None = 撞墙
    pub relative_speed_mps: f32,
    pub relative_heading_rad: f32,
}
```

`CarFrame` 全是标量，**不引入 glam**，服务端从自己的物理或客户端上报都能填。

赛道侧纯数据：

```rust
pub struct TrackProfile {
    pub length_m: f32,
    pub sector_count: usize,
    pub pit_lane_length_m: Option<f32>,
    /// 每 `reference_step_m` 米一个参考速度，用于判断出界是否「得利」。
    pub reference_speed_mps: Vec<f32>,
    pub reference_step_m: f32,
    /// 只在指定进度区间判赛道边界；空 = 全程。
    pub limit_zones: Vec<(f32, f32)>,
}

pub struct SessionConfig {
    pub total_laps: u32,
    pub grid: Vec<CarId>,
    pub track: TrackProfile,
}
```

注意这里**把 `RaceConfig` 拆成两半**：`SessionConfig` 是「这一场比赛」的参数（圈数、赛道、
参赛车），`RuleSet` 是「这一系列赛事」的法典。现状把 `total_laps` 塞在 `RaceConfig` 里，
一旦要「多赛事共用一套规则」就混了。

### 4.2 事实 → 事件

```rust
pub enum IncidentKind {
    LeftTrack { wheels: u8 },
    OffTrackAdvantage { entry: f32, exit: f32, gain_s: f32 },
    SpeedingUnderYellow { limit_mps: f32, actual_mps: f32 },
    SpeedingUnderVsc { .. },
    PitSpeeding { limit_kmh: f32, actual_kmh: f32 },
    UnsafeRelease { gap_m: f32 },
    IgnoringBlueFlag { blocking_s: f32 },
    CausingCollision { with: Option<CarId>, severity: f32, fault: Fault },
    RejoinCollision { .. },
    FalseStart { moved_m: f32 },
    WrongWay { .. },
    CuttingPitLane { .. },
    Retired { reason: RetireReason },
}

pub struct Incident {
    pub car: CarId,
    pub kind: IncidentKind,
    pub tick: u64,
    pub evidence: EvidenceRef,   // 引用帧序号，服务端可回查
}
```

### 4.3 判罚：`PenaltyKind` 与罚单生命周期

```rust
pub enum PenaltyKind {
    Warning,            // 只计数，不罚时
    Time(f32),          // 加时
    DriveThrough,       // 下一次经过维修区即消费
    StopGo(f32),        // 维修区车位停稳 N 秒
    GridDrop(u8),       // 预留：排位赛用
    Disqualify,         // 预留：恶性犯规
}

pub struct PenaltyTicket {
    pub id: u32,
    pub car: CarId,
    pub offence: Offence,
    pub kind: PenaltyKind,
    pub issued_tick: u64,
    pub deadline_lap: Option<u32>,
    pub status: PenaltyStatus,
}

pub enum PenaltyStatus {
    Pending,                    // 还没开始服
    Serving { since_tick: u64 },
    Served { tick: u64 },
    Converted { extra_s: f32 }, // 超期未服 → 转罚时
}
```

关键点：`penalty_s` 不再是「历史累计的装饰数字」，而是
`unserved_time_s`（结算用）+ `served_history`（HUD 历史）分开，玩家能看到「还剩几圈服罚」。

### 4.4 对外视图

```rust
pub struct RaceView {
    pub protocol: u32,
    pub ruleset: RulesetStamp,     // id / revision / digest
    pub phase: RacePhase,
    pub sectors: Vec<SectorFlag>,
    pub leader_lap: u32,
    pub cars: Vec<CarStatus>,
    pub classification: Vec<Standing>,
    pub events: Vec<Event>,        // 结构化，见 §5.3
    pub message: Option<Message>,
}
```

`RaceView` 是 serde 可序列化的，本地 HUD 和网络下发**用同一个结构**——这是「版本一致」
最省事的地方：服务端给你什么，客户端就画什么，不存在两套口径。

---

## 5. 规则集：`RuleSet`

> **已落地**：规则文件按「事件块」组织——一个 `[event.<id>]` 里含检出（detect）、
> 分级（stage.when，判定组合）与结果（stage.then）。分层与语义见
> [`race-control-rules.md`](race-control-rules.md)。

### 5.0 格式选型：为什么是 TOML

规则文件的读者是**赛事/模组作者**（游戏设计，不是运维），同时它又是**握手校验的一部分**
（`digest`），所以选型标准是：手写友好 > 报错清晰 > 类型无歧义 > 工具链成本，而不是「表达力越强越好」。

| 候选 | 优点 | 本项目里的问题 | 结论 |
| --- | --- | --- | --- |
| **TOML** | 类型显式、支持注释、数组可跨行可尾逗号、`toml` crate 纯 Rust 无 unsafe、serde 原生、错误带行列 span | 深层嵌套丑；没有 `null` | ✅ 主格式 |
| YAML | 可读、锚点、多行字符串 | 隐式类型（`on`/`yes`/`1.0`/`1e3`）、重复键静默覆盖、缩进敏感、锚点展开与 digest 天然冲突；Rust 侧上游 `serde_yaml` 已停止维护 | ❌ |
| JSON | `serde_json` 已在 `world` 用过，零新依赖 | 不能写注释、不能尾逗号、手写易错 | ⚠️ 只做线格式 |
| RON | 能原生表达 `enum` / `Option`，和 `PenaltyKind` 一对一 | 只有 Rust 圈看得懂，编辑器支持弱，规则作者不是程序员 | ❌ |
| INI（`vettura_acdata::ini`） | AC 生态原生、零依赖、模组作者最熟 | 无嵌套、无类型、无数组、报错没有位置 | ⚠️ 只做覆盖前端 |
| KDL / Dhall / CUE / Lua | 表达力强，可编程校验 | 生态小，或需要执行代码（破坏确定性与服务端安全） | ❌ |

三条硬理由：

1. **判罚后果要一眼看懂，写错要立刻报错**：`ladder = ["warning", "time:5", "drive_through"]`
   一行就能读完；同样的东西在 YAML 里是列表套映射，而 `time: 5`（映射）和 `time: "5"`（字符串）
   结构完全不同——一个多余空格就换了语义。
2. **`digest` 必须稳定**：`RuleSet` 解析后序列化成规范 JSON 再哈希，所以**格式排版差异不影响
   digest**——但 YAML 的隐式类型会。`on` → `true`、`1.0` → float、锚点展开，都可能让
   「只改了格式」的文件算出一个新 digest，握手直接拒绝开局。TOML 的显式类型把这类事故面缩小到近乎为零。
3. **工具链成本最低**：Rust 侧一个 `toml` 依赖（纯 Rust、无 unsafe、serde 原生、错误带
   `line:col`）；Python 侧 3.11+ 自带 `tomllib`，`tools/rules-inspect` 和 CI 校验不需要装
   PyYAML（本机 Python 3.13 已确认可用）；仓库现在 0 个 YAML 文件，TOML 本来就是 Cargo /
   rustfmt 的既有格式。

代价与规避：

- **深层嵌套丑** → 规则集硬性限制两级（`[track_limits]` 下只放标量和数组），需要更复杂的结构
  就用字符串编码（`ladder` 已是这个思路），不再往下嵌套；
- **没有 `null`** → 缺省即「未设置」，用 `Option<T>` 承载；禁止 `enabled = "none"` 这种伪空值
  （`ladder` 里的 `"none"` 是**语义**「这一档不罚」，不是空值）；
- **日期类型意外** → `id` 必须是字符串，`revision` 必须是整数；写成 `revision = 2026-12` 会被
  TOML 解析成日期，靠 `deny_unknown_fields` + 类型错误当场报出来；
- **数组类型混用** → TOML 1.0 允许混合类型数组，但我们要求 `ladder` 全是字符串，`validate()`
  显式检查。

**三个「不是 TOML」的数据面**（别混）：

| 数据面 | 格式 | 理由 |
| --- | --- | --- |
| 规则集（人写） | TOML | 见上 |
| `RaceView` / `Snapshot`（机器传） | `serde_json`（以后可换 bincode/postcard） | 可 diff、可调试、已有依赖；与赛规格式无关 |
| 遥测 / 判罚审计日志 | JSONL | 一行一条，方便 `jq` 和落库 |

如果将来确实要给不想写 TOML 的模组作者留口子，走 `RuleSource` trait 加 INI 前端，
**不要**同时维护两套主格式——那会让 `digest` 和测试矩阵翻倍。

### 5.1 文件示例（`rulesets/f1-2026.toml`）

按**事件**组织：一个 `[event.<id>]` 块 = 事件（detect）→ 分级（stage.when）→ 结果（stage.then），块名即 id。
完整字段表见 [`race-control/RULESET.md`](../../race-control/RULESET.md) §4。

```toml
schema = 1
id = "f1-2026"
revision = 1
name = "Formula 1 2026"

[clock]
tick_hz = 120

[pit]
limit_kmh = 80.0
service_s = 2.5
box_window = [0.40, 0.75]

[penalty.serving]
window_laps = 3
unserved_extra_s = 5.0
apply_at_finish = true

[result]
mode = "corrected_time"

[event.blue-flag]                 # 块名即事件 id
name = "被套圈"
[event.blue-flag.detect]          # 阈值只写一次
kind = "car_behind_within"
gap_m = 90.0
laps_ahead = 1
require_blocking = true
blocking_s = 5.0
[[event.blue-flag.stage]]         # 第 1 级：亮旗 + 让车
[event.blue-flag.stage.then]
flag = "blue"
order = "give_way"
[[event.blue-flag.stage]]         # 第 2 级：超时 → 罚时
[event.blue-flag.stage.when]
all = ["blocking_long"]
[event.blue-flag.stage.then]
ladder = ["warning", "time:5"]
repeat_after_s = 10.0

[event.track-limits]
name = "四轮出界且得利"
[event.track-limits.detect]
kind = "off_track"
min_s = 0.12
advantage_s = 0.25
# zones 已废弃：出界一律按赛道边界判（见 RULESET.md）
[[event.track-limits.stage]]
[event.track-limits.stage.when]
all = ["gained_time"]
[event.track-limits.stage.then]
ladder = ["warning", "time:5", "time:10", "drive_through"]
ladder_repeat = "time:10"
window_laps = 0
invalidates_lap = true
```

其余事件（黄旗、双黄、VSC、红旗、维修区、碰撞、抢跑）见 `rulesets/f1-2026.toml`；
这里只留两个能体现「分级」与「判定组合」的。

### 5.2 阶梯字符串的解析

`ladder` 是给人写的，用自定义 `Deserialize` 解析成 `PenaltyKind`：

```rust
impl FromStr for PenaltyKind {
    // "none" | "warning" | "time:5" | "time:5.5" | "drive_through" | "stop_go:10"
}
```

- 第 n 次同类犯规用 `ladder[min(n, len-1)]`；超过长度用 `ladder_repeat`；
- `"none"` 用来在某个赛事里**关掉某一档**而不删整条规则；
- `ladder_window_laps > 0` 时用滑动窗口计数，实现「本圈内两次出界才警告」这类赛规。

### 5.3 事件不含文案

```rust
pub struct Event {
    pub seq: u32,
    pub tick: u64,
    pub kind: EventKind,
    pub car: Option<CarId>,
    pub data: EventData,     // 数字与枚举，不含英文句子
}

pub enum EventKind {
    Flag(RacePhase, Option<SectorFlag>),
    Incident(IncidentKind),
    Penalty { offence: Offence, kind: PenaltyKind },
    PenaltyServed { offence: Offence },
    PitService { car: CarId },
    Retirement { car: CarId },
    Finished { car: CarId, position: usize, time_s: f32 },
}
```

**理由**：现在的 `race.rs` 硬编码 `"TRACK LIMITS +3S"` 这种英文大写串，违反仓库的 i18n 约定，
服务端写日志也不该存 UI 文案。改成结构化后：

- GDScript 侧按 `EventKind` + `I18n.t(...)` 组装（中英文都在 `game/i18n/i18n.gd`）；
- 服务端直接 `serde_json` 落库，字段可查询。

代价：HUD 要改。这是**必须付的债**，晚付更贵。

---

## 6. 时间与确定性（版本一致的技术核心）

现状是 `now_s += dt`，`f32` 累加。同样一场比赛，Godot 60 fps 变帧长和服务端 120 Hz 固定步进
会走出**不同的罚单**——「一套代码两边用」就名存实亡。

### 6.1 整数时钟

```rust
pub struct RaceControl {
    rules: RuleSet,
    session: SessionConfig,
    tick: u64,              // 唯一时间源
    tick_hz: u32,
    carry_s: f64,           // 仅 update(dt) 模式使用
    ...
}
```

- 所有计时器、阈值、冷却全部存 tick（`deadline_tick`、`blocking_ticks`）；
- `advance(&mut self, frames)` 推进**恰好 1 tick**，服务端逐 tick 调用；
- `update(&mut self, dt_s, frames)` 用 `carry_s` 折算成整数个 tick，客户端用；
- 对外只读时间用 `tick as f64 / tick_hz as f64`，不参与判定。

这样「同一串帧序列 + 同一 tick 数 = 同一结果」，与调用方帧率无关。

### 6.2 确定性约束（写进 crate 文档）

1. 规则内**不用随机数**（需要随机时用 `tick` 派生的确定性序列）；
2. 规则内**不用 `sin/cos/exp/powf`**，只用 `+ - * / min max clamp`（跨平台 `libm` 差异会咬人）；
3. 不读系统时间、不读环境变量、不读文件（规则集在构造时一次性传入）；
4. `HashMap` 不参与遍历顺序；需要有序用 `BTreeMap` / `Vec`。

### 6.3 快照与恢复

```rust
pub struct Snapshot { pub protocol: u32, pub stamp: RulesetStamp, pub tick: u64, /* ... */ }

impl RaceControl {
    pub fn snapshot(&self) -> Snapshot;                          // serde
    pub fn restore(s: Snapshot, rules: &RuleSet) -> Result<Self, RestoreError>;
}
```

服务端用途：断线重连、进程迁移、复盘。客户端用途：调试时把比赛倒回某一 tick 重放。
`restore` 第一件事就是校验 `stamp.digest`，不一致直接拒绝——**不允许用错赛规跑比赛**。

---

## 7. 双端运行方式

### 7.1 本地（Godot）

```
每帧：world 快照 → CarFrame[] → RaceControl::update(dt, frames)
HUD 0.1s：RaceControl::view() → Dictionary → GDScript 模块
```

`ext/sim` 只增加三件事：

```rust
#[func] pub fn set_ruleset_toml(&mut self, text: String) -> bool;   // 解析失败 → false + 明确错误
#[func] pub fn load_ruleset(&mut self, path: String) -> bool;       // res:// 或 user://
#[func] pub fn ruleset_info(&self) -> Dictionary;                  // id / revision / digest
```

默认从设置 `[race] ruleset = "gt3"` 取；内置预设用 `include_str!` 编译进 crate，
**不依赖导出时把 `.toml` 打进包**（现在 `export_filter="all_resources"`、`include_filter=""`，
`.toml` 根本不会被导出——这是个会踩的坑）。外部自定义规则放 `user://rulesets/*.toml`，
或 mod 目录，显式加载。

### 7.2 服务端（未来）

```rust
// 纯循环，没有任何 Godot 依赖
let mut rc = RaceControl::new(rules.clone(), session);
rc.go();
loop {
    let frames = collect_frames();       // 服务端物理 or 客户端上报
    rc.advance(&frames);
    if rc.tick() % 12 == 0 {             // ~10 Hz
        broadcast(rc.view());
    }
}
```

拆分后服务端 `cargo build -p vettura-race-control` 只会拉 `serde` + `toml` + `thiserror`，
不会碰 Jolt、不会碰 Godot、不会碰 KN5。

### 7.3 联机（更远）：握手

```rust
pub const PROTOCOL_VERSION: u32 = 1;   // 视图/消息格式

pub struct Handshake {
    pub protocol: u32,
    pub crate_version: &'static str,   // env!("CARGO_PKG_VERSION")
    pub ruleset_id: String,
    pub ruleset_revision: u32,
    pub ruleset_digest: u64,           // RuleSet 规范化后的 FNV-1a
}

impl RuleSet { pub fn digest(&self) -> u64; }
```

规则：**digest 不一致 → 拒绝开局**（不是警告）。客户端本地赛会只做预测和 UI，
权威结果永远来自服务端 `RaceView`。这样「版本一致」不靠人自觉，靠协议卡住。

---

## 8. 全量赛规能力表

按「配置可调 / 需写代码」分类，避免对「功能丰富」产生不切实际的期待：

| 规则 | 判定 | 后果 | 备注 |
| --- | --- | --- | --- |
| 黄旗 / 双黄 / VSC | 代码 | 配置（阈值、限速、时长） | 已有 |
| 红旗 | 代码 | 配置（退赛数阈值） | 需接 `retire` |
| 赛道边界 | 代码 | 配置（阶梯、得利阈值、区域） | 新增得利判定 |
| 蓝旗 | 代码 | 配置（距离、是否需阻挡、阶梯） | 去掉纯距离误判 |
| 维修区超速 | 代码 | 配置（限速、阶梯） | 已有 |
| 不安全放行 | 代码 | 配置（间距、阶梯） | 新增 |
| 碰撞责任 | 代码（启发式） | 配置（最小严重度、三类责任、阶梯） | 新增 |
| 抢跑 | 代码 | 配置（阶梯） | 新增 |
| 逆行 / 切维修区 | 代码 | 配置 | 新增 |
| 罚时 / DT / StopGo / 警告 | — | 配置（全部） | 新增生命周期 |
| 名次分类（完赛顺序 / 修正时间） | 代码 | 配置（模式） | 新增 |
| 分段赛 / 排位赛 / 积分 | **代码** | 配置有限 | 需要新模块，不在本期 |
| 安全车实体 | **不做** | — | VSC 是限速，不做实体车 |

**边界要讲清楚**：调阈值、调阶梯、开关某项判罚、加自定义赛事预设——**只写 TOML**；
新增一种「以前没判过的行为」——要加 `IncidentKind` 变体和一个检测函数（Rust），
但后果仍然走配置。这是刻意的：规则引擎不做脚本化（`eval` 会毁掉确定性和服务端安全）。

---

## 9. 迁移与实施（每步可独立提交）

> **当前状态（2026-12-03）**：P0 / P1 / P2（时钟）/ P4 / P5 的 crate 内部分完成，
> 另外补了**会话类型**（`SessionKind` 19 种赛制 + `SessionClass` 4 个判罚口径 +
> `stage.scope` + `ClassificationMode::auto`）——
> 同一事故在排位赛删圈时、在正赛罚时，是一份赛规跑完整个比赛周末的前提；
> **P0 的接线也已完成**：`world/src/race.rs` 已删除，`ext/sim/src/world/race_session.rs`
> 把模拟采样翻成 `TickFrame`，`WorldBody.start_race` → `RaceControl`，
> `race_probe` 端到端 PASS（黄旗 → 双黄 → VSC）。
> **剩余**：快照恢复（P2 后半）、HUD 改读结构化事件 + i18n（P3 后半，现在由胶水层
> 拼英文短句过渡）、握手协议（P6）、黄金回放（P7）。

### P0 · 搬家（0.5 天）

> **已落地（2026-12-03）**：`world/src/race.rs` 已删除；`ext/sim` 改依赖
> `vettura-race-control`，新增胶水层 `world/race_session.rs`（采样 → `TickFrame`，
> 结论 → `race_info`）；`drive.gd` 绿灯起赛会，赛规取 `[race] ruleset`。

- 新建 `race-control/`（`Cargo.toml` + `README.md`），把 `world/src/race.rs` 拆成
  `control.rs` / `frame.rs` / `penalty.rs` / `view.rs` 等，**行为不变**；
- `world` 删 `mod race`，`world/src/lib.rs` 的导出移除；
- `ext/sim` 改依赖 `vettura-race-control`，`use` 路径改一行；
- `scripts/build/extensions.py` 的 `LIB_CRATES` 加 `"race-control"`；
- 验收：`cargo test --manifest-path race/Cargo.toml` 全绿（原 6 个单测跟着搬），
  `python3 scripts/build.py check` 通过，`drive_smoke` 行为不变。

### P1 · 规则集（1-1.5 天）

> **已落地（2026-12-03）**：`RuleSet` schema v1、`validate()`（一次报全部问题、带字段路径）、
> `digest()`、`migrate`（v0 → v1）、三份内置预设、往返与摘要测试，规范见
> [`race-control/RULESET.md`](../../race-control/RULESET.md)。**剩余**：`RaceControl::new(rules, session)`
> 接线、`ext/sim` 的 `set_ruleset_toml` / `ruleset_info`、设置项 `[race] ruleset`。

- `RuleSet` serde 结构 + `validate()`（错误带字段路径）+ `digest()`；
- 三份内置预设（`f1-2026` / `gt3` / `arcade`），**默认值与现行为完全等价**；
- `RaceControl::new(rules, session)`；`ext/sim` 的 `set_ruleset_toml` / `ruleset_info`；
- 设置项 `[race] ruleset`；
- 验收：切换预设后 `f1` 与 `gt3` 在同一段帧流上产出不同但可解释的罚单；
  默认预设回放结果与 P0 完全一致（黄金测试）。

### P2 · 整数时钟 + 快照（1 天）

> **时钟已落地（2026-12-03）**：`update(&TickFrame)` 只认 tick，内部无 `dt` 累加；
> 秒数一律 `tick / tick_hz` 现算。**剩余**：`snapshot` / `restore`。

- `now_s` → `tick`，所有计时器改 tick；`update(dt)` 保留为薄封装；
- `snapshot` / `restore` + digest 校验；
- 验收：同一帧流按 60/120/240 Hz 调用 `update`，事件序列与 tick 完全一致；
  `restore(snapshot())` 后继续跑 1000 tick，结果与不中断一致。

### P3 · 结构化事件 + HUD 适配（1 天）

- `Event` 去掉文案，`view()` 输出结构化；
- `ext/sim::race_info` 映射新结构；GDScript 侧 `race_state.gd` → 各风格模块；
- i18n 中英补齐；
- 顺手修「两套名次」：`RaceState._rank_cars()` 有比赛时直接读 `view.classification`；
- 验收：`i18n_smoke` 通过；telemetry/gt7 都能显示同一条事件。

### P4 · 罚单生命周期 + 分类（1.5 天）

> **已落地（2026-12-03）**：`PenaltyLedger` + `PenaltyTicket`（pending / served /
> expired / noted）、进站服刑、超期转加时、两种分类模式。**剩余**：`ext/sim` 的
> 限速/油门缩放改读「未服罚单」。

- `PenaltyTicket` 状态机、服刑（DT / StopGo）、超期转罚时；
- `classification` 两种模式，冲线即重排；
- 限速/油门缩放改读「未服罚单」而不是累计秒数；
- 验收：A 先冲线但 +5 s，B 拿 P1；DT 未服 → 结算 +5 s；单测覆盖。

### P5 · 新判定（2 天）

> **crate 内已落地（2026-12-03）**：出界得利（自身节奏做参考 + 出界后 1 秒宽限）、
> 碰撞三类定责（分不清不判）、抢跑、蓝旗去误判（`require_blocking` 只在建档时用）、
> 退赛阈值。**剩余**：真实赛道上的阈值标定。

- 出界得利（`TrackProfile.reference_speed_mps` + 入/出点）；
- 碰撞责任（追尾 / 并线 / 出界返回三类，其余只警告）；
- 抢跑、逆行、不安全放行；
- `retire()` 接线（翻车 / 长时间无位移 / 结构性损坏）；
- 验收：合成圆环赛道切弯得利必罚；蓝旗不再误判正常行驶车。

### P6 · 协议与示例（1 天）

- `Handshake` / `PROTOCOL_VERSION` / `RulesetStamp`；
- `race-control/examples/server_tick.rs`：不依赖 Godot 的最小服务端循环（也是编译期守门人，
  保证 crate 真的不引 Godot）；
- 验收：`cargo build --example server_tick` 通过；digest 不一致时握手拒绝。

### P7 · 工具与回归（1 天）

- `tools/rules-inspect`：读取 TOML，打印生效规则 + 校验错误（和现有 `kn5-inspect` 同风格）；
- 黄金回放 fixtures：`f1` / `gt3` 各一条，CI 里比对事件摘要；
- crate `README.md` 写清楚：模块地图、扩展点、版本升级规则。

合计约 8-9 个工作日。

---

## 10. 版本一致的落地规则（写进 README，进 code review checklist）

1. **同一 commit 出双端**：本地与服务端都依赖仓库内的 `race-control/`，不允许服务端另存一份拷贝；
2. **规则集编进二进制**：`include_str!("../rulesets/gt3.toml")`，避免「装错规则文件」；
   外部覆盖必须显式加载，且 digest 进握手；
3. **行为锁**：任何改动导致黄金回放事件摘要变化，必须在 PR 里说明并重新生成 fixture；
4. **语义化**：改判定逻辑 / 默认规则 → minor；改 API 形状或协议 → major + `PROTOCOL_VERSION`；
   纯重构 → patch；
5. **schema 严格**：`#[serde(deny_unknown_fields)]`，旧服务端遇到新字段直接报错，
   比静默忽略安全；
6. **升级路径**：`RuleSet::migrate(from_schema)` 只做「旧字段名 → 新字段名」的显式映射，
   不做猜测。

---

## 11. 测试策略

| 层 | 内容 |
| --- | --- |
| 单元 | 每个 `rules/*.rs` 一个模块：构造帧序列 → 断言 `Incident` 序列 |
| 判罚 | 同一 `Incident` 在 `f1` / `gt3` / `arcade` 下得到不同 `PenaltyKind`（表驱动） |
| 回放 | `tests/replay.rs` + `fixtures/*.jsonl`：帧流重放 → 事件摘要比对（行为锁） |
| 确定性 | 三种 dt 调用方式产出同一 tick 序列；`restore` 续跑一致 |
| 配置 | 预设全部 `validate()` 通过；畸形 TOML 的报错含字段路径 |
| 端到端 | `probes/race_probe.tscn`（真实 Daytona）跑黄旗/VSC/出界/进站/分类截图 |
| 服务端 | `examples/server_tick.rs` 在 CI 编译，确保无 Godot/Jolt 依赖 |

---

## 12. 风险与取舍

| 风险 | 应对 |
| --- | --- |
| 一次性大重构打断当前开发 | P0 纯搬运、行为不变；P1 默认预设与现行为等价，靠黄金回放兜底 |
| TOML 加依赖、增大 APK | 只解析一次、体量小；若不接受可换 INI 前端（`RuleSource` trait 已留口） |
| 整数 tick 改动面大 | 与 P1 分开提交；先把「同一帧流不同 dt」的测试写出来再改 |
| 规则过于灵活变成「配置地狱」 | 内置三份预设 + `tools/rules-inspect` 打印生效值；只暴露有明确语义的旋钮 |
| 碰撞责任误判 | 第一版只罚三类最确定的，其余只 `Warning`；`min_severity` 可调 |
| 服务端与客户端漂移 | digest 握手 + 黄金回放 + 单一 crate，三重卡口 |
| 未来赛事需要完全不同的赛制（分段/耐力） | 承认边界：新赛制 = 新 `RuleModule` + 新 `SessionConfig` 字段，不是配置能解决的 |

---

## 13. 和现状的关系

- 现有 `race.rs` 的规则量级、状态机骨架、AI 限速联动**全部保留**，只是换 crate、换时钟、
  换配置来源、换事件形状；
- `race-penalties.md` 里的 P0-P2 差距清单仍然有效，本文把它们重新编排进 P1-P5；
- 唯一被推翻的判断是「先在本地把判罚补完，以后再考虑服务端」——正确的是
  **先拆 crate + 定时钟 + 定规则集，再补判定**，否则补完还得返工。
