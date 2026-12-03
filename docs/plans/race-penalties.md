# 赛会判罚（Race Control）现状与实施规划

> **已被 [`race-control.md`](race-control.md) 取代。**
> 本文保留价值在于 §1-§2 的现状盘点与差距清单（代码位置、行号仍然有效）；
> §3 之后的本地化改造顺序不再适用——架构设计改为「先拆 crate / 整数时钟 / 规则集」，
> 见新文档 §9 的 P0-P5。

版本：v1.0
日期：2026-12-03
范围：单人对 AI 比赛（`game/drive.tscn`），不含联机

---

## 0. 一句话结论

**判罚的内核已经做了，但只做到「算出来、写进事件流」；玩家在默认 HUD 上看不到，
罚时也不改变名次，碰撞与抢跑完全没有后果。** 现在属于「有规则、没执法」的状态：
`world/src/race.rs` 是一个完整的纯状态机（旗帜 / VSC / 出界 / 进站 / 蓝旗 / 罚时累计），
`ext/sim` 每帧把真实车辆采样喂给它，AI 也确实按限速收油；但结算、呈现和
责任判定三块是空的。

---

## 1. 现在已经有的（代码事实）

| 能力 | 实现位置 | 状态 |
| --- | --- | --- |
| 黄旗 / 双黄 / VSC / 红旗 / 黑白格 | `world/src/race.rs:949-1070`、`:1148-1164` | 可用 |
| 赛道边界：四轮出界 > 0.15 s 记一次，每 3 次 +3 s（之后 +5 s），并作废当前圈 | `race.rs:798-838` | 可用 |
| 维修区超速 +5 s；维修区停稳 3 s 完成换胎/加油 | `race.rs:868-920` | 可用 |
| 蓝旗：后方 90 m 内有套圈车即亮，6 s 警告、14 s 后 +5 s / 每 10 s 再 +5 s | `race.rs:1072-1146` | 可用（判定过激，见 §2.7） |
| 处罚累计 / 事件流 / 名次表 | `race.rs:487-547`、`:696-711` | 可用 |
| 真实采样接线：进度投影、四轮所在表面、进站线投影、碰撞严重度 | `ext/sim/src/world/mod.rs:560-678` | 可用 |
| AI 遵守限速（黄旗 0.72 油门 / VSC 0.55 / 进站 0.35 / 完赛刹停） | `ext/sim/src/world/mod.rs:713-729` | 可用 |
| 出界作废圈同步给 `LapTimer` | `ext/sim/src/world/mod.rs:660-668` | 可用 |
| HUD（仅 telemetry 风格）：旗位条、事件流、名次塔、结果表、`PEN +X.XS` | `game/hud/styles/telemetry/tm_flags.gd:42-45`、`tm_results.gd:42-80` | 可用 |
| 真实赛道探针（未提交） | `probes/race_probe.tscn` / `.gd` | 工作区新文件 |
| 单测 6 个（圈数、三振、黄旗→VSC、进站超速、蓝旗、三车退赛红旗） | `race.rs:1173-1349`，`cargo test --lib race` 全绿 | 可用 |

注意：`world/src/race.rs` 和 `probes/race_probe.*` 目前是 **未提交** 状态
（`git status` 里是 `??`），`ext/sim/src/world/mod.rs`、`game/drive.gd` 是已改未提交。

---

## 2. 缺什么

按「玩家能不能感觉到」排序。

### P0-1 默认 HUD 完全不显示判罚（最致命）

默认风格是 `gt7`（`game/hud/build_manifest.cfg` 的 `default="gt7"`），
而 `game/hud/styles/gt7/` 下 **没有任何模块读取 `state.race`**（全目录 grep
`state.race` / `flag` / `penalty` 为空）。也就是说：黄旗、VSC、蓝旗、`+5S`，
在默认配置下玩家一个都看不见，只有切到 telemetry 才有。用户问「判罚做没做」，
体感答案是「没做」，根因就在这里。

### P0-2 罚时不影响名次

`race.rs:923-935`：跨线瞬间就 `finish_position = finish_order.len() + 1`，
罚时只累加到 `finish_time_s`；`standings()`（`race.rs:495-547`）对已完赛车辆
按 `finish_position` 排序。结果：一辆被 +15 s 的车仍然是 P1，结果表只是
多一列 `+15.0S` 的装饰。真实赛事的时间罚必须重排名次。

