# 比赛周末清单规范

> 第一次写周末清单？先看 [`docs/rules/weekend-planning.md`](../docs/rules/weekend-planning.md)
> （从空文件到跑起来的教程），本文是字段全表与时序规则。

本文件是 `race-weekend/src/plan.rs` 的**镜像**：结构体是唯一事实来源，这里是给人看的
参考。两者必须同步改——`race-weekend/tests/weekend.rs` 会守住行为。

## 1. 最小可用清单

```toml
schema = 1
id = "my-weekend"
revision = 1
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"

[[session]]
id = "r"
kind = "race"
laps = 20
grid = "q"
```

三行就够跑一节；`grid` 省略时默认取上一节的结果，第一节退回报名顺序。

## 2. 一节回答三件事

| 问题 | 字段 | 例子 |
| --- | --- | --- |
| 这是什么环节 | `kind` | `qualifying` / `race` / `heat` / `hyperpole` |
| 跑多久 | `laps` / `duration_s` / `segment` | `laps = 57`、`duration_s = 1080` |
| 谁先发车 | `grid` | `"qualifying"`、`{ from = "race-1", reverse = 10 }` |

**判罚不在这里**。`kind` 决定判罚口径（排位删圈、正赛罚时），具体阈值和阶梯在
`race-control` 的赛规文件里。清单和赛规各自有版本号，互不牵连。

## 3. 字段参考

### 顶层

| 字段 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- |
| `schema` | 是 | — | 结构版本，只增不改 |
| `id` | 是 | — | `a-z0-9-_`，进摘要，联机握手用 |
| `revision` | 是 | — | 内容版本：改圈数、换赛制都要加 |
| `name` | 否 | `""` | 展示名，**不进摘要** |
| `ruleset` | 是 | — | 默认赛规 id（`race-control` 的预设键） |
| `session` | 是 | `[]` | 按顺序执行的节 |

### `[[session]]`

| 字段 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- |
| `id` | 是 | — | 清单内唯一；`grid` 用它引用 |
| `name` | 否 | 按 `kind` | 展示名，不进摘要 |
| `kind` | 是 | — | 19 种赛制之一，见 `race-control/RULESET.md` §14.4 |
| `ruleset` | 否 | 顶层值 | 单节换赛规 |
| `laps` | 否 | — | 圈数 |
| `duration_s` | 否 | — | 时长（秒），计时类会话用 |
| `grid` | 否 | `"previous"` | 发车格来源 |
| `standing_start` | 否 | `true` | 静止发车；`false` = 滚动，不判抢跑 |
| `segment` | 否 | `[]` | 分段，空 = 单段 |
| `start` | 否 | 立即可开 | 开赛时机（下界），见 §5 |
| `window` | 否 | 无上界 | 结束上界，见 §5.6 |

`laps` 和 `duration_s` 都不写表示「不限」——练习赛常这样。分段会话的时长写在段上，
节上不用再写。

### `[[session.segment]]`

| 字段 | 必填 | 说明 |
| --- | --- | --- |
| `laps` / `duration_s` | 否 | 本段的长度；不写就沿用节上的值 |
| `advance` | 中间段必填 | 前 N 名晋级下一段；**最后一段不能写** |

## 4. 发车格

三种写法：

```toml
grid = "previous"          # 上一节的结果（默认；第一节退回报名顺序）
grid = "entry"             # 报名顺序，不看任何结果
grid = "qualifying"        # 指定某一节的结果
```

倒序（F2 / BTCC / GTWC 第二回合）：

```toml
grid = { from = "race-1", reverse = 10 }
```

规则是**只翻前 N 名**：前 10 名倒过来，第 11 名起保持原顺序。`reverse` 超过车数时
全部倒序，不会报错——短车队也照样能跑。

引用必须是**已经跑完**的节。指向后面的节会在加载期报错：

```
session[r1].grid: grid 只能引用已经跑完的节，`r2` 排在当前节之后
```

## 5. 时刻表：开赛时机与窗口

一节什么时候能开、什么时候必须结束，由 `[session.start]` 和 `[session.window]`
两个子表决定。前者是**下界**，后者是**上界**：

```toml
[[session]]
id = "race"
kind = "race"
laps = 57
grid = "qualifying"

[session.start]
after_s = 900                     # 排位结束后至少 15 分钟
at = "2026-12-05T14:00:00+08:00"  # 且不早于这个绝对时刻

[session.window]
close = "2026-12-05T16:00:00+08:00"   # 16:00 前必须结束
```

### 5.1 开赛：两个下界取较晚

