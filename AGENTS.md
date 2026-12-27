# AGENTS.md — AI 助手仓库导航

给 AI 助手（OpenCode / Claude / 其他 agent）的项目地图与工作规则。
人类读者请看 [`README.md`](README.md) 与 [`docs/README.md`](docs/README.md)（文档总入口）；
深入设计看 [`docs/architecture/architecture-overview.md`](docs/architecture/architecture-overview.md)。

## 项目一句话

拟真赛车游戏主工程：**Godot 4.8 + 4 个独立 Rust GDExtension + `addons/fmod` 插件（fmod-gdextension）+ Rust（无 workspace）**。
每个 crate 都是独立 Cargo 工程；kn5 / sim / render / controls 各出一个 `.gdextension`，
**扩展之间零依赖**，共享代码放在不定义 `GodotClass` 的胶水库里。
Rust 负责 AC 格式解析（KN5/ACD/INI）、车辆物理（Jolt 底座 + Chrono 可选后端）；
FMOD 音频由 `addons/fmod`（Godot Audio Bus + On Demand）与 GDScript `FmodAudio` 负责；
GDScript 只做 UI/流程。加载时直读 AC 原格式，不做资产转换。

## 仓库地图（每个目录是什么 / 不是什么）

> 每个 crate 目录内都有 `README.md`（模块地图、关键入口、边界、验证命令）；
> 下表只给取舍概览，进入 crate 先读它的 README。

