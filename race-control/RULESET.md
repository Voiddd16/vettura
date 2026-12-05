# 赛规配置规范（RuleSet Schema v1）

> 第一次写赛规包？先看 [`docs/ruleset-bundle.md`](../docs/ruleset-bundle.md)
> （从空文件夹到进游戏能跑的教程），本文是字段参考与求值语义。

本文件是 `race-control/src/ruleset/mod.rs` 的**镜像**：结构体是唯一事实来源，这里是给人看的参考
与升级手册。两者必须同步修改——`race-control/tests/ruleset_schema.rs` 会守住行为。

- 格式：TOML（选型论证见 `docs/plans/race-control.md` §5.0）
- 当前结构版本：[`SCHEMA_VERSION = 1`](src/ruleset/mod.rs)，**第一个落盘格式**
- 内置预设：`rulesets/arcade.toml`、`rulesets/gt3.toml`、`rulesets/f1-2026.toml`

**组织方式：一个 `[event.<id>]` 块 = 一个事件，块名就是事件 id。**
块里依次写「怎么检出（`[event.<id>.detect]`）→ 分几级（`[[event.<id>.stage]]`）→
每级做什么（`[event.<id>.stage.then]`）」。不写某个事件，就是不判它。

---

## 1. 最小可用文件

```toml
schema = 1
id = "my-series"
revision = 1

[event.pit-speeding]           # ← 块名就是事件 id
name = "维修区超速"
[event.pit-speeding.detect]
kind = "pit_speeding"
[[event.pit-speeding.stage]]
[event.pit-speeding.stage.then]
ladder = ["time:5"]
```

只有 `schema` / `id` / `revision` 与每个事件的 `id` / `name` / `detect` / 一个 `stage` 必填。
顶层 `[clock]` / `[pit]` / `[penalty.serving]` / `[result]` 整块可省，省掉取默认值。

---

## 2. 一个事件的四段

| 段 | 位置 | 回答什么问题 |
| --- | --- | --- |
| 身份 | 块名 / `name` / `enabled` | 这是什么事件（块名即 id） |
| 检出 | `[event.detect]`：`kind` + 参数 | **什么时候算发生了**（阈值只写这一次） |
| 作用域 | `[[event.stage]]` 的 `scope` | **哪种比赛里才有这一级**（可留空） |
| 分级 | `[[event.stage]]` 的 `when` | **还要满足什么**（判定组合，可留空） |
| 结果 | `[event.stage.then]` | **判成什么**（亮旗 / 限速 / 指令 / 阶梯） |

蓝旗是这套结构最好的例子：一个事件、两个阶段，`gap_m` 只写一次。

```toml
[event.blue-flag]
name = "被套圈"
[event.blue-flag.detect]
kind = "car_behind_within"
gap_m = 80.0          # 阈值只在这里
laps_ahead = 1
require_blocking = true
blocking_s = 5.0

[[event.blue-flag.stage]]       # 第 1 级：检出即执行
[event.blue-flag.stage.then]
flag = "blue"
order = "give_way"

[[event.blue-flag.stage]]       # 第 2 级：还在挡路 → 罚时
[event.blue-flag.stage.when]
all = ["blocking_long"]
[event.blue-flag.stage.then]
ladder = ["warning", "time:5"]
repeat_after_s = 12.0
```

### 同一件事，不同会话不同后果

这是 `scope` 存在的唯一理由。四轮出界在排位赛是**删掉这一圈**，在正赛才是罚时——
同一个 `detect`，两条带 `scope` 的 stage：

```toml
[event.track-limits.detect]
kind = "off_track"
min_s = 0.12

[[event.track-limits.stage]]        # 排位/练习：出界即删圈，不看得利
[event.track-limits.stage.scope]
session = ["practice", "qualifying"]
[event.track-limits.stage.then]
invalidates_lap = true

[[event.track-limits.stage]]        # 正赛/冲刺：得利才罚
[event.track-limits.stage.scope]
session = ["race", "sprint"]
[event.track-limits.stage.when]
all = ["gained_time"]
[event.track-limits.stage.then]
ladder = ["warning", "time:5", "time:10"]
```

`scope` 是**静态**的（整场不变，取决于「这是什么比赛」），`when` 是**动态**的
（每 tick 重算，取决于「这一瞬间得没得利」）。分开写，是为了让「这条只在排位赛生效」
在文件里一眼可见，而不是混在一堆动态谓词中间让人逐个判断。

---

## 3. 内置预设的事件表（gt3）

这张表就是「什么情况 → 怎么判 → 判成什么」的总览。

