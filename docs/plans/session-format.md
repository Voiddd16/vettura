# 按赛制的可配置会话参数（Session Format）

版本：v1.1
日期：2026-12-04
状态：**实现中**——P0/P1/P2a/P2c 已落地，P2b 部分落地（见 §11）

v1.1：加入实现进度与已知降级点（§11）。设计结论不变。
范围：给不同赛制配不同的会话参数；不含积分与锦标赛

v1.0：确认 §9 的三项建议——pit_lane 选 C、parc fermé 选 A（硬锁）、
无 `setup.ini` 选 A 起步（C 作后续增强）；默认时长为现实赛事的 25%。
此前 v0.2~v0.7 的修正记录见文末 §10。

完整决策清单：
- **车辆设置 = 底盘调校**：倾角、束角、减震阻尼、弹簧、防倾杆、胎压、轮胎选择等，
  **不是** `grip_scale` 这类车辆参数，也不是选车涂装；
- **可调项从车辆模组读取**，不硬编码字段表——模组 `data.acd` 里的 `setup.ini`
  是权威声明；
- **编队圈 = 真实跑一圈**，不是只在 HUD 显示阶段；
- **静态发车 / 动态发车可配**，与编队圈独立组合；
- **围场在排位赛「车驶出车库、驶上赛道」那一刻锁定**，不是排位结束才锁；
- **"出库"用赛道模组已有的维修区数据判定**，不新建车库页面：
  从维修区（`pit_lane.ai` 覆盖区域）起步，或出现在赛道上，就算驶出车库；
- **默认时长 = 现实赛事的 25%**，圈数按目标时长反推（§4.0）；
- **`pit_lane` 起步**：做放出、不做强制交汇让路（§9.1 选项 C）；
- **parc fermé**：硬锁，不进判罚账本（§9.2 选项 A）；
- **无 `setup.ini` 的车**：返回空表（§9.3 选项 A）。

## 0. 一句话

把「这一节怎么跑」从散落的字段收敛成一份**赛制方案**：按 `kind` 给默认值，
清单只写覆盖；判罚仍归赛规，车况跨节流转单列一层。

## 1. 现状盘点

| 类别 | 已有 | 缺口 |
| --- | --- | --- |
| 会话长度 | `laps` / `duration_s` / 两者「先到先算」/ `window.close` | 按赛制默认值、最短有效圈数、目标时间+1圈 |
| 发车起步 | `grid` 来源与倒序、`standing_start` 抢跑开关 | 编队圈只有空 phase，没有真实流程；暖胎圈、pit-lane 起步、灯光延迟 |
| 车辆设置 | `VehicleTuning`（内部物理缩放） | **玩家不可编辑**；没有调校模型、没有跨节锁定/继承 |
| 名次计时 | `mode`、有效圈、绿旗起算、冲线后结算等待 | 红旗停表/不停表策略 |
| 安全旗 | 红旗 / VSC / 双黄 / 蓝旗 | 全安全车 SC、红旗重跑、慢车列表 |
| 赛制特有 | 分段淘汰、倒序第二回合 | 耐力赛强制进站/车手轮换、冲刺积分晋级 |

用户点名的四件事里，**练习赛总时间、时长或圈数已经做了**（`WEEKEND.md` §2/§5），
真正要新做的是**编队圈**和**正赛沿用排位赛设置**。

## 2. 三个发现（决定怎么拆）

### 2.1 时长/圈数已有，缺的是「按赛制默认」

现在每节都得自己写 `laps` 或 `duration_s`。练习赛跑 60 分钟还是 90 分钟、
正赛按圈还是按时，这些是**赛制常识**，不该让每个清单重复写。
要的是 `kind → 默认参数`，本地清单只写例外。

### 2.2 编队圈只有一个空壳

`SessionPhase::Formation` 存在，但语义是「绿旗前挂起」：
`ext/sim` 的 `RaceSession.armed=false` 时不推进 tick，绿旗一响 `frame.racing=true`
直接跳到 `Racing`。**没有车真的跑过一圈编队圈**，也没有圈数配置。
计时起点放在绿旗这件事已经对了（`green_tick`），不用推倒。

### 2.3 可调项来自车模的 `setup.ini`（关键）

车模 `data.acd` 里有 `setup.ini`——这就是模组在声明「这台车哪些项可调、范围多少」。
实测 `trr_porsche_992_gt3r` 有 40+ 项，覆盖你说的全部：

