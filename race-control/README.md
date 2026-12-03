# vettura-race-control

赛会（Race Control）：一份 TOML 写的「赛事法典」＋ 一个把事实变成判罚的求值器。
本地 Godot 与将来的服务端共用同一份代码、同一份规则、同一串 tick。

**现状**：规则集（加载 / 校验 / 摘要）与求值器（`RaceControl`）都已在本 crate 内，
45 个测试全绿。`ext/sim` 已接上（`WorldBody.start_race` → `RaceSession` 胶水层），
`world/src/race.rs` 已删除。会话类型（练习 / 排位 / 正赛 / 冲刺）已进求值路径。

## 目录地图

| 路径 | 是什么 |
| --- | --- |
| `src/lib.rs` | 导出面、三个版本号、确定性约束 |
| `src/frame.rs` | **输入契约**：`CarFrame` / `TickFrame`（事实，只有 tick 没有秒） |
| `src/view.rs` | **输出契约**：`RaceView` / `RaceEvent` / `Standing`（结论，结构化无文案） |
| `src/control/mod.rs` | 求值器：ingest → 阶段机 → 检出 → 分级 → 执行 |
| `src/control/detect.rs` | 12 种 `detect.kind`，每种一个函数，只报「发生了什么」 |
| `src/penalty.rs` | `PenaltyKind` 文本语法 + `PenaltyLedger`（罚单账本） |
| `src/hash.rs` | FNV-1a 64（摘要用，行为永不改变） |
| `src/ruleset/mod.rs` | `RuleSet` 结构与默认值（**schema 的唯一事实来源**） |
| `src/ruleset/validate.rs` | 语义校验，一次报全部问题，带点分字段路径 |
| `src/ruleset/presets.rs` | 内置预设 `include_str!` 编进二进制 |
| `rulesets/*.toml` | 三份预设：`arcade` / `gt3` / `f1-2026` |
| `examples/ruleset.rs` | 校验工具：列预设、打印生效值、一次报全部问题 |
| `examples/simulate.rs` | 合成帧跑一场比赛，打印旗帜、罚单与名次 |
| `examples/rulesets/weekend-cup.toml` | 从零写赛规的完整样例（测试守着它不腐烂） |
| `RULESET.md` | **配置规范**：字段表、ladder 语法、求值语义、升级手册 |
| `tests/ruleset_schema.rs` | 规范合同：加载、校验、摘要、往返 |
| `tests/control.rs` | 行为合同：旗链、出界、蓝旗、碰撞、服刑、名次、会话分流、确定性 |

## 怎么驱动

```rust
use vettura_race_control::{
    CarFrame, RaceControl, RuleSet, SessionConfig, SessionKind, TickFrame,
};

let rules = RuleSet::preset("gt3")?;
let mut control = RaceControl::new(
    rules,
    SessionConfig {
        kind: SessionKind::Race,   // 排位赛换成 Qualifying：出界只删圈时
        total_laps: 20,            // 圈赛用；计时赛给 0
        duration_s: None,          // 或 Some(1080.0)：到点自动挥格旗
        standing_start: true,
    },
)?;

// 每个 tick 喂一帧事实，时间只有 tick。
control.update(&TickFrame { tick, racing: true, cars, contacts });

let view = control.view();          // 旗帜 / 阶段 / 名次 / 圈速 / 罚单，给 HUD
let events = control.events();      // 结构化事件，给录像和上传
```

`update` 的四个承诺：

1. **tick 单调**：回退的帧被忽略，重放安全；
2. **同帧同果**：同一串帧必得同一串判罚（`tests/control.rs` 守着）；
3. **不动输入**：只读 `TickFrame`，判罚状态全在 `RaceControl` 里；
4. **不产生文案**：`EventKind` 是枚举，中文/英文由客户端 `I18n` 组装。

## 边界（硬约束）

- **不依赖** `godot` / `oxijolt` / `vettura-physics` / `vettura-track`：服务端
  `cargo build -p vettura-race-control` 只拉 `serde` / `toml` / `serde_json` / `thiserror`；
- **不解析资产**：赛道长度、进站线进度、车道半宽都由调用方算好放进 `CarFrame`；
- **不含 UI 文案**：事件只产出枚举与数字；
- **不做脚本化规则**：检测逻辑是代码，后果是数据；没有 `eval`（理由见
  `docs/plans/race-control-scripting.md`）。

## 常用命令

```bash
cargo test   --manifest-path race-control/Cargo.toml
cargo clippy --manifest-path race-control/Cargo.toml --all-targets -- -D warnings
cargo run    --manifest-path race-control/Cargo.toml --example simulate

# 也可以从仓库根
python3 scripts/build.py check      # 已包含 race-control/
python3 scripts/build.py test
```

## 加一份内置赛规

1. 新建 `rulesets/<id>.toml`，`schema` / `id` / `revision` 必填，其余按 `RULESET.md` §3；
2. `src/ruleset/presets.rs` 的 `PRESETS` 加一条（`include_str!` + `id`）；
3. 跑测试：`every_builtin_preset_loads_and_validates` 会强制 id 与文件名一致、摘要唯一。

## 加一种判定 / 一种检出

- **改阈值、改阶梯、开关某条**：只写 TOML，不动代码；
- **加一种「以前没判过的行为」**：`DetectKind` 加变体 + `detect.rs` 加一个函数 +
  `validate::detect_fields` 补必填表，后果仍然走配置；
- **加一种判定词**：`validate::PREDICATES` 与 `control::predicate` 必须同时改，
  否则规则写不出来或永远不成立（有测试守着）。

## 改结构（加字段 / 改名 / 换单位）

看 `RULESET.md` §6 的升级手册与 checklist。一句话：
**加字段不升 schema，改字段才升；调数值不升 schema，升 `revision`。**

## 版本与摘要

`RuleSet::digest()` 对语义字段取 FNV-1a 64，`name` 不参与。
`stamp()` 返回 `{ schema, id, revision, digest }`，联机握手用它拒绝版本不一致的对局。