| 事件 id | 什么时候发生（detect） | 分级条件（when） | 结果（then） |
| --- | --- | --- | --- |
| `yellow-stopped` | 停住（< 4 m/s）2.5 s | — | 黄旗，限速 40 m/s |
| `yellow-impact` | 重撞（严重度 ≥ 0.55） | — | 黄旗，限速 40 m/s |
| `double-yellow` | 黄旗持续 6 s | — | 双黄 |
| `vsc` | 双黄持续 4 s | — | VSC，25 m/s，最短 12 s，冷却 45 s |
| `red-flag` | 退赛 ≥ 3 辆 | — | 红旗 + 终止 |
| `blue-flag` | 后方 80 m 内有套圈车 | 第 2 级：`blocking_long` | 亮蓝旗 + 让车；超时 `+5 s` |
| `track-limits` | 四轮出界 0.15 s | 排位：无；正赛：`gained_time` | 排位删圈时；正赛阶梯（警告 → +5 → +10），均作废圈 |
| `pit-speeding` | 进站线内超 `[pit] limit_kmh` | — | `+5 s` |
| `pit-unsafe-release` | 与旁车间距 < 3 m 驶出 | — | `+5 s` |
| `contact-rear-end` | 追尾，严重度 ≥ 0.40 | 第 2 级：`other_retired` | `+5 s`；撞退赛 → 停走 10 s |
| `contact-sideswipe` | 并线侧撞 | 同上 | 同上 |
| `contact-rejoin` | 出界返回撞人 | 同上 | 同上 |
| `false-start` | 发车前移动 > 1 m | — | 通过维修区 |

街机预设只有 5 个事件，且全是「只提示」；`false-start` 甚至用 `enabled = false` 留着当模板。
**不判的事件直接不写**——这就是「关掉」的自然写法。

---

## 4. 字段参考

### 顶层

| 块 | 字段 | 单位 | 默认 | 范围 | 说明 |
| --- | --- | --- | --- | --- | --- |
| `[clock]` | `tick_hz` | Hz | 120 | 30..=480 | 固定步进频率，双端必须一致 |
| `[pit]` | `limit_kmh` | km/h | 80.0 | 20..=120 | 维修区限速（AC 惯例用 km/h） |
| `[pit]` | `service_s` | s | 3.0 | 0..=60 | 停稳多久完成换胎/加油 |
| `[pit]` | `box_window` | 比例 | `[0.40, 0.75]` | 0..=1，起点 < 终点 | 车位区间 |
| `[penalty.serving]` | `window_laps` | 圈 | 3 | 0..=20 | 多少圈内服完；0 = 不限期 |
| `[penalty.serving]` | `unserved_extra_s` | s | 5.0 | 0..=60 | 超期未服的额外加时 |
| `[penalty.serving]` | `apply_at_finish` | — | `true` | — | 结算时计入完赛时间；`false` = 罚时只显示、按冲线顺序排名 |
| `[penalty.serving]` | `drive_through_as_time_s` | s | 10.0 | 0..=120 | 没有服刑环节的会话（排位/练习）里，`drive_through` 折算成多少秒 |
| `[result]` | `mode` | — | `"auto"` | `"auto"` / `"corrected_time"` / `"crossing_order"` / `"fastest_lap"` | `auto` 按会话类型选；其余是强制口径 |

### 事件身份

| 字段 | 默认 | 说明 |
| --- | --- | --- |
| 块名 | 必填 | `[event.<id>]` 的 `<id>`：`a-z0-9-_`，1..=32，天然唯一（TOML 不允许重复键） |
| `name` | 必填 | 展示名，≤ 40 字符（HUD/日志用） |
| `enabled` | `true` | `false` = 保留规则但不执行 |

### `[event.detect]`：kind 与参数

必填项缺失、或多写了该 kind 不用的字段，都会报错。

| `kind` | 必填 | 可选 | 含义 |
| --- | --- | --- | --- |
| `stopped` | `speed_mps`, `min_s` | — | 低于速度并持续 |
| `impact` | `severity_at_least` | `hold_s` | 重撞（严重度 0..1） |
| `off_track` | `min_s` | `zones`, `advantage_s` | 四轮出界；`advantage_s` 给 `gained_time` 用 |
| `yellow_sustained` | `min_s` | — | 黄旗持续 |
| `double_yellow_sustained` | `min_s` | — | 双黄持续 |
| `sectors_with_hazard` | `count` | — | 同时有事故的区段数（判据：该区有车停住，`< 4 m/s`，不含维修区与退赛车） |
| `car_behind_within` | `gap_m`, `laps_ahead` | `require_blocking`, `blocking_s` | 后方来车接近；`blocking_s` 给 `blocking_long` 用 |
| `pit_speeding` | — | — | 限速取 `[pit] limit_kmh` |
| `pit_unsafe_release` | `gap_m` | — | 与旁车间距过小 |
| `contact` | `fault`, `min_severity` | — | `fault` = `rear_end` / `sideswipe` / `rejoin` |
| `moved_before_start` | `moved_m` | — | 发车前移动 |
| `retirements_at_least` | `count` | — | 退赛数达到阈值 |
| `lua` | `script` | — | 自定义判定（Lua 逃生舱，见 §3.1） |