| 写法 | 含义 | 典型场景 |
| --- | --- | --- |
| 都不写 | 上一节一结算就开 | 本地快速跑，内置清单都是这样 |
| `after_s = N` | 距上一节**结算**至少 N 秒 | 排位后给 15 分钟换胎/调整 |
| `at = "..."` | 不早于某个绝对时刻 | 「周六 14:00 准时开赛」 |
| 两个都写 | 取**较晚**的那个 | 预约 14:00，但排位拖了就顺延 |

"取较晚" 是有意的：真实赛程里正赛预约 14:00，前面排位拖了 10 分钟，正赛跟着
顺延到 14:10；反过来排位提前结束，也不会在 14:00 之前开赛。

### 5.2 `at` 必须带时区

`at` 写成 RFC3339，**末尾必须有 `Z` 或 `±HH:MM`**：

```toml
at = "2026-12-05T14:00:00+08:00"   # 东八区 14:00
at = "2026-12-05T06:00:00Z"        # 同一个时刻，另一种写法
```

不带时区会被拒绝——「14:00」在东京和柏林不是一个时刻，赛程不能靠猜。
两种写法解析成同一个整数，摘要也一致，不会因为换了个写法就握手失败。

程序生成清单时也可以直接写整数（Unix 秒），省一次格式化：

```toml
at = 1796450400
```

`at` 落在 2000 年之前或 2100 年之后会被拒绝，多半是把毫秒当成了秒。

### 5.3 基准是「上一节整节结算」

`after_s` 从上一节**整节**结束算起，不是从上一段：

```text
Q1 ──► Q2 ──► Q3 ──── 10 分钟 ────► 正赛
      └─ 段的推进不改基准 ─┘
```

所以时间约束只能写在节上，写进分段会话会直接报错——「Q2 结束到 Q3 之间等
10 分钟」在真实赛程里不存在。

第一节没有上一节，它的 `after_s` 以**周末开始**为基准：「9:00 开工，留 10 分钟
热身再跑 FP1」可以写成 `after_s = 600`，配合 `at` 表达「不早于 9:00」。

### 5.4 谁来读这个时间

`Runner` 只负责算出一个时刻，**不读系统时钟**——那样不可测，双端也会不一致。

```rust
let mut run = Runner::new_at(plan, entries, now_unix())?;

run.finish_view_at(&view, now_unix())?;   // 记下本节结束时刻
run.advance()?.unwrap();

run.opens_at();        // Some(1796450400) 或 None
run.opens_in(now);     // 还有多少秒
run.is_open(now);      // 现在能不能开
```

`advance()` 会在没到点时返回错误（`WeekendRun` 那层是 `false`），调用方忘了看表
也不会提前发车。

### 5.5 联机：服务端说了算

`after_s` 的基准是「上一节结束」，而每台机器看到的结束时刻差几百毫秒到几十秒。
不统一就会出现「有人已经发车、有人还在倒计时」。所以联机时**服务端算一次，
广播出去**：

```rust
run.set_opens_at(Some(server_unix));   // 客户端照抄服务端的值
```

`Client` 侧只拿它算倒计时，不自己推。`advance()` 进入下一节时会清掉覆盖值，
由服务端重新给——不会把上一节的时间带到下一节。

Godot 侧对应 `WorldBody.set_weekend_opens_at(unix)`（`0` = 取消覆盖）与
`weekend_opens_in()`（`-1` = 无约束）；`race_info.weekend` 里同时带
`opens_at`（绝对时刻）和 `opens_in`（相对现在的秒数），HUD 只读后者。

### 5.6 窗口：到点就结束

`close` 是「这一节最晚什么时候必须结束」——转播窗口、日落、赛道租期到了都算。

```toml
[session.window]
close = "2026-12-05T16:00:00+08:00"
```

到点由赛会**挥格旗**，按当时的名次结算，不是「重新排名」。这也是真实赛事的
做法：转播切走、天黑了、赛道要关，比赛就提前结束。

- 只在**整节**上写，分段会话会报错——Q1/Q2/Q3 是连着跑的，不存在「Q2 到点
  结束但 Q3 继续」；
- 和 `start.at` 一起写时，`close` 必须晚于 `at`，否则窗口为空、直接拒绝；
- 没写 `close` 就是「想跑多久跑多久」，`closes_at()` 返回 `None`；
- `RaceControl::force_checkered()` 是执行者。它幂等，编队圈里调用无效——还没
  开跑，结束没有意义。

客户端每帧问一次 `window_closed(now)`，到点就调 `force_checkered()`；之后照常走
「格旗 → 结算 → 换节」的流程，不需要特殊分支。

## 6. 分段晋级

排位赛的三段淘汰写在这里：

```toml
[[session]]
id = "qualifying"
kind = "qualifying"

[[session.segment]]
duration_s = 1080      # Q1
advance = 15           # 前 15 进 Q2

[[session.segment]]
duration_s = 900       # Q2
advance = 10           # 前 10 进 Q3

[[session.segment]]
duration_s = 720       # Q3
```