| 目录 | 是什么 | 不是什么 |
| --- | --- | --- |
| `kn5/` | `vettura-kn5`：KN5 二进制解析（节点树/网格/材质/内嵌 DDS 解码/合成车模） | 不做 Godot 资源转换 |
| `acdata/` | `vettura-acdata`：`.acd` 解密 + INI/LUT 解析 | 不管车目录结构 |
| `assets/` | **代码 crate** `vettura-assets`：AC 车目录组织 + AC 参数→`VehicleSpec` 映射 + 赛道目录组装（`TrackModule`） | **不是资产文件目录！** 资产在 `mods/` |
| `physics/` | `vettura-physics`：`VehicleSpec/State/Controls` + `VehicleBackend` trait + 固定步长 `Simulation`（默认 600 Hz）+ Simple/Chrono 后端 | 不含赛道碰撞（那是 world/） |
| `track/` | `vettura-track`：赛道/环境**纯数据**——表面表、橡胶进化、天气、AI 线（`AiSpline`）、计时分段（**无 Jolt、不解析资产**） | 不含控制律/世界/解析 |
| `controls/` | `vettura-controls`：驾驶员接口**双向规范语义**——`ControlFrame`（输入：符号/单位/换挡边沿）+ 轴整形 + 设备 profile（TOML）+ 多设备聚合 + `FeedbackFrame`（输出：七轨触觉/扭矩预算/`TactileSink` 插槽），纯 Rust 可 headless 测，方案见 `docs/plans/controls-interface.md` | 不做设备发现、不做 Godot、不发力反馈报文 |
| `race-control/` | `vettura-race-control`：赛会规则集（事件块 TOML schema / 校验 / 摘要）+ 求值器（`RaceControl`：tick 状态机 / 罚单账本 / 名次 / 19 种赛制），本地与服务端共用，规范见 `race-control/RULESET.md` | 不含物理、Godot、资产解析、UI 文案 |
| `race-weekend/` | `vettura-race-weekend`：比赛周末编排（清单 TOML / 校验 / 摘要 / 状态机 / 发车格与倒序 / 分段晋级），本地与服务端共用，规范见 `race-weekend/WEEKEND.md` | 不含判罚（走 `race-control`）、不含时刻表与积分 |
| `world/` | `vettura-world`：Jolt 世界——碰撞三角网安装、多车调度、车辆适配、AI 控制律、圈速计时、遥测、碎片（**只吃纯数据，不解析资产**） | 不做渲染 |
| `audio/` | `vettura-audio`：只剩 `sfx/GUIDs.txt` 事件表 + bank 定位（供 `AcCar` 诊断；**不再链接 FMOD**） | 不解析 bank/FSB、不播放（播放由 `game/audio/fmod_audio.gd` + `addons/fmod` 负责） |
| `godot/` | **Godot 胶水库**（依赖 godot，但**不定义任何 `GodotClass`**，可被多个扩展安全链接）：`common/`（日志、`res://` 路径）、`kn5/`（KN5→网格/材质/贴图缓存/分帧） | 不放扩展类、不放业务逻辑 |
| `ext/` | **4 个独立 Rust 扩展**（各自 cdylib + `.gdextension`，互不依赖）：`kn5/`（`Kn5File`/`Kn5SceneBuilder`）、`sim/`（`AcCar`/`VehicleBody`/`WorldBody`/`VetturaLogger`）、`render/`（`AcVisualCompat`）、`controls/`（`ControlHub`：输入/反馈唯一桥） | 不互相依赖；类必须各自独占；FMOD 不在 Rust 扩展里 |
| `probes/` | 只剩 **Rust/桌面验证探针**（GDScript 场景，无 Rust 代码，见其 README） | 不是 crate，不放游戏 UI |
| `game/` | 主游戏场景与回归冒烟（GDScript）：大厅/车库/车辆预览/模组目录/设置/布局；`game/hud/` 是可切换 HUD（`styles/gt7`、`styles/classic`，见其 README） | 不是 Rust 冒烟 |
| `stylized/` | 风格化渲染子项目：玻璃/HUD/颜色/形状/光照/滤镜 shader 框架（纯 shader+GDScript，见其 README） | 不放游戏逻辑/物理/Rust |
| `tools/` | `kn5-inspect` / `acd-inspect` / `render-inspect` CLI（格式逆向排查用，各自独立工程） | — |
| `engine/` | **魔改引擎落点**：Godot 补丁序列（`patches/`）、显示能力契约（`display_contract.json`）、扩展 manifest（`mods/`） | 不是 crate；不放引擎源码/二进制 |
| `scripts/` | Python 标准库构建脚本：`build.py`（host/android/apk/check/test）、`android.py`、`extensions.py`（扩展清单）、`clean.py`、`fetch_fmod.py`、`fetch_godot.py`（给 CI 下 Godot）、`load_probe.py`、`check_platform_refs.py` + `check_platform_excludes.py`（平台目录裁剪的两条检查） | 不是游戏代码 |
| `.github/workflows/` | `nightly.yml`：每晚全平台构建（check+test / macOS+Linux 导出 / Android APK）；`dev-build.yml`：推 `dev` 分支即出 Windows/Linux/Android 的 dev 包（产物名带构建时间、保留 1 天、失败静默重试 3 次；macOS 只在本地出）。**都不带任何 mod 内容**（`--no-bundle`），靠 `export_presets.example.cfg` 补预设，见 `docs/build/build-guide.md` §5.5–5.6 | 不是可执行代码 |
| `docs/` | 分类设计文档 + `README.md`（总入口）+ `mobile/`（移动端总览）+ `plans/`（方案文档，如主项目方案评审稿） | — |
| `mods/` | **游戏 mod 根目录**（车模/赛道/车库，递归扫描自动分类；数 GB，gitignore + `.gdignore`） | **不是测试代码！** |
| `addons/` | `fmod`（魔改 fmod-gdextension：Godot Audio Bus + On Demand；源码/各平台库/Distance Filter 插件都随仓库）+ `godot_mcp`（AI 操作 Godot 的 MCP 服务）+ `vettura_bundle`（内置资源导出钩子，见 `docs/bundled-resources/bundled-resources.md`） | `godot_mcp`/`vettura_bundle` 导出时排除；`fmod` **必须随包导出**（预设 exclude_filter 只点名排除前两者）；`godot_mcp` 的 autoload 会被临时摘除 |
| `platform/` | **平台专用文件**：`<tag>/`（android/ios/macos/windows/linux/desktop）+ `common/`，导出时按预设的 `exclude_filter` 裁掉别的平台（见 `docs/build/build-guide.md` §5.7） | 不是第二个 `game/`：只放差异，且**禁止** `.tscn`/`preload()` 静态引用 |
| `third_party/` | Chrono C++ 源码（按需拉取，gitignore，只跟踪 README） | — |
| `android/` `build/` `target/` `.godot/` `.cache/` | 构建产物 / 缓存 | 全部 gitignore，别提交 |
| `.claude/` `.agents/` `.codegraph/` | AI 技能 / 索引 | gitignore |

