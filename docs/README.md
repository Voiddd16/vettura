# 文档总入口

本目录按主题分类存放设计文档、格式笔记与方案文档。**AGENTS.md 是 AI 助手入口**（仓库根的 [`AGENTS.md`](../AGENTS.md)：项目地图、工作规则与精简文档索引）；人类读者的项目总览见 [`README.md`](../README.md)，版本变更与真机验证记录见 [`CHANGELOG.md`](../CHANGELOG.md)。

## 架构、集成与构建

| 文档 | 用途 |
| --- | --- |
| [`README.md`](README.md) | 文档总入口：按分类列出全部设计与方案文档 |
| [`architecture/architecture-overview.md`](architecture/architecture-overview.md) | **先读这个**：crate 分层、4 个 Rust 扩展与 `addons/fmod` 插件的职责边界、关键数据流 |
| [`godot/godot-integration.md`](godot/godot-integration.md) | Godot 4.8 集成：扩展类接口、`.gdextension` 配置、场景探针与冒烟层次 |
| [`build/build-guide.md`](build/build-guide.md) | 环境要求、各产物编译命令、导出与发行打包流程 |
| [`build/release-checklist.md`](build/release-checklist.md) | SemVer 与 alpha/beta/rc 发版清单：版本号同步落点、验证、打 tag、CI 出包与 Pre-release |
| [`bundled-resources/bundled-resources.md`](bundled-resources/bundled-resources.md) | 编译时内置资源 `bundled/` 的分类规则与打进包、拷到 `user://mods/bundled/` 的机制 |
| [`../engine/README.md`](../engine/README.md) | 魔改引擎落点：Godot 补丁序列、显示能力契约与 FSR3.1 扩展 manifest |
| [`roadmap/project-roadmap.md`](roadmap/project-roadmap.md) | 阶段进度（Phase 0–16）与项目非目标 |

## 移动端

| 文档 | 用途 |
| --- | --- |
| [`mobile/mobile-enhancement-overview.md`](mobile/mobile-enhancement-overview.md) | **移动端总入口**：Android/桌面能力矩阵（含 iOS 已搁置记录列）、已落地与待推进指针、真机验收与完整文档地图 |
| [`../game/hud/README.md`](../game/hud/README.md) | 手机 HUD 布局（`tm_phone.gd`、触屏留位、强制环境变量）与 16 种风格 |
| [`../scripts/README.md`](../scripts/README.md) | Android 真机自动化测试（`android_device_test.py`）的用法、用例分组与报告 |

> 当前移动端范围聚焦 Android 与移动端通用功能；iOS 适配已搁置（见 [`plans/ios-port.md`](plans/ios-port.md) 顶部决策）。
> 其它专题（渲染档位、平台条件编译、用户数据、构建与权限）见总览的「文档地图」。

## 格式与资产

| 文档 | 用途 |
| --- | --- |
| [`kn5/kn5-format-spec.md`](kn5/kn5-format-spec.md) | KN5 二进制容器布局与 `vettura-kn5` 实际解析的字段顺序 |
| [`acdata/ac-data.md`](acdata/ac-data.md) | `.acd` 解密容器、AC 车目录结构与 INI/LUT 格式笔记 |
| [`visual-mods/visual-mods-compatibility-guide.md`](visual-mods/visual-mods-compatibility-guide.md) | 面向玩家与作者的 AC 视觉模组兼容规则、降级行为与贡献方式 |

## 子系统

### 物理（`physics/`）

| 文档 | 用途 |
| --- | --- |
| [`physics/physics-overview.md`](physics/physics-overview.md) | `vettura-physics` 的设计目标、后端契约、物理子系统清单与 Chrono 映射边界 |
| [`physics/physics-backend-abstraction.md`](physics/physics-backend-abstraction.md) | 面向 Rapier3D 迁移的后端抽象设计与完整控制面清单 |
| [`physics/physics-rapier3d-adapter.md`](physics/physics-rapier3d-adapter.md) | Rapier3D 适配层：API 分析与核心结构体到物理概念的映射 |
| [`physics/physics-chrono-removal.md`](physics/physics-chrono-removal.md) | 移除 `ChronoBackend`、改以 Rapier3D/Jolt 为主的迁移计划 |
| [`physics/physics-collision-design.md`](physics/physics-collision-design.md) | 后端迁移补充：车辆碰撞与多体世界契约（分层、冲击事件、CCD 与碰撞测试矩阵） |
| [`physics/physics-damage-design.md`](physics/physics-damage-design.md) | 碰撞损伤计划（仅 A/B）：分区判定、AC 原生部件级外观与性能衰减映射；C 档真塑性形变见 roadmap |
| [`physics/physics-events-design.md`](physics/physics-events-design.md) | 物理事件系统：统一事件目录与消费链路（换挡/发动机事件优先落地） |
| [`physics/physics-migration-checklist.md`](physics/physics-migration-checklist.md) | 物理后端迁移的逐阶段勾选检查清单与中止条件 |

### 渲染、FX 与音频