### P0-3 没有「服刑」路径

`Penalty` 只有 `reason / seconds / lap / at_s / label`（`race.rs:144-153`），
没有 `served` 状态。罚时只能等终点结算，没有 drive-through（通过维修区）、
stop-go（维修区停 10 s）、也没有「X 圈内不服完则转罚时」的规则。
`penalty_s` 只增不减，HUD 显示的 `PEN` 是历史累计，玩家无法知道还剩多少。

### P0-4 出界判罚与「得利」脱钩

现在只看「四轮出界时长」，不看是否因此赚了时间/位置。0.15 s 门限很松，
3 次才罚 3 s，于是：高速切减速弯（四轮出界 0.1 s × 若干次）净赚；
出界后也不用让回位置。F1/iRacing 的通行做法是「出界 + 得利」才罚，
且给「还位 / 减速让回」窗口。

### P0-5 接触没有任何后果

`race.rs:846-861` 只写一条 `CONTACT · CAR TO CAR` 事件；`impact_severity`
没有进入任何罚则，也没有责任判定（谁撞谁）。玩家把 AI 顶出赛道是零成本，
AI 互撞也是零成本——这在单机对人机对战的公平性上是硬伤。

### P1-6 抢跑未判

`game/drive.gd:370-374` 在倒计时结束后才 `start_race()`；倒计时期间玩家和 AI
输入都被锁（`drive.gd:251-254`、`:410-420`），所以目前「抢跑」物理上不可能发生，
但也意味着没有发车程序（formation lap / 发车格越线 / 跳发）可判。
若以后放开倒计时输入或做滚动发车，需要补。

### P1-7 蓝旗误判

`race.rs:1092-1107` 只判断「后方 90 m 内有高一圈的车」，不判断被套圈车是否
真的挡路（是否在同一横向位置、是否在让线、相对速度是否为正）。
一辆正常跑在自己线上、后方套圈车还在 89 m 外的车，会在 14 s 后白吃 +5 s。
误判比漏判更伤体验。

### P1-8 退赛链路没接

`RaceControl::retire()`（`race.rs:641-655`）除测试外 **没有任何调用方**。
车辆损坏、翻车、卡死都不会进入赛会，于是 `update_finish()` 里
「3 辆退赛 → 红旗」永远不触发。`world` 侧也没有 damage → DNF 的判定。

### P1-9 其他未判

- 维修区不安全放行（与另一辆车并排驶出）；
- 逆行（`LapTimer` 只作废圈，不出罚单）；
- 切维修区 / 从维修区外绕过着色线；
- 黄旗区段超速（现在只是 AI 自己收油，玩家超速不罚）。

### P2-10 两套名次

HUD 的 `RaceState._rank_cars()`（`game/hud/shared/race_state.gd:235-247`）
用「圈数 + 进度」自己排序，完全不读 `race.standings`。于是引擎判罚出的名次
和 HUD 显示的名次是两套并行真相，任何一次罚时/退赛都会让两边对不上。

### P2-11 AI 不会服罚、不会让蓝旗

AI 的限速只体现在油门缩放；被套圈时不会主动让线，吃罚时也不痛不痒
（因为名次不重排）。要让判罚对 AI 有效，必须有 §3.3 的分类重排。

### P2-12 判罚强度不可配

`RaceConfig`（`race.rs:155-185`）只有 `track_limits / blue_flags / vsc` 开关，
没有阈值、罚时长度、是否启用接触判罚等。街机玩家和拟真玩家需要两套。

### P2-13 文案未 i18n

事件文案全是硬编码英文大写（`"TRACK LIMITS +3S"`），没走 `game/i18n/i18n.gd`，
违反 AGENTS.md 的 UI 文案约定。

---

## 3. 设计

原则：**判罚是本地权威、玩家与 AI 同一套规则、宁可漏判不可误判。**
不引入服务器，所有状态留在 `RaceControl` 内，HUD 只读快照。

### 3.1 处罚模型

```rust
pub enum PenaltyKind {
    Warning,              // 不计时，仅提示 + 累计计数
    Time(f32),            // 终点/结算加时
    DriveThrough,         // 下一次经过维修区即消费
    StopGo(f32),          // 维修区车位停稳 N 秒
}

pub struct Penalty {
    pub car: usize,
    pub reason: PenaltyReason,   // TrackLimits / Contact / BlueFlag / PitSpeeding / FalseStart
    pub kind: PenaltyKind,
    pub issued_lap: u32,
    pub deadline_lap: u32,       // 超过则自动转 Time
    pub served: bool,
    pub at_s: f32,
}
```

