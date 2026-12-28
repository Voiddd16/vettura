# 贡献指南 / Contributing

项目总览见 [`README.md`](README.md)，AI 助手与仓库地图见 [`AGENTS.md`](AGENTS.md)，设计与方案文档总入口见 [`docs/README.md`](docs/README.md)。本文件说明提 issue、分类与提交代码时需要遵守的约定。
See [`README.md`](README.md) for the overview, [`AGENTS.md`](AGENTS.md) for the repository map, and [`docs/README.md`](docs/README.md) for design docs. This file covers issue, label and code contribution conventions.

## 提 issue 前 / Before Opening an Issue（中文）

1. 搜索已有 issue，并查看 [`CHANGELOG.md`](CHANGELOG.md)、[`README.md`](README.md) 的「已知限制」与 [`docs/roadmap/project-roadmap.md`](docs/roadmap/project-roadmap.md)（含非目标与已搁置项，如 iOS 适配）。
2. 选择与诉求对应的模板；仓库已关闭空白 issue。
   - **缺陷报告**：崩溃、加载、物理、音频、渲染、UI、平台问题；
   - **功能请求 / 改进**：新功能与工程优化；
   - **模组 / 资产兼容报告**：AC 车模 / 赛道 / 车库 / 视觉模组、赛规包与周末清单；
   - **本地化 / 翻译**：译文问题、新增语言支持、提交或校对语言包。
3. 填清版本与构建信息（`config/version`、`dev` / `release` flavor、大厅右下角 `dev · 构建时间 · commit` 构建戳）、平台与硬件、日志片段（`user://logs/vettura.<日期>.log`）。

### 资产与凭证红线

**不要上传或提交** AC 模组文件（`.kn5` / `data.acd` / 贴图 / 整包）、`addons/fmod` 二进制、`.fmod.env`、FMOD 账号密码，以及任何 `mods/` / `bundled/` 中的非本仓库许可资源。只贴名称、目录层级、报错字段与文字日志。安全问题请使用私密报告，不要发公开 issue。

### 标签速查

| 维度 | 标签 | 用途 |
| --- | --- | --- |
| 类型 | `bug`、`enhancement`、`documentation`、`mod-compat`、`i18n` | 由模板自动附加，或人工分类 |
| 优先级 | `priority:blocker`、`priority:high` | beta 阶段重点标注阻断与严重问题 |
| 平台 | `platform:android`、`platform:desktop`、`platform:macos`、`platform:windows`、`platform:linux` | 区分真机与桌面问题 |
| 模块 | `area:physics`、`area:kn5`、`area:audio`、`area:render`、`area:ui`、`area:race-control`、`area:mobile`、`area:build` | 按子系统分派 |
| 状态 | `status:needs-triage`、`status:needs-logs`、`beta-blocking` | 待分类 / 待补日志 / beta 阻断项 |
| 语言 | `lang:zh_CN`、`lang:en` | 其他语言按需创建 `lang:<locale>` |

### 提交代码

- **提交信息**：中文 commit message，一事一提交，写清动机；推送沿用仓库约定 `git push origin release/<minor>:main`（详见 `AGENTS.md`）。
- **crate 边界**：工程没有 cargo workspace，每个 crate 是独立 Cargo 工程；4 个 Rust 扩展（`ext/kn5`、`ext/sim`、`ext/render`、`ext/controls`）互不依赖；纯 Rust 库不依赖 godot-rust、保持 headless 可测；`godot/` 胶水库可依赖 godot 但绝不定义 `GodotClass`。
- **文案与 i18n**：当前支持 `zh_CN` / `en`，中文原文就是翻译 key。静态 `.tscn` 靠 `auto_translate`，动态文本用 `I18n.t("中文模板", [参数])`；新增任何可见文案必须同时在 `game/i18n/i18n.gd` 的 `EN` 字典补英文，并跑 `godot --headless --path . res://game/i18n_smoke.tscn`。
- **验证**：至少跑 `python3 scripts/build.py check` 与 `python3 scripts/build.py test`，以及改动相关的 headless 冒烟场景（见 `AGENTS.md`「常用命令」与 `docs/build/release-checklist.md`）。`--quit-after N` 是帧数不是秒。
- **忽略项**：`mods/`、`bundled/`、`target/`、`build/`、`.godot/`、`addons/fmod`（生成目录）等均不入库，见 `AGENTS.md`「已知坑」。

