# 标准大气与动态天气接入方案

> **状态：正式方案，尚未实现。** 依赖选型已收敛到 MIT/Apache-2.0 生态，暂不改代码。
> 相关现状见 [`../physics/physics-overview.md`](../physics/physics-overview.md)、
> [`../rendering/rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md)
> 与 [`../roadmap/project-roadmap.md`](../roadmap/project-roadmap.md)。

## 1. 目标

为后续**动态天气**与**空气动力**在物理层建立统一基础：

1. 用标准大气模型替换当前「固定海平面密度 × 指数海拔衰减」的近似，让气温、气压、海拔共同决定气动载荷；
2. 把风场（侧风/阵风）与天气演化接到车辆气动受力上，而不是只做视觉/抓地修正。

本轮**不做**翼型 LUT 生成与 `aero.ini` 表校验，见第 5 节。

## 2. 现状基线（以代码为准）

| 层 | 现有实现 | 边界/缺口 |
| --- | --- | --- |
| `track/src/weather.rs` | `Weather` 已含 `wetness`、`rain_intensity`、`air_temperature_c`、`track_temperature_c`、`sun_w_m2`、`wind: Vec3`、`grip_scale`、`air_density_kg_m3`、`fog_density`，并有 `blend()` 做平滑过渡 | `rain_intensity` 目前仅作表现层输入；`air_density_kg_m3` 默认固定 `1.225`，不随气温/气压变化 |
| `world/src/world.rs` | `World::air_density_kg_m3()` = `weather.air_density_kg_m3 * exp(-altitude_m / 8500)`，夹到 `0.02..=5.0`；`apply_external_forces()` 用它算每辆车的气动载荷 | 指数标高大即是 ISA 低空的粗略近似，气温/气压无耦合；风场由 `Weather::wind` 直接给出 |
| `world/src/vehicle/mod.rs` | 逐翼 `cl_area` / `cd_area` + `0.5·ρ·v²` + `AERO_REFERENCE_SPEED_MPS` 平滑 + `dirty_air` 尾流折减，`air_density_kg_m3` 为入参 | 气动施力在 `world/` 混合机里完成，不在 `physics::VehicleBackend::step(dt, controls)` 内 |
| `physics/src/spec/aero.rs` | `WingSpec` 已有 `aoa_cl` / `gh_cl` / `aoa_cd` / `gh_cd` 四张表，`AeroSpec` 含 aggregate fallback、侧力与尾流参数 | 表继续由 `aero.ini` 提供，本方案不改表结构；`physics/src/spec/constants.rs` 的 `AIR_DENSITY_KG_M3` 仍是常量 |
| `physics/src/backend.rs` | `VehicleBackend::step(&mut self, dt, controls)` | 纯 Rust 后端没有环境输入；扩签会波及所有后端与测试，宜慎重 |

**边界结论**：气动/天气环境数据在 `track::Weather`（纯数据）定义、由 `world` 计算并施力；
`physics` 只消费 `air_density_kg_m3` 等标量，保持 headless 可测。外部库只放在
`world`/`track` 的实现层并隔一层自有接口，不进入 `VehicleBackend` trait。

## 3. 依赖选型与维护性评估

选型前提：**许可证必须与全仓 16 个 crate 的 `MIT OR Apache-2.0` 兼容**；不引入
GPL-3.0-only 的库（静态链进 `ext/sim` cdylib 会触发 GPL-3.0 分发与源码提供义务）。

### 3.1 主选：`icao-isa`（MIT）

- 仓库 <https://github.com/kenba/icao-isa-rs> · crates.io <https://crates.io/crates/icao-isa>
- 实现 ICAO Doc 7488/3 标准大气与空速方程，`no_std`，约 418 行。
- 维护性：2.5 年 7 个版本（2024-02～2026-07），6863 次下载（近 90 天 517），
  GitHub 1 star / 0 fork、最后提交 2026-07-30。社区规模小但**标准是冻结的**，
  公式不会漂移、bug 面极小；即便作者停更，MIT 下整库可直接 vendor，接盘成本约半天。

### 3.2 可选升级：`hpr_atmos`（MIT OR Apache-2.0）

- 仓库 <https://github.com/nrdptel/fusionspace-eridanus>（monorepo）·
  crates.io <https://crates.io/crates/fusionspace-hpr-atmos>
- 提供 US Standard Atmosphere 1976（含温度偏移/海平面气压）、湿空气密度、
  恒定/幂律/对数/分层风与**种子化 Dryden 湍流**（任意步长精确、可复现），
  对动态天气最完整。
- 风险：2026-10 建仓、0.2.2 版本、4 star / 1 fork，三天内连发 0.2.0→0.2.2，
  MSRV 1.98.1，属于火箭仿真 monorepo 的一小块。**API churn 是主要维护成本**，
  若采用须锁精确版本并隔一层自有 trait，避免扩散到 `world` 之外。

### 3.3 评估口径

这一细分领域（含早期评估过的气动库）普遍是 0～19 star 的单人项目，
不存在「社区流行的大热门」。因此按三条标准决策：
**标准是否冻结、代码是否小到可自己接盘、是否进入游戏运行时二进制**。

## 4. 分阶段实施

### P0 — 接口边界
- 确定 `track::Weather` 到气动计算的单一数据源：`Weather` 提供 `air_temperature_c`、
  `air_density_kg_m3`、`wind`，`World` 按海拔与温度修正后传给 `world/src/vehicle/mod.rs`。
- 在 `world` 内定义窄封装（如 `air_density(altitude_m, weather)`、`wind_at(pose, time)`），
  把具体库隔离在封装内，便于锁版本、替换或日后自研。

### P1 — 标准大气替换（`icao-isa`）
- 目标：以 ISA/US 1976 替代 `(-altitude_m / 8_500.0).exp()`。
- 输入：海拔、气温、气压（或 `Weather::air_density_kg_m3` 作为海平面基准）。
- 约束：ISA 标准海平面为 15 °C / 101325 Pa → `1.225 kg/m³`；而 `Weather::dry()` 默认
  气温 32 °C，需明确「密度是取标准大气+海拔，还是叠加气温/气压偏差」，避免一改就让
  现有车的手感整体偏移。
- 验收：海平面、纽北海拔、高海拔三档与标准表误差在容差内；确定性回放哈希在输入不变时稳定。

### P2 — 动态风场与天气耦合
- 先在 `track`/`world` 内实现确定性的风廓线/阵风，接入 `Weather::wind` 与
  `Weather::blend()`，支持侧风、阵风随时间和赛道位置变化；风矢量统一到物理帧
  （`+X` 右、`+Y` 上、`-Z` 前）。若需要湿空气密度或 Dryden 湍流，再按 3.2 引入 `hpr_atmos`。
- 相对空速进入 `world/src/vehicle/mod.rs` 的 `0.5·ρ·v_rel²` 计算；保留
  `AERO_REFERENCE_SPEED_MPS` 的停车平滑，避免静止时被微风吹动。
- 雨强/湿度继续走 `surface` 抓地与 `Weather::blend()`；与气动的耦合只经空气密度与风，
  不额外杜撰「雨天 wing stall」之类未验证语义。
- 遥测 `world/src/telemetry.rs` 的 `WeatherFrame` 同步输出有效密度与风矢量，便于核对。

### P3 — 回归与文档同步
- 更新 `docs/physics/physics-overview.md`、`docs/roadmap/project-roadmap.md`、
  `AGENTS.md` 与 `docs/README.md`；记录实际接入版本与验收结果。

## 5. 显式不做

- **不做 NACA/面元法 LUT 生成与 `aero.ini` 表校验**（本轮范围外；现有表继续由 `aero.ini` 提供）；
- 不在 `physics::VehicleBackend::step` 签名里塞外部库类型（保持纯 Rust headless 边界）；
- 不把 CFD 或 3D VLM 接入每帧物理步进；
- 不自研完整轮胎模型（见 `docs/roadmap/project-roadmap.md` 非目标）。