## Godot 场景分工约定

- **`probes/*.tscn` = Rust / 桌面验证探针**：`baseline`（真实赛道+车 20s）、`kn5_probe`、
  `fmod_probe`（fmod-gdextension 音频冒烟）、`load_probe`、`desktop_probe`、`race_probe`（赛会判定帧流）、
  `race_feed_probe`（外部 `race_info` → HUD）、`weekend_probe`（起周末 → 跳过一节 →
  换节 → 摆格 → arm）。headless 或桌面窗口可跑，验证的是 Rust/GDExtension 链路与真实渲染结果。
- **`game/*.tscn` = 主游戏场景**：`lobby`（游戏大厅：车库模组 + 选车/选赛道 +
  环绕镜头，也是 `project.godot` 主场景）、`drive`（WorldBody 真实赛道 + AI 对手 + GT7 HUD）、
  `track_picker`（赛道/布局选择）、`main`（展厅：浮空车+触摸+多视角+HUD）、
  `garage`（车模库）、`garage_mod_picker`（车库模组选择）、`settings_popup`
  （游戏内设置弹窗）、`smoke` / `garage_smoke` / `lobby_smoke` / `drive_smoke` /
  `i18n_smoke` / `layout_smoke` / `gyro_smoke`（倾斜转向映射与设置页同步）、
  `controls_smoke`（ControlHub 的字典契约：帧字段、换挡边沿、扭矩预算、deadman）、
  `touch_pedals_smoke`（触屏踏板两种布局的几何与接线）、
  `hud_mobile_smoke`（手机 HUD 只留紧凑信息板、给底部滑杆留位、子风格重写对层级）、
  `log_smoke`（日志/GDScript API
  冒烟，含 `LOG_SMOKE_PANIC=1` panic 转储验证）。
- **`stylized/showcase.tscn` = 风格化效果展示页**：六大类 shader 各一个展台（纯合成几何，
  不依赖 `mods/`），桌面窗口运行看效果。
- 新增游戏页面/控件放 `game/`；shader 效果放 `stylized/`；不要往 `probes/` 里加游戏 UI。

## 常用命令

```bash
# 日常：没有 workspace，逐 crate 检查/测试（脚本内部按 manifest-path 跑）
python3 scripts/build.py check                       # cargo check + clippy（逐 crate，警告视为错误）
python3 scripts/build.py test                        # cargo test（逐 crate）

# 只改某个 crate 时，直接对它跑
cargo check --manifest-path kn5/Cargo.toml
cargo test  --manifest-path world/Cargo.toml

# 构建 4 个 Rust 扩展（debug）；FMOD 插件库已随 addons/fmod 提供，无需 fetch SDK
python3 scripts/build.py host
for d in ext/kn5 ext/sim ext/render ext/controls; do cargo build --manifest-path $d/Cargo.toml; done
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn   # 音频冒烟

python3 scripts/build.py                             # 交互 TUI：选「平台+架构」→ 动作 → flavor → 确认
python3 scripts/build.py --list                      # 矩阵与可用性（哪些能编、哪些能导出）
python3 scripts/build.py -p macos+arm64 -p android+arm64 --flavor dev --export   # dev 包（给志愿者）
python3 scripts/build.py -p macos+arm64 --flavor release --export               # release 包
python3 scripts/build.py --platform all --dry-run     # 只打印计划
python3 scripts/build.py check|test|host|android|apk|all   # 固定动作（老用法，详见 scripts/README.md）
python3 scripts/build.py apk --hud classic                 # HUD 构建选项：auto|gt7|classic|all
python3 scripts/build.py apk                        # 导出 build/android/Vettura.apk（Gradle 构建；FMOD 随 addons/fmod 的 AAR 进包，无需 fetch/pack_fmod）

# 冒烟（--quit-after N 是帧数不是秒！）
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . --quit-after 1500 res://game/garage_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/i18n_smoke.tscn      # 中英切换/翻译完整性
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/drive_smoke.tscn    # 真实赛道+车驾驶冒烟
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/weekend_probe.tscn  # 周末编排 + 发车格 + HUD 字段
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/baseline.tscn   # 需 mods/ 真车

# 日志冒烟：上面任一场景跑完后，user 目录应有 vettura.<日期>.log
ls ~/Library/Application\ Support/Godot/app_userdata/Vettura/logs/   # macOS
VETTURA_LOG="info,vettura_assets::track=debug" /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/baseline.tscn

python3 scripts/load_probe.py                        # 合成车模加载性能探针（不依赖 mods/）

python3 scripts/engine_patch.py --list               # 魔改引擎补丁序列（engine/patches/*/series）
python3 scripts/engine_patch.py --source <godot> --check   # 校验补丁能否应用
```