---

## Before Opening an Issue（English）

1. Search existing issues and check [`CHANGELOG.md`](CHANGELOG.md), the "Known Limitations" section of [`README.md`](README.md), and [`docs/roadmap/project-roadmap.md`](docs/roadmap/project-roadmap.md) (including non-goals and shelved items such as the iOS port).
2. Pick the matching template; blank issues are disabled.
   - **Bug Report**: crashes, loading, physics, audio, rendering, UI or platform defects.
   - **Feature Request**: new features and engineering improvements.
   - **Mod & Asset Compatibility**: AC cars / tracks / garages / visual mods, ruleset bundles and weekend plans.
   - **Localization & Translation**: translation issues, new language requests or language pack submissions.
3. Include version and build info (`config/version`, `dev` / `release` flavor, the lobby's `dev · build time · commit` stamp), platform and hardware, and log snippets (`user://logs/vettura.<date>.log`).

### Asset & Credential Red Line

**Do NOT upload or commit** AC mod files (`.kn5`, `data.acd`, textures, full packs), `addons/fmod` binaries, `.fmod.env`, FMOD credentials, or any `mods/` / `bundled/` resources outside this repository's license. Provide names, directory layout, error fields and text logs only. Report security concerns privately rather than in a public issue.

### Labels

| Dimension | Labels | Purpose |
| --- | --- | --- |
| Type | `bug`, `enhancement`, `documentation`, `mod-compat`, `i18n` | Auto-applied by templates or set manually |
| Priority | `priority:blocker`, `priority:high` | Blockers and severe issues during beta |
| Platform | `platform:android`, `platform:desktop`, `platform:macos`, `platform:windows`, `platform:linux` | Device vs desktop issues |
| Area | `area:physics`, `area:kn5`, `area:audio`, `area:render`, `area:ui`, `area:race-control`, `area:mobile`, `area:build` | Subsystem routing |
| Status | `status:needs-triage`, `status:needs-logs`, `beta-blocking` | Triage, missing logs, beta blockers |
| Language | `lang:zh_CN`, `lang:en` | Create `lang:<locale>` as new languages are added |

### Submitting Code

- **Commit messages**: Chinese commit messages, one concern per commit, stating the motivation; push using the repository convention `git push origin release/<minor>:main` (see `AGENTS.md`).
- **Crate boundaries**: No cargo workspace; every crate is an independent Cargo project. The four Rust extensions (`ext/kn5`, `ext/sim`, `ext/render`, `ext/controls`) must not depend on each other; pure Rust crates must not depend on godot-rust and stay headless-testable; the `godot/` glue crates may depend on godot but must never define a `GodotClass`.
- **Copy & i18n**: Currently `zh_CN` / `en`, with Chinese source text as the translation key. Static `.tscn` text uses `auto_translate`; dynamic text uses `I18n.t("中文模板", [args])`. Any new user-visible string must be added to `I18n.EN` in `game/i18n/i18n.gd`, and `godot --headless --path . res://game/i18n_smoke.tscn` must pass.
- **Verification**: Run at least `python3 scripts/build.py check` and `python3 scripts/build.py test`, plus relevant headless smoke scenes (see "Common Commands" in `AGENTS.md` and `docs/build/release-checklist.md`). `--quit-after N` counts frames, not seconds.
- **Ignored paths**: `mods/`, `bundled/`, `target/`, `build/`, `.godot/`, `addons/fmod` (generated) and similar paths are not tracked; see "Known Pitfalls" in `AGENTS.md`.