| TAB（分组） | 代表项 | MIN/MAX/STEP | 物理落点 |
| --- | --- | --- | --- |
| `ALIGNMENT` | `CAMBER_LF/RF/LR/RR`、`TOE_OUT_LF/...` | 模组给（如 camber −4~0） | `static_camber_deg`；toe 加静态偏移 |
| `DAMPERS` | `DAMP_BUMP_*`、`DAMP_FAST_BUMP_*`、`DAMP_REBOUND_*`、`DAMP_FAST_REBOUND_*` | 模组给（如 10600~25000） | `damper_*_ns_per_m`、`fast_*`，每轮独立 |
| `SUSPENSIONS` | `SPRING_RATE_*`、`ROD_LENGTH_*`、`ARB_F/R` | 模组给（如 70~140） | `spring_rate`、`travel/ride_height`、`anti_roll` |
| `SUSPENSION ADV.` | `PACKER_RANGE_*` | 模组给 | `bump/rebound_stop_travel_m` |
| `TYRES` | `PRESSURE_LF/RF/LR/RR` | 15~45 psi | `VehicleState.tyre_pressures_psi` |
| `AERO` | `WING_1/2` | 1~5 / 1~12 | `aero` / `downforce_coefficient` |
| `GEARS` | `USE_GEARSET` | — | 齿比组（可选支持） |

每项还带 `SHOW_CLICKS`（步进显示）、`POS_X/Y`（UI 布局）、`HELP`（提示键），
连调校页怎么摆都由模组决定。**所以正确做法是把 `setup.ini` 解析成可调项清单，
UI 动态生成，而不是在代码里写死 camber/toe 那几个字段。**

`CarData` 已经能读到 `setup.ini`（`CarData::text("setup.ini")` 可直接取），
`acd-inspect` 也验证过解密正常——解析这一层没有资产侧障碍。

轮胎配方同理：车模里是 `slicksGT3s/m/h_*` 三组 `.lut` + `tyres.ini` 多套索引，
配方选项也从模组列出来，不硬编码 Soft/Medium/Hard。

## 3. 分层：三类配置三个落点

```
清单（race-weekend）  这一节跑什么、怎么起步、车况策略   → 摘要、握手、联机
   │ SessionSetup
   ├─► 赛规（race-control）  判罚口径、旗、名次          → 已有，基本不动
   ├─► 模拟（ext/sim + world） 编队圈流程、调校应用       → 执行层
   └─► 游戏（game/HUD）      设置页、锁定提示、阶段显示   → 呈现层
```

硬规则沿用现有边界：`race-weekend` 不判罚、不碰物理；`race-control` 不管赛程；
`ext/sim` 只做翻译与流程。新增字段一律**进摘要**——联机握手用，漏一个就是
「规则一致但赛程/车况不一致」的静默漂移。

## 4. 设计 A：赛制方案（默认值 + 覆盖）

在 `race-weekend` 加 `src/format.rs`，按 `SessionKind` 给基线，
清单显式字段覆盖。19 种赛制先归到 4 个口径的默认档：

| 档 | 赛制 | 默认时长/圈数（现实 25%） | 编队圈 | 起步方式 | 车况策略 |
| --- | --- | --- | --- | --- | --- |
| practice | 练习/热身/试车/预排位 | `duration_s=900`（F1 60min→15min） | 0 | rolling | free |
| qualifying | 排位系（6 种） | 分段 270/225/180s（18/15/12min→4.5/3.75/3min） | 0 | rolling | free（驶出车库即锁） |
| race | 正赛/主赛/决赛/耐力 | `laps` 必填（见 §4.0 的圈数规则） | 1（耐力 1） | standing | inherit 排位 |
| sprint | 冲刺 | `laps` 必填（19→5~8） | 0 | standing | inherit 排位 |

清单写法（只写覆盖项）：

```toml
[[session]]
id = "fp1"
kind = "practice"
duration_s = 1200          # 覆盖默认的 900（15 min → 20 min）

[[session]]
id = "race"
kind = "race"
laps = 57
grid = "qualifying"

[session.procedure]
formation_lap = 1          # 覆盖默认；0 = 不跑
start_mode = "standing"    # standing | rolling | pit_lane（见 §4.1）
lights_delay_s = 3.0

[session.setup]
policy = "inherit"         # free | inherit | locked（见 §6）
inherit_from = "qualifying"
lock_at = "garage_exit"    # 何时锁定，见 §6.2
allow_edit = []            # 锁定期间仍可改的字段白名单
```

字段都带 `#[serde(default)]`，schema 仍为 1，旧清单原样可加载。
校验补三条：计时类写 `laps` 给 warning；比赛类 `laps`/`duration_s` 都缺报错；
`inherit_from` 必须是**已经跑完**的节（复用 `grid` 的引用检查）。

### 4.0 默认时长：现实的 25%

基准是内置清单里的全尺寸值，统一乘 `0.25`，取整到便于显示的数字：