真机资产测试（需本地 `mods/` 在位）：

```bash
cargo test --manifest-path assets/Cargo.toml --test track_module -- --ignored   # 真赛道
cargo test --manifest-path assets/Cargo.toml --test real_car     -- --ignored   # 真车数据映射
```

## 代码约定

- **语言**：注释与文档用中文（现状一致）；代码标识符英文。
- **UI 文案 / i18n**：当前支持 zh_CN / en。中文原文就是翻译 key：静态 `.tscn`
  文本靠 `auto_translate`，动态文本用 `I18n.t("中文模板", [参数])`；新增任何
  可见文案必须同时在 `game/i18n/i18n.gd` 的 `EN` 字典补英文。
- **位置**：GDScript 场景→`game/`（验证探针→`probes/`）；Python 脚本→`scripts/`；
  新扩展→`ext/<name>/`；新纯库→顶层新目录。**没有 cargo workspace**：每个 crate
  自带 `Cargo.toml` + `Cargo.lock` + 空 `[workspace]` 表，共用根 `target/`
  （见 `.cargo/config.toml` 的 `build.target-dir`）。
- **crate 边界（硬约束）**：
  - 纯 Rust 库（`kn5`/`acdata`/`physics`/`track`/`world`/`assets`/`audio`/`render`）
    不依赖 godot-rust，保持 headless 可测；
  - `godot/` 胶水库可以依赖 godot，但**绝不能定义 `GodotClass`**——它会被多个
    扩展同时链接；
  - `ext/*` 是唯一定义类的层，**扩展之间不能互相依赖**（两个 `#[gdextension]`
    会在同一个 dylib 里重复导出 `gdext_rust_init`，类也会被注册两次）；
  - 需要共享的 Godot 代码 → 放进 `godot/` 胶水库，不要 ext→ext。
- **依赖**：纯库之间可以用普通 path 依赖；扩展只依赖「纯库 + 胶水库」。
  宁可加 feature，不开新空 crate（Chrono 适配器只是 physics 的 feature，前车之鉴）。
- **提交**：中文 commit message，一事一提交，写清动机；推送方式
  `git push origin release/0.0.1:main`。
- **错误处理**：面向用户的降级给 warning（如默认车缺失），硬错误不静默吞。

## 已知坑（都踩过，别再踩）

1. **`mods/` 是游戏 mod 根目录不是测试**：车模/赛道/车库放这里，几 GB，
   gitignore + `.gdignore`（Godot 不导入）。运行时由 `game/mod_library.gd` 递归
   扫描并自动分类；工程内路径写 `res://mods/...`，用户导入写 `user://mods/...`。
2. **导出 APK 与 godot_mcp**：`addons/godot_mcp/*` 被 exclude_filter 排除（`addons/fmod` 保留），但插件注册的
   `MCPRuntimeProbe` autoload 指向 addons，真机启动报 Unrecognized UID。
   `scripts/android.py` 会在导出期临时摘除 autoload + `[editor_plugins]` 条目再恢复，
   不要手工改 `project.godot` 来"修"它。
3. **Android 链接**：`.cargo/config.toml` 里三个 android target 的
   `-C link-arg=-lc++_shared` 不能删——否则 dlopen 报 `__cxa_pure_virtual`，
   整个 GDExtension 加载失败。
