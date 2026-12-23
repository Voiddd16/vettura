# AC / CSP 物理观测数据字典（与 Vettura 逐项对照）

> 2026-12-23 建分支 `feat/rustyac-physics-data` 时整理。
> 对照基线：`dev/void1666` 的 `HEAD`（不含当时工作区未提交的改动）。

## 边界（先说清楚什么能抄）

rustyAC 的游戏与物理代码是 **GPL-3.0-or-later**，它的 `crates/rustyac-physics` 里还含大量逆向自
`acs.exe 1.16.4` 的函数地址与常量表。因此本分支**只搬事实层**：

| 可以搬 | 不搬 |
| --- | --- |
| 公开移植报告里观测到的公式、常量、经验拟合、INI 键与默认值、遥测对照数值 | rustyAC 的 Rust 源码、结构体与方法实现 |
| 验证口径与故障注入方法（方法论） | `acs.exe` 的函数地址、反汇编常量表 |
| 由事实写成的对照测试与独立基准模块 | 任何 GPL 授权的代码片段 |

可复用的基准已落在 [`physics/src/ac_reference.rs`](../physics/src/ac_reference.rs)，数值回归在
[`physics/tests/ac_reference.rs`](../physics/tests/ac_reference.rs)。该模块**不接入**求解器，
改动手感要按下面"接入建议"逐项评估。

## 来源索引（rustyAC 公开文档）

已搬运：

| 文档 | 内容 |
|---|---|
| `docs/port/conditions.md` | 空气密度公式、DynamicTrack、风随机、赛会条件与 setup loader、oracle 数值 |
| `docs/port/drivetrain.md` | 刹车/发动机/传动缺省回退值、精度路径、179,784 步 bit-exact 与 12 项故障注入 |
| `docs/port/grip_investigation.md` | plain AC vs CSP 胎压/空气密度规律、AI `ULTRA_GRIP`、会话启动状态、实驾遥测 |

后续可继续搬运（已确认存在，尚未逐篇读）：`chassis.md`（若有）、`contacts.md`、
`awd_ers.md`、`damage_sparkles.md`、`ode_stage1.md`、`leftovers.md`、`proofs.md`、
`proof_honesty.md`、`differences.md`。

## 逐项对照

状态：`✅` 已一致 · `⚠️` 语义不同/近似 · `➖` 未实现 · `🧪` 仅作观测记录