| 项 | 现实 | 25% | 说明 |
| --- | --- | --- | --- |
| F1 练习 FP1/2/3 | 3600 s | **900 s**（15 min） | 与现有 probe 的节奏接近 |
| F1 排位 Q1/Q2/Q3 | 1080/900/720 s | **270/225/180 s** | 4.5 / 3.75 / 3 min |
| F1 冲刺排位 SQ1/2/3 | 720/600/480 s | **180/150/120 s** | 3 / 2.5 / 2 min |
| GT3 练习 | 5400 s | **1350 s**（22.5 min） | — |
| GT3 单节排位 | 1200 s | **300 s**（5 min） | — |
| 卡丁车练习/排位 | 600/480 s | **150/120 s** | — |
| F1 正赛 | 57 圈 | **15 圈**（见下） | 圈数不等于 57×0.25 |
| F1 冲刺 | 19 圈 | **6 圈** | — |
| GT3 回合 | 30 圈 | **8 圈** | — |
| 卡丁车 heat / pre-final / final | 8/10/15 圈 | **4/5/8 圈** | 卡丁车本来就短，砍到 2~4 圈没法跑 |

**圈数不按 25% 硬除**，因为圈数不是时长：把 57 圈砍成 14 圈，若单圈 90 秒就是 21 分钟，
和"正赛 25% ≈ 22 分钟"差不多；但赛道单圈长度差异巨大（摩纳哥 vs 斯帕），
固定圈数会让短赛道比赛过长、长赛道过短。规则改为：

- `format.rs` 提供 `laps_for(kind, lap_time_s, target_s)`：用目标时长反推圈数，
  `laps = clamp(round(target_s / lap_time_s), 下限, 上限)`；
- 目标时长 = 现实比赛时长的 25%（F1 正赛约 90 min → 1350 s）；
- 下限保证比赛有意义（比赛类 ≥ 6 圈，冲刺 ≥ 4 圈，卡丁车 ≥ 4 圈）；
- 上限防止过长（≤ 现实圈数）；
- 单车测得的 `lap_time_s` 来自 probe / 上次练习的统计；没有时用赛道
  `AiSpline` 长度除以经验速度估算；
- 清单里显式写 `laps` 时完全跳过这套估算——内置清单可以照旧写死圈数，
  只有"按赛制默认"时才用 25% 规则。

这样默认时长由 `format.rs` 一处定义（`TIME_SCALE = 0.25`），想改成 50% 只动一个常量。

### 4.1 静态发车与动态发车

`start_mode` 是**起步方式**，和 `formation_lap` 是两个正交的旋钮——
"跑不跑编队圈"与"怎么起跑"自由组合：

| `start_mode` | 含义 | 抢跑判定 | 典型组合 |
| --- | --- | --- | --- |
| `standing` | 静止发车，灯灭起步 | 判（`standing_start=true`） | F1：编队圈 1 + 静止 |
| `rolling` | 动态发车，车滚动通过起点 | 不判 | 卡丁车 / 雨天：编队圈 0 + 动态 |
| `pit_lane` | 从维修区依次放出 | 不判 | 安全车后 / 排位被罚 |

**与现有代码的关系**：`SessionConfig.standing_start: bool` 已经是这个开关——
`RaceControl` 的 `moved_before_start` 检测在 `standing_start=true` 且未绿旗时才判抢跑，
`rolling()` 构造器把它设为 `false`。所以 `start_mode` 不必另起判罚逻辑：
清单里的 `start_mode` 在 `weekend::begin()` 映射成 `standing_start = (mode == standing)`，
`race-control` 一行都不用改。`pit_lane` 与 `rolling` 在判罚上等价（都不判抢跑），
差别只在流程——由 `ext/sim` 放车的方式体现。

起步流程（`ext/sim::RaceSession`，接续 §5 的状态机）：

```
编队圈结束 → GridHold → LightsOut{lights_delay_s}
                            │
        ┌───────────────────┼────────────────────┐
        ▼                   ▼                    ▼
   standing            rolling              pit_lane
  原地停稳→灯灭      保持低速→灯灭加速     从 pit 依次放出→上路并入
```

- `rolling` 期间 AI 按发车顺序跟车、限速；玩家不能停车（停了就是自己亏时间）；
- `pit_lane` 按发车格顺序逐车放出，间隔可配（`release_gap_s`，默认 2 秒）；
- 三者都在 `frame.racing` 那一帧才让 `RaceControl` 起算——计时口径统一。

## 5. 设计 B：编队圈真实流程

状态机放在 `ext/sim::RaceSession`，**不进 `race-control`**：