`zones`：`"all"`（全程）或 `"authored"`（只用赛道标注区间）。


### 3.1 `kind = "lua"`：自定义判定

固定词表表达不了的判定（带状态、任意组合条件）可以用 Lua 写，但**只替换
「这一 tick 成不成立」这一步**——罚什么仍由 `[[event.stage]]` 决定，所以判罚
依旧可审计、可回放。

```toml
[event.blocking-exit]
name = "维修区出口挡人"
[event.blocking-exit.detect]
kind = "lua"
script = "blocking_exit"          # 脚本里定义的全局函数名
[[event.blocking-exit.stage]]
[event.blocking-exit.stage.then]
ladder = ["warning", "time:5"]
```

```lua
-- config/rulesets/<id>/scripts/exit.lua
function blocking_exit(ctx)
  if ctx.car.in_pit then return false end
  for _, other in ipairs(ctx.others) do
    if other.speed_mps > ctx.car.speed_mps + 5
       and other.progress_m - ctx.car.progress_m < 80 then
      return true
    end
  end
  return false
end
```

`ctx` 字段（**契约**，改名字要同步本文与 `docs/`）：

| 字段 | 含义 |
| --- | --- |
| `tick` / `hz` / `t` | 当前 tick、频率、秒 |
| `flag` | `green` / `yellow` / `double_yellow` / `blue` / `red` |
| `standing_start` | 是否静态发车 |
| `car` | 本车事实（见下） |
| `others` | 其余车，**按 id 升序的数组**（`ipairs` 顺序稳定） |

车事实：`id`、`lap`、`progress_m`（自起跑累计里程，两车相减即间距）、`x`/`z`、
`forward_x`/`forward_z`、`speed_mps`、`lateral_m`、`half_width_m`、`wheels_off`、
`in_pit`、`retired`、`sector`。

**沙箱**（`race-control/src/script.rs`）：

- 只开 `string` / `table` / `math` / `utf8`；`os` / `io` / `package` / `debug` 不打开；
- 抹掉 `load` / `loadfile` / `dofile` / `require` / `collectgarbage`；
- 抹掉 `pairs` / `next`，改用 `keys_sorted(t)` —— Lua 5.4 的表哈希种子按进程
  随机，`pairs` 顺序在两端天然不同，放出去就是一个只在联机时复现的判罚差异；
- `math.random` 换成按 `(tick, car)` 播种的确定性 PRNG，`math.randomseed` 不可用；
- 单次调用最多 20 万条 VM 指令（`ScriptHost::INSTRUCTION_BUDGET`），超了抛错。

**出错策略**（必须二选一，这里选的是前者）：

- **编译/绑定失败** → `RaceControl::new` 直接失败，**开局前**暴露；
- **运行期出错或超预算** → 该脚本**整场停用**，记一条 error（`RaceControl::script_failures`
  由 Godot 侧写进日志），比赛继续。

不选"脚本出错就跳过这一条判定"：那样判罚会静默消失，玩家看到的是"规则莫名其妙
不生效"，而且只在比赛中暴露。

`"authored"` 读的是 `CarFrame.limit_zone`，由 `ext/sim` 按赛道的
`<layout>/data/limit_zones.ini` 填：

```ini
[ZONE_1]
IN=0.120       ; 圈内归一化位置 0..1
OUT=0.185
TEXT=Turn 4 exit
```

`IN > OUT` 表示跨起终点，会被拆成两段。赛道没有这个文件时，必须是 `"all"`；
用 `"authored"` 会在开局时直接失败并给出这条提示（**不会**默默退化成全程或
不判，判罚口径不能靠猜）。

### `[event.stage.scope]`：作用域

不满足作用域的 stage 在当前比赛里**当作不存在**：不执行，也不占「已触发」的槽位。
所以正赛里排在排位专用 stage 之后的那一级，仍然能正常首次触发。

| 字段 | 取值 | 说明 |
| --- | --- | --- |
| `session` | `practice` / `qualifying` / `race` / `sprint` 数组 | 判罚口径；空 = 全部 |
| `kind` | 具体赛制名（`hyperpole` / `feature_race` …，见 §14.4） | 在口径内再收窄；空 = 不限制 |
| `phase` | `vsc` / `vsc_ending` / `red` / `chequered` 数组 | 空 = 全部阶段 |

不复用 `when` 而单开一节，是因为两者的求值时机根本不同：`scope` 整场不变，
`when` 每 tick 重算。混在一起写，「只在排位赛生效」这条会被误读成动态条件。

### `[event.stage.when]`：判定组合