| 文档 | 用途 |
| --- | --- |
| [`rendering/rendering-pipeline-overview.md`](rendering/rendering-pipeline-overview.md) | 渲染层：Forward+/Mobile 后端、天空/环境、后处理、AC 材质映射与湿路面 |
| [`rendering/rendering-references.md`](rendering/rendering-references.md) | AC/CSP 草地与雨天渲染的外部资料核实及本地实测事实 |
| [`rendering/rendering-vs-rustyac-comparison.md`](rendering/rendering-vs-rustyac-comparison.md) | rustyAC 与本工程渲染实现的逐项对照 |
| [`fx/fx-architecture.md`](fx/fx-architecture.md) | `vettura-render::fx` 的天气/雨/草/灯光/粒子模块化接入与扩展流程 |
| [`audio/audio-integration.md`](audio/audio-integration.md) | 当前车模声浪实现：`addons/fmod`（Godot Audio Bus + On Demand）、GDScript `FmodAudio`、GUID 事件表与录制链路 |
| [`audio/audio-references.md`](audio/audio-references.md) | 外部项目音频方案评估与 AC bank/FSB5 格式的实测事实 |

### 遥测、用户数据、日志与赛规

| 文档 | 用途 |
| --- | --- |
| [`telemetry/telemetry-overview.md`](telemetry/telemetry-overview.md) | 实时遥测：`telemetry.cfg` 配置全表、JSON 帧格式与 UDP/TCP 输出 |
| [`user-data/user-data-directory.md`](user-data/user-data-directory.md) | 玩家数据 `mods/` `logs/` `config/` 的目录布局与归属规则 |
| [`logging/logging-module-overview.md`](logging/logging-module-overview.md) | 日志模块设计取舍、环形缓冲、`VetturaLogger` 与 panic 转储 |
| [`logging/logging-channels-reference.md`](logging/logging-channels-reference.md) | 日志五通道划分、`log.cfg` 清单 schema 与时序保证 |
| [`rules/ruleset-bundle-guide.md`](rules/ruleset-bundle-guide.md) | 从零编写赛规包（ruleset bundle）的教程，含 Lua 逃生舱与报错对照表 |
| [`rules/weekend-planning.md`](rules/weekend-planning.md) | 从零编写比赛周末清单（weekend plan）的教程、字段规则与常见错误 |

## 外部参考

| 文档 | 用途 |
| --- | --- |
| [`references/rustyac-code-snippets.md`](references/rustyac-code-snippets.md) | 逐文件摘录 rustyAC 中可借鉴的实现片段 |
| [`references/rustyac-project-review.md`](references/rustyac-project-review.md) | rustyAC 项目的优缺点评估与本工程可拿走的部分 |

## 方案文档（`plans/`）

| 文档 | 用途 |
| --- | --- |
| [`plans/主项目方案.md`](plans/主项目方案.md) | 主项目方案 v1.0：自研 sim-* 方向的设计定稿（与当前 Jolt 路线存在待决策分歧） |
| [`plans/controls-interface.md`](plans/controls-interface.md) | 统一控制接口方案（设备→语义→反馈），P0/P1 已落地、P2 起待排期 |
| [`plans/audio-pipeline.md`](plans/audio-pipeline.md) | 车模音频管线历史决策记录；当前实现以 [`audio/audio-integration.md`](audio/audio-integration.md) 为准 |
| [`plans/build-flavor.md`](plans/build-flavor.md) | dev / release 构建风味的定义、派生规则与运行时判定（已实现） |
| [`plans/ios-port.md`](plans/ios-port.md) | iOS 移动端适配方案与实测依据（**已搁置**，仅保留档案） |
| [`plans/ac-mod-compat.md`](plans/ac-mod-compat.md) | AC 视觉模组兼容分支的目标与源码优先热加载思路 |
| [`plans/ai-speed-dreams.md`](plans/ai-speed-dreams.md) | 参考 Speed Dreams Simplix 机器人引擎优化 AI 的方案 |
| [`plans/ai-top-pace.md`](plans/ai-top-pace.md) | AI 110 档在 992 + Daytona 追平人类最快圈速的方案与实测 |
| [`plans/race-control.md`](plans/race-control.md) | 赛会系统架构设计 v1.0（设计稿，待评审） |
| [`plans/race-control-rules.md`](plans/race-control-rules.md) | 赛会规则三层模型（事件→判定→结果）与事件块落地方案 |
| [`plans/race-control-scripting.md`](plans/race-control-scripting.md) | 声明式配置 vs Lua 的决策记录与沙箱边界（已实现） |
| [`plans/race-control-multiplayer.md`](plans/race-control-multiplayer.md) | 多人联机下赛会判罚的本地预测、权威决策与云端复核设计讨论稿 |
| [`plans/race-penalties.md`](plans/race-penalties.md) | 赛会判罚现状盘点与差距清单（架构部分已被 `race-control.md` 取代） |
| [`plans/race-weekend.md`](plans/race-weekend.md) | 比赛周末编排（`race-weekend` crate）的范围与状态机设计 |
| [`plans/session-format.md`](plans/session-format.md) | 按赛制可配置会话参数（Session Format）v1.1 与各阶段落地进度 |
| [`plans/atmosphere-weather.md`](plans/atmosphere-weather.md) | 标准大气与动态天气接入方案（`icao-isa` 主选、`hpr_atmos` 可选，含维护性评估；暂未改代码） |
| [`plans/csp-support.md`](plans/csp-support.md) | CSP 支持方案与全面调查：分层目标、配置/物理语义地图、官方资料索引与分阶段路线 |