```
Pending ──arm()──► Formation{lap:1..N} ──全部车回绕起点──► GridHold
                                                            │ 复位到初始格
                                                            ▼
                                          LightsOut{delay} ──► Running
```

要点：

- **编队圈期间完全不调 `control.update()`**，只跑物理与 AI。这样圈数、计时、判罚
  都从绿旗那一帧起算，不需要在 `RaceControl` 里加「跳过这一段」的分支；
- AI 在编队圈里限速、按发车顺序跟车，不超车（AI 侧加一个 formation 模式）；
  玩家超车这次**不做判罚**，只给 HUD 提示——要判罚就得进赛规事件，是下一步；
- 回格复用已有的 `arrange_grid(PackedInt32Array)` 与 `initial_pose`，不新造接口；
- `formation_laps=0` 走现在的直达路径，行为完全不变；
- HUD：`race_info` 加 `formation_lap`（0 = 不在编队圈）与 `formation_total`，
  `phase_word()` 的 `GRID` 保持不变；
- `race-control` **不改**——起步方式经 `standing_start` 映射，见 §4.1。

验收：用 `weekend_probe` 加一条路径——起 F1 清单 → arm → 观察 4 台车各绕一圈 →
回格 → 绿灯 → `elapsed_s` 从 0 起、`leader_lap` 从 0 起。

## 6. 设计 C：玩家调校与围场（parc fermé）

### 6.1 三层结构：声明 → 取值 → 应用

不写死字段表，而是三层：

**（1）声明层**——从车模 `setup.ini` 解析，放 `assets`（它已经能读 ini）：

```rust
/// 模组声明的一个可调项。`key` 是 setup.ini 的节名，如 `CAMBER_LF`。
pub struct SetupItem {
    pub key: String,          // CAMBER_LF / DAMP_BUMP_LF / PRESSURE_LF …
    pub tab: String,          // ALIGNMENT / DAMPERS / SUSPENSIONS / TYRES / AERO …
    pub label: String,        // NAME，模组里的显示名
    pub min: f64,
    pub max: f64,
    pub step: f64,
    pub show_clicks: u8,      // SHOW_CLICKS
    pub help: Option<String>, // HELP 键，交给 i18n
}

/// 一台车支持哪些调校项，从 CarData 解析。
pub fn setup_items(data: &CarData) -> Vec<SetupItem>;
```

- 没有 `setup.ini` 的车返回空表（调校页显示"此车无可调项"，不出错）；
- `HELP` 是 i18n 键，客户端查 `I18n.t()`，模组没翻译时回退 `label`；
- 配方选项另从 `tyres.ini` 的多套索引 + `*.lut` 文件名列出（`slicksGT3s/m/h`），
  作为一类特殊 `SetupItem`（枚举型）。

**（2）取值层**——玩家的选择是键值表，不是固定结构体：

```rust
/// 一套调校 = 模组项 key → 值。只存被改过的项；没改的沿用原厂。
pub type CarSetup = BTreeMap<String, f64>;

/// 枚举型项（轮胎配方）存字符串 id，单独一表。
pub type CarSetupEnums = BTreeMap<String, String>;
```

- `base()` = 空表 + 原厂 `VehicleSpec`；这样换车也能套（只应用 key 对得上的项）；
- `digest()`：把 key 按字典序排好，逐个写 `key + f64::to_le_bytes`，FNV-1a 64；
  跨节与联机比对用，与 `race-weekend` 算法一致；
- 值一律 clamp 到 `SetupItem.min/max`，且按 `step` 取整——**模组是权威**，
  不在这里另定范围。

**（3）应用层**——`key → 物理字段` 的映射表（`physics` 或 `world`）：

| key 前缀 | 写到 |
| --- | --- |
| `CAMBER_*` | `wheels[i].suspension.static_camber_deg` |
| `TOE_OUT_*` | `wheels[i].suspension.static_toe_rad`（新增字段，见下） |
| `DAMP_BUMP_*` / `DAMP_REBOUND_*` / `DAMP_FAST_*` | `wheels[i].suspension.damper_*_ns_per_m` |
| `SPRING_RATE_*` / `ARB_*` / `ROD_LENGTH_*` / `PACKER_RANGE_*` | `spring_rate` / `anti_roll` / `travel` / `bump_stop_travel` |
| `PRESSURE_*` | `VehicleState.tyre_pressures_psi[i]` |
| `WING_*` | `aero` / `VehicleTuning.downforce_coefficient` |

- 未知 key 记 debug 日志后跳过——新模组加了新项不会让旧程序崩，只是那项暂时无效；
- 映射表是**唯一**把模组 key 翻译成物理字段的地方，新增支持项只改这里。

两个必要的新落点：