- `CarRaceStatus` 增加 `pending: Option<PenaltyKind>`、`pending_label: String`、
  `served_s / unserved_s`，让 HUD 能显示「还剩 3 圈内进站服罚」。
- `penalty_s` 改为「已结算的净罚时」，历史累计另存 `penalty_history_s`，
  避免 HUD 上的数字只涨不清。

### 3.2 出界：从「计数」改成「判得利」

`CarFrame` 增加两个字段（`ext/sim` 侧算好）：

- `off_since_progress`：本次四轮出界的入点进度；
- `rejoin_progress`：四轮重新上路的进度；
- `time_gain_s`：出界区间相对「AI 线参考速度」的时间差（用 `AiSpline` 在
  入点/出点的距离除以参考速度，减去实际耗时）。

规则：

1. 出界 < 0.1 s 且未得利 → 不记（保留现有宽容度）；
2. 出界且 `time_gain_s > 0.3` → 立即 `Warning` + 要求「3 s 内让回位置」；
   3 s 内没有让回（进度回到入点之前）→ `Time(5.0)`；
3. 连续 3 次 `Warning`（任意原因）→ 升 `DriveThrough`；
4. 出界但明显减速让回 → 只记 `Warning`，不罚时。

这套规则的关键是把「位置/时间」作为判据，而不是「次数」，否则玩家只会
把切弯控制在 0.14 s。

### 3.3 结算：`classify()`

在 `checkered` 之后、进入 `Finished` 之前跑一次：

```
score = finish_time_s + sum(unserved Time penalties)
按 (finished, score) 排序 → 重排 finish_position
```

- 未完赛车辆按圈数 + 进度排在后面（现状已如此）；
- 退赛车辆固定末尾；
- `standings()` 改为读缓存好的 `classification: Vec<usize>`，不再每次现算；
- HUD 的 `_rank_cars()` 改为优先读 `race.standings`（有 race 时用引擎口径，
  自由驾驶时退回进度口径），消灭两套真相。

### 3.4 接触责任（简化但可解释）

输入已有：`ImpactEvent { a, b, severity }` + 两车速度/朝向/是否在赛道内。

判定顺序（先判先得，避免重复罚）：

1. `severity < 0.35` → 不罚（擦碰）；
2. A 在后、B 在前、A 的速度矢量指向 B → A 全责（追尾）；
3. 两车横向重叠且都在赛道内、相对横向速度大 → 并线方（横向速度朝向对方）全责；
4. 一方四轮出界后返回赛道撞到正常行驶车辆 → 返回方全责；
5. 其余 → 各 `Warning` 一次，不罚时。

输出：全责方 `Time(5.0)`；造成对方退赛 → `StopGo(10.0)`。
AI 与玩家完全对称。

### 3.5 服刑

- `DriveThrough`：车辆进入进站线且通过整条线（`pit_progress >= 1.0`）→ `served`；
- `StopGo(n)`：在 pit box 区间停稳累计 n 秒（复用现有 `pit_service_s` 计时器，
  但独立计数，不顺带换胎）→ `served`；
- 超过 `deadline_lap`（默认 3 圈）未服 → 转 `Time(n + 5.0)`；
- 结算时只累加未服的 `Time`。

### 3.6 HUD

- **GT7（默认）**：新增 `hud_flags.gd`（顶部旗色条 + 黄/蓝/VSC 文字）与
  `hud_penalty.gd`（右上 `+5S TRACK LIMITS` / `DRIVE-THROUGH`，带剩余圈数）。
  GT7 已有模块化框架（`hud_module.gd`），加两个模块即可，不动布局逻辑。
- **telemetry**：`tm_flags.gd` 的 `PEN` 改为显示「未服罚时 + 原因」，
  结果表按 `classify()` 顺序、加一列「罚时原因」。
- **classic**：至少显示旗色（一个色块即可）。
- 文案全部走 `I18n.t("赛道边界 +%sS", [...])`，中英同步补 `i18n.gd`。

### 3.7 配置

```ini
[race]
penalties=strict    ; off | lenient | strict
```

映射：