```toml
[event.stage.when]
all = ["gained_time"]           # 全部成立
any = ["blocking", "gave_way"]  # 任一成立
not = ["gave_way"]              # 都不成立
```

平铺列表，**不嵌套、不写表达式**。判定名只能来自固定词表：

| 判定 | 含义 |
| --- | --- |
| `gained_time` | 出界期间净赚到时间（阈值取 `detect.advantage_s`） |
| `blocking` | 正在挡路（横向带重叠、未让线） |
| `blocking_long` | 阻挡已超过阈值时长（阈值取 `detect.blocking_s`） |
| `gave_way` | 已经让开 |
| `other_retired` | 对方退赛 |
| `fault_found` | 接触责任成立 |

同一个判定不能同时出现在 `all` 和 `not`（永远不成立，校验会拒）。

### `[event.stage.then]`：结果

至少写一种；可以同时写多种（例如「亮蓝旗 + 让车指令」）。

| 字段 | 类型 | 说明 |
| --- | --- | --- |
| `flag` | `yellow` / `double_yellow` / `blue` / `red` | 亮旗 |
| `phase` | `vsc` / `vsc_ending` / `red` / `chequered` | 会话阶段 |
| `min_duration_s` / `ending_s` / `cooldown_s` / `earliest_s` | 秒 | 阶段时长控制（VSC 用） |
| `speed_limit_mps` | m/s | 限速。与 `phase` 同时写就是该阶段限速；只写 `flag` 就是该旗的区间限速（多面旗取最慢） |
| `order` | `give_way` / `serve_penalty` | 对车辆的指令 |
| `invalidates_lap` | 布尔 | 作废当前圈 |
| `ladder` | 判罚数组 | 按该事件发生次数依次取用 |
| `ladder_repeat` | 判罚 | 超出阶梯长度后的固定判罚 |
| `window_laps` | 圈 | 违规计数滑动窗口；0 = 整场累计 |
| `repeat_after_s` | 秒 | 同车重复触发的最小间隔 |

---

## 5. 判罚（ladder）语法

| 写法 | 含义 |
| --- | --- |
| `"none"` | 这一档不罚 |
| `"warning"` | 只计数并提示，不加时 |
| `"time:5"` | 加时 5 秒（小数可用 `"time:5.5"`） |
| `"drive_through"` | 通过维修区 |
| `"stop_go:10"` | 维修区停稳 10 秒 |
| `"grid_drop:3"` | 发车格后退 3 位（预留） |
| `"disqualify"` | 取消资格（预留） |

第 n 次同类事件取 `ladder[n-1]`，超出长度用 `ladder_repeat`；`ladder` 只有一项等于「每次都同样判罚」。

**没有服刑环节的会话**（练习/排位）里，`drive_through` 会当场折算成
`[penalty.serving] drive_through_as_time_s`，`stop_go:N` 折算成 `time:N`——
否则那张单永远 pending，成绩表上挂着一个没人执行的处罚。这是兜底：正经做法是
用 `scope.session` 把开服刑单的那一级排除掉。

---

## 6. 版本：三个号各管什么

| 名字 | 在哪 | 什么时候动 |
| --- | --- | --- |
| `SCHEMA_VERSION` | 代码常量（当前 `1`） | **结构**变了：改名、删字段、换单位、改语义 |
| `revision` | 每个规则文件 | **内容**变了：调阈值、改阶梯、增删事件 |
| crate 版本 | `race-control/Cargo.toml` | 代码 API 或默认行为变了 |

一句话：**加字段/加事件不升 schema，改字段才升；调数值不升 schema，升 revision。**

v1 是第一个落盘格式，所以没有 `migrate_0_to_1`；升到 2 时在
`ruleset/` 下新增 `migrate.rs`，接一条 `migrate_1_to_2`（见 §7.4）。

---

## 7. 升级手册

### 7.1 新增字段（最常见）

**不升 schema。**1) 结构体加字段，`Default` 给旧行为等价值；2) 三份预设显式写出；
3) 本文 §4 补一行；4) 跑 `cargo test -p vettura-race-control`。

### 7.2 新增一种事件

**不升 schema。**加 `DetectKind` 变体 + 在 `detect_fields()` 里声明必填/可选，然后就能在规则文件里用了。
预设里加一段注释说明触发条件。

### 7.3 新增一种判定

**不升 schema，但要改代码**：`PREDICATES` 加名字 + 求值器实现。配置只能引用词表里的名字。

### 7.4 字段改名 / 挪块 / 换单位 / 改语义

**升 schema**：`SCHEMA_VERSION += 1`，新增 `migrate_1_to_2`，把旧键搬到新位置（只搬不改语义）。
**不要**用 `#[serde(alias)]` 兼容旧名——那会让旧字段静默通过，`deny_unknown_fields` 就白设了。