| 项 | AC / CSP 观测事实 | Vettura 现状 | 状态 | 落点 |
|---|---|---|---|---|
| 物理频率 | plain AC 固定 **3 ms/步（333.33 Hz）** | `World::fixed_dt = 1/600`（600 Hz） | ⚠️ | `world/src/world.rs:261`；有意选择，换取稳定性但无法逐 bit 对 oracle |
| 空气密度（plain） | `1.2922 - 0.0041 × 气温°C`，与海拔无关；14 °C → `1.2348` | `weather.air_density_kg_m3` 默认 `1.225` × `exp(-altitude/8500)`，不随气温变 | ⚠️ | `world/src/world.rs:1353`、`track/src/weather.rs:66` |
| 空气密度（CSP） | Spa 14 °C 实测 `1.157–1.172`（比 plain 少 5–6 %）；实验常数 `1.165` | 无 CSP 空气密度模型 | ➖ | `ac_reference::CSP_AIR_DENSITY_*` |
| 胎压（plain） | `10 + 0.16 × (core - 26)` psi；80 °C → 18.64 psi | `cold + ((ideal-cold)/(optimal+window)) × temp`，由车数据派生 | ⚠️ | `physics/src/spec/tyre.rs:312` |
| 胎压（CSP） | F2004/14 °C：`10.97 + 0.084 × (core - 26)`，误差 <0.03 psi；热胎低约 6 psi、抓地少 1–2.4 %、胎体软 22–30 % | 无 | ➖ | `ac_reference::csp_tyre_pressure_psi_f2004` |
| 胎毯 | 80 °C 保持到 10 km/h（`TYRE_BLANKETS=1`） | 未见等效逻辑 | ➖ | `ac_reference::TYRE_BLANKET_*` |
| 会话初始状态 | 冷压 10 psi、燃油 80 l、抓地 100 %、胎料默认 medium、TC level 4/10（`SLIP_RATIO_LIMIT=0.08`） | 由车数据/`World` 初始化 | ⚠️ | `physics/src/spec/fuel.rs` 默认 80 l 一致；TC 按闭环实现 |
| DynamicTrack 抓地 | `clamp(start + laps × gain, 85 %, 100 %)` | 有橡胶演进，非同一公式 | ⚠️ | `track/src` 无等效；表面表在 `track/` |
| 风 | 基础风速抽自 `[MIN, MAX]`（限 0–40 km/h）× 0.8–1.2；方向 ±20°；60 s 周期摆动 10 % | 天气有风参数，未见该抽值/摆动规则 | ⚠️ | `ac_reference::WIND_*` |
| AI 抓地 | `ai.ini [ULTRA_GRIP] = 1.2`：离油门 +20 % 抓地；AI 关 TC/ABS 且有强稳定辅助；AI 遥测 `2.38` vs 玩家 `1.93` tyre force / N load | `world/src/ai.rs` 自有 `lateral_grip_policy` / `ULTRA_GRIP` 无对应 | ➖ | `ac_reference::AI_ULTRA_GRIP` |
| 发动机怠速 | 低于怠速时至少 `15 Nm`（即全部怠速控制） | 未见等效下限 | ➖ | `ac_reference::IDLE_TORQUE_FLOOR_NM` |
| 断油拖曳 | 无燃油压力时 `0.01 Nm/rpm` | 未见 | ➖ | `ac_reference::NO_FUEL_DRAG_NM_PER_RPM` |
| 传动缺省回退 | 离合扭矩 `0 → 450 Nm`、怠速 `0 → 1000 rpm`、换挡 `0 → 0.1/0.15 s`、自动离合 `0 → 1500/2500 rpm`、限流 `0 → 50 steps`、turbo lag `0.003` | `world/src/vehicle/constraint.rs` 由 `clutch_max_torque_nm/50` 等映射 | ⚠️ | `ac_reference::*_FALLBACK_*` |
| rad/s → rpm | 单精度 `0.15915507f × 60`（engine/shifter/fuel）；双精度 `0.15915507152579872 × 60`（autoclutch/downshift/H-shifter） | 常规换算 | ⚠️ | `ac_reference::rad_per_s_to_rpm_{f32,f64}` |
| 限流器 | `LIMITER_HZ` 走两次整数除法，单精度比较 `(float)limiter * multiplier` | 软限速器按 60 Hz 断续断火 | ⚠️ | `docs/physics.md` §287 |
| CSS 网格碰撞 | CSP `ENABLE_MESH_COLLIDER_SOONER=1` / `CLAMP_MESH_COLLIDERS=1` / `EXTEND_COLLIDER_BOXES=1` / `ODE_BATCH_RAYCAST=0`（Embree）；主因尚未证实 | Jolt 车-车/车-墙/赛道分块碰撞 | 🧪 | `ac_reference::CSP_MESH_COLLIDER_KEYS` |

## 验证口径（值得借的方法）

rustyAC 的物理结论不是"开起来像"，而是**同进程 oracle 逐位比对**：

- 把 `acs.exe 1.16.4` 与 Rust 移植装进同一进程，同输入逐 bit 比对每步状态；
- `drivetrain.md`：179,784 步 100 % bit-exact，4,549,282 次力调用比对；
- 故障注入：12 处单 bit 扰动全部被 oracle 在 0–803 步内检出；
- `conditions.md`：7 个条件/setup 场景 55,465 步、每步 2,412 个值、3,635,394 次力调用，100 % bit-exact；
- 实驾公平对比要求：相同 `race.ini`/`assists.ini`、相同 setup、相同辅助、同样胎毯/圈数；
  空气/路面温度不同时 `tools/compare_laps.py` 直接打印 `NOT A FAIR PAIR`。

我们无法跑 `acs.exe` oracle（闭源 + Windows + 正版安装），但可借两条：

1. **golden replay 哈希**：`physics` 已有跨编译器一致性待办（`docs/physics.md` §662），
   先打通 clang/gcc 与 macOS/Linux/Android 的固定输入哈希；
2. **能力包络探针**：`world/tests/longitudinal_probe.rs`、`steer_probe.rs` 已能输出真车
   直线加减速与稳态转弯包络，可作为"A-B 改动有没有把物理改坏"的量化门槛。

## 接入建议（按风险从低到高）

1. **零风险**：把 `ac_reference` 当数据字典用，后续新增 AC 映射时先查这里有没有观测基准。
2. **低风险**：会话初始条件（胎毯 80 °C 到 10 km/h、冷压/燃油/抓地 100 %）、
   空气密度按 `AMBIENT` 气温算 `1.2922 - 0.0041 × T`（需确认 `World` 的 `weather` 来源）。
3. **中风险**：DynamicTrack `clamp(start + laps×gain, 85, 100)`、风抽值规则、
   发动机怠速 15 Nm / 断油拖曳 / 传动回退值——会改变曲线手感，要配包络探针回归。
4. **高风险，暂不动**：胎压规律（直接联动抓地与胎体刚度）、物理步长 600→333.33 Hz、
   CSP 网格碰撞与薄空气。这几项须等 A/B 对照基线建好后再逐项试。
