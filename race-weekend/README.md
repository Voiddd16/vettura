# vettura-race-weekend

比赛周末编排：一份 TOML 写的「赛程表」＋ 一个把会话串起来的状态机。
本机单人对战与服务端联机共用同一份代码、同一份清单、同一串推进。

**现状**：清单（加载 / 校验 / 摘要 / 导入导出）、状态机（推进 / 分段晋级 / 发车格与
倒序）、运行器（`Runner`）、开赛时机（间隔 / 预约时刻）与断线快照
（`WeekendSnapshot`）都在本 crate 内，45 个测试全绿。驾驶页已接：`WorldBody.start_weekend()` 起第一节，`drive.gd` 负责换节节奏。

## 目录地图

| 路径 | 是什么 |
| --- | --- |
| `src/lib.rs` | 导出面、三个版本号、与 `race-control` 的分工 |
| `src/plan.rs` | **清单定义**：`WeekendPlan` / `SessionPlan` / `SegmentPlan` / `GridSource`，加载与校验 |
| `src/outcome.rs` | **结果契约**：`SessionOutcome` / `OutcomeRow`、`reverse_grid` |
| `src/weekend.rs` | 状态机：`begin` / `finish` / 发车格 / 分段收窄 |
| `src/runner.rs` | **运行器**：`setup` / `finish_view` / `advance` / `skip` / `status` |
| `src/snapshot.rs` | **断线快照**：`Weekend::snapshot` / `restore`（四道一致性校验） |
| `src/time.rs` | RFC3339 ↔ Unix 秒（手写，不带时区数据库） |
| `src/presets.rs` | 内置清单 `include_str!` 编进二进制 |
| `plans/*.toml` | 四份内置清单：`f1-standard` / `f1-sprint` / `gt3-double` / `kart-club` |
| `WEEKEND.md` | **清单规范**：字段表、发车格语法、分段、校验、升级 |
| `examples/weekend.rs` | 打印清单并跑一遍流程 |
| `tests/weekend.rs` | 行为合同：分段收窄、合并、倒序、校验、摘要、Runner、快照 |
| `tests/plan_io.rs` | 清单文件读写、外来清单的摘要校验 |
| `tests/schedule.rs` | 开赛时机：固定间隔、预约时刻、叠加取较晚、服务端覆盖 |

## 怎么驱动

```rust
use vettura_race_weekend::{preset, Runner};

let mut run = Runner::from_preset("f1-standard", vec![1, 2, 3, 4])?;

loop {
    let setup = run.setup().clone();          // SessionConfig + 发车格
    let mut control = RaceControl::new(RuleSet::preset(&setup.ruleset)?, setup.config)?;
    // …跑这一节，每 tick control.update(&frame)…

    run.finish_view(&control.view())?;        // 冲线：登记结果
    match run.advance()? {
        Some(next) => { /* 下一段 / 下一节 */ }
        None => break,                        // 周末结束
    }
}
```

想跳过一节（练习赛、测试）用 `run.skip()`；想落库/重连用
`weekend.snapshot()` + `Weekend::restore(plan, snapshot)`。

`begin` 返回的东西刚好够构造一节比赛：

| 字段 | 用途 |
| --- | --- |
| `config` | `RaceControl::new` 的第二个参数 |
| `ruleset` | `RuleSet::preset` 的键 |
| `grid` | 摆车顺序（正序 / 倒序 / 报名顺序） |
| `session` / `segment` | 日志、录像、成绩表的键 |
| `lane` | 本段的圈数、时长、晋级人数 |

## 设计约定

1. **只管编排，不管判罚**：`kind` 决定判罚口径，但阈值、阶梯、旗帜都在
   `race-control` 的赛规里。这里多写一行判罚逻辑都是错的。
2. **名次只抄不算**：`SessionOutcome` 直接取 `RaceView` 的 `position`。HUD、成绩表、
   发车格共用同一个名次，不再各排一遍。
3. **推进只依赖结果**：`finish(outcome)` 之后的状态由结果决定，不依赖时间或本地状态。
   服务端和客户端喂同样的结果序列，必然走到同样的下一节。
4. **`begin` 幂等**：重连、重试、同一段多调一次，返回同一份配置，不会把流程推进两次。
5. **摘要排除展示名**：`name` 不进 `digest`，改文案不影响联机握手。

## 验证

```bash
cargo test  --manifest-path race-weekend/Cargo.toml
cargo clippy --manifest-path race-weekend/Cargo.toml --all-targets -- -D warnings
cargo run --example weekend -- f1-sprint

# 也可以从仓库根
python3 scripts/build.py check      # 已包含 race-weekend/
```

## 还没做

- **驾驶页接入**：现在只跑单节，需要在 `drive.gd` 里按清单推进；
- **多组预赛**：`heat` 只支持「一节一组」，多个 heat 并行、各组分别晋级要再上一层；
- **积分分配**：本 crate 只算名次，积分属于锦标赛层；
- **时刻表**：清单没有「周六 14:00」这种信息，那是赛事运营，不是游戏。