### 7.5 升级 checklist

- [ ] `SCHEMA_VERSION` 真的需要变吗？（加字段/事件/判定 → 不需要）
- [ ] 迁移步骤有没有？只做显式映射？
- [ ] §3 事件表、§4 字段表更新了吗？
- [ ] 三份预设更新了吗？
- [ ] 旧文件迁移用例加了吗？
- [ ] `cargo test` + `cargo clippy -- -D warnings` 过了吗？
- [ ] 摘要变化是否符合预期（`name` 不该影响摘要）？

---

## 8. 摘要（digest）

`RuleSet::digest()` 对**语义字段**取 FNV-1a 64：`schema`、`id`、`revision`、
`clock`、`pit`、`penalty`、`result`、`events`（含顺序）。**不含** `name`、注释、排版。

所以：改显示名/注释 → 摘要不变；调阈值、调事件顺序 → 摘要必变。
未来联机时两端 `RulesetStamp` 不一致直接拒绝开局。

**脚本源码也进摘要**（按相对路径排序后追加，`RuleSet::scripts`）。只哈希文本、
不哈希运行期行为：两端同 commit 同源码必然一致。没有脚本的赛规摘要**不变**
（`script::tests::preset_digest_is_stable` 钉住了这一点）。

---

## 9. 校验与报错

`from_toml` 反序列化后立刻校验，一次报全部问题，路径形如
`event[blue-flag].detect.gap_m`：

```
规则集 `gt3` 校验失败：event[blue-flag].detect.gap_m: 90 超出范围 0..=500；
event[x].stage[0].when.all[0]: 未知判定 `gained_tyme`；可用：gained_time, blocking, …
```

只拒「一定是错的」：缺必填参数、多写该 kind 不用的参数、未知判定、空阶梯、
`ladder_repeat` 没有 `ladder`、重复事件 id、`all` 与 `not` 自相矛盾。

---

## 10. 常见错误

| 报错 | 原因 | 怎么改 |
| --- | --- | --- |
| `unknown field 'gap_mm'` | 参数拼错 | 对照 §4 的 kind 参数表 |
| `kind Stopped 不使用这个字段` | 参数放错事件类型 | 检查是不是该用 `car_behind_within` |
| `kind Impact 必填` | 少了必填参数 | 补 `severity_at_least` |
| `未知判定 'gained_tyme'` | 判定名拼错 | 用 §4 的词表名 |
| `至少要给一种结果` | `stage.then` 是空的 | 写 `flag` / `ladder` / `phase` … |
| `事件名只允许小写字母…` | 块名用了大写/空格 | 改成 `[event.blue-flag]` 这种 |
| `schema = 0（或缺少 schema）` | 忘了写 `schema` | 补 `schema = 1` |
| `schema = 2，本程序只支持到 1` | 文件来自更新版本 | 升级程序，别手改数字 |

---

## 11. 与运行时/双端的关系

- 内置预设用 `include_str!` **编进二进制**，不依赖导出时把 `.toml` 打进包
  （Godot 导出是 `all_resources` + 空 `include_filter`，普通 `.toml` 不会进 APK）；
- 自定义赛规从 `user://rulesets/*.toml` 显式加载，加载时同样校验、同样算摘要；
- 客户端与服务端跑同一份 crate、同一份预设 → 摘要必然一致；
  自定义赛规摘要不一致 → 拒绝开局。

---

## 12. 完整示例

完整可运行的文件：[`examples/rulesets/weekend-cup.toml`](examples/rulesets/weekend-cup.toml)，
一段一个事件、逐行注释。`tests/ruleset_schema.rs` 有测试守着它——文档示例不会腐烂。

```bash
cd race-control
cargo run --example ruleset -- examples/rulesets/weekend-cup.toml
id=weekend-cup revision=1 schema=1 digest=#<16 位十六进制>
schema = 1
...
[event.yellow-stopped]
...
```

输出是**生效后的完整规则**（默认值也展开），可以直接和队友的版本 diff。

其他模式：

```bash
cargo run --example ruleset                  # 列出内置预设 + 摘要
cargo run --example ruleset -- broken        # 演示「一次报全部校验问题」
```

### 把需求翻译成事件