4. **FMOD 与 APK（已迁移）**：音频改由 `addons/fmod`（fmod-gdextension，Godot Audio Bus +
   On Demand）提供，旧 Rust `ext/audio`、`audio` 的 FMOD runtime、WavWriterNRT、`pack_fmod.py`
   注入/重签路径已移除；插件库（macOS/Windows/Linux/Android AAR）与 Distance Filter 插件
   都在 `addons/fmod/` 下。Android 预设必须 `gradle_build/use_gradle_build=true`，AAR 由
   `FmodAndroidExportPlugin.gd` 带入；各预设的 `exclude_filter` 只排除 `addons/godot_mcp/*`
   与 `addons/vettura_bundle/*`，**不要**恢复 `addons/*`。旧 SDK 凭证缓存/`pack_fmod.py` 仅
   作为历史文件保留，构建不再调用。真机（小米 13 / Android 17）迁移后复测仍遇到
   `Studio::create` error 28 无声；FMOD 2.02.22 原生库也仍是 4 KiB 对齐，待升级 SDK 后复测。
5. **`--quit-after N` 是帧数**，不是秒；headless 编辑器会加载 EditorPlugin，
   插件日志走 `log_message` 信号不进 stdout。
6. **物理引擎**：`project.godot` 用 Jolt（`3d/physics_engine="Jolt Physics"`），
   车辆动力学走 `world/`(Jolt) 与 `physics/`(Chrono 可选) 两条链，共享 `VehicleSpec`。
   **现阶段不自研完整轮胎模型**（roadmap 非目标；与 `docs/plans/主项目方案.md`
   的自研 sim-* 方向是当前最大待决策分歧，评审记录见该目录）。
7. **MCP**：godot_mcp 配置在编辑器 `user://mcp_settings.cfg`（auto_start, port 9080）；
   会话里的 `godot` MCP 工具可用于场景/节点操作。
8. **显示管线**：`scaling_3d_mode` / `scaling_3d_scale` / `vrs_*` 不要写在场景里，
   统一走 autoload `DisplayPipeline`（`game/render/display_pipeline.gd`）；
   `RenderQuality` 会在全屏/设置变化时覆盖。FSR3.1 需要 `engine/` 补丁，stock
   4.8 只有 FSR1/FSR2/MetalFX/VRS/XR。
9. **Android 的 mods 只能从共享存储读**：`user://` 在
   `/data/data/com.vettura.game/files`，文件管理器进不去；SAF 的 `content://`
   又只有 Godot 认得（Rust `std::fs` 读不了 KN5/ACD）。所以玩家必须先在
   「模组目录」（`game/mod_root_picker.tscn`）里选一个**空文件夹**当根目录，
   游戏在里面建 `mods/`，并需要「所有文件访问」
   （`MANAGE_EXTERNAL_STORAGE`，已在 `export_presets.cfg` 声明）。
   **选目录一律用系统选择器**（`ModRoots.pick_root()` →
   `DisplayServer.file_dialog_show(OPEN_DIR)`），别在游戏里自绘目录列表；
   SAF 回的 `content://.../tree/primary%3Axxx` 由
   `ModRoots.resolve_selected_path()` 映射成真实路径（`primary:` = 内部存储，
   `downloads:` = 下载目录，`1A2B-3C4D:` = SD 卡；没有卷标的第三方 provider 拒绝）。
   选择失败时面板会显示「系统返回 / 解析为」两行——真机排查先看这两行。路径存
   `user://settings.cfg` 的 `[mods] root`；扫描根由 `ModRoots.mods_dir()` 提供，
   别再往 `ModLibrary` 里硬编码 `res://mods`。选择结果走 autoload 的
   `root_pick_finished` 信号，不要给系统对话框传绑定面板的 Callable。
10. **4 个 Rust 扩展互不依赖**：`ext/kn5`、`ext/sim`、`ext/render`、`ext/controls` 各自
    cdylib + `.gdextension`，共用根 `target/`。不要写 `ext/sim` 依赖 `ext/kn5`
    这类路径——两个 `#[gdextension]` 会让 `gdext_rust_init` 重复定义。需要复用
    Godot 转换代码就放进 `godot/kn5` / `godot/common`（它们没有类）。
    `tracing` 的全局 dispatcher 是**静态链接进每个 dylib** 的，不共享；所以
    kn5 / sim / render 三个装了日志的扩展都在 `InitStage::Scene` 各装一次
    subscriber，写同一个 `user://log.cfg` 指定的日志文件（O_APPEND），
    `VetturaLogger` 只管理 sim 扩展自己的那份（`ext/controls` 不装 subscriber）。
