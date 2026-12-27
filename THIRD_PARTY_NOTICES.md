# 第三方组件与许可边界

根目录 [`LICENSE`](LICENSE) 适用于 Vettura 项目自身的代码与文档：**MIT + NO CLAUDE
License（MITNC-1.0）**——对非 Excluded Party 等同 MIT 式宽松许可，对 Anthropic, PBC
及其关联方和为其利益运行的系统不授予任何许可。下列第三方组件、资产与外部依赖
**不在**该许可范围内，适用各自的许可条款；本仓库不重新许可它们，也不能用根许可
去限制这些第三方内容自身的授权。

## 随仓库分发的第三方内容

| 范围 | 许可 | 说明 |
| --- | --- | --- |
| `addons/godot_mcp/` | MIT | Copyright (c) 2026 yurineko73；全文见 [`addons/godot_mcp/LICENSE`](addons/godot_mcp/LICENSE) |
| `game/hud/styles/gt7/assets/fonts/` | SIL Open Font License 1.1 | **Barlow Semi Condensed**；全文见 [`fonts/OFL.txt`](game/hud/styles/gt7/assets/fonts/OFL.txt)。同目录的图片与音效由 `scripts/gen_hud_assets.py` 生成，随项目 MITNC-1.0 许可 |

## 专有组件：FMOD（`addons/fmod/`）

`addons/fmod/`（本地随附，仓库当前未跟踪）是 FMOD 集成，包含 Firelight Technologies
的 FMOD Engine 动态库与插件（`libs/` 下的 `libfmod*`、`fmod-*.aar` 等）以及基于上游
fmod-gdextension 的编辑器扩展。**FMOD 引擎及其二进制是 Firelight Technologies 的
专有软件，不适用本仓库的 `MITNC-1.0` 许可**，只能按 Firelight 的 FMOD 许可
使用。把这些二进制放进公开仓库或发行包之前，请先按 FMOD 条款确认再分发权限；
若上游 fmod-gdextension 的代码被收进版本库，也需保留其原始许可与版权声明。

## 按需拉取 / 未入库的第三方内容

| 范围 | 许可 | 说明 |
| --- | --- | --- |
| `third_party/chrono/` | BSD-3-Clause | Project Chrono 10.0.0，供 `physics` 的 `chrono` feature 使用；按需拉取，不入库。`physics/src/tyre_model.rs` 移植了 `ChPac89Tire` 的 Magic Formula 公式并保留出处说明 |
| `third_party/*`、`engine/third_party/` | 各自原许可 | 按需拉取，不入库（见 [`third_party/README.md`](third_party/README.md)、[`engine/README.md`](engine/README.md)） |
| `mods/`、`bundled/`（README 除外） | 各作者 / 权利人 | 本地车模、赛道、车库、音频等资源，已被 `.gitignore` 排除，**不随代码许可分发**，不要提交到版本库 |
| crates.io 依赖 | 各自原许可 | 由 Cargo 按各 crate 的 `Cargo.lock` 拉取，不随本仓库再许可 |

## 游戏内容与商标

本仓库不包含 Assetto Corsa 的游戏资产，也不包含任何第三方车辆、赛道或音频素材。
用户本地 `mods/`、`bundled/` 中的内容归其各自作者或权利人所有，可否分发以他们的
许可为准。Assetto Corsa 及相关名称、车辆与赛道设计归 Kunos Simulazioni 等权利人
所有；Vettura 与本项目引用的任何车辆、赛道或音频品牌方均无关联，也未获其认可。

## 再分发提示

分发本仓库代码或构建产物时，请保留 `LICENSE`（含版权声明、许可声明与第 2 节
NO CLAUDE EXCLUSION）与本文件，并保留仍在分发包中的第三方声明与许可全文（如
`addons/godot_mcp/LICENSE`、
`game/hud/styles/gt7/assets/fonts/OFL.txt`）。打包时不要把无权分发的 `mods/`
或 `bundled/` 本地资源打进发行包（见 [`bundled/README.md`](bundled/README.md)）。