| 你想做的事 | 怎么写 |
| --- | --- |
| 改比赛圈数 | 不在赛规里，是 `SessionConfig.total_laps` |
| 出界第一次就罚 5 秒 | `track-limits` 的 `then.ladder = ["time:5"]`，删掉 `when` |
| 出界完全不罚 | 删掉 `track-limits` 事件（直接不写这个块） |
| 蓝旗只看距离（不推荐） | `blue-flag` 的 `detect.require_blocking = false` |
| 维修区限速 60 | `pit.limit_kmh = 60.0` |
| 碰撞一律不判 | 删掉三个 `contact-*` 事件 |
| 只判追尾 | 只保留 `contact-rear-end` |
| 红旗门槛调到 4 辆 | `red-flag` 的 `detect.count = 4` |
| 抢跑罚通过维修区 | `false-start` 的 `then.ladder = ["drive_through"]` |
| 名次按冲线顺序 | `[result] mode = "crossing_order"` |
| 罚时只显示、不改名次 | `[penalty.serving] apply_at_finish = false` + `crossing_order` |
| 换一整套口径 | 复制 `rulesets/gt3.toml`，改 `id` / `revision` 后逐项调 |

## 13. 求值语义（规则是怎么被执行的）

写规则的人不需要读代码，但必须知道下面这几条，否则会写出「以为会罚、其实不罚」的配置。

### 13.1 时间是 tick，不是秒

规则文件里的 `_s` 全是秒，运行时一律换算成 tick（`round(秒 × clock.tick_hz)`）。
**不存在 `dt` 累加**：客户端变帧长和服务端固定 120 Hz 得到同一条时间线。

`tick_hz` 因此是双端一致的硬约束，已进摘要：两端不一致就握手失败。

### 13.2 一个 tick 的顺序

```
ingest  → 阶段机 → 检出 → 分级判定 → 统一执行
```

检出读的是**上一 tick 末**的状态，结果是本 tick 末统一应用的。所以：

- 事件之间不会形成环（`黄旗 → 双黄 → VSC` 每秒只前进一步）；
- 同一 tick 内的事故谁先判谁后判**不影响结果**，配置里挪动事件不会改变判罚。

### 13.3 事故的「一生」

一条事故 = `(事件, 车, 对方车)` 三元组，从检出成立开始，到条件消失结束：

| 阶段 | 何时 |
| --- | --- |
| 建立 | 检出成立**且**满足 `require_blocking`（如果配了） |
| 存活 | 每 tick 刷新度量（不再重复判定 `require_blocking`，所以「让开车」之后还能观察） |
| 关闭 | 检出不再成立 → 撤掉它挂的旗、下的指令 |

`stage` 的触发：

- 第 1 级通常不写 `when`，事故一建立就执行；
- 后续级别每 tick 重新求值，**首次成立时**执行一次；
- 配了 `repeat_after_s` 的级别可以重复执行，间隔就是它——蓝旗「挡满 5 秒罚一次，
  再挡 12 秒再罚一次」就是靠这个。

### 13.4 度量的算法（别猜，就是这几行）

| 度量 | 算法 | 注意 |
| --- | --- | --- |
| `gained_time` | `出界期间跑过的距离 ÷ 出界前自身节奏 − 实际用时` | 用自己的节奏做参考，不需要赛道参考线；出界结束后保留 1 秒，防止「最后一刻切回来」躲罚 |
| `blocking` | 两车半宽之和 > 横向间距 | 只要在对方线上就算，不看速度 |
| `blocking_long` | `blocking` 连续累计 ≥ `detect.blocking_s` | 一旦让开就清零，不累计历史 |
| `gave_way` | 还在窗口内，但已经不在对方线上 | 可用 `not = ["gave_way"]` 豁免 |
| `other_retired` | 碰撞对方已退赛 | 接触事故有 **10 秒观察窗**，期间持续刷新 |
| `fault_found` | 责任判定成立 | 追尾 / 并线 / 出界返回三种，分不清就不判 |

`blocking_s`、`repeat_after_s`、出界收益都按 `tick_hz` 折算，改频率不改变判罚。

### 13.5 罚单的一生

```
issue ──┬─ warning ──────────────→ noted（只计数）
        ├─ time:n ───────────────→ pending（结算时加进完赛时间）
        └─ drive_through / stop_go → pending ──┬─ 进站服完 → served
                                               └─ 超期未服 → expired + 加时
```

- 服刑只在**进站后**判定：罚单开在进站之前才算数（不能就地免疫）；
- 期限 = `issued_lap + penalty.serving.window_laps`，`0` = 不限期；
- 超期后按 `unserved_extra_s` 转成一张加时单，原单标记 `expired`——**改判是加单，不是改单**；
- `apply_at_finish = false` 时加时只显示、不改名次（配合 `crossing_order`）。

### 13.6 名次

| `mode` | 排序依据 | 什么时候用 |
| --- | --- | --- |
| `auto` | 按会话类型选下面两行 | 默认。一份赛规跑完整个比赛周末 |
| `corrected_time` | 完赛时间 + 未服加时 | 正赛 / 冲刺 |
| `crossing_order` | 冲线顺序（罚时只显示） | 街机；或 `apply_at_finish = false` |
| `fastest_lap` | 最快**有效**圈 | 排位 / 练习 |