1. **静态 toe**：`SuspensionGeometry.steer_rad` 由硬点解出，没有静态输入。
   在 `SuspensionSpec` 加 `static_toe_rad: f32`（默认 0），`steer_rad()` 返回
   「几何值 + 静态偏移」，建 Jolt WheelSettings 时一并加上去；
2. **多套配方**：从 `tyres.ini` 的多套索引和 `slicksGT3{s,m,h}_*.lut` 列出可选配方，
   `CarSetupEnums` 存 id；mapper 按 id 选对应 `.lut`/参数生成 `TyreSpec`，
   默认 id 指向原厂配方，老车模行为不变。

### 6.2 锁定时机：驶出车库那一刻（关键）

真实围场规则不是"排位结束锁"，而是**车驶出车库、驶上赛道那一刻封存**。
两者差很多：排位赛里车可以多次回场调整，但最后一次出去之后就不能再碰——
锁定的是"出去时的状态"，不是"结束时的状态"。

`lock_at` 可配，四种时机：

| `lock_at` | 触发点 | 用途 |
| --- | --- | --- |
| `garage_exit` | 车**首次**驶出车库、进入赛道 | 排位赛（默认）——封存后回场也不能调 |
| `session_end` | 本节结算时 | 练习赛，方便简化流程 |
| `green` | 绿旗亮起时 | 冲刺/街机口径 |
| `never` | 不锁 | 自由练习 |

**"驶出车库"用空间位置判定，不新建车库页面**。AC 赛道模组本来就带了维修区数据：

- `ai/pit_lane.ai`：维修区样条，起点即车库出口；`TrackModule::pit_lane_path()` /
  `load_pit_lane()` / `has_pit_lane()` 已经能取到（`assets/src/track.rs`）；
- `data/surfaces.ini`：每个表面的 `IS_PITLANE` 标志，已解析成
  `SurfaceSample.is_pitlane`；
- `TrackModule::start_pose()` / `starting_grid()`：赛道上的出生点与格位。

据此定义"出库"判据（`ext/sim`，每帧观测）：

| 出生位置 | 出库事件 |
| --- | --- |
| 维修区起步（`start_mode = pit_lane`） | 车沿 `pit_lane.ai` 驶过**出口线**（样条末端 / `is_pitlane` 由 true 变 false） |
| 直接在赛道上（格位出生） | 车首次进入赛道表面（`is_pitlane == false`）且向前移动超过阈值（如 2 m） |

- 两种入口统一成一次 `lock_setup(car)`：把当前调校**快照**进 `RaceSession.locked_setup`；
- 判定每帧只跑一次，锁定后不再检查——**同一节多次进出维修区，只锁第一次出库的值**；
- 没有 `pit_lane.ai` 的赛道（实测部分小赛道没有）退化成"出现在赛道上即出库"；
- 快照进 `WeekendSnapshot`——断线重连后锁定状态不能丢；
- 对外接口从 v0.5 的 `leave_garage(car)` 改成只读的 `setup_locked(car)`，
  出库由引擎自己判定，不再由 UI 手动触发。

### 6.2.1 策略与流转（race-weekend）

`[session.setup]` 的 `policy`：`free` 随便改 / `inherit` 从指定节继承 /
`locked` 继承且只允许白名单字段改。策略是**编排规则**，只描述"从哪来、能改什么、何时锁"，
不含具体数值，保持 headless。

- `Weekend` 状态加 `setups: BTreeMap<CarId, (CarSetup, CarSetupEnums)>`（按节快照）；
- `SessionSetup` 带出 `setup_policy`、`lock_at` 与继承来源；
- `finish()` 时把本节结束的调校登记进 `WeekendSnapshot`（断线重连要能恢复）；
- `inherit_from` 校验复用 `grid` 的"只能引用已跑完的节"；
- **注意**：摘要必须覆盖调校值本身（不只是策略），否则"同一份赛程但排位调校不同"
  会握手通过——那正是围场要防的事。

### 6.3 执行与呈现（ext/sim + game）

- 换节时把继承到的 `CarSetup` 应用到 `world` 的车辆；锁定时 `set_setup()` 返回
  `false` 并给出原因（"沿用排位赛出库设置"）；
- 锁定由引擎按 §6.2 的空间判据自动触发；HUD/调校页只读 `setup_locked(car)` 的锁定状态；
- `WorldBody` 加：`setup_items(car) -> Array[Dictionary]`（从车模 `setup.ini` 解析出的
  `key/label/tab/min/max/step/show_clicks/help`）、`setup_for(car) -> Dictionary`
  （当前键值表）、`set_setup(car, key, value) -> bool`、
  `setup_compounds(car) -> PackedStringArray`、`setup_digest(car) -> String`；