`advance` 是**上限**，不是硬性要求：4 台车跑这份清单时，15 进 Q2 等于「全都进」，
程序不会报错——本地单机最多 6 台车，用大场次的清单不该被挡住。真正需要拦住的是
「中间段没写 `advance`」「`advance` 没有逐段递减」这类配置错误（见 §7）。

运行时分三步：

1. `begin()` → 第 1 段，参赛 20 台；
2. `finish(结果)` → `NextSegment`，下一段参赛收窄到 `min(advance, 车数)`；
3. 最后一段 `finish` → `NextSession`，**合并成完整榜单**。

合并顺序是「后面一段排前面」：Q3 的 10 台占 1-10，Q2 淘汰的 5 台按 Q2 成绩占 11-15，
Q1 淘汰的占 16-20。所以正赛发车格仍然是 20 台，不是 10 台。

## 7. 校验清单

加载期一次报**全部**问题，不是遇到第一条就停：

| 检查 | 报错示例 |
| --- | --- |
| `id` 格式与唯一 | `session[r].id: 重复了` |
| `ruleset` 必须是已知预设 | `ruleset: 未知赛规 \`f9\`；可用：arcade / gt3 / f1-2026` |
| `grid` 只能引用在前的节 | `grid 只能引用已经跑完的节` |
| 中间段必须有 `advance` | `segment[0].advance: 中间段必须写晋级人数` |
| 最后一段不能有 `advance` | `segment[2].advance: 最后一段不该有晋级` |
| `advance` 必须递减 | `segment[1].advance: 必须比上一段少（10 >= 10）` |
| 最多 5 段 | `segment: 最多 5 段` |
| `advance` ≤ 参赛车数 | `segment[0].advance: 20 超过了参赛车数 10` |

最后一条在 `Weekend::new` 时检查，因为清单本身不知道有多少台车。

## 8. 版本与摘要

三个号各管一件事：

| 号 | 位置 | 什么时候动 |
| --- | --- | --- |
| `SCHEMA_VERSION` | `src/plan.rs` | 结构变了（改名、删字段、换语义） |
| `revision` | 清单文件 | 内容变了（改圈数、换赛制、改发车格） |
| crate 版本 | `Cargo.toml` | API 或默认行为变了 |

`digest()` 覆盖语义字段，**排除 `name`**：改展示名、改缩进、改注释都不变；改一个
圈数必变。联机时它和赛规的 `RulesetStamp.digest` 一起进握手——**规则一致但赛程
不一致，同样不能开局**。

## 9. 与 `race-control` 的分工

```
WeekendPlan（本 crate）      这一周跑哪些节、谁先发车
      │  SessionSetup
      ▼
SessionConfig + RuleSet     这一节按什么判
      │  TickFrame
      ▼
RaceControl                 tick 状态机 → RaceView
      │  SessionOutcome::from_view
      ▼
Weekend::finish             登记结果、收窄、推进
```

边界很硬：本 crate **不判罚、不算圈速、不碰物理**。`SessionOutcome` 里的名次直接
抄 `RaceView` 的 `position`——HUD 和编排不再各算一遍。

### 9.1 客户端接的是 `Runner`，不是 `Weekend`

`Weekend` 是纯状态机，它不记得「正在跑的是哪一节」。`Runner` 补上这一层，
把「开工 → 跑 → 交结果 → 推进」收成四个方法：

```rust
let mut run = Runner::from_preset("f1-standard", entries)?;
let setup = run.setup().clone();          // 这一节的 SessionConfig / 发车格

let mut control = RaceControl::new(RuleSet::preset(&setup.ruleset)?, setup.config)?;
// …每个 tick 喂 TickFrame…

run.finish_view(&control.view())?;        // 冲线：登记结果，节 id / 段号自动带上
match run.advance()? {                    // 下一段 / 下一节 / None = 周末结束
    Some(next) => control = RaceControl::new(rule(next.ruleset)?, next.config)?,
    None => {}
}
```

`finish_view` 只认 `RaceView`，不认「名次表」——少一层转换就少一处对不上的可能。
重复结算、没结算就推进都会报错（不是静默推进两次）。

`Runner::status()` 是给 UI / 联机广播的结构化进度：第几节 / 共几节、第几段、
下一节是谁、`ready` / `complete`。**文案不在这里**，客户端自己拼。

## 10. 联机

- 两端加载同一份清单 + 同一份赛规 → 两个摘要必然一致；
- 会话推进只依赖 `SessionOutcome`（名次表），不依赖时间、不依赖本地状态；
- 服务端权威：客户端只报结果，权威按同一份清单推进，再把「下一节 / 下一段」广播；
- `begin()` 是**幂等**的：重连、重试、同一段多调一次，返回同一份配置，不会把流程
  推进两次。

