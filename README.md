<div align="center">

<img src="icon.svg" width="88" height="88" alt="Vettura 图标">

# Vettura

**以 Godot 4.8 为运行时的拟真赛车工程：直读 Assetto Corsa 车模与物理数据，不做资产转换，桌面与 Android 双端可跑。**

[![Godot 4.8](https://img.shields.io/badge/Godot-4.8-478cbf)](project.godot)
[![Rust 1.101+](https://img.shields.io/badge/Rust-1.101%2B-dea584)](rust-toolchain.toml)
[![平台](https://img.shields.io/badge/平台-macOS%20%7C%20Windows%20%7C%20Linux%20%7C%20Android-0f766e)](#快速开始)
[![版本](https://img.shields.io/badge/版本-0.0.1-1f2937)](CHANGELOG.md)
[![许可](https://img.shields.io/badge/License-MITNC--1.0-6d28d9)](LICENSE)

[快速开始](#快速开始) · [它能做什么](#它能做什么) · [使用](#使用) · [架构](#架构) · [文档](docs/README.md) · [dev 构建（Actions）](https://github.com/Voiddd16/vettura/actions/workflows/dev-build.yml)

</div>

---

## 它能做什么

把本地的 Assetto Corsa 车模、赛道与车库模组放进 `mods/`，Vettura 会直接解析 `.kn5` / `data.acd` / INI / LUT，在 Jolt 物理世界里生成可驾驶的车辆与赛道：

| 能力 | 说明 |
| --- | --- |
| **原格式直读** | KN5 节点树、网格、材质与内嵌 DDS 贴图；`data.acd` 解密与 AC 参数 → `VehicleSpec` 映射，加载时不转格式 |
| **拟真车辆物理** | Jolt 固定步长（默认 600 Hz）之上叠加 AC 数据驱动的轮胎 Magic Formula、悬架几何、涡轮/扭矩曲线、差速器、刹车热衰减、空气动力学与 ERS；可选 Chrono::Vehicle 后端 |
| **完整赛道与比赛** | 表面表、`groove.ini` 橡胶进化、天气与积水、`fast_lane.ai` / `pit_lane.ai` AI 车流、分段计时，以及赛会规则与比赛周末编排 |
| **视觉与音频** | Forward+ / Mobile 双渲染管线、雨/草/灯光/粒子 FX、AC 视觉兼容层；FMOD 播放车模声浪（`addons/fmod`） |
| **多端操控与界面** | 键盘 / 手柄 / 触屏踏板 / 体感倾斜转向，GT7 与 Classic 两套 HUD，简体中文 / English 双语界面 |

## 快速开始

### 环境要求

| 依赖 | 要求 |
| --- | --- |
| Godot | **4.8**（桌面 Forward+ / 移动端 Mobile） |
| Rust | **stable ≥ 1.101**（使用 1.101 稳定的 `#[optimize]`） |
| 物理引擎 | Jolt Physics（已在 `project.godot` 启用） |
| Python | ≥ 3.10，仅工程脚本需要；只用标准库，无需 pip/uv |
| macOS 额外 | Xcode Command Line Tools（`xcode-select -p`） |

### 最短路径

```bash
git clone https://github.com/Voiddd16/vettura.git && cd vettura
rustup update stable                      # 确认 rustc >= 1.101
python3 scripts/prepare_fmod_addon.py     # 用官方 FMOD 2.03.16 SDK 生成 addons/fmod
python3 scripts/build.py host             # 编译 4 个 Rust GDExtension（debug）
```

然后用 **Godot 4.8** 打开 `project.godot`，编辑器会重建 `.godot/` 导入缓存，按 `F5` 运行主场景 `res://game/lobby.tscn`。

**成功标志**：进入 3D 车库大厅，右下角显示版本与构建信息，顶部可见「车辆库 / 赛道 / 车库模组 / 设置」与「开始游戏」入口。大厅 UI 不依赖外部资产即可打开；要看到真实车辆和赛道，请按[下方说明](#放入-ac-模组)把 AC 模组放进 `mods/`。

> 没有安装 FMOD 或只想先跑 UI / 物理时，可以跳过 `prepare_fmod_addon.py` 与扩展编译，直接在 Godot 中打开工程；加载真实车模与赛道需要 4 个 Rust 扩展就位。

## 使用

### 大厅与驾驶

1. 在大厅选择车辆、涂装、赛道与车库模组，设置界面语言与操控方式（写入 `user://settings.cfg`）；3D 背景可拖动旋转、滚轮缩放。
2. 点「开始游戏」进入赛前配置页：选择天气（晴 / 小雨 / 暴雨）、AI 对手数量（0 = 自由驾驶）与模式（正赛 / 排位 / 练习 / 冲刺，以及比赛周末清单）。
3. 进入 `game/drive.tscn`：真实赛道 + 选中车辆 + AI 对手。按 `F1` 或在游戏内设置切换 **GT7 / Classic** HUD；右上角控制菜单可暂停、调整视角与重置车辆。
4. 「展厅预览」进入 `game/main.tscn`，只看车模与多视角环绕，不接赛道物理。

### 放入 AC 模组

`mods/` 是统一的 mod 根目录，启动时由 `ModLibrary` 递归扫描并自动分类：

- **车辆**：含 `data.acd` / `data/car.ini` 与 `.kn5`；
- **赛道**：含 `models*.ini`、`surfaces.ini`、`ai/fast_lane.ai` 或 `ui_track.json`；
- **车库**：有 `.kn5` 但不属于车或赛道的展示场景。

扫描顺序为「玩家自选模组根目录」→ `res://mods` → `user://mods`（自动创建）→ 桌面导出版可执行文件旁的 `mods/`。包目录（如 `某车包/assettocorsa/content/cars/xxx`）会继续向下递归识别。`mods/` 体积可达数 GB，**不纳入版本库，也不随包分发**；AC 资产仅用于本地开发验证，请勿提交或再分发。

**Android**：`user://` 是应用私有目录，文件管理器无法直写。首次运行会调用系统文件夹选择器（SAF）让你选一个空文件夹作为软件根目录（建议新建 `vettura`），游戏在其下创建 `mods/`；大厅「模组目录」可随时更换。共享存储直读需要在面板中授予「所有文件访问」权限。

## 构建与验证

工程**没有 cargo workspace**：每个 crate 是独立 Cargo 工程（自带 `Cargo.toml` / `Cargo.lock`），统一用 `--manifest-path <crate>/Cargo.toml` 或 `scripts/build.py` 驱动，共享根 `target/` 避免重复编译 Jolt 与 godot-rust。

| 想得到什么 | 命令 |
| --- | --- |
| 逐 crate 检查（check + clippy，警告视为错误） | `python3 scripts/build.py check` |
| 逐 crate 单元测试 | `python3 scripts/build.py test` |
| 4 个 Rust 扩展（debug） | `python3 scripts/build.py host` |
| 导出 dev 包（macOS 示例） | `python3 scripts/build.py -p macos+arm64 --flavor dev --export` |
| 矩阵与可用性预览 | `python3 scripts/build.py --list` |
| 交互构建菜单 | `python3 scripts/build.py` |

无头冒烟验证（最后一行应为对应的 `[...] PASS`，退出码 0）：

```bash
godot --headless --path . res://game/i18n_smoke.tscn
godot --headless --path . res://game/lobby_smoke.tscn
godot --headless --path . res://game/drive_smoke.tscn
godot --headless --path . res://probes/baseline.tscn       # 需本地 mods/ 真车与赛道
python3 scripts/load_probe.py                              # 合成车模加载性能探针
```

CI 会在推 `dev` 分支时产出 Windows / Linux / Android 的未签名 dev 包（Actions 产物保留 1 天）；macOS 包使用上面的命令在本地导出。完整矩阵、导出预设与故障排查见 [`docs/build/build-guide.md`](docs/build/build-guide.md)。

## 架构

```mermaid
flowchart TB
    UI["Godot 4.8 · GDScript<br/>大厅 / 驾驶 / HUD / 设置"] --> EXT
    subgraph EXT["4 个独立 Rust GDExtension（互不依赖）"]
        E1["ext/kn5<br/>Kn5File · Kn5SceneBuilder"]
        E2["ext/sim<br/>AcCar · VehicleBody · WorldBody"]
        E3["ext/render<br/>AcVisualCompat"]
        E4["ext/controls<br/>ControlHub"]
    end
    EXT --> GLUE["godot/ 胶水库<br/>仅转换与日志，不定义 GodotClass"]
    EXT --> CORE["纯 Rust 库（headless 可测）<br/>kn5 · acdata · assets · physics · track · world<br/>controls · race-control · race-weekend · render"]
    CORE --> JOLT["Jolt Physics"]
    UI --> FMOD["addons/fmod + FmodAudio<br/>FMOD 2.03.16 音频插件"]
```

拆分约束：每个扩展 crate 都会导出 `gdext_rust_init` 并注册自己链接的 `GodotClass`，因此扩展之间**零依赖**；可复用的转换代码下沉到 `godot/` 胶水库。核心格式解析与物理求解不依赖 Godot，`tools/` 下的 CLI 可直接复用。

<details>
<summary>展开完整目录地图</summary>

```text
vettura/
├── project.godot                 # Godot 工程配置（主场景 game/lobby.tscn、Jolt、Forward+）
├── kn5/  acdata/  assets/        # KN5 解析 / ACD+INI / AC 目录与 VehicleSpec 映射
├── physics/  track/  world/      # 车辆物理 / 赛道纯数据 / Jolt 多车世界
├── controls/                     # ControlFrame ↔ FeedbackFrame 双向接口规范
├── race-control/  race-weekend/  # 赛会规则集 / 比赛周末编排
├── audio/  render/               # sfx GUID 表与 bank 定位 / AC 视觉兼容
├── godot/{common,kn5}/           # Godot 胶水库（不定义 GodotClass）
├── ext/{kn5,sim,render,controls}/# 4 个独立 GDExtension
├── tools/                        # kn5-inspect / acd-inspect / render-inspect
├── game/                         # 主游戏场景、HUD、控制、FX 与回归冒烟
├── probes/                       # Rust / 桌面验证探针（GDScript 场景）
├── stylized/                     # 风格化 shader 展台
├── engine/                       # Godot 补丁序列、显示能力契约、扩展 manifest
├── scripts/                      # Python 标准库构建 / Android 导出 / 检查工具
├── addons/                       # fmod（生成）、godot_mcp、vettura_bundle
├── docs/                         # 分类设计文档，总入口 docs/README.md
└── mods/                         # 本地 AC 模组（gitignore + .gdignore）
```

每个 crate 与 `game/` 内都有各自的 `README.md`；AI 助手的仓库导航见 [`AGENTS.md`](AGENTS.md)。

</details>

<details>
<summary>展开物理子系统一览</summary>

车辆物理直接读取 AC 的 `car.ini` / `engine.ini` / `drivetrain.ini` / `suspensions.ini` / `tyres.ini` / `aero.ini` / `brakes.ini` 与赛道 `groove.ini` / `surfaces.ini`，以「Jolt 线性底座 + 平行力 / 乘性倍率 / 输入修正」叠加，默认参数不改变 Jolt 原有行为：

| 子系统 | 覆盖内容 |
| --- | --- |
| 轮胎 | `DY0/DX0`、`FZ0`/`LS_EXP*` 载荷敏感、松弛长度、Magic Formula 滑移曲线、胎温/胎压/磨损、平点与抱死振动、联合滑移摩擦圆、动态水膜 |
| 悬架 | 渐进弹簧与 bump/rebound stop、两级阻尼、静态/动态外倾、侧倾中心与 anti-dive/anti-squat、caster/KPI、半主动/全主动执行器 |
| 动力总成 | `power.lut` 全扭矩曲线、涡轮滞后、`COAST_REF` 收油制动、换挡/离合器时间、限滑差速器、软限速器、换挡断油与自动补油、手刹 |
| 空气动力学 | 逐翼攻角 × 离地表 LUT、前后轴分配、侧向力与回正横摆力矩、DRS、脏空气尾流、海拔空气密度 |
| 热与环境 | 刹车双质量热浸、发动机水温/油温、三层胎温与 `PERFORMANCE_CURVE`、冬季负温、阳光→路温→胎温演化 |
| 车身与世界 | 惯量张量、燃油载荷与油耗、ERS、ABS/TC 闭环、赛道橡胶堆积、AI 控车、分段计时、碰撞碎片、确定性回放 |

设计取舍与已知边界（Jolt 轮胎力与轮毂冲量耦合、Chrono 仅平地工况、AC 悬架硬点坐标系不一致）见 [`docs/physics/physics-overview.md`](docs/physics/physics-overview.md)。

</details>

## 文档

| 想了解 | 入口 |
| --- | --- |
| 全部设计文档索引 | [`docs/README.md`](docs/README.md) |
| 架构分层与数据流 | [`docs/architecture/architecture-overview.md`](docs/architecture/architecture-overview.md) |
| 环境、编译、导出与测试 | [`docs/build/build-guide.md`](docs/build/build-guide.md) |
| GDExtension 接口与场景探针 | [`docs/godot/godot-integration.md`](docs/godot/godot-integration.md) |
| 物理设计与 Chrono 边界 | [`docs/physics/physics-overview.md`](docs/physics/physics-overview.md) |
| 渲染管线与移动端能力矩阵 | [`docs/rendering/rendering-pipeline-overview.md`](docs/rendering/rendering-pipeline-overview.md) · [`docs/mobile/mobile-enhancement-overview.md`](docs/mobile/mobile-enhancement-overview.md) |
| 音频 / 遥测 / 赛规与周末清单 | [`docs/audio/audio-integration.md`](docs/audio/audio-integration.md) · [`docs/telemetry/telemetry-overview.md`](docs/telemetry/telemetry-overview.md) · [`race-control/RULESET.md`](race-control/RULESET.md) · [`race-weekend/WEEKEND.md`](race-weekend/WEEKEND.md) |
| 版本变更记录 | [`CHANGELOG.md`](CHANGELOG.md) |

开发辅助：`addons/godot_mcp` 提供 MCP 服务供 AI/CLI 操作场景与脚本（见 [`addons/godot_mcp/README.zh.md`](addons/godot_mcp/README.zh.md)）；`scripts/` 脚本用法见 [`scripts/README.md`](scripts/README.md)，其中包括 FMOD 插件生成与 Android 真机自动化测试。

## 已知限制

- **尚无正式发行版**：仓库没有 Release 成品，可下载的只有 Actions 上短期保留的未签名 dev 包；运行 dev 包可能需要手动放行系统安全提示。
- **iOS / iPadOS 已搁置**：当前仅面向 Android 与桌面平台，见 [`docs/plans/ios-port.md`](docs/plans/ios-port.md)。
- **不含任何 AC 资产**：车辆、赛道与车库模组需自行准备并放入 `mods/`；本地 `mods/` / `bundled/` 资源不在本仓库许可范围内。
- **许可不是 OSI 开源许可**：见下方说明。

## 许可证

除另有说明，本仓库代码与文档以 **MIT + NO CLAUDE License（MITNC-1.0）** 发布，全文见 [`LICENSE`](LICENSE)：

- 对非 **Excluded Party** 的个人与组织，条款等同 MIT（可自由使用、修改、商用与再分发）；
- 对 **Anthropic, PBC 及其关联方**、为其行事的员工/代理，以及其拥有、运营或控制的爬虫、训练管线、模型与产品服务（含 Claude、Claude Code、ClaudeBot 等），**不授予任何版权、专利或其他许可**；
- 副本或派生作品须保留版权声明、许可声明与第 2 节（NO CLAUDE EXCLUSION），不得向 Excluded Party 再许可、转让或出售。

这是 **source-available（源码可得）许可，不是 OSI 认定的开源许可**，GitHub 会将其标为 `Other`。第三方组件、Barlow 字体、FMOD 专有组件及本地 `mods/` / `bundled/` 资源不在本许可范围内，详见 [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)。各 Rust crate 的 `Cargo.toml` 通过 `license-file` 指向根 `LICENSE`；除非明确说明，提交的贡献按同一许可授权。