- 调校页**完全由 `setup_items()` 动态生成**（按 `TAB` 分组、按 `POS_X/Y` 摆放、
  滑杆范围取 `MIN/MAX`、步进取 `STEP`、`HELP` 走 i18n），代码里没有 camber/toe 的硬编码控件；
- 锁定时控件禁用并显示来源节；HUD 显示"沿用排位赛设置"。

### 6.4 联机与硬锁

采用**硬锁**：UI 禁用 + digest 不匹配拒绝起跑，**不进罚单账本**（避免跨层耦合）。
setup 具体值是车队隐私，不上报服务端；只上报 16 位十六进制 digest，
服务端比对"**正赛 digest == 排位赛出库快照的 digest**"——注意基准是 §6.2 的
`garage_exit` 那一刻，不是排位结束。digest 进摘要覆盖，不能只存本地。

## 7. 改动清单

| crate / 目录 | 改动 |
| --- | --- |
| `race-weekend` | `format.rs` 默认值、`SessionPlan.procedure/setup`（含 `start_mode`/`lock_at`）、摘要覆盖、校验、`setups` 快照 |
| `race-control` | 不改——`standing_start` 已覆盖静止/动态的抢跑口径 |
| `ext/sim` | 编队圈 + standing/rolling/pit_lane 起步子状态机；出库空间判定与锁定；setup 应用与校验；新 HUD 字段 |
| `assets` | 解析 `setup.ini` 为 `Vec<SetupItem>`；列出轮胎配方；按 id 生成 `TyreSpec` |
| `physics` | `CarSetup` 键值表 + digest；`SetupItem` 映射应用；`SuspensionSpec.static_toe_rad` |
| `world` | setup → 车身状态桥接（写回 wheels[i].suspension、胎压、配方） |
| `ext/sim` | 导出 Godot 接口（setup_items/for/set/compounds/digest/setup_locked） |
| `game` | **动态**调校页（按 `setup_items` 生成控件）、锁定提示、起步/编队圈 HUD |
| 文档 | `WEEKEND.md` 增 §6/§13、`RULESET.md` 同步、本方案 |

## 8. 分阶段落地

| 阶段 | 内容 | 依赖 | 可单独交付 |
| --- | --- | --- | --- |
| P0 | 清单 `procedure`/`setup` 字段 + 赛制默认值 + 摘要/校验 + 设置页骨架 | 无 | 是 |
| P1a | 起步方式配置：standing / rolling / pit_lane 三种流程 + 与编队圈组合 + HUD | P0 | 是 |
| P1b | 编队圈真实流程 + AI formation 模式 + HUD + probe | P0 | 是 |
| P2a | `assets` 解析 `setup.ini` → `SetupItem` 清单 + 配方列表（可单独验收） | 无 | 是 |
| P2b | `CarSetup` 键值表 + 映射应用 + 静态 toe + 多配方 + 出库空间判定锁定快照 + digest | P0, P2a | 是 |
| P2c | 动态调校页（只读 `setup_items` 生成控件，无硬编码字段）+ 锁定提示 | P2a, P2b | 是 |
| P3 | 红旗停表策略、SC、目标时间+1圈、耐力赛进站、软锁+判罚（§9.2 选项 B）、无 setup.ini 混合补项（§9.3 选项 C） | 独立 | 可插队 |

P1 与 P2 互不依赖，可并行。P1a（起步方式）比 P1b（编队圈）轻，
两者共用 `ext/sim` 的起步状态机，建议 P1a 先落地。
P2 拆三段是因为 P2a 的 `setup.ini` 解析可以先独立测试
（拿 `trr_porsche_992_gt3r` 当样本，断言 40+ 项、camber/toe/阻尼各就位），
P2c 的 UI 又完全建立在 P2a 的输出上——顺序装反了会返工。

## 9. 三项决定的依据与边界

默认时长已定（25%，见 §4.0）。以下三项已确认采用建议方案，记录依据与
后续边界，避免实现时反复。

### 9.1 `pit_lane` 起步：做放出，不做强制交汇（选项 C）

**背景**。三种起步方式里，standing 和 rolling 都只需在绿灯那一刻切换"车能不能动"；
pit_lane 要额外做两件事：按发车格顺序逐车放出、放出的车从维修区并入赛道。
现成基础：`TrackModule::pit_lane_driver()` 给出可跟随维修区样条的 AI  driver，
`arrange_grid()` 给出顺序，`surfaces.ini` 的 `is_pitlane` 给出出口判据。