### 10.1 断线重连：快照

服务端推进到一半掉线时，把 `Weekend::snapshot()` 落库，重连时
`Weekend::restore(plan, snapshot)` 恢复：

```rust
let saved = weekend.snapshot();            // serde，可直接 JSON / 数据库
// …重启 / 换机…
let mut weekend = Weekend::restore(plan, saved)?;
```

快照只存**编排状态**（cursor、每节的段号/晋级名单/各段结果），不存比赛中的圈速。
`restore` 会核对三件事，任一条不满足就拒绝：

| 检查 | 不通过说明 |
| --- | --- |
| `digest` == `plan.digest()` | 不是同一份赛程（改过圈数/赛制/发车格） |
| 节数与 id 逐个对齐 | 清单被换过 |
| `history.len() == segment`、`cursor` 与状态一致 | 快照本身坏了 |

半个周末比没有周末更难查，所以宁可拒绝恢复。

## 11. 内置清单

| id | 内容 | 覆盖的赛制 |
| --- | --- | --- |
| `f1-standard` | 三节练习 → 排位三段 → 正赛 | `practice` / `qualifying` / `race` |
| `f1-sprint` | 一节练习 → 冲刺排位 → 冲刺 → 排位 → 正赛 | `sprint_qualifying` / `sprint` |
| `gt3-double` | 两节练习 → 排位 → 两回合（第二回合前 10 倒序） | 倒序发车 |
| `kart-club` | 练习 → 计时排位 → 预赛 → 半决赛前一轮 → 决赛 | `heat` / `pre_final` / `final` |

四份都用 `include_str!` 编进二进制——`.toml` 不会进 APK，而且同 commit 的双端摘要
必然一致。

自定义清单放 `user://weekends/<id>.toml`：`WorldBody.weekend_plans()` 会把内置和
自定义一起列出来，`set_weekend(id)` 先查内置再查目录。id 只允许字母/数字/`-`/`_`，
避免路径穿越；「内置优先」保证同一个 id 不会被用户文件顶掉。

## 12. 分发：导入、导出、服务端同步

一份清单是**内容寻址**的：`id + revision + digest`。谁写的、从哪来都不重要，
只要这三样一致，两端跑的就是同一份赛程。客户端侧对应这几个接口（都在 `WorldBody`）：

| 接口 | 用途 |
| --- | --- |
| `weekend_plans()` | 内置 + `user://weekends/*.toml`，设置页下拉用 |
| `weekend_stamp(id)` | `{schema, id, revision, digest, name}`，`digest` 是 16 位十六进制字符串 |
| `weekend_toml(id)` | 原始 TOML（内置保留注释），发给别人 / 上传服务端 |
| `import_weekend(path)` | 从文件导入（`FileDialog` 给的绝对路径、`res://`、`user://` 都行） |
| `install_weekend_toml(text, digest)` | 服务端下发；`digest` 空 = 不比对 |
| `delete_weekend(id)` | 删自定义清单；内置删不掉 |

### 12.1 三条硬规则

1. **内置 id 不能覆盖**——`f1-standard` 这类名字和客户端版本绑定，被用户文件顶掉会让
   双端摘要静默漂移。要改就改 `id` 再存。
2. **给了摘要就必须一致**——`digest` 覆盖圈数、赛制、发车格、分段这些语义字段。
   对不上说明内容被改过或版本不同，直接拒绝，而不是开局后判罚对不上。
3. **校验失败不落盘**——先 `WeekendPlan::from_toml`（含全部语义校验），再写文件。
   不会留下半个坏清单。

### 12.2 服务端同步的流程

```text
服务端                                   客户端
  │  WeekendStamp{id, revision, digest}     │
  │ ──────────────────────────────────────► │
  │  toml（整份，不是摘要）                  │
  │ ──────────────────────────────────────► │ install_weekend_toml(toml, digest)
  │                                         │   ├─ 校验 + 比摘要
  │                                         │   └─ 落 user://weekends/<id>.toml
  │                                         │ weekend_stamp(id) 复核
  │                                         │ set_weekend(id) → start_weekend()
```

握手失败要能说清是**规则**不一致还是**赛程**不一致——两个摘要分开比，报错分开写
（见 `race-control-multiplayer.md` 的结论）。

### 12.3 本地文件示例

把 `weekend_toml("gt3-double")` 的内容存成 `my-cup.toml`，改个 id 和圈数，
放进 `user://weekends/`（或从设置页导入），它就和内置清单一样出现在下拉里。

```toml
schema = 1
id = "my-cup"
revision = 1
name = "我的杯赛"
ruleset = "gt3"

[[session]]
id = "q"
kind = "qualifying"
duration_s = 600

[[session]]
id = "r"
kind = "race"
laps = 12
grid = "q"
```