11. **每个 crate 有自己的 `Cargo.lock`**：改依赖后在对应目录跑一次 `cargo check`，
    别指望根目录有 workspace 锁文件；版本漂移时以 `scripts/build/extensions.py` 的
    清单为准逐个对齐。
12. **Android 传感器默认是关的**（Godot 4.4 起）：`Input.get_gravity()` /
    `get_gyroscope()` 只在 `project.godot` 的 `[input_devices]` 里显式打开
    `sensors/enable_gravity` / `sensors/enable_gyroscope` 后才返回数据，否则**恒为零
    向量且不报错** —— 倾斜转向/体感视角的表现就是「开关是开的、完全没反应」，
    `calibrate_gyro()` 也永远读不到中位。删这两个开关前先看 `game/gyro_smoke.gd`
    的 `_check_sensor_settings()`（它会红）。
13. **新增扩展后要让编辑器重扫**：`.godot/extension_list.cfg` 是编辑器生成的清单，
    新增/移动 `.gdextension` 后不重扫（`godot --headless --path . --editor --quit`），
    headless 运行就**不会加载**它，表现是"类不存在"（如 `ControlHub` 缺失 →
    `InputHub` 降级 → 车不动），而 cargo 全绿，极易误判。
14. **Android 返回键默认会直接退出 Activity**：Godot 4 的 `SceneTree.quit_on_go_back`
    默认 `true`，不关掉的话 `NOTIFICATION_WM_GO_BACK_REQUEST` 根本不会发，导航栈
    收不到返回（弹窗里按返回整个游戏退出）。`GameInput._ready()` 在 mobile 上设
    `get_tree().quit_on_go_back = false` 才进统一导航栈（真机验证过）；别删。

## 文档索引