| 选项 | 内容 | 工作量 | 风险 |
| --- | --- | --- | --- |
| A. 本轮做全 | 三种起步都实现，含逐车放出 + 并入主赛道 | 中（P1a 从"轻"变"中"） | 并入主赛道要处理与正在高速行驶车的交汇，AI 让路逻辑不简单 |
| B. 只做 standing/rolling | `pit_lane` 留在 `start_mode` 枚举里但暂时按 rolling 处理 | 小 | 配置写了 pit_lane 却不生效，要在加载时给明确 warning |
| C. 做放出但不做交汇 | 车依次放出，AI 自己找空隙并入，不做强制让路 | 中偏小 | 偶发碰撞，街机口径可接受 |

**决定：选项 C**。pit_lane 在真实赛事里本就是"低速放出、自己找空隙"，
不做强制让路符合直觉；而且它和 §6.2 的"出库判定"共用同一条 `pit_lane.ai`，
一次实现两处受益。偶发碰撞按街机口径接受；若后续实测太糟，再加"强制让路"，
那是叠加不是返工。

### 9.2 parc fermé：硬锁（选项 A）

**背景**。车出库后调校该不该"绝对不能改"。这决定改动落在哪一层：

| 选项 | 行为 | 落点 | 联机 |
| --- | --- | --- | --- |
| A. 硬锁 | 出库后 `set_setup()` 直接拒绝，UI 禁用控件 | 只在 `ext/sim` + `game`，**不碰判罚** | digest 不匹配拒绝起跑 |
| B. 软锁 + 判罚 | 允许改，但记一笔违规，按赛规罚（罚时/退后发车/pit-lane 起步） | 要接 `race-control` 新事件 + 赛规阶梯 | 服务端比对 digest 后判罚 |
| C. 软锁只提示 | 能改，HUD 警告"违反围场"，不影响成绩 | 只 UI | digest 仅记录不拦截 |

**决定：选项 A（硬锁）**，理由有三：

1. 真实赛事里 parc fermé 的确是硬约束，违反直接 pit-lane 起步或取消成绩，
   不是"罚 5 秒了事"；
2. 硬锁能在源头保证联机一致——客户端连改都改不了，就不需要在服务端判罚，
   也不需要把具体调校值传上服务端（保护车队隐私）；
3. 改动范围小，不碰 `race-control` 的双缓冲状态机和赛规 schema。

若后续想要"玩家能改但会受罚"的游戏性，再上选项 B：给 `race-control`
加一个 `setup_violation` 事件类型、在赛规则文件里配阶梯，服务端起跑前
比对 digest 后把违规记进罚单账本。独立工作，已列入 P3。

### 9.3 模组没有 `setup.ini`：返回空表（选项 A）

**背景**。实测的车模有 40+ 项，但老 mod 或简化的车可能只有 `data/` 目录、没有
`setup.ini`。三种处理：

| 选项 | 行为 | 优点 | 缺点 |
| --- | --- | --- | --- |
| A. 空表 | 调校页显示"此车无可调项" | 诚实；不猜用户没声明的东西；实现最简单 | 老车模完全不能调，哪怕物理层有参数 |
| B. 反推默认项 | 从 `VehicleSpec` 的字段（static_camber / damper / pressure）反推一组 `SetupItem`，范围取经验值 | 老车模也能调 | 范围是我猜的，可能与模组作者意图冲突；不同车差异大，经验值容易不合理 |
| C. 混合 | 先读 `setup.ini`；缺项时只用**有物理落点且范围明确**的少数项（胎压、camber）补，其余不给 | 兼顾老车模与安全性 | 实现比 A 复杂，但仍可控 |

**决定：选项 A 起步，C 作为后续增强**。理由：车模作者没声明可调项，很可能就是
"这台车不该调"；擅自给出滑杆会让玩家以为在调，实际改的是我们猜的倍率。
而且 A 让 P2a 的验收标准非常清晰——没有 `setup.ini` 就返回空表，测试好写。
如果实际用下来发现老车模太多、玩家抱怨不能调，再上 C 补胎压和 camber 两项
（这两项范围可从 `TyreSpec.ideal_pressure_psi` 和 `camber_optimal_rad` 推出来，
不是纯猜），已列入 P3。

### 9.4 关于 25% 的两个提醒

1. **分段排位砍到 3 分钟段**，单机只有 4~6 台车是够的；如果以后上 20 台车的联机，
   Q1 4.5 分钟可能不够所有人跑出有效圈，届时把 `TIME_SCALE` 提到 0.4 即可，
   内置清单的显式值不受影响；
2. **圈数按目标时长反推**（§4.0），所以同一 "race" 档在不同赛道上圈数不同。
   这是有意的——固定圈数会让短赛道比赛过长。联机时两端必须用同一份清单的
   显式 `laps`，不能各算各的。

## 10. 修正记录（设计过程）