| 预设 | 出界 | 接触 | 蓝旗 | 服刑 |
| --- | --- | --- | --- | --- |
| off | 关 | 关 | 关 | — |
| lenient | 只警告，不罚时 | 只警告 | 关 | 终点结算 |
| strict | 得利即罚 + 三振升 DT | 全责 +5 s | 阻挡才罚 | DT/StopGo 必须服 |

---

## 4. 分阶段实施

每个阶段独立可提交、可回滚，按顺序做。

### 阶段 0 · 让已有能力可见（半天）

- 提交现有 `world/src/race.rs`、`ext/sim` 接线、`probes/race_probe.*`；
- GT7 HUD 加 `hud_flags.gd` + `hud_penalty.gd`，读 `state.race`；
- 验收：默认风格跑 `drive.tscn`，停车 3 s 能看到黄旗；出界 3 次能看到 `PEN`。

### 阶段 1 · 结算与分类（1 天）

- `PenaltyKind` + `classify()` + `standings()` 读分类缓存；
- HUD 结果表与名次塔改读引擎口径；
- 单测：两车同圈，A 先跨线但 +5 s，B 应 P1。

### 阶段 2 · 出界得利（1-2 天）

- `CarFrame` 加出界入点/出点/时间增益；
- 规则 §3.2；`Warning → Time(5) → DriveThrough` 升档；
- 单测：合成圆环赛道，从线上切到内侧 20 m 跑过弯心，应判得利并罚时。

### 阶段 3 · 接触责任 + 蓝旗收紧（1-2 天）

- `ImpactEvent` → 责任判定（§3.4），全责罚时；
- 蓝旗增加「同横向带 + 相对速度 > 0 + 未让线」条件，去掉纯距离误判；
- `retire()` 接线：车辆翻车/长时间无位移/结构损坏 → 退赛，红旗可触发。

### 阶段 4 · 服刑（1 天）

- DriveThrough / StopGo 的服刑与超期转罚时；
- HUD 显示「剩余几圈服罚」，进站时提示「服刑中」；
- 单测：DT 未服 → 结算自动 +5 s。

### 阶段 5 · 配置、i18n、回归（1 天）

- `[race] penalties` 三档预设；
- 全部判罚文案 i18n；
- 扩展 `probes/race_probe` 为多场景冒烟（黄旗 / 出界 / 进站超速 / 终点分类），
  `game/drive_smoke.tscn` 加一条「跑完 1 圈后 race_info 有 standings」断言。

总计约 6-8 个工作日。

---

## 5. 测试计划

| 层 | 内容 |
| --- | --- |
| `race.rs` 单测 | 分类重排、得利判定、DT 服刑、接触责任、蓝旗误判回归、抢跑（若启用） |
| `probes/race_probe` | 真车 + Daytona：黄旗/VSC（已有）、出界三振、进站超速、终点分类截图 |
| `game/drive_smoke` | 1 圈短赛：`race_info` 的 `standings` 长度 = 车辆数，`phase` 最终 `CHEQUERED` |
| 手动 | 真实赛道各跑 3 圈，检查默认 GT7 HUD 旗色/罚时可见、AI 吃罚后名次下降 |

性能：`standings()` 目前每帧被 `car_status()` 调用一次，分类缓存后改为
「变更时重算 + 0.1 s 节流」；蓝旗 O(n²) 在 ≤8 辆车时可接受，保持现状。

---

## 6. 风险与取舍

1. **误判 > 漏判**：接触责任必然是启发式。第一版只罚「追尾 + 出界返回撞人」
   两类最确定的，其余只警告；宁可少罚，不要冤判。
2. **单机本地权威**：判罚结果只影响本地名次与 HUD，不存在作弊问题；
   将来联机时这套 `RaceControl` 直接搬到服务端，`CarFrame` 换网络采样即可
   （模块文档已按这个前提设计）。
3. **AI 公平性**：AI 的圈速来自纯追踪控制器，切弯能力弱于玩家；
   对它启用同样的判罚不会让它更慢，但能让「玩家撞 AI 无成本」这个问题消失。
4. **不要引入安全车实体**：VSC 是限速不是实体车，判罚体系也不该依赖
   Safety Car 的物理存在，否则赛道侧要新增车辆与调度，成本翻倍。
5. **罚时显示口径**：玩家最容易困惑的是「为什么我 P1 却显示 P2」。
   §3.3 的分类重排必须在冲线瞬间就做，而不是等结算页——否则又是一次体验事故。