| 文档 | 内容 |
| --- | --- |
| [`docs/README.md`](docs/README.md) | **文档总入口**：按分类列出全部文档与一句话用途 |
| [`docs/architecture/architecture-overview.md`](docs/architecture/architecture-overview.md) | **先读这个**：crate 图、职责与"不放入"、数据流 |
| [`docs/physics/physics-overview.md`](docs/physics/physics-overview.md) | 物理子系统全覆盖清单、设计取舍、Chrono 映射边界 |
| [`docs/godot/godot-integration.md`](docs/godot/godot-integration.md) | Godot 集成：扩展类、场景探针、冒烟层次 |
| [`docs/rendering/rendering-pipeline-overview.md`](docs/rendering/rendering-pipeline-overview.md) | 渲染层：Forward+/Mobile 后端、天空、后处理、材质映射、湿路面、上采样/动态分辨率/VRS |
| [`engine/README.md`](engine/README.md) | 魔改引擎落点：补丁序列、显示能力契约、FSR3.1 扩展 manifest/桥接 |
| [`docs/build/build-guide.md`](docs/build/build-guide.md) | 构建、环境、导出细节 |
| [`docs/bundled-resources/bundled-resources.md`](docs/bundled-resources/bundled-resources.md) | **编译时内置资源**：`bundled/` 按类别放车库/车辆/赛道/图形/音频，`--bundle` 原样打进包，运行时拷到 `user://mods/bundled/` |
| [`docs/audio/audio-integration.md`](docs/audio/audio-integration.md) / [`docs/audio/audio-references.md`](docs/audio/audio-references.md) | fmod-gdextension（Godot Audio Bus + On Demand）运行时、事件表与录制链路；外部音频评估与 bank 格式事实 |
| [`docs/telemetry/telemetry-overview.md`](docs/telemetry/telemetry-overview.md) | 实时遥测：`telemetry.cfg` 配置全表、JSON 帧格式、UDP/TCP 输出 |
| [`docs/fx/fx-architecture.md`](docs/fx/fx-architecture.md) | FX 子系统：天气/雨/草/灯光/粒子模块化接入与扩展流程 |
| [`docs/kn5/kn5-format-spec.md`](docs/kn5/kn5-format-spec.md) / [`docs/acdata/ac-data.md`](docs/acdata/ac-data.md) | 格式逆向记录 |
| [`docs/physics/physics-backend-abstraction.md`](docs/physics/physics-backend-abstraction.md) / [`docs/physics/physics-rapier3d-adapter.md`](docs/physics/physics-rapier3d-adapter.md) | Rapier3D 迁移：后端抽象设计与适配层细节 |
| [`docs/physics/physics-chrono-removal.md`](docs/physics/physics-chrono-removal.md) / [`docs/physics/physics-migration-checklist.md`](docs/physics/physics-migration-checklist.md) | Chrono 移除计划与逐阶段迁移检查清单 |
| [`docs/physics/physics-collision-design.md`](docs/physics/physics-collision-design.md) | 后端迁移补充：车辆碰撞与多体世界契约（`WorldBackend`、`ImpactEvent`、分层/CCD/测试矩阵） |
| [`docs/physics/physics-damage-design.md`](docs/physics/physics-damage-design.md) | 碰撞损伤设计：分区、外观降级方案与性能衰减乘子（气动/转向/制动/轮胎/动力） |
| [`docs/physics/physics-events-design.md`](docs/physics/physics-events-design.md) | 物理事件系统：统一 `PhysicsEvent` 目录（碰撞/换挡/发动机/ERS/轮胎/制动/悬架）与消费链路 |
| [`docs/rendering/rendering-references.md`](docs/rendering/rendering-references.md) / [`docs/rendering/rendering-vs-rustyac-comparison.md`](docs/rendering/rendering-vs-rustyac-comparison.md) | AC 草地/雨天外部事实与 rustyAC 渲染对照 |
| [`docs/roadmap/project-roadmap.md`](docs/roadmap/project-roadmap.md) | 阶段进度（Phase 0–16）与非目标 |
| [`docs/user-data/user-data-directory.md`](docs/user-data/user-data-directory.md) | 玩家的东西放哪儿：`mods/` `logs/` `config/` 的布局与归属 |
| [`docs/rules/ruleset-bundle-guide.md`](docs/rules/ruleset-bundle-guide.md) | **写赛规包的教程**（含 Lua 逃生舱、沙箱、报错对照表） |
| [`docs/rules/weekend-planning.md`](docs/rules/weekend-planning.md) | **写周末清单的教程**（分节、发车格、时刻表、常见错误） |
| [`docs/logging/logging-module-overview.md`](docs/logging/logging-module-overview.md) / [`docs/logging/logging-channels-reference.md`](docs/logging/logging-channels-reference.md) | 日志模块设计取舍；分通道、清单 schema 与时序保证 |
| [`docs/visual-mods/visual-mods-compatibility-guide.md`](docs/visual-mods/visual-mods-compatibility-guide.md) | AC 视觉模组兼容规则与模组作者指南 |
| [`docs/references/rustyac-code-snippets.md`](docs/references/rustyac-code-snippets.md) / [`docs/references/rustyac-project-review.md`](docs/references/rustyac-project-review.md) | rustyAC 可借鉴代码摘录与项目评估 |
| [`docs/mobile/mobile-enhancement-overview.md`](docs/mobile/mobile-enhancement-overview.md) | **移动端总入口**：平台能力矩阵、已落地/待推进指针、真机验收与文档地图 |
| [`docs/plans/ios-port.md`](docs/plans/ios-port.md) | iOS 移动端适配历史方案与实测依据（**已搁置**，保留档案、暂不实施） |
| [`docs/plans/atmosphere-weather.md`](docs/plans/atmosphere-weather.md) | 标准大气与动态天气接入方案（`icao-isa` 主选，暂未改代码） |
| [`docs/plans/csp-support.md`](docs/plans/csp-support.md) | CSP 支持方案与调查资料（分层目标、ext_config/扩展物理映射、官方索引） |
| [`docs/plans/`](docs/plans/) | 方案文档（主项目方案 v1.0 等） |
| [`CHANGELOG.md`](CHANGELOG.md) | 版本变更与真机验证记录 |