| 版本 | 修正 |
| --- | --- |
| v0.2 | 初稿：把"车辆设置"误当成 `grip_scale` 那类车辆参数，且塞进翼片/齿比/制动平衡 |
| v0.3 | 改为底盘调校；核实物理层已有 camber/阻尼落点，误判"要给 backend 加入口" |
| v0.4 | 改为从车模 `setup.ini` 读取可调项（实测 40+ 项），调校页动态生成，不再硬编码字段 |
| v0.5 | 加静态/动态发车配置；围场锁定改为"出库那一刻"；当时设计中要新建车库页 |
| v0.6 | 出库改用赛道模组的 `pit_lane.ai` + `is_pitlane` 判定，去掉车库页 |
| v0.7 | 默认时长定为现实 25%；圈数按目标时长反推；三条待定点展开 |
| v1.0 | 三项决定确认（pit_lane=C / 硬锁=A / 空表=A）；清理前后矛盾，定稿 |

被否掉的方案（记录以免重提）：

- 硬编码 `CarSetup` 固定字段表 → 车模可调项各异，改由 `setup.ini` 声明；
- 新建车库页面/手动出库按钮 → 赛道模组已有维修区数据，空间判定即可；
- 围场"排位结束才锁" → 真实规则是出库即封存；
- 圈数直接乘 0.25 → 赛道长度差异大，改为按目标时长反推。

## 11. 实现进度与已知降级点

已提交（分支 `feat/race-weekend`）：
- `57bd184` P0：`format.rs` 默认档、清单 `procedure`/`setup` 字段、摘要与校验；
- `f3dba4b` P1：编队圈真实跑圈 + 起步方式 + HUD + 探针；
- `0c7c6e1` P2a：`assets` 解析 `setup.ini`（真实 992 GT3R 验收 40+ 项）；
- `fcb64f5` P2b：`CarSetup` 键值表 + digest + 出库锁定 + 跨节继承 + Godot 接口；
- 调校页 `game/setup_popup.gd`、`drive.gd` T 键入口、i18n（未提交时点以 git 为准）。

**已知降级点，不要当成已完成**：

1. **调校的物理应用已接通（2026-12-16）**。新增 `World::apply_vehicle_setup`
   （`world/src/world.rs`）：克隆当前 `VehicleSpec` → `apply_setup` → 用新规格
   重建 Jolt 车辆与车身，**保持 `VehicleHandle`、位姿、车速与热状态不变**
   （`body_to_vehicle` 同步更新，旧的 body 在新建成功后移除）。
   `WorldBody.set_setup` 成功后立刻调用它；`start_weekend_session` 在继承调校
   之后对现存车辆重新应用一遍。`apply_setup` 的单位也已按 `setup.ini` 声明
   修正（`SPRING_RATE` N/mm、`DAMP_*` Ns/m、`PACKER_RANGE` mm 绝对值；
   `FRONT_BIAS`/`BRAKE_POWER_MULT` 新接）。回归：`world` 单测
   `applying_a_setup_rebuilds_the_vehicle_in_place_and_reaches_physics`、
   `assets/tests/real_car.rs::camber_setup_reaches_the_runtime_camber`。
   仍缺：**逐轮胎压**（`PRESSURE_*` 返回的列表被忽略）、**toe**、**翼片**、
   **差速器/限转** 的物理落点。
   四车模交叉核对后修正：`PACKER_RANGE_*` 写 `travel_m`（不是 `bump_stop_travel_m`，
   后者来自 `BUMPSTOP_UP`）；`ARB_FRONT`/`ARB_REAR` 按 `[ARB]` 的 Nm 写入
   `anti_roll = value × 0.5`；`BRAKE_POWER_MULT` 从出厂 `base_spec` 重新应用，
   重复 `set_setup` 不再叠乘；`ROD_LENGTH_*`/`TOE_OUT_*`/`ARB_F`/`ARB_R` 量纲
   无依据，改为只识别不写物理。
2. **逐轮胎压未应用**。`world` 只有整组 `reset_tyres`，没有
   `set_tyre_pressure(handle, wheel, psi)`；胎压值已进摘要与继承。
3. **静态 toe 只存不算**。`SuspensionSpec.static_toe_rad` 已加，Jolt 没有 toe 入口；
   当前供遥测/将来自研后端读取。
4. **翼片未换算**。`WING_*` 被识别为合法项（不再报 unknown），但 Cl·A 是物理量，
   需要按车模 `wing_*.lut` 查表，直接用档位覆盖会算错。
5. **`pit_lane` 逐车放出未实现**。按 §9.1 选项 C 的设计，当前按滚动起步运行，
   会打印明确 warning，不静默降级。

这些都已在代码里以 warning 或注释标注，不会伪装成生效。