`auto` 的映射：`practice` / `qualifying` → `fastest_lap`，`race` / `sprint` →
`corrected_time`（若 `apply_at_finish = false` 再退回 `crossing_order`）。

退赛的永远排在最后；没有有效圈的排在有效圈之后；都同分时按累计里程。

HUD **不应该**再按进度自己排一遍——那是两套真相，必然对不上。

## 14. 会话类型：判罚的时间维度

同一件事在不同时刻判罚力度不同，这不是例外，是赛规的常态。最典型的一条：

> 排位赛中四轮出界 → 圈速作废；正赛中四轮出界且得利 → 罚时。

所以「这是什么会话」是判罚的输入，和圈数、发车方式一样属于**会话参数**，
不属于赛规文件：

```rust
SessionConfig {
    kind: SessionKind,
    total_laps: u32,          // 0 = 不限
    duration_s: Option<f64>,  // None = 不限；计时赛到点挥格旗
    standing_start: bool,
}
```

| `kind` | 名次依据（`mode = "auto"`） | 服刑 | 典型判罚 |
| --- | --- | --- | --- |
| `practice` | 最快有效圈 | 无 | 基本只提示 |
| `qualifying` | 最快有效圈 | 无 | 出界删圈、不看是否得利 |
| `race` | 修正时间 | 有 | 阶梯罚时、通过维修区 |
| `sprint` | 修正时间 | 有 | 同正赛 |

一份 `f1-2026.toml` 跑完整个比赛周末，靠的就是 `mode = "auto"` + `scope.session`。

### 14.1 排位赛引发的三条连锁反应

改一个 `kind`，求值器里有三处会跟着变——这就是为什么它不能只是展示字段：

1. **后果**：`scope.session` 把正赛那套阶梯排除掉，只留 `invalidates_lap`；
2. **名次**：`auto` 解析成 `fastest_lap`，榜单按最快圈排；没跑完圈的按里程排；
3. **服刑**：排位赛没有维修区服刑这件事，`drive_through` 当场折算成罚时。

### 14.2 有效圈

`invalidates_lap = true` 只标记「这一圈不算数」，圈时本身照样记下来——
HUD 要能显示「1:23.456（已删除）」，而不是把这一圈藏起来。

由此派生的两条规则：

- `best_lap_s` **只统计有效圈**。否则排位榜第一名可能是一圈已经被删掉的成绩；
- `last_lap_valid` 在 `CarView` 和 `Standing` 上都有，客户端据此加删除线。

### 14.3 什么时候该用 `scope`，什么时候该拆事件

| 需求 | 写法 |
| --- | --- |
| 同一事故，不同会话后果不同 | 一个事件 + 多条带 `scope` 的 stage |
| 同一事故，不同会话**检出条件**也不同 | 拆成两个事件（`track-limits-quali` 之类） |
| 只在某个会话判 | 一个事件 + 一条 `scope.session` 的 stage |
| 某些会话完全不判 | 同上，不写别的 stage |

第二条容易走错：`detect` 是事件级的，`scope` 是 stage 级的。如果排位赛的
`min_s` 要更严，那不是「同一件事的不同后果」，而是「另一个事件定义」——
拆开写反而更清楚，也让 `digest` 的变化能对应到具体改动。

### 14.4 赛制清单（19 种，4 个判罚口径）

`SessionKind` 已经硬编码全部赛制；`SessionClass` 是它们归并出的判罚口径。
配置里 `scope.session` 写**口径**，`scope.kind` 写**具体赛制**。

| 口径 | 赛制（`SessionKind`） | 名次 | 出界 | 服刑 |
| --- | --- | --- | --- | --- |
| `practice` | `practice`（练习）、`warm_up`（热身）、`shakedown`（试车）、`pre_qualifying`（预排位） | 无 | 可删圈 | 无 |
| `qualifying` | `qualifying`（含 Q1-Q3）、`sprint_qualifying`（SQ1-Q3）、`hyperpole`（H1/H2）、`superpole`（单节杆位）、`shootout`（单圈淘汰）、`duel`（1v1） | 最快有效圈 | 删圈，不看得利 | 无 |
| `race` | `race`、`feature_race`（F2 主赛）、`heat`（预赛）、`pre_final`、`semi_final`、`final`、`qualifying_race`（比赛定发车格）、`endurance`（耐力赛） | 完赛时间 | 得利才罚 | 有 |
| `sprint` | `sprint`（F1 / MotoGP / F2） | 完赛时间 | 得利才罚 | 有（无强制进站） |

**边界是刻意划的**：只收「场地赛、多车同场、按圈或按时间跑」的会话。拉力赛段、
直线竞速、漂移、绕桩不进表——它们的「违规」和赛道边界、蓝旗、维修区不是一回事，
塞进来会污染整个模型。要支持它们得另写一个判定器，不是加个枚举值。

同一个口径下的赛制**判罚逐条相同**，差别全在参数：

| 差别 | 该放哪 |
| --- | --- |
| 时长（Q 18 min / SQ 12 min / Hyperpole 10 min） | `SessionConfig.duration_s` |
| 圈数或距离（Sprint 100 km、耐力赛 6h） | `SessionConfig.total_laps` |
| 发车方式（静止 / 滚动） | `SessionConfig.standing_start` |
| 强制进站 | 赛规 `[pit]` 或 `SessionConfig`（待加） |
| 分段淘汰 | 编排层（跨会话的晋级名单） |
| 发车格来源（最快圈 / 上一场 / 倒序） | 编排层（`grid_from`） |

所以「加一种赛制」的正确做法是：**如果它的判罚和现有某个口径一样，加一个
`SessionKind` 变体并归组；如果判罚不一样，才动 `SessionClass`。** 前者十分钟，
后者是整个模型的改动。

### 14.4.1 三层匹配怎么写

```toml
# 所有排位性质的环节（含 SQ / Hyperpole / Shootout）
[event.track-limits.stage.scope]
session = ["qualifying"]

# 只在 Hyperpole 里额外加严（其它排位不变）
[event.blocking.stage.scope]
session = ["qualifying"]
kind = ["hyperpole"]
```

`session` 空 = 全部口径，`kind` 空 = 该口径下全部赛制，两者是**与**关系。
绝大多数场景只写 `session` 就够——写 `kind` 意味着「这条规则只对某个具体赛制生效」，
通常是标定阶段的临时手段，别让它变成常态。

### 14.4.2 名字是闭合的

`scope.session` 只认 4 个口径名，`scope.kind` 只认 19 个赛制名。写别的会在
**加载期**报错，而不是运行时静默不生效：

```
未知判罚口径 `super_sprint`；可用：practice / qualifying / race / sprint。
要限定到某个具体赛制（比如只对 Hyperpole 生效）请写 scope.kind
```

**为什么不做成自由字符串**：

| 理由 | 具体后果 |
| --- | --- |
| 摘要要能比对 | 自由字符串会让「只改了拼写」也算一条新规则，双端握手立刻失败 |
| `scope` 决定「生效与否」 | 写错的后果是这条规则**永远不触发**——静默失败比报错难查一个量级 |
| 第三方规则包会传播 | 一旦能发明词汇，服务端就要跑一门没人验证过的方言 |

**如果确实需要新赛制**（某个国家级赛事的特殊环节）：加一个 `SessionKind` 变体、
在 `class()` 里归组、同步 `ALL` 与 `as_str`，十分钟。前提是它的判罚和现有某个
口径一样——不一样就说明该动 `SessionClass`，那是模型改动，要单独评审。

**如果只是想让这场比赛叫别的名字**：那是**显示名**，不进枚举，也不进摘要。
调用方自己保存并传给 HUD，判罚仍走内置口径。这两件事分开，规则作者既能叫
「周末杯 Super Sprint」，又不会把判罚模型撑破。

### 14.5 当前实现的一个空洞

`race` 与 `sprint` 在求值器里目前**完全等价**：`can_serve_penalty`、`auto` 分类、
所有预设的 `scope` 都是成对写的。保留两个值只是为了配置上能区分（`scope.session =
["race"]` 不含冲刺），并为将来「冲刺赛无强制进站」留钩子。同理 `practice` 与
`qualifying` 只差在配置怎么写，代码路径一致。

### 14.6 计时会话怎么结束

`duration_s` 只做三件事，多一件都不做：

1. **绿旗起算**——`Formation` 的帧不进时钟，编队圈不吃练习赛的时间；
2. **到点挥格旗**——`phase` 变 `Chequered`，事件流里记一条 `Phase`，`checkered()`
   从此为 `true`；红旗期间时钟照走（真赛事的计时器不会因为红旗停表）；
3. **先到先算**——同时写了 `total_laps` 和 `duration_s` 时，谁先到谁结束
   （耐力赛 6 小时或 200 圈）。

`SessionView` 同时给出 `elapsed_s` / `duration_s` / `remaining_s`，HUD 的倒计时
**不需要**自己按 `dt` 累加——那会和判罚用的时钟对不上。

### 14.7 外部提前结束

赛规管不到「转播窗口到了」「天要黑了」「赛道租期结束」。这类结束由调用方决定，
用 `RaceControl::force_checkered()`：挥格旗、记一条 `Phase` 事件，之后和「时间到」
完全一样——名次按**当时**的快照结算，不重新排名。

它幂等，编队圈里调用无效（还没开跑）。红旗期间也可以调：赛道关闭不会等红旗撤掉。
时刻表（什么时候该调）属于 `race-weekend` 的 `[session.window]`，不在赛规里。
