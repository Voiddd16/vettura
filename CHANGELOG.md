# 变更记录

本文件记录 Vettura 的版本级变更。版本号遵循 SemVer：`0.x` 阶段允许在次版本间
调整内部结构，公共 API（GDExtension 暴露给 GDScript 的类与方法）以“能用”为准。

## 未发布

### 修复：移动端控制菜单、开赛配置、赛道分类与车库占位方块

- **移动端暂停菜单**（`drive.tscn` / `drive.gd`）：右上角控制按钮放大到 60×60，
  下拉项统一 56 px 高并按安全区避让刘海；展开菜单自动暂停整棵树与 FMOD，
  清零踏板/方向盘残余输入，点「继续游戏」恢复。「设置 / 视角 / 重置 / 大厅」
  都在同一菜单内，`Esc`/Start 也走该菜单。
- **开始游戏菜单**（新增 `race_setup.tscn` / `race_setup.gd`）：大厅「开始游戏」
  先进入配置页，集中选择车辆、涂装、赛道与布局、天气（晴天/小雨/暴雨）、
  AI 对手数量（0 = 自由驾驶）和模式（正赛/排位/练习/冲刺，以及周末清单），确认后统一写入
  `GameSettings` 再进驾驶页。`[race] weather` 新增并落盘；进赛道后写入
  `WorldBody.set_weather`，物理抓地与 WeatherFX/RainSystem 视觉一起生效。
- **赛道分类**（`mod_library.gd` / `bundle_resources.py`）：外层包装目录即使只
  放了一张预览/备用 `.kn5`，只要子树里还有 `models*.ini`（如 Suzuka 的
  `assettocorsa/content/tracks/...`）就不再抢先判成车库并停止递归；同时
  `models.ini` 大小写识别与布局枚举保持一致；打包脚本先做根目录 `.kn5` 快速
  判断再递归，并对不可读子目录降级跳过（新增 `test_bundle_resources.py`）。
- **车库占位方块**（`godot/kn5/src/builder.rs`）：默认仍只跳过与主 LOD 包围盒
  重合的重复低模；车库/展厅加载通过 `Kn5SceneBuilder.start_with_options(..., true)`
  额外隐藏次级低模占位盒，车辆和赛道不受影响；没有主 LOD 的模型仍保留其唯一网格。
  新增三条 Rust 单测。
- **测试**：`race_setup_smoke` 新增（六项选择、48 px 触控高度、设置落盘）；
  `mod_library_smoke` 新增嵌套 Suzuka 包装目录断言；`drive_smoke` 新增控制菜单
  自动暂停/恢复、按钮尺寸与暴雨写入断言；`i18n_smoke` 补新文案。

### 修复：移动端控制菜单、开赛配置、赛道分类与车库占位方块

- **移动端暂停菜单**（`drive.tscn` / `drive.gd`）：右上角控制按钮放大到 60×60，
  下拉项统一 56 px 高并按安全区避让刘海；展开菜单自动暂停整棵树与 FMOD，
  清零踏板/方向盘残余输入，点「继续游戏」恢复。「设置 / 视角 / 重置 / 大厅」
  都在同一菜单内，`Esc`/Start 也走该菜单。
- **开始游戏菜单**（新增 `race_setup.tscn` / `race_setup.gd`）：大厅「开始游戏」
  先进入配置页，集中选择车辆、涂装、赛道与布局、天气（晴天/小雨/暴雨）、
  AI 对手数量（0 = 自由驾驶）和模式（正赛/排位/练习/冲刺，以及周末清单），确认后统一写入
  `GameSettings` 再进驾驶页。`[race] weather` 新增并落盘；进赛道后写入
  `WorldBody.set_weather`，物理抓地与 WeatherFX/RainSystem 视觉一起生效。
- **赛道分类**（`mod_library.gd` / `bundle_resources.py`）：外层包装目录即使只
  放了一张预览/备用 `.kn5`，只要子树里还有 `models*.ini`（如 Suzuka 的
  `assettocorsa/content/tracks/...`）就不再抢先判成车库并停止递归；同时
  `models.ini` 大小写识别与布局枚举保持一致；打包脚本先做根目录 `.kn5` 快速
  判断再递归，并对不可读子目录降级跳过（新增 `test_bundle_resources.py`）。
- **车库占位方块**（`godot/kn5/src/builder.rs`）：默认仍只跳过与主 LOD 包围盒
  重合的重复低模；车库/展厅加载通过 `Kn5SceneBuilder.start_with_options(..., true)`
  额外隐藏次级低模占位盒，车辆和赛道不受影响；没有主 LOD 的模型仍保留其唯一网格。
  新增三条 Rust 单测。
- **Android APK 首次启动卡 Godot logo**（`scripts/build/android.py` /
  `bundle_resources.py`）：auto 模式把 APK 内的 `assets/bundled_payload.zip`
  改为 `ZIP_STORED` 并清掉漏进包的原始 bundled 文件，避免 Android 首次解压
  700 MB 级嵌套 zip 时卡死（新增 `test_bundle_resources.py` 覆盖）。
- **测试**：`race_setup_smoke` 新增（六项选择、48 px 触控高度、设置落盘）；
  `mod_library_smoke` 新增嵌套 Suzuka 包装目录断言；`drive_smoke` 新增控制菜单
  自动暂停/恢复、按钮尺寸与暴雨写入断言；`i18n_smoke` 补新文案。

### 文档：根许可证采用 MIT + NO CLAUDE License（MITNC-1.0）

- 根目录新增 `LICENSE`（取自 `the-shop/mitnc` 的 v1.0 冻结文本，版权人改为
  `Vettura contributors`）与 `THIRD_PARTY_NOTICES.md`；这是 source-available 许可，
  不是 OSI 开源许可，对 Anthropic, PBC 及其关联方和为其利益运行的系统（含 Claude、
  Claude Code 等）不授予任何许可；
- 21 个 crate 的 `Cargo.toml` 由 `license = "MIT OR Apache-2.0"` 改为
  `license-file` 指向根 `LICENSE`（`LicenseRef-*` 不被 crates.io 接受，且均为
  `publish = false`）；
- README 增加「许可证」章节并说明许可传递义务，更新 GT7 HUD 文档里「无根 LICENSE /
  保留所有权利」的过期说法；
- 明确不在根许可内的内容：`addons/godot_mcp`（MIT）、Barlow 字体（OFL-1.1）、
  `addons/fmod` 的 FMOD 专有二进制、Chrono 移植公式（BSD-3-Clause）及本地
  `mods/` / `bundled/` 资源。

### 修复：自动看弯心与自由视角互斥 + 防抖（不再叠加、不再抖）

旧实现在座舱里同时接受两套路：`_look_offset`（鼠标/右摇杆/陀螺仪自由视角）与
`_steer_view_yaw`（转向联动"看弯心"）直接相加；手机默认又把体感模式设成
`叠加（转向+视角）` 且 `steer_view_strength=0.5`，等于默认同开，视角会异常。
「看弯心」在体感下还会拿**未滤波的原始 `GameInput.tilt`** 与平滑后的 `_steer`
比大小，多数帧切到原始重力倾角（带噪声、没有死区），几乎无防抖地追着抖。

- **配置层互斥**（`game_settings.gd` / `settings_popup.gd` / `input/game_input.gd`）：
  - 体感模式含自由视角（`look` / `both`）时，把 `steer_view_strength` 归零；
  - 调高 `steer_view_strength` 时，`both → steer`、`look → off`；
  - 设置页切模式或拖滑杆时自动切换另一个控件并提示互斥；默认体感模式改为
    `steer`（只转向），与默认开启的转向联动（50%）不冲突；
  - 旧配置（`gyro_mode=both/look` 且 `steer_view_strength>0`）启动迁移：保留转向联动，
    把模式降为 `steer/off`；`GameSettings.set_value` 统一强制这条不变量。
- **运行时兜底**（`game/drive.gd`）：座舱 + 转向联动强度 >0 时由自动看弯独占视角，
  右摇杆/体感视角增量不接收、`_look_offset` 清零，鼠标拖动直接忽略；
  `_update_camera` 只应用 `_steer_view_yaw`；车后/前机盖不受影响，仍可自由环视。
- **防抖**（`drive.gd`）：
  - 目标偏航只由 `_steer`（InputHub 合并后的最终舵量，已含体感死区/灵敏度/响应
    速度）经 `steer_view_target()` 计算：中心 **10% 死区** + 外圈 **smoothstep**
    柔化，小舵量只给很小偏航，满舵才到 `0.38 rad * 强度`；
  - 一阶低通 `steer_view_next()`：建立速率 3.0→**2.0/s**、回中 6.0→**3.0/s**，
    `<0.001 rad` 归零防尾数漂。
- **测试**：
  - `drive_smoke` 新增断言：死区吃掉 ±0.09 舵量、±0.08 中性抖动 60 帧不摆、单帧
    跟进小于目标 5%、中段柔化、配置互斥（both→强度 0；强度 0.5→steer）、
    座舱自动看弯开启时改 `_look_offset` 镜头角度不变、关闭后手动视角恢复；PASS；
  - `gyro_smoke` 更新默认模式为 steer，新增配置互斥与设置页 UI 联动（选「视角」→
    转向联动滑杆归零；拖高转向联动→模式自动降为「关」并同步下拉）；PASS；
  - `i18n_smoke`、`layout_smoke` PASS。
- **真机**（小米 13 / Android 17，新 APK）：旧配置 `gyro_mode=both + steer_view=0.5`
  启动后设置页显示模式「转向（不转视角）」、转向联动 50%；切到「视角（不转方向）」后
  落盘 `gyro_mode="look"`、`steer_view_strength=0.0`（截图 `target/device_gyro_after_both.png`
  / `target/device_settings_steer_view.png`），互斥联动生效。物理晃手机的防抖手感
  仍建议玩家实握复测（自动化只能验证曲线/滤波/互斥，无法给真机注入重力传感器）。

### 优化：移动端画质优先第一批（3D 下限 80% + FXAA + 固定比例修复）

真机基准（小米 13 / Android 17，Baku，`[perf]` 每秒采样）：固定 100% 约 29~34 fps，
固定 80% 约 28~30 fps，固定 60% 并没有更快（同机长时间连续跑后受发热影响降到 20 fps）。
60%~100% 调分辨率对 Baku 几乎不换帧率（瓶颈在顶点/提交侧），却让画面从 2400×1080
掉到 1440×648 的双线性放大——所以默认策略改为**质量优先**：

- **`game/render/render_tier.gd`**：非低端机 `MOBILE_TARGET_WIDTH` 1600→**1920 px**、
  `MOBILE_MIN_SCALE` 0.60→**0.80**（起手 80%、下限 80%、动态仍可升到 100%）；
  低端机保持 1600 px 预算 / 50% 下限（新增 `target_width()` 按档位取值，
  `MOBILE_LOW_END_TARGET_WIDTH=1600`）。
- **`game/render/render_quality.gd` + `game/fx/rain/rain_system.gd`**：非低端移动端
  **2x MSAA + FXAA 同时开**（MSAA 管几何边/草 alpha-to-coverage，FXAA 补车漆高光、
  细密护栏/看台网格的着色闪烁）；低端仍只开 FXAA。移动端暗角后处理不变。
- **`game/render/display_pipeline.gd`**：修掉固定比例被覆盖的 bug——关掉动态分辨率后
  `RainSystem.set_scale_cap(1.0)` 旧实现会把用户滑杆设的 80% 等固定比例直接盖回 100%；
  现在静态模式 cap 只作上限：`scale = min(用户固定比例, cap)`。
- **`game/display_smoke.gd`**：新增「强制移动端 target_fps=90 被夹到上限」「固定 80%
  不被 cap 覆盖」「`RenderTier.target_width()` 档位值」断言；桌面 `display_smoke` 与
  `VETTURA_FORCE_MOBILE=1` 均 PASS。
- **真机验证**：新 APK 在设置 → 画面显示「移动端动态：当前 3D 80%，目标 60 FPS，
  范围 80%~100%，上限 60 FPS」，Baku drive 真机截图 `target/device_fxaa_dynamic.png`
  比旧 60% 画面明显干净；目标 60 下动态保持 80% 未再触底。测试过的 `lod="low"`
  在发热状态下没有可确认的帧率收益，暂不把移动端默认 LOD 从 `auto→medium` 改动；
  场景侧 LOD/阴影优化留作下一批，避免只凭一次热机数据调档。

### 修复：移动端动态分辨率目标 FPS 超过 60 上限，3D 被锁在 60% 下限

真机排查「移动端画面颗粒、不实体」：小米 13（12 GB，Android 17）设置里
`dynamic_target_fps=90`，但 `RenderQuality._apply_frame_cap()` 把移动端帧率封顶 60。
目标 90 永远达不到 → 动态分辨率每个采样周期都判“低帧率”，一路降到 60% 下限：
3D 实际只渲 1440×648，再用双线性放大到 2400×1080（像素少 2.78 倍），车漆/护栏/
贴图高频细节全是糊和颗粒；即使改目标 60，Baku 4.6M 顶点在 60% 档也仍会落到下限。
把动态分辨率关掉、3D 固定 100% 后，真机截图车贴/尾翼/护栏明显锐利干净。这**不是**
“模型面数太多所以必须精简源模型”：面数只影响帧率，颗粒来自低分辨率上采样与
2x MSAA 覆盖不足；移动端已默认 `lod="auto"`→`medium`（生成 LOD，阈值 1.0，细碎件
4 px 裁剪，实测 752/1364 批次生成 LOD）。

- **`game/render/display_pipeline.gd`**：`_resolve_target_fps()` 在移动端夹到
  `RenderTier.fps_cap()`（高/中端 60、低端 30）；`auto`/跟随显示器同样不超过上限。
- **`game/settings_popup.gd`**：移动端「动态目标」下拉不再列出超过帧率上限的
  90/120/144，并把高于上限的旧值显示为上限；不再出现「目标 90、上限 60」。
- **`game/display_smoke.gd`**：`_check_mobile_profile()` 新增断言：强制移动端配置
  `target_fps=90` 时状态里的目标必须 ≤ `RenderTier.fps_cap()`；`VETTURA_FORCE_MOBILE=1`
  `display_smoke` PASS。
- **真机对比**：`target/device_drive_t60.png`（动态分辨率 60% 下限）vs
  `target/device_drive_100.png`（关闭动态分辨率、3D 100%）；后者的车漆/字样/护栏
  清晰度明显恢复。已将设备 `fullscreen_adaptive=false, render_scale=1.0` 落盘供实机
  对比帧率手感；若帧率优先可随时在设置 → 画面重新勾选动态分辨率。
- 后续画质方向：第一批（移动端分辨率下限/默认像素预算、非低端 FXAA、固定比例修复）
  已落到上方条目；仍待做 ETC2 运行期压缩不可用导致贴图退回 RGBA8 的带宽浪费、
  场景侧背景/看台 LOD 与阴影开销优化（不轻易减车企划）。

### 调整：车后自由视角限安全角度；画面亮度/对比度/饱和度可调

- **视角安全角度**（`game/drive.gd`）：车后公转的自由视角原来可转到 ±66° 偏航 /
  +31.5° 俯仰，半径 5.9 m 的机位很容易甩进赛道护栏/其他车而穿模。收紧到
  `LOOK_YAW_LIMIT = 0.35 rad`（约 ±20°，横向 ≤ ~2.0 m）、`LOOK_PITCH_LIMIT = 0.30 rad`
  （最高 ~3.5 m）、`CHASE_MIN_PITCH = -0.12 rad`（最低离地 ~1.15 m）；输入层与
  `_chase_orbit_position()` 双重夹紧，`drive_smoke` 补了超大角度直接塞给相机的钳制断言。
- **画面色彩可配置**（设置 → 画面）：新增「画面色彩」三个滑杆——**亮度 50%~200%、
  对比度 70%~150%、饱和度 0%~200%**，默认 100%，即时生效并写入
  `user://settings.cfg` 的 `[video] brightness/contrast/saturation`。作用在 3D
  `Environment.adjustment_*`（引擎内置 tonemap 后色彩校正，Mobile/Forward+ 均可用），
  只调 3D 画面，不把 HUD/菜单文字一起洗白。
  - 新增 `RenderFX.apply_environment_adjustment(env, base_b, base_c, base_s)` / `color_setting()`
    统一合成：天气（WeatherRig）、雨（RainSystem）、模组 ExtraFX 各自提供基准对比度/
    饱和度，用户倍率叠在最外层；设置变化经 `GameSettings.changed` 立即刷新当前场景所有
    Environment（含默认环境与 WeatherRig 克隆）。
  - 默认值保持 100%（不改原基线）；偏灰偏暗时可在设置 → 画面自行提高亮度/对比度/饱和度，
    「恢复默认」一并还原。`i18n` 补中英文案；`drive_smoke` 增加 Environment 合成与
    实时更新断言。
- **真机实测（小米 13 / Android 17）**：Baku drive 最大鼠标拖动仅转到安全角度，机位保持在
  车后安全区；设置 → 画面（滚动可见三滑杆）拖到亮度 160%、饱和度 110% 后 3D 场景立即
  变亮、HUD 不受影响，关闭设置后保持，配置落盘为 `brightness=1.6 / saturation=1.1`；
  测后已恢复设备默认 100%。桌面 `drive_smoke`（含车后角度钳制、色彩合成/实时刷新）、
  `i18n_smoke`、`layout_smoke`、`hud_mobile_smoke`、`touch_pedals_smoke` 全部 PASS。

### 修复：车后自由视角改为绕车身公转

车后视角下拖拽鼠标、右摇杆或陀螺仪「看四周」时，相机原来只是在自己身上
`rotate_object_local`：机位在车后 5.8 m，轴心因此是车后那一点，视角一动车就被甩出
画面，不像「绕车观察」。现在改成真正的绕车公转：

- **`game/drive.gd`**：新增 `CHASE_PIVOT_LOCAL`（轴心为车身中心 `y=0.75`）、
  `_chase_orbit_position()`（把默认机位 `(0, 1.85, 5.8)` 绕轴心旋转：先俯仰再偏航，
  到车中心距离恒为 5.90 m）。`_look_offset` 只改公转角度，不再让相机原地自转；
  座舱/前机盖保持「眼位原地转头」，因为镜头本来就在车身里。
- **保留原取景**：`_chase_look_target()` 由「当前机位 → 车中心」绕视线右轴抬
  6.76°，车中心始终在画面下方同一角度、前方留路面；注视点在机位更新后再算，
  `_camera_snap` / 一阶滞后时也不会按旧机位瞄偏。转向时仍由机位滞后绕车画圆，
  不会「一打方向镜头跟着自转」。
- **不钻地**：车后视角向下俯仰的有效下限 `CHASE_MIN_PITCH = -0.24 rad`，机位离车
  原点地面保留约 0.44 m 净空（原先相机在 1.85 m 高处原地低头，改成公转后会绕到
  车底以下）。
- **鼠标拖动不再被回中抢**：`_unhandled_input` 收到左键拖动时重置 `_look_idle`；
  此前拖动超过 0.4 s 后自动回中会和鼠标输入同时生效，表现为「越拖越回弹」。
- **验证**：`drive_smoke` 新增车后公转断言（右偏航机位移动 >1.5 m 且绕到车左侧、
  到车中心半径不变、车中心构图角 0.118 rad 不变；向上俯仰机位升高 0.5 m 以上；
  向下俯仰不低过地面 +0.35 m；座舱自由视角不移动眼位），`drive_smoke` PASS
  （`chase orbit ok radius=5.90 framing=6.8°`）。小米 13 / Android 17 真机进
  Baku drive 后用 `adb shell input mouse swipe` 按住左键循环拖动 6 s：拖动中截图
  可见机位绕到车侧、背景转过约 60° 而车仍在画面同一位置与大小；松手约 2.5 s 后
  回到车后原位。真机注入未覆盖陀螺仪/右摇杆本身（走同一个 `_look_offset`）。

### 工具链：Rust 1.101 与热点 `#[optimize(speed)]`

- 最低 Rust 版本从 1.94 升到 1.101（21 个独立 crate 的 `rust-version` 同步；
  `rust-toolchain.toml` 继续跟踪 stable，本机解析为 1.101.0）。Rust 1.101
  稳定了函数级 `#[optimize]` 属性，README 与构建指南同步更新。
- 只给 profile 确认的核心热点加 `#[optimize(speed)]`：Jolt 轮胎回调里的
  `GripState::friction`、每个物理步都会跑的 `VehicleRuntime::apply_suspension_forces`
  与 `VehicleRuntime::update_thermals_and_fuel`，以及 AI 每帧路径上的
  `AiDriver::update` 与 `AiSpline::scan_segments`（见 `world/src/vehicle/grip.rs`、
  `world/src/vehicle/mod.rs`、`world/src/ai.rs`、`track/src/spline.rs`）。
- M1 release 基准前后差异在噪声内（`world --bench step` 30k 步中位
  331.2 → 331.0 ms；`track --bench spline` 全量投影 414.4 → 403.6 ms、hint
  投影 33.5 → 33.0 ms）。release 默认 `opt-level=3` 本就是速度优先，因此该标注
  不虚报加速；它的价值是给热点函数明确的速度优先约束，并覆盖 `size` 优化档位。
- 同步修复 1.101 clippy 报错：`physics/src/state.rs` 测试模块位置、`render/src/inipp.rs`
  的 5 处 lint；并补上 `EXTENDS` 解析循环缺失的 `idx += 1`，避免测试死循环。

### 真机验证与修复：Xiaomi 13 / Android 17（2026-12-26）

设备：小米 13（`2211133C`，序列号 `b7997c1`）· Android 17 / API 37 / HyperOS ·
arm64-v8a · 1080×2400 / density 440 · 4 KB 页；安装 `--no-bundle` dev APK（debug
keystore，含 FMOD），模组根目录 `/storage/emulated/0/vettura`（Baku GP 2022 +
BMW M4 GT3 + 1 个展示车库）。旧包与本机 debug 签名不一致，先卸载再装；HyperOS
「USB 安装管理」拦截需在设备上解除，首次授予「所有文件访问」后才能扫到共享存储。

- **测试套件结果**：`scripts/android_device_test.py` 最终
  **21 PASS / 0 FAIL / 3 WARN / 3 SKIP**（报告 `build/android_test/20261226_190336/`）。
  预检 PF01–PF06、生命周期、首屏 VS01–VS04、功能 FN01–FN09、稳定 ST02 全过；
  WARN：LC04 前台文本格式、VS03 全屏 3D 场景边缘像素、VS04 展厅环绕镜头 0.8 s
  内运动（非加载遮罩残留）；SKIP：VS05 未给基准图、VS06 MIUI 方向锁无法旋转、
  ST03 发行包无 headless 冒烟标记。桌面回归 `drive_smoke` / `touch_pedals_smoke` /
  `hud_mobile_smoke` / `layout_smoke` / `gyro_smoke` / `i18n_smoke` 全 PASS。
- **修 Android 返回键直接退出整个游戏**（`game/input/game_input.gd`）：Godot
  `SceneTree.quit_on_go_back` 在 Android 默认 `true`，导航栈收不到返回，弹窗里按返回
  直接结束 Activity。`GameInput._ready()` 在 mobile 上设 `quit_on_go_back = false`；
  真机验证弹窗返回关闭（FN01）、drive 按返回回大厅且进程存活，大厅随后重新预热
  （534.9 ms）。已补入 `AGENTS.md` 已知坑 14。
- **修加载期间 3D 渲染争用与移动端预算**（`game/drive.gd`）：真机 Baku（4.6M 顶点、
  8 个视觉模型、1486→1364 批次）实测：
  8 ms 预算 + 照常渲染 3D 时赛道视觉阶段 40.8 s、点开始→`[drive] ready` 48.8 s；
  只把移动端预算放宽到 14 ms（3D 仍渲染）反而 43.2 s / 53.2 s（帧时间被越建越多的
  3D 提交占满）；加载期间 `get_viewport().disable_3d = true`、到末段预热帧前恢复后
  降到 **28.4 s / 37.5 s**。旧包（2026-12-22 同步加载日志）约 26.1 s 但全程不可交互；
  新包加载页持续响应、进度条推进、约 3 s 时点「返回大厅」可立即取消并重新预热。
  桌面保持 8 ms 预算。
- **修加载页仍显示触屏踏板**（`game/drive.gd`）：`_ready` 改为
  `_set_touch_visible(false)`，`_started = true` 后再显示；此前加载遮罩下踏板层
  （layer 3）仍可见可误触。真机验证：加载页截图无踏板；drive 内 `adb shell input
  swipe` 按住油门 3 s，HUD 由 `N / 0 km/h` 变为 `1 挡 / 21 km/h / 1506 RPM`；
  仪表分帧完成后 `leds=10, screens=0`，`vehicles=4 opponents=3`。
- **修 APK 16 KB 页对齐**（`scripts/audio/pack_fmod.py`）：Android 17 首启弹「16 KB
  对齐要求」系统兼容性提示（调试包），因 `zipalign -p 4` 只按 4 KiB 对齐、且 FMOD
  预编译库 ELF LOAD 仍 4 KiB。改为 `zipalign -P 16 4`（旧 build-tools 不认识 `-P`
  时退回 `-p`），`zipalign -c -P 16 4` 通过；Godot/自有 Rust 扩展/`libfmod_distance_filter.so`
  均已是 16 KiB LOAD。**遗留**：FMOD 2.02.22 的 `libfmod.so` / `libfmodstudio.so`
  仍为 4 KiB LOAD，真 16 KB 页设备不满足，需升级 SDK。
- **大厅预热真机命中**：`[lobby] preheated track in 386.7–660.8 ms`；进 drive 只建
  Jolt 世界 `world=6.1–11.7 ms`（parse/ai 取预热缓存），物理先就绪；`[drive] FMOD
  未启动` 为独立音频问题（见下）。
- **真机遗留：Android 17 FMOD 启动失败**：`_setup_audio` 在 `Studio::create` 返回
  `FMOD_Studio_System_Create ... (28)`（`FMOD_ERR_INTERNAL`，尚未到 bank/插件加载），
  游戏按降级继续但无音频。旧日志无 Android 真机 FMOD 成功记录（文档本就标「真机
  听感未验证」）；下一步升级 FMOD Engine SDK（2.03+，同时争取 16 KB 对齐）后复测。
  进 drive 墙钟 37.5 s 仍长于旧同步包 26.1 s，是换取可交互/可取消加载的取舍；
  后续瓶颈为视觉节点与合批忙时，可继续按 §13 思路优化。
- **测试工具修正**（`scripts/tools/device_*.py`、`android_device_test.py`）：
  `PF05` 通过 `appops get` 识别 `MANAGE_EXTERNAL_STORAGE`（`dumpsys package` 不打印
  granted）；`LC03` 的 `dlopen failed` 规则只认自有/Godot/FMOD 库，避免厂商
  `mapper.qti.so` 误报；启动首屏等待 `[lobby] car loaded` + `[lobby] preheated`
  后再截图，避免把「正在加载车辆…」遮罩当首屏导致 VS02/FN01 假失败。

### 增强：赛道视觉分帧加载（移动端进入性能）

进赛道不再让主线程在视觉模型实例化上一次卡住数秒——物理先就绪，赛道视觉模型
按每帧预算分帧补齐，进度条连续推进且加载页可取消。

- **`ext/sim`（`WorldBody`）**：
  - 新增 `load_track_physics(path, layout)`：只做解析 / Jolt 世界 / AI 线与赛车线 /
    发车格，"可进入"的物理世界先就绪；失败时旧赛道保持原样（不再先 `unload`）；
  - 新增 `start_track_visual()` / `step_track_visual(max_nodes)`（`0` = 一次做完）/
    `track_visual_progress()` / `is_track_visual_building()` / `cancel_track_visual()`；
  - `track_models::TrackModelsBuild` 复用 `vettura_godot_kn5::builder::Build`
    （与 `Kn5SceneBuilder` 同一路径）分帧构建 `models.ini` 视觉模型，进度按文件大小
    加权 + 当前模型节点进度；全部模型完成后才做贴图去重统计与合批；没有可用视觉模型
    时回退碰撞低模路面；
  - 同步 `load_track` / `load_track_with_options` 保持兼容，内部同一套准备逻辑。
- **`godot/kn5/src/merge.rs`**：新增 `MergeJob`，把静态网格合批拆成「扫描实例 →
  构建批次 → 移除原节点」逐项分步（`merge_static_children` 保留为一次性兼容包装）；
  `TrackModelsBuild::step` 在模型阶段结束后接着按同一预算推进合批，进度后 10% 归合批。
  Daytona 2008 → 804 批次的约 1.5–1.7 s 忙时已摊到多帧。
- **车辆视觉也分帧**（`ext/sim`）：`AcCar::acquire_model_resources()` 取共享资源；
  `WorldBody.spawn_vehicle_on_grid_staged` / `spawn_vehicle_staged` 立即生成物理车身
  并把车模 `Build` 入队，`step_vehicle_visuals(max_nodes)` 逐帧构建，每台车建完后自动
  `bind_wheels`；`vehicle_visuals_progress()` / `is_vehicle_visual_building()` 给进度与
  状态。原 `spawn_vehicle*` 保持一次性行为。
- **解析前移（大厅预热）**：新增静态 `WorldBody.preheat_track(path, layout)`——解析
  `TrackModule`、`fast_lane.ai` 与赛车线优化、维修区线、发车格，写入线程本地缓存；
  `prepare_track` 命中同路径+布局时直接取走，只付 Jolt 世界创建开销。`lobby.gd`
  在启动完成、换赛道、换模组根目录、设置改赛道后 `call_deferred` 预热（同一选择只
  预热一次）。实测预热 ~358–372 ms 在大厅空闲帧完成，进赛道 `physics` 墙钟由
  ~586–633 ms 降到 ~202 ms。
- **单步粒度**：`drive.gd` 的 `TRACK_LOAD_STEP_TASKS` 4 → 1，内层循环仍按每帧 8 ms
  预算反复推进；赛道视觉单步峰值 138 → ~97–105 ms，车辆视觉 147 → ~72–81 ms。
  `VETTURA_LOAD_TRACE=1` 会额外打印 Rust 侧超过 20 ms 的慢动作（open / build step /
  merge step），便于定位原子开销。
- **首帧不抖**：加载末段拆成独立两帧——先显示「正在准备音频…」初始化 FMOD，
  再显示「正在准备界面…」创建 HUD（各带进度）；`_started` 置真后额外 `await
  process_frame` 一帧预热（相机/音频/HUD 首次更新与资源提交）再撤加载遮罩；
  `warm_up_vehicle` 不占尾帧。新增 i18n 英文 "Preparing audio…" / "Preparing interface…"。
- **`game/drive.gd`**：赛道与车辆均走分帧路径，进度条按真实进度推进；加载页
  「返回大厅」在加载期间可见并可立即取消；旧扩展无分帧 API 时自动退回一次性路径。
- **实测**（macOS 无头 · 内置 Daytona roadcourse + 3 辆对手，帧间隔探针）：最慢帧
  2.1 s → ~0.68 s（仅赛道+车辆分帧）→ ~0.67 s（单步粒度 1 与末段拆帧）→ **~0.24 s**
  （大厅预热命中，剩 Jolt 世界创建 ~0.2 s 与音频初始化 ~0.21–0.33 s 两段原子开销）；
  p95 65–107 ms → ~34 ms；预热命中时整体墙钟 ~9.3–9.6 s。赛道视觉分帧约 2.6–3.3 s，
  合批忙时约 1.5 s，车辆视觉 4 台约 4.0–4.1 s。剩余单步尖峰：单个超大 KN5 节点
  ~82 ms、单个批次 LOD 生成 ~99 ms（Godot 单次调用的原子开销，已用 trace 标注）。
- **验证**：`drive_smoke`（真实车模车轮绑定成功、移动 2.38 m）、`touch_pedals_smoke`、
  `hud_mobile_smoke`、`gyro_smoke`、`layout_smoke`、`i18n_smoke` 全过；合成赛道探针
  覆盖分帧进度单调、合批分步、取消撤容器并可重启、失败不清空旧世界、同步旧入口兼容；
  临时探针确认预热缓存命中（physics 墙钟 ~202 ms）与大厅自动预热触发。

### 文档：移动端入口与 iOS 计划搁置

- 新增 [`docs/mobile/mobile-enhancement-overview.md`](docs/mobile/mobile-enhancement-overview.md)
  作为移动端总入口（能力矩阵 / 现状指针 / 真机验收 / 文档地图），删除 5 行英文草稿；
- iOS 适配计划标记为**已搁置、保留但不做**，从路线图优先级与各入口移出，
  [`docs/plans/ios-port.md`](docs/plans/ios-port.md) 仅作历史档案保留；
- 订正若干与代码脱节的事实：移动端 MSAA 口径、LOD 阈值 1.0、体感四模式、
  HUD 风格数量、`--no-fmod`、路线图 §13/§14/§16 状态与行号等。

### 修复：无默认车库时大厅不再把赛道模组当车库

编译期没带默认车库（`--no-bundle` / 未选 `--garage` 且没有可打包的车库）时，
大厅 `_preferred_garage()` 原来会回退到 `ModLibrary.visual_scenes()[0]`；该列表
按「车 → 赛道 → 车库」排序，赛道排在车库前面，于是未经验证的赛道模组被当成展厅，
车辆也被按 `AC_PIT_0` / 包围盒摆进赛道里。

- **大厅**（`game/lobby.gd`）：首选车库只认玩家已选的有效车库与构建期默认车库
  （`mods/ltk_csr_garage`）。两者都没有时不再自动挑任何 mod，改为车辆浮空展示
  （`FLOAT_HEIGHT = 1.2`，与展厅一致），信息面板显示「无（车辆浮空展示）」；
  玩家仍可从「车库模组」手动选。加载车库失败后也回到浮空，不留旧位姿。
- **构建脚本**（`scripts/build/bundle_resources.py`）：`auto_garage()` 从 `mods/`
  兜底挑默认车库时跳过车模与赛道（`models*.ini`），只收目录根有 `.kn5` 的车库目录；
  找不到就不打包，运行时走大厅浮空分支。

### 修复：`--no-fmod` 关不掉 FMOD；桌面导出不带运行库

排查"桌面 CI 明明绿了，是不是根本没接 FMOD"时发现的两个问题。

**1. `--no-fmod` 只是"不要求、不注入"，并没有关掉 feature。**
`ext/audio` 的 `default = ["fmod"]`，只少传 `--features fmod` 会被 default 加回来。
实测（本机有 SDK）：`build.py -p macos+arm64 --no-fmod` 出来的 dylib 仍然
`@rpath/libfmod.dylib`；Android 的 `.so` 仍然 `DT_NEEDED libfmod.so`。配上"导出
不注入运行库"就是安装后 dlopen 失败（Android 有导出期守卫会拦，桌面静默没声音）。
现在关闭时显式传 `--no-default-features`（`build.py` 与 `android.py` 两处），
并且 step 标题 / `+ fmod` 标签改按实际开关打印，不再谎报。

**2. 桌面导出不拷 FMOD 运行期库。**
`pack_fmod.py` 早就支持桌面（含 `.app` → `Contents/MacOS`），但 `build.py` 只在
Android 那条路上调用它。带 FMOD 的桌面包因此少 `libfmod*.dylib` / `fmod.dll` /
`libfmod.so`，装好的机器上音频扩展加载失败，日志里只有一行
`GDExtension library not found`。现在 `export_variant()` 收尾时按需分发。

判断"要不要拷"看**二进制的动态库名**而不是 `--fmod` 开关：`--fmod` 但缺 SDK 时
`build.rs` 会退化成 stub，此时拷库没意义、还会顺手触发一次 SDK 下载。

顺带澄清一处长期误解：桌面 CI 的绿是**静默降级**——`--features fmod` 传了，
但 CI 没有 SDK，`build.rs` 走 `fmod_sdk_missing`，产物里根本没有 `libfmod` 依赖
（`readelf` 确认只有 libc/libgcc/ld）。也就是说 CI 的桌面包一直没有音频，
只是没人因此变红。现在无凭证时显式走 `--no-fmod`，行为与产物一致。

### 修复：音频一次性实例泄漏、物理子步预算、`set_vehicle_state` 位置参数

三处来自代码审查：

- **`studio.rs` `reap_oneshots`**：`get_playback_state()` 出错时原来走
  `Err(_) => {}`，`OneShot` 被 drop 但从未 `release()`。`libfmod` 的
  `EventInstance` 是 `Copy` 且**没有 `Drop`**，这条路径会一路漏掉 FMOD 句柄。
  现在与 `Stopped` 一样处理（先 `release` 再丢弃）。
- **`world.rs` `max_substeps` 16 → 32**：600 Hz 步长下 16 步只够 26.7 ms/帧
  （≈37.5 fps），30 fps 需要 20 步却被截断，`step()` 丢掉多余累加器 → 物理与
  墙钟脱钩，表现为慢动作、圈速被拉长。按 53 ms（≈18.75 fps）给 32 步。
- **`set_vehicle_state` 改用字典**：原来是 9 个连续的 `f32`/`i64`，
  `slip`/`brake`/`tyre_load` 三个 0..1 的量挨在一起，漏一个或换顺序**编译期
  完全看不出来**（本项目已经因此漏过一次 `brake`，录制出来的声音对不上）。
  现在按键取值，缺键沿用上一帧，于是展厅只需要推 `rpm`/`throttle`。
  键表见 `docs/audio/audio-integration.md`。

顺带修掉 `probes/hud_drive_probe.gd` 的一处解析错误（`var car := _drive._car`
在"警告即错误"下让整个脚本加载失败，`HUD_DRIVE_DUMP_MATS=1` 那条路径从来没跑过）。

### 修复：外部涂装“没加载”——其实是 detail 层把涂装乘成了深灰拉丝

选 `1_2022_st_racing_28` 时整车是深灰拉丝，看着像涂装没生效。实际涂装贴图
（`EXT_Skin.dds`，4096²）**已经加载**，真正的问题是 `EXT_Carpaint_Inst` 的
`txDetail` 槽挂着碳纤维纹 `T_CarbonFiber_Twill_R.dds`（均值 0.13），而 Godot 的
detail 层是**无条件**乘法。

AC 的 `considerDetails`（`mods/imitate/acc-shaders/.../utils_ps.fx`）带遮罩：

```hlsl
txDiffuseValue = lerp(txDiffuseValue, txDetailValue * txDiffuseValue, 1 - txDiffuseValue.a);
```

修法是把这个权重烘进 Godot 的 `detail_mask`：

- **`texture.rs`**：新增 `detail_mask_from_diffuse()`，把 `1 - diffuse.a` 写成 L8
  单通道贴图（车漆 4096² 是 16 MB，用 RGBA8 要 64 MB）。
- **`material.rs`**：接上 `detail_mask`；`detail_uv_layer` 由 **UV1(0) 改为
  UV2(1)**——旧值让 `uv2_scale`（`detailUVMultiplier`）从未生效，detail 按 1:1
  铺满整个 UV，这是"拉丝"的另一半原因，也是内饰碳纤维/alcantara 编织纹理
  一直显示不出来的原因（A/B 实测：UV1 时碳纤维完全消失）。

验收：M4 三套涂装（#28 迷彩 / #82 白蓝红 / 原厂深灰）区分明确；Porsche 992
（18 套）与 Audi R8（13 套）无回归；Daytona 实车 chase 机位涂装正确；
`godot/kn5` 17 项单元测试全绿。文档同步到 `docs/rendering/rendering-pipeline-overview.md` §4.1。

新增验收探针 `probes/verify_probe.tscn`：一次跑完「外部 3/4 + 座舱 + 轮毂」
三组机位，并 dump 每个带 detail 层材质的 `detail_uv_layer` / `uv2_scale` /
`detail_mask` 尺寸，用来一次性排查涂装与细节层的所有材质。

```bash
CAR=res://mods/bmw_m4_gt3_acc SKINS=1_2022_st_racing_28,0_2022_bmw_82 \
  OUT_DIR=/tmp/verify godot --path . --resolution 1280x720 res://probes/verify_probe.tscn
```

> 排查坑：`AcCar` 属于 **sim 扩展**，静态链接了自己那份 `vettura-godot-kn5`。
> 只重编 `ext/kn5` 不会改变 `AcCar.instantiate()` 的行为，必须同时重编 `ext/sim`。

### 修复：车窗“看不见”，车看起来像没外壳

`GLASS_OPACITY` 原来是 0.30，加上玻璃材质 `metallic = 0`，等于一层几乎全透明的灰纱：
从外面能清楚看到防滚架和座椅，读起来像“车壳没渲染”。改成 **0.55** 不透明度 +
`metallic 0.35` / `roughness ≤ 0.10`，玻璃能接住 ReflectionProbe/天空的环境色，
才有“面”。（`godot/kn5/src/convert.rs`、`material.rs`）

顺带加的排查开关：`VETTURA_FX_OFF=mirror,tyres,…`（逐个关 FX 模块）、
`VETTURA_LOD_OFF=1`（关网格 LOD）、`VETTURA_NO_SSR=1`（关 SSR）；
`probes/ai_lap` 支持 `AI_LAP_SHOT_AT/SHOT_DIR` 静帧截图；
`probes/hud_drive_probe` 支持 `HUD_DRIVE_CAR/LIVERY/DUMP_MATS`。

### 新增：Rust 侧读出 `lods.ini` / `ambient_shadows.ini`，以及原生分辨率验收

- **`assets`**：`CarFolder` 新增 `lod_distances()`（`[LOD_n] IN/OUT`）、
  `cockpit_hr_distance()` / `driver_hr_distance()`（`DISTANCE_SWITCH`，默认 2 / 15 m）、
  `ambient_shadow_size()`（`[SETTINGS] WIDTH/LENGTH`，**半长**）。都在 `data.acd` 里，
  GDScript 读不到，所以在 Rust 侧读。
- **`ext/sim`**：`AcCar` 委托这三个方法；`VehicleBody` 生成时把值快照进去，
  并导出 `ambient_shadow_size()` / `cockpit_hr_distance()` / `driver_hr_distance()` 给 GDScript。
- **`weather_rig`**：车底假阴影尺寸改用 `ambient_shadows.ini` 的 `WIDTH/LENGTH × 2`
  （实测 M4 为 2.29 × 5.52 m），没有该文件的 mod 仍用车模 AABB。
- **验收分辨率**：`VETTURA_RENDER_SCALE=1.0` 跳过像素预算与动态分辨率，按原生像素出图
  ——默认全屏预算会把 2880×1800 渲在 40% 再上采样，后视镜/滑痕这种小部件根本看不清。
- **`fx_probe`**：默认改用车的**第一个 skin**（KN5 自带外观常是作者对照用的噪点/碳纹贴图），
  `FX_SKIN=<skins 目录名>` 指定，`FX_SKIN=__stock__` 回到自带外观。

### 新增：后视镜、贴图版车底阴影、滑痕

三条都照 AC 的实现搬（参考来源见 `docs/references/rustyac-code-snippets.md`）：

- **后视镜**（`game/render/car_mirror.gd` + `mirror_glass.gdshader`）：一张 **4:1** 的
  `SubViewport` 纹理（宽 384 / 高 96，high 档开 MSAA + far 800 m），镜子相机放在车头
  朝车尾看，整车挪到 layer 20 让镜子相机排除（否则镜子里是自己的内饰）；车模里
  `MIRROR_L/R` 的材质换成镜面 shader，只取后视纹理中间那条带。之前座舱视角**完全没有**镜子。
- **车底阴影改用真贴图**（`weather_rig.gd` + `contact_shadow.gdshader`）：读车目录的
  `body_shadow.png` + `tyre_0..3_shadow.png`（AC 的 `CarFakeShadow` 同源资产），车身一块 +
  四个 0.3 m 的轮胎印记，逐帧贴地；没有贴图的 mod 仍退回程序化圆角矩形。
- **滑痕**（`game/fx/skid_marks.gd`）：MultiMesh 环形缓冲 2200 段，滑移 ≥0.35 且贴地时
  每 0.25 m 落一段，离地 0.02 m，alpha 随滑移加深（AC `SkidMarkBuffer` 同义）。

`fx_runtime` 新增 `enable_mirror` / `enable_skid_marks` 两个开关；`probes/fx_probe.gd`
新增 `FX_SHOT_CAM="rel:..."`（相对车辆机位）、`FX_SLIP_DEBUG`、`FX_DUMP_MIRROR`。

### 修复：车看起来“飘在天上”（雨天没有影子）

先量再说：`fx_probe` 的贴地诊断显示车模是**踩在地上**的——Daytona（31° 倾斜）与
纽北（平地）的车节点离地差都是 0.00，逐轮胎底比脚下地面低 0.02–0.13 m（胎被压扁的
量），轮心高 0.35–0.40 m。所以“飘”不是几何，是**没有影子**：

- **雨天的光比把阴影吃掉了**：`STORM` 预设原来是 `sun_energy=0.40 / ambient_energy=2.6`，
  直射/环境比 0.15，方向光阴影只值 13% 的差——干天关阴影改 13.9% 的像素，雨里只有
  **1.7%**。全场（车、灯柱、看台）都没影子，看起来像贴纸。现在 `sun=1.55 / ambient=1.45`、
  `shadow_opacity 0.14 → 0.62`，阴天仍是低对比，但物体开始落地。
- **接触阴影本身三处坏**：只给主车做（AI 车没有）、位置在 2 Hz 的 `_drive_runtime` 里
  更新（40 m/s 时落后 20 m）、水平面只跟 yaw（遇到 31° 倾角一半扎进路面）。
- **着色器有硬边**：圆角矩形 SDF 的 `half_box=1.0` 让 alpha 在四边形边缘被硬切，
  加大强度后直接变成“一块深色方砖”。`half_box` 收到 0.62，边缘在贴图内收干净。

现在每辆 `VehicleBody` 一块影子，逐帧跟随，法线按 `surface_sample_at` 三点差分
（10 Hz）躺在坡面上，尺寸取车模 AABB（1.26/1.52 倍），中心再按光照方向水平偏 0.5 m
（`h·|水平|/|竖直| × 0.5`，太阳接近天顶时退回居中），强度 0.58（干）→ 0.86（湿）——
越湿越重，因为雨里方向光阴影已经被压掉。四轮离地 ×0.15；超过 1.2 m 或打不到地面
（展厅浮空车）直接隐藏，不会出现一块影子吊在半空。

### 修复：雨天看不见雨、草地像一条黑带

三处都是“公式/单位错了”，不是效果不够猛：

- **雨丝被可见度公式压成 0**：`rain_drop.gdshader` 的 alpha 乘 `max(light − bg·0.85, 0)`，
  阴天 `bg` 亮 → 差值恒 0，16000 粒全透明。改成双向对比度（亮背景前雨丝是**被吃暗**
  的灰线）+ 覆盖度模型，`rain_amount` 参与；长度取 `max(|v|·T, 标定 0.36 m)`，
  `exposure_gain` 语义改为亮度总增益（默认 1.0，旧值 7.0 是把 `τ/T≈0.015` 硬拉回来的）。
- **雨“零星几根”**：1.6 万粒摊在横向 44–80 m 的盒子里只有 0.1 粒/m³。发射盒收到
  24–48 m（密度 ×2.5），桌面 Forward+ 粒子 ×2（high 32000），雨丝收细到 7–12 mm。
- **草比草皮暗三四倍**：图集 `srgb_to_linear()` 与采样器 `source_color` 转两次，
  线性值掉到 0.01。改成只转一次并抬到阴天草地反照率；地形草皮只压 8%；新增
  `ground_tint`（草贴图平均色）让草叶与地面同色相；`fade_end` 对齐撒点半径
  （74 → 78 m），末端改成 dither dissolve，不再是直线边界。
- **湿路面黑成一块**：自带 `*_wet` 材质的赛道 albedo 线性值只有 0.04–0.06，平方后
  到 0.002，水膜反光消失。改乘 0.68 + 下限 0.008，标线额外压暗 0.72。
- `probes/fx_probe.tscn` 新增 `FX_SHOT_CAM` / `FX_SHOT_AT` / `FX_QUIT_AT`（固定机位、
  稳态截图），并打印车坐标；AC/CSP 语义与逐条对照见 `docs/rendering/rendering-references.md`。

### 变更：车模音频改走 FMOD Studio 直通，删掉自混音链路

AC 的 `.bank` 本来就是 Studio bank，之前因为缺 `common.bank`（master bus）而绕开
Studio、从 bank 里切 FSB5 自己混。那条路要维护一份"哪个采样对应哪个转速"的目录，
而 bank 里没有这份目录——层叠与音量自动化在 `CTRL`/`CURV` 里，由 FMOD 解释——所以
一直靠猜：修到"中低转对、高转偏一个八度"就再也收敛不了。

现在按 AC 的方式加载：`load_plugin(FMOD Distance Filter)` → `common.bank`（随包放
`bundled/audio/`）→ 车 bank，事件用 `GUIDs.txt` 的 GUID 查，参数按事件**自己声明**
的名字转发（`studio_probe --dump` 可列出每辆车的真实参数表）。

- 删除 `audio/src/runtime/engine.rs`、`roles.rs`、`bank.rs` 与依赖它们的示例
  （`fallback_probe` / `lap_probe` / `sample_render` / `fsb_dump` / `bank_roots`）；
- `FmodSystem` 去掉 `set_cache_dir()`（不再解包 FSB），新增
  `use_bundled_master_bank()` / `set_master_bank()` / `trigger_event()` / `peak_db()`，
  `fallback_summary()` 改名 `summary()`；
- `bus:/` 固定 −3 dB 余量（`VETTURA_AUDIO_GAIN_DB` 可覆盖）：实测原始 `engine_ext`
  8000 rpm 峰值 +1.9 dBFS 会削波，加了余量后 8500 rpm 是 −6.5 dBFS；
- `probes/fmod_probe.tscn` 改成起播后量 master 峰值，要求 `-40 < peak < 0 dBFS`。

### 补完空间化：距离、锥角、遮挡、真实参数

- **`Distance` / `Event Cone Angle` 是 Studio 内置只读参数**（`--dump` 里已标 `(内置)`），
  之前每帧手设的两个调用其实都被拒了。现在只发可写参数，这两个改由 3D 属性驱动：
  `FmodSystem.set_spatial(car, listener, distance_scale)` 收 `Transform3D`（朝向一起给），
  后端每帧设监听者与实例的 3D 属性，并用位置差估车速/相机速度喂多普勒。
- **`distance_scale` 真的接上了**：落到 `System::set3DSettings` 的 rolloff scale。
  实测 60 m 处 scale 7 直接静音（**越大衰减越快**，不是拉远）。
- **引擎挂点按 AC 的 `computeTransforms`**：车外挂保险杠外 ±2.4 m（方向由
  `[ENGINE] POSITION` 决定），座舱挂听者前后 0.5 m。
- **遮挡**：AC 用 FMOD 几何，我们没上传几何，改成车体近似盒（4.4×1.9×1.1 m）做
  线段求交，音量乘 `(1 - 遮挡)`（与 AC 的 `(1-direct) × base` 同义）。
  实测 8 m 处：车尾 −7.1 dBFS、车头（被挡）−13.3 dBFS、关掉遮挡 −6.3 dBFS。
  强度可用 `VETTURA_AUDIO_BODY_OCCLUSION` 调（0 = 关），另有 `set_occlusion()` 给游戏侧补。
- **`wheel` 的 `brake` 参数**接上真实刹车踏板（`set_vehicle_state` 多一个 `brake`）；
  **`turbo` 的 `boost`** 改用 `engine.ini [TURBO_n] MAX_BOOST`（没写才退回 1.5 bar）。
- 修掉一条静音 bug：`transmission` / `turbo` 建实例后音量一直是 0（只设了参数没设音量）。
- `probes/fmod_probe.tscn` 新增 `FMOD_PROBE_CAM=front` / `FMOD_PROBE_CAM_Z` / `FMOD_PROBE_DIST`
  三个开关，用来分别验证遮挡与距离衰减。

### 修复：录视频没有音轨（WAV 采集随自混音一起被删了）

`VETTURA_AUDIO_WAV` 之前只用来让 `FmodSystem` 别自动 `update`，真正写 WAV 的是已删除的
自混音引擎，所以 `record_ai_lap.py` 产出的 mp4 只有画面。

- Studio 后端补回采集：`set_output(WavWriterNrt)` + `set_dsp_buffer_size(rate/60, 2)`
  + 文件名走 `extradriverdata`；`step_audio()` 每帧推进一个 buffer，8 s 仿真 → 8.2 s WAV。
- `record_ai_lap.py` 的输出名不再直接拼 `--track`：`res://mods/daytona_2017` 会造出
  `build/ai_lap_res:/...` 目录，现在取最后一段并过滤非法字符。
- 实测 992 @ Daytona roadcourse 一圈：1:35.53，138 s / 60 fps / 1080p，音轨
  mean −14.0 dB、peak 0.0 dB（6.6 M 采样里 18 个 ≥1.0，属 AAC 过冲，无实听削波）。

### 音频与前端接线：音量分组、喇叭、暂停、展厅

- **设置页四档音量**：主音量之外新增引擎 / 胎噪 / 特效三档（
  `audio/engine_volume|tyres_volume|effects_volume`），滑杆运行时生成；
  改一项走 `GameSettings.changed` → `FmodSystem.set_volume()` → FMOD 的 `bus:/` 与
  `grp_*` 总线组。此前滑杆只作用于 Godot 的 Master 总线，车声完全不受影响。
- **喇叭**：新增 `game_horn`（H / 手柄 R3），按住 `start_event("horn")`、松开
  `stop_event()`；开设置/离开场景主动松开，避免暂停后一直响。
- **暂停与切后台**：打开设置时 `get_tree().paused` 不会停 FMOD，显式
  `set_paused(true)` 暂停 `bus:/`；`NOTIFICATION_APPLICATION_FOCUS_OUT/IN` 同样处理。
- **展厅有声**：`game/main.tscn` 加载车模时同步启动音频，怠速 1200 rpm，踩油门拉到
  6200；换涂装不重复加载 bank（44 MB）。
- `probes/fmod_probe.tscn` 覆盖 `set_volume` / `start_event` / `set_paused`；
  `game/gyro_smoke.gd` 增加设置页音量滑杆的断言（数量、初值、写入设置）。

### 环境遮挡走 Jolt 射线、限转接上

- `vettura-world` 新增 `World::occlusion_between(from, to, ignore)`：`cast_ray` +
  `exclude_body`（排除被听的车自己的碰撞体），返回最近命中点比例。单测在 Jolt 世界里
  放一堵墙验证通视/阻挡/退化射线。
- `WorldBody.occlusion(from, to, vehicle)` 暴露给 GDScript；`drive.gd` 每帧车外机位查
  一次，命中按 0.7（约 −10 dB）喂给 `set_occlusion()`。座舱不查（听者就在车里）。
- `limiter` 事件接上：`VehicleBody.redline_rpm()` → `FmodSystem.set_redline_rpm()`，
  rpm 到断油转速后每 120 ms 重触发一次，模拟限转的连续弹。
- 明确两条不做：`turbo` 的 `bov` 需要物理侧的 `turbo_bov`（我们只有 `turbo_bar`），
  凭空造会变成猜；`engine.ini DISTANCE_SCALE` 语义是"衰减多陡"，实测 60 m 处 ×6
  接近静音，跟随它只会让外部机位莫名变小声，仍由调用方按机位给。

### 修复：银行过渡处车头弹起、撞墙像橡皮墙

两个都在接触层，一个是判据、一个是默认值：

- **接缝弹起**：Jolt 只把相邻三角面法线夹角小于阈值的共享边当"内部边"（接触丢弃），
  默认 5°。赛道模组的路面是一块块拼出来的，直道与银行倾斜的过渡面法线差常常超过
  5°，那条边就被当成真折角，车壳压过去被弹一下。静态网格的判据放宽到 20°
  （`TRACK_EDGE_COS`），连续路面不再产生碰撞，路肩/护栏那种 60°~90° 的照旧。
- **撞墙回弹**：`VehicleTuning::collision_restitution` 默认 0.1，Jolt 在车体这侧取
  较大值，于是任何撞墙都固定回弹 10% 的入射速度——70 m/s 撞上去被推回 7 m/s
  （26 km/h），就是"橡皮墙"。默认改成 0；预接触距离同时从 2 cm 提到 0.3 m
  （240 Hz 下 75 m/s 一步走 0.31 m），让接触在撞上之前建立，不再"嵌进去再被顶出来"。

回归测试 `a_fast_wall_hit_does_not_bounce_the_car_back`：20/40/70 m/s 撞墙，反弹
必须 < 8% 入射速度。反向验证：把 0.1 改回去，测试立刻红（9.9%）。


### 修复：车后视角在转向时镜头跟着自转

车后机位的**位置**本来是滞后的（`lerp`，τ≈110 ms），**朝向**却是刚性的：
注视点取的是 `t * (0, 0.75, -10)`——车头正前方 10 m。车一打方向，这个点立刻甩到
新方向，`look_at` 当场把镜头转过去。位置滞后 + 朝向刚性，看起来就是"转向时机位
和镜头一起转"，非常晕。再叠上「转向联动视角」的偏航（最多 22°）更明显。

改成机位绕车画圆、镜头不自转：

- 注视点改由**机位 → 车**这条世界空间的线决定，再越过车 10 m
  （`_chase_look_target()`）。镜头朝向因此只跟"绕车画圆的机位"有关，
  车转时机位沿圆弧跟过去，镜头只是在"把车保持在画面里"这个意义上转；
- 「转向联动视角」**只给座舱**（`link_active` 收紧到 `CAMERA_COCKPIT`），
  车后视角不再吃这层偏航；
- 取景保持不变：越过车 10 m 是为了让车仍偏画面下方、前方留出路面。

验证（临时探针，已删）：车原地瞬间转 30°，镜头朝向变化 **0.000 rad**
（旧实现约 0.52 rad = 直接跟转）；打方向 1.5 s 时镜头相对车最多偏 0.063 rad，
说明是"追"而不是"刚绑"。


### 修复：转向左右反了 / 中位死区过大 / 模拟量被低通（"转向有延迟"）

输入能用了之后暴露的三个手感问题，根因各不相同：

1. **左右反**：`InputHub._read_actions()` 写的是
   `Input.get_axis("game_steer_left", "game_steer_right")`。`get_axis(负, 正)`
   算的是"正动作 − 负动作"，所以按右键得到 `+1`；而语义层定的是**正值 = 左**
   （`controls/README`、`physics::Controls`、Jolt 的 `right: -steering` 三处一致），
   于是按右就变成左。改成 `get_axis("game_steer_right", "game_steer_left")`。
   触屏滑杆（右端 +1）与体感倾斜（`tilt` 正值 = 右倾）同样是"右为正"，在
   `_read_phone()` 里统一取反，三个来源一个符号。
2. **中位死区 18%**：所有动作共用 `InputMap.action_set_deadzone(action, 0.18)`，
   套在摇杆上等于"前 18% 行程不响应"，引擎又把死区外重新铺满，中位附近发空、
   满舵区变陡——玩家说的"不线性"。现在按动作给死区（`ACTION_DEADZONES`）：
   油门/刹车 0.02、转向 0.03，菜单动作仍 0.18。
3. **模拟量被低通**：`drive.gd` 对**所有**转向输入套 `lerpf(..., exp(-10·dt))`
   （时间常数 100 ms），鼠标/摇杆这类连续量再滤一遍就是"延迟"。现在只给数字
   输入（键盘、十字键）留 45 ms 斜坡（`STEER_DIGITAL_RATE`），模拟量直接跟手
   （`InputHub.steer_is_analog()` 判断来源）。

顺带修了转向联动视角在体感模式下的符号（`tilt` 正值 = 右，`_steer` 正值 = 左，
不取反会把镜头甩反）。

### 修复：内置资源重复打包（赛道出现两份）＋ 涂装被 Godot 侧车文件顶掉

两个都是"只在打包产物里出现"的问题：

- **赛道重复**：`bundle_resources._resolve()` 遇到同名目录会走 `_unique_dir()`，
  于是第二次 `--track mods/daytona_2017` 建出 `bundled/tracks/daytona_2017-2`。
  PCK 里两条同名赛道 → 游戏里赛道列表出现两份。改成"同名再打 = 刷新已有副本"。
- **涂装不生效**：`bundled/` 在 `res://` 下，Godot 编辑器给里面的文件生成了
  `.uid` / `.import` 侧车文件，一起进了 payload。`Livery::scan()` 按
  "完整文件名 + 去扩展名"建索引，`RIM.dds.uid` 的 stem 正好是 `rim.dds`，
  覆盖掉真贴图（顺序取决于 readdir）→ 解不出 DDS → 静默退回**内嵌**贴图。
  实测 #80 Rexy 有 4 张覆盖贴图全被顶掉（`car_chassis`/`car_windows`/`lcovers`/`RIM`）。
  三处收口：`Livery::scan()` 跳过 `.uid`/`.import`（带回归测试）、
  `bundle_resources._is_junk()` 打包时滤掉、`bundled/` 里既有的侧车文件清掉。
  修后同一个涂装从"47 个覆盖（含 15 个侧车）"变成"32 个真实贴图，零解码失败"。


### 修复：按键存档 v3——每个动作单独记「玩家改过没有」

旧格式（v2）是**整套快照覆盖**：只要玩家存过一次档（包括点过「恢复默认键位」），
之后所有默认键位的改动都到不了他手上。表现很隐蔽——某一版默认值里油门还没有
手柄 A/十字键、车辆库还没有 LB，这些按钮就永远缺失；而设置页照常显示"已绑定"。

改成 v3：档里多一个 `[custom]` 段，只有玩家真正 `rebind()` 过的动作才读回档里的
值，其余动作每次启动都用当前 `_defaults()`。`reset_action` / `reset_all_bindings`
会把标记清掉，回到"跟随默认"。

v2 旧档的迁移按内容判断：某个动作的每条绑定都能在当前默认里找到 → 认定为"旧版
默认快照"，丢弃、改跟随当前默认（少掉的手柄按钮就这么补回来）；有任何一条不在
默认里 → 当成玩家自定义，原样保留。另加一条收尾规则：**旧默认被挪给别的动作时
当前默认赢**（`LB` 以前是「切换视角」，现在是「车辆库」；迁移后不能一键干两件事，
视角键会按当前默认补回 `Y`，日志里留一条 warn 说明原因）。

### 修复：桌面导出不再漏摘 godot_mcp 探针

`MCPRuntimeProbe` autoload 指向 `addons/godot_mcp` 里的 UID，而 `addons/*` 被四个
预设的 `exclude_filter` 排除，导出包启动第一行就是
`ERROR: Unrecognized UID: "uid://bsg12huaf1u5i"` + autoload 加载失败。
Android 的 `step_export()` 早就处理了（`strip_mcp_autoload()` + 导完恢复），
桌面导出一直漏。现在把这一步提到 `build.py::_export_all()`，用新增的
`android.clean_project_for_export()` 包住整个导出窗口，所有平台一致；
Android 内层那份已摘过时会识别为空操作，不会提前恢复。


### 修复：发行包里油门/刹车/转向全部无响应（macOS 包最先暴露）

症状：导出后的 `Vettura.app` 里，菜单能用手柄导航（打开设置、翻列表都正常），
一进比赛油门/刹车/转向完全没反应——键盘也一样，但没有任何报错。看起来像
「macOS 手柄支持不全」「自定义键位不生效」。

根因不在输入映射，而在**导出**：设备 profile 是 `game/controls/profiles/*.toml`，
`.toml` 不是 Godot 资源，`export_filter="all_resources"` 不会把它打进 PCK。
于是运行时 `DirAccess.open("res://game/controls/profiles")` 返回 null，
`ControlHub` 给两台虚拟设备（`actions` / `phone`）派了空 profile，
`read_channels()` 恒返回 0 —— 所有轴被"整形"成 0，车自然是死的。
编辑器/headless 直跑时文件在磁盘上，所以永远复现不出来。

改动：

- 三个预设 + `export_presets.example.cfg` 的 `include_filter` 补
  `game/controls/profiles/*.toml`（`export_presets.cfg` 不入库，本机已同步）；
- `input_hub.gd`：profile 一个都没读到时**报错**（`Log.ui_error`）并退到内置
  `FALLBACK_PROFILES`，不再"安静地全零"——包缺文件也不会整车不可控，日志里
  还留着成因提示；载入成功打一行 `内置 profile 载入 N 份`；
- `controls_smoke`：新增 `_check_input_hub_profiles()`，`InputHub.builtin_profile_count < 2`
  或 `fallback_active` 直接红。**导出的 `.app` 也值得跑一遍**（见 docs/build/build-guide.md §5.8）；
- 新增 `probes/input_map_probe.tscn`：没有手柄也能用合成事件验「InputMap →
  InputHub」这条链（打印每个动作的绑定 + RT/LT/左摇杆的最终轴值）。

验证：同一份预设重新导出后 `strings Vettura.pck | grep controls/profiles` 能搜到两份
toml；导出的 `.app` 启动日志不再出现「内置 profile 目录打不开」；
`input_map_probe` 里 RT 拉满 → `InputHub.throttle = 1.0`。

### 新增：手机端 HUD 简化布局（遥测家族）

手机上（移动端 + 物理短边 ≤ 4.2 英寸，平板不算）遥测家族 14 个风格统一切到紧凑
布局：桌面版那些 8–11 px 小字面板全部收起，换成一块 `tm_phone.gd` 信息板——

- 名次、圈数、当前圈速、与最快圈的差值；
- 大号挡位 + 速度 + 转速条；
- 四轮温度（2×2，胎压/胎耗留到以后单做详情面板）；
- 基准高度 900（桌面 1080），等于整块 HUD 再放大一档；信息板底部留 120 px
  给转向滑杆，不再和滑杆、左右下角的触屏踏板挤在一起。

收起的是「常驻但读不清」的：计时塔、轮胎墙、状态 MFD、分段、输入轨迹、单圈卡、
事件流、雷达；事件类（旗语 / 赛会消息 / 倒计时灯 / 完赛成绩）保留并按手机重排。

实现上把布局拆成 `_layout()`（算缩放 + 判平台）→ `_layout_desktop()`（原桌面布局，
子风格重写这一层）→ `_layout_phone()`（手机收起与重排）。顺带修掉一处隐患：
`_layout_desktop()` 现在显式恢复模块可见性——否则从手机布局切回桌面（转屏、
投屏、DPI 变化）会留下"轮胎面板再也不出现"的 bug。

`game/hud/shared/screen_profile.gd` 负责判定；`VETTURA_HUD_MOBILE=1|0` 可强制
手机/桌面布局，`VETTURA_FORCE_TOUCH=1` 在桌面上预览整套移动端控件时会一并走
手机 HUD 布局。`gt7` 与 `classic` 是独立实现，没有接这套布局。

新增 `game/hud_mobile_smoke.tscn`：断言手机布局只留信息板与事件条、信息板给底部
滑杆留位、以及子风格重写的是 `_layout_desktop()` 而不是 `_layout()`（重写错层会
让手机布局整段被跳过，桌面上完全看不出来）。

### 新增：移动端触屏踏板布局（双按钮 / 半屏）

设置 →「输入」→「踏板布局」，只在触屏设备上出现：

- **双按钮**（默认）：左右下角各一个圆形按钮，按住油门/刹车。半透明、按下变亮，
  松手或控件被移除时自动归零（不会"卡着油门"）。屏幕其余区域留给转向滑杆与视角，
  滑杆自动收窄到中间避免与角落抢位置；
- **半屏**：原来的左右半区整块可点，保留给喜欢大目标的玩家。

实现放在 `game/controls/touch_pedals.gd`（布局是数据，两种风格都只往 `InputHub`
写值，手感仍由 `vettura-controls` 决定）。踏板画布单独开了一层 CanvasLayer(3)：
HUD 是 layer 2，否则左下刹车会被遥测面板盖住、右下油门压在小地图下面。

`VETTURA_FORCE_TOUCH=1` 让桌面上也能看到移动端控件（只改"是否按触摸设备处理"，
不改任何手感参数），配 `game/touch_pedals_smoke.tscn` 覆盖几何与接线。

### 新增：统一控制接口（`vettura-controls` + `ext/controls` + `InputHub`）

驾驶员的**输入与输出**现在只有一条语义链：设备原始值 → `InputHub`（GDScript）
→ `ControlHub`（`ext/controls`）→ `vettura-controls`（纯 Rust）→ 一帧
`ControlFrame` → 车辆；反馈反方向走同一条链。方案见
`docs/plans/controls-interface.md`。

- **`controls/`（原 `input/`）**：`ControlFrame`（转向正=左、油门/刹车 `0..=1`、
  倒车靠 `ShiftIntent` 而非负油门、换挡是边沿、帧带 `source`/`tick`）、`AxisShape`
  整形、`Profile`/`ProfileSet`（TOML、VID:PID/GUID/名称匹配、三级覆盖、组合踏板）、
  `Aggregator`（主控制器独占、超时释放、离散并集、换挡同 tick 去重）、
  `FeedbackFrame`（齿条扭矩 + 七轨触觉 + 扭矩预算 + `TactileSink`/`SinkRegistry`）。
- **`ext/controls`（第 5 个扩展）**：`ControlHub` 把上面那套暴露给 GDScript；
  报文/硬件不在这里（将来 FFB 走原生后端）。
- **`game/controls/input_hub.gd`（autoload `InputHub`）**：设备适配 + 唯一读取口。
  按"一只手能同时操作的一组"切设备：`actions`（键盘+手柄）、`phone`（触屏踏板 +
  滑杆 + 体感倾斜，**必须合成一个设备**，否则按住油门再动滑杆会被主控规则判成 0）。
- **场景不再直接读 `Input`**：`drive.gd`/`main.gd`/`lobby.gd` 全部改读 `InputHub`；
  `VehicleBody` 新增 `apply_frame(Dictionary)`，整帧进物理（离合/换挡/手刹/DRS
  不再在边界上被丢掉）。
- **反馈统一出口**：`InputHub.vibrate()` 与连续反馈都由 `compose_feedback()` 合成
  后再下发，`GameInput.vibrate()` 只是转发，所以"关掉震动"对两者同时生效。
- **语义收敛的两处实质修复**：
  - `physics::ErsMode` 改为转导出 `vettura_controls::ErsMode`（全项目只剩一份定义）；
  - `physics::Controls::clamped()` 之前对 NaN/Inf 不做处理（`f32::clamp` 会放过 NaN，
    一个 NaN 进物理就是整车数值炸掉），现在非有限值一律视为"无输入"，
    与 `ControlFrame::clamped()` 同一条规则。

**仍然保留的旧结构**（后续再收）：`world::DriveInput` 与遥测 `ControlsFrame` 还是
独立定义（`throttle` 的 `-1..=1` 语义分歧仍在 `DriveInput` 注释里）；
`VehicleBody::set_controls` 保留为兼容壳，`probes/` 里的脚本仍用它。

### 修复：移动端陀螺仪倾斜转向完全不生效

Godot 4.4 起 Android 的传感器**默认全部关闭**（`Input::Input()` 里
`GLOBAL_DEF_RST_BASIC(..., false)`）。`project.godot` 没有 `[input_devices]`，
于是 `Input.get_gravity()` 恒返回零向量、也不报错：`calibrate_gyro()` 永远读不到
中位 → `tilt` 一直是 0 → 车辆收到的舵量只有键盘/滑杆那部分，手机上"倾斜转向开关
明明开着却毫无反应"，设置页的实时舵量预览也一直停在中间。

- `project.godot` 新增 `[input_devices]`：打开 `sensors/enable_gravity` 与
  `sensors/enable_gyroscope`（倾斜转向只要重力，体感视角只要陀螺仪；加速度计/
  磁力计没人用，不开，少两个 10–100 Hz 回调）；
- `GameInput` 不再拿 `OS.has_feature("mobile")` 冒充"有陀螺仪"：新增
  `sensors_configured()` / `mobile_sensors_available()`，开关没打开时
  `gyro_available` 就是 false，设置页如实置灰并提示原因；
- 传感器"开着却一直读不到数据"超过 2 s 打一条 warning（含当前两个开关的取值），
  移动端静默失效不再需要靠猜；
- `gyro_smoke` 增加 `_check_sensor_settings()`：删掉项目设置里的传感器开关会让
  冒烟直接失败。

### 修复：评审发现的 6 处问题

- **蒙皮网格不再生成 LOD**：`ImporterMesh::generate_lods()` 对带 skin 的表面需要
  bone transform，之前传空数组会产出丢蒙皮的 LOD1+；文档一直写着"蒙皮跳过"，
  现在代码与文档一致（`godot/kn5/src/mesh.rs`）。
- **FSB 混音层构建失败不再泄漏**：已启动的 channel 由 `LoopSample::drop` 停掉，
  临时 `.fsb` 由 `TempFiles::drop` 删除；半路失败不会静默占声道/留垃圾。
- **赛会时钟与 tick 同步**：补 tick 上限 8 的同时 clamp `dt`，卡顿后
  `elapsed_s` 不再跑到 tick 前面。
- **移除限界分区（`zones` / `authored`）**：出界一律按赛道边界判。原来的
  `authored` 没有数据来源、静默等价于全程，留着只会误导。删掉 `LimitZones`、
  `DetectRules.zones`、`CarFrame.limit_zone`、`limit_zones.ini` 解析与校验；
  各预设 `revision` +1。
- **并排/接触判定用真实车宽**：`VehicleBody` 从 `VehicleSpec::chassis_half_extents`
  取半宽，经 `Sample.half_width_m` 传给赛会，替代写死的 1.0 m。
- **`setup.ini` 过滤非有限值**：`MIN`/`MAX`/`STEP` 为 NaN 时跳过该项，避免
  `f64::clamp` panic。
- **构建预设可恢复**：`build_info.py` 改写 `export_presets.cfg` 前留备份，
  进程被 kill -9 后下次启动自动还原。

### 音频：改用 Core API 混音，修 APK 无声 / 回火爆音 / 高转「上不去」

AC 的 `.bank` 是 FEV/Designer 容器，没有 Studio 的 `bus:/` 混音树：实测
`Bank::getBusCount() == 0`，事件 `start()` 后实例几帧就变 invalid，任何
`FmodEventEmitter3D` 式的 Studio 播放都出不了声。所以把 Studio 事件路径整段删掉，
只保留真正发声的那条：切出 bank 内嵌 FSB5，按角色分层，用 Core API 混音。

- 车辆总线 `ChannelGroup` → `Limiter(-1 dB)`，总增益 2.0：多层叠加不再削波；
- 引擎层只混相邻两条采样，权重改**等功率**（cos/sin），消掉梳状/拍频；
- `pitch = rpm / 录制转速`，范围 0.60–1.60（原来 0.75–1.20，高转听着不上去）；
- 怠速层只在低转淡出；车外优先车尾录音；`rpm` 区间做门控；
- 一次性音效改**暂停态起播**，设好 pitch/音量再放，回火不再「啪」一下；
- 单条 channel 操作失败不再中断整帧；`stop()` 卸载时清理临时 FSB 文件；
- `set_cache_dir()`：FSB 解包落盘目录，Android 必须传 `OS.get_cache_dir()`
  （`/tmp` 在 APK 沙箱不可写，之前会静默失败 → 整机无声）；
- `FmodSystem` API 收缩为 `start / set_cache_dir / load_car_path / set_view /
  set_vehicle_state / stop`，GDScript 侧（`drive.gd`、`ai_lap.gd`）同步。

实测（Porsche 992 GT3R，rpm 1000→8000 台阶）：峰值 -10.3…-5.3 dBFS，
RMS -23.5…-15.7 dB，单调上升、无削波。详见 `docs/audio/audio-integration.md`。

### 渲染：草卡片重做（噪声场风场 / 圆柱 billboard / 车推草 / 亮度修复）

参考掘金《[Godot] 使用 MultiMeshInstance3D 和 Shader 绘制可交互草》里的
「世界空间噪声贴图 + 方向空间变换 + 按半径推倒」做法，把 `game/fx/` 的草从
「一堆近黑纸片」改成能看的草：

- **风场改成噪声贴图**：setup 时程序化生成一张 128² 可平铺噪声场
  （R 风-宏观 / G 风-细节 / B 成簇密度 / A 枯草斑，64 m 一循环），顶点 2 次
  `textureLod`、片元 3 次采样，替掉原来每株 ~28 次 hash、每像素 ~12 次 hash
  （移动端 ALU 收益最大）。噪声由「小整数晶格 → 末行列复制 → `Image.resize`
  三次插值」生成，晶格首尾相接所以天然可平铺。
- **圆柱 billboard**：只取相机偏航、Y 轴恒为世界 up。俯视时草不再被扳倒；
  卡片平面等于世界水平面的正投影，世界风与推倒量可以直接投到卡片平面。
- **车推草**：最近的 2 辆车按车速给强度（停着 0.45 / 高速封顶 1.1），半径
  1.9 m，推倒量按 `height²` 加权（根部不动、叶尖倒伏），每帧只写 3 个
  uniform，不触发实例重建。天气风（`WorldBody.wind`）也按 5 Hz 喂给草场倒向。
- **撒点分两层**：62% 预算进相机 26 m 内（移动端 20 m），其余均匀铺满 build
  radius。老实现把大半预算摊在 40 m 外，相机脚下反而秃——同一份预算把近景
  密度提高约 5 倍。数量随之调整：桌面 medium 6000→9000 / high 14000→16000 /
  ultra 18000→22000（全赛道 52000）；移动端 3200→3800 / 7200→7600。
  实测重建（`VETTURA_GRASS_TIMING=1`，Daytona，M1）：medium 9000 株约
  17~30 ms、high 16000 株约 30~43 ms，每 0.9 s（且移动 > 9 m）一次；上传只占
  2~3 ms，其余是 GDScript 侧的撒点与候选点筛选。
- **修 `tint` 近黑 bug**：`Color.darkened(n)` 是「变暗 n 的比例」，旧代码
  `darkened(0.8)` 只留 20% 亮度，草卡片一直是近黑剪影（此前看到的「草」多半
  是地面烘焙贴图）。现在 `COLOR_FACTOR` 直接当亮度倍率。
- **修图集线性色**：程序化图集是运行时 `ImageTexture`，不经导入器，采样回来
  是线性的；旧代码按 sRGB 观感写数值，屏幕上会亮一档、发荧光。现在写回前
  `srgb_to_linear()`，并把图集提到 128 px/格 × 7 根叶（近景不再糊）。
- 叶片纵向 3 段细分（弯曲是弧线而不是斜切），每株按实例相位微倾。
- 撒点成本：地面候选点按 24 m 块缓存（采样结果只跟地面有关，重建只补新驶入
  的边缘块），候选网格 1.25→1.6 m；近景层再按视野方向收一下（相机后方 8 m
  以外的点留给远景层），同一份预算把可见方向密度再抬一倍。
- ultra 在全赛道底色层之外也会给相机附近补一层：赛道没有草材质三角形
  （Daytona 靠 surface 表标草地）时回退 SurfaceMap 采样。
- 验证：`fx_probe` 晴/雨两套截图 + 近景取景探针（临时，已删）；headless
  跑 `fx_probe`（medium/high/ultra）与 `drive_smoke` 均 PASS。

### 渲染：移动端给运行时网格补上 LOD（降面数）

运行时从 KN5 建的 `ArrayMesh` 只有 LOD0，`rendering/mesh_lod` 的阈值一直空转
（上一版把移动端阈值调到 2.0 没有任何效果）。现在移动端用
`ImporterMesh::generate_lods(25°, 60°)` 补上 LOD 链：

- `godot/kn5/src/mesh.rs`：车模/道具的静态网格（索引 ≥ 900）生成 LOD；
  蒙皮网格跳过（LOD 需要骨骼重映射）。
- `godot/kn5/src/merge.rs`：合并后的赛道批次同样生成；新增 `MergeStats`
  的 `lod_batches` / `lod_ms` 与日志。
- 移动端合并空间块默认 **64 m**（桌面仍 200 m）：LOD 按批次 AABB 中心算距离，
  200 m 的块会把近处一段当成远处而降模。`VETTURA_MERGE_BUCKET` 可覆盖。
- 开关集中在 `mesh::mesh_lod_enabled()`：`mobile` 特性开；
  `VETTURA_MESH_LOD=0/1` A/B；`VETTURA_FORCE_MOBILE=1` 桌面模拟。
- `project.godot` 的移动端 LOD 阈值改回 **1.0**（2.0 会把 5 m 外的玩家车降到
  LOD3）。
- **档位可调**：设置 → 画面 → 几何细节（`video/lod`），
  `auto / off / low / medium / high` → 生成开关 + `mesh_lod_threshold`
  `（0 / 3.0 / 1.0 / 0.3）`。阈值立即生效，生成开关下次载入赛道/车模生效；
  `auto` 在移动端是「平衡」、桌面是「关闭」（桌面不付 meshopt 载入时间）。
  跨扩展用 `ProjectSettings` 的 `vettura/mesh_lod` 传递（各 dylib 的 `static`
  不共享），`RenderTier` 新增 `LOD_ORDER` / `LOD_THRESHOLDS` /
  `resolve_lod_level()`，`display_smoke` 增加档位映射断言。
- **HLOD（visibility range 细节裁剪）**：`godot/kn5/src/mesh.rs::apply_detail_cull`
  按 `end = AABB 对角 × 514 / N px` 给 `MeshInstance3D` 设
  `visibility_range_end`（`fade_mode = DISABLED`），只对 `end ≤ 200 m` 的小件
  生效 —— 螺栓/线束/内饰小件在屏幕投影不足 N 像素后不再提交。档位
  `vettura/mesh_detail_cull_px`：off 0 / low 6 / medium 4 / high 2.5。
  实测图元 -3%~8%、**draw call -11%~15%**（比赛场景，截图无可见缺口）。
- **VRS**：密度图从 32×18 升到 128×72（旧尺寸在 1080p 下分区边界有大块阶梯）；
  支持判定按官方矩阵收紧 —— Metal 后端与 Apple GPU 直接判不支持（以前
  `vrs.texture` 在 macOS 上误报为 true），显式选「纹理」时打一条 warning 说明
  原因，不再静默假装启用。
- 实测（M1 / 1600 px / 强制移动端）：比赛场景每帧图元 10 450 454 → 2 092 297
  （-80%）、fps 39 → 58；截图对比无可见差异。代价是纽北合并阶段
  1.5 s → 3.0 s（LOD 1.3 s / 475 批次），只在载入时付一次。
- 诊断结论记入 `docs/rendering/rendering-pipeline-overview.md` 3.7：远平面 1800→300 m 图元只掉 5%（远景
  不是瓶颈），太阳阴影占约一半图元，且与 CSM 分级数/距离无关。

### 渲染：移动端档位集中收口，移动端真正跑起动态分辨率

对照 Godot 官方《优化 3D 性能》《GPU 优化》《遮挡剔除》《可见性范围》四篇逐条
核了一遍（结论表见 `docs/rendering/rendering-pipeline-overview.md` 3.6），改掉了几处“文档这么写、代码那么
跑”的地方：

- 新增 `game/render/render_tier.gd`（`class_name RenderTier`）：移动端判定与
  全部档位常量集中到一处；`VETTURA_FORCE_MOBILE=1` / `VETTURA_MOBILE_LOW_END=1`
  让桌面能跑移动端分支，`display_smoke` 因此能自动验证。
- **移动端动态分辨率**：`DisplayPipeline` 原来把 `dynamic` 写死成
  `... and not mobile`，移动端唯一的救帧率旋钮是锁死的。现在按像素预算起手
  （3D 内部 1600 px，2160 px 宽的手机开局 0.74），按帧率在 60%~100%（低端
  50%）调整；`scaling_3d_scale` 改为只由 `DisplayPipeline` 写，`RainSystem`
  的画质档位改成 `set_scale_cap()` 给上限 —— 旧实现两处直接赋值互相覆盖。
- **glow 移动端 2 级 mip**（原来是 7 级，逐级一次整屏读写）；噪音级仍保留，
  车灯/太阳还有柔光。
- **阴影**：移动端 2 级 CSM / 64 m（雨天 48 m）/ 2048² 阴影图 / Soft Very Low
  滤波；`weather_rig` 之前无条件 4 级 CSM + 120 m + 4096²，文档里写的
  “移动端 2 级 / 64 m” 其实只在探针里生效。反射探针移动端不再渲染阴影。
- **AA**：移动端中高端 2x MSAA 且关 FXAA（两者同时开是白花钱还把车缝磨糊），
  低端只留 FXAA；移动端打开 debanding（天空/雾纯渐变不抖色就是色带）。
- **帧率上限**：移动端 60（低端 30），设置里显式选更高目标帧率时尊重设置。
- **各向异性**：枚举是 `0=关 / 1=2× / 2=4× / 3=8× / 4=16×`，旧值写的是 `8`
  会被钳到 **16×**（注释说 8×、实际跑最贵一档）。现在桌面 8×、移动端 4×。
- `project.godot` 新增移动端 feature override：阴影图 2048²、Soft Very Low、
  聚簇元素 128、LOD 阈值 2.0 —— 只在 `mobile` 特性下生效。
- 文档：`docs/rendering/rendering-pipeline-overview.md` 补 3.2（移动端动态分辨率）、3.6（逐条对照，含
  “遮挡剔除/光烘焙/Billboard 为什么不做”）。
- 验证：`display_smoke` 三档（桌面 / 强制移动 / 强制低端）全 PASS；
  `smoke` / `drive_smoke` / `garage_smoke` / `i18n_smoke` / `layout_smoke` PASS。

### 架构：去掉 cargo workspace，拆成 4 个独立 GDExtension

- 删除根 `Cargo.toml` / `Cargo.lock`：每个 crate 变成独立工程（自带
  `Cargo.toml` / `Cargo.lock` / 空 `[workspace]` 表），共用根 `target/`
  （`.cargo/config.toml` 的 `build.target-dir`）。
- `gdext/`（`vettura-godot`）拆成 4 个扩展 + 2 个无类胶水库：
  - `ext/kn5`：`Kn5File`、`Kn5SceneBuilder`
  - `ext/sim`：`AcCar`、`VehicleBody`、`WorldBody`、`VetturaLogger`
  - `ext/audio`：`FmodSystem`
  - `ext/render`：`AcVisualCompat`
  - `godot/kn5`：KN5 → Godot 转换/缓存/分帧（不定义类）
  - `godot/common`：日志、`res://` 路径（不定义类）
- 扩展之间零依赖：每个扩展独立 `#[gdextension]`，`.gdextension` 各自一份。
  共享的 Godot 代码下沉到胶水库，避免同一个 dylib 里出现两个
  `gdext_rust_init` 与类重复注册。
- 日志：`tracing` 的全局 dispatcher 按 dylib 独立，四个扩展各自在
  `InitStage::Scene` 装自己的 subscriber，写同一个日志文件（O_APPEND）；
  `VetturaLogger` 只管理 sim 那份。
- `FmodSystem` 去掉 `load_car(Gd<AcCar>)`，统一走 `load_car_path()`，audio
  不再依赖 sim。
- 构建：新增 `scripts/build/extensions.py`（扩展清单）；`build.py` / `android.py` /
  `run_ai_lap_test.py` 改为逐 crate `--manifest-path` 构建，Android 每个 ABI
  产出 4 个 `.so`；`gdext/` 只剩探针场景。
- 验证：4 个 dylib 同时被 Godot 加载（4 条 `Initialize godot-rust`），
  `game/log_smoke.tscn` PASS。

### 构建脚本：TUI + 「平台 × 架构」组合 + 参数化

- `scripts/build.py` 重写成「平台 + 架构矩阵 → 执行计划」模型：`Variant`
  （平台/架构/Rust target/产物名/导出预设/ABI）→ `Plan`（要不要编库、导出、
  check、test，release / fmod / hud / jobs）→ `execute()`。三种入口最终都落到
  同一份计划上，行为一致。
- **TUI**：不带参数且是 TTY 时进四页问答（平台+架构多选 → 动作 → 选项 → 确认），
  方向键/空格/`a`/`n`/回车/`q`；新增 `scripts/build/tui.py`（纯标准库，ANSI +
  `termios`），Windows 没有 `termios` 或非 TTY 时自动降级成「输序号」问答。
- **参数化**：`--platform macos+arm64,windows+x86_64`（逗号或重复 `-p`）、
  `--arch` 过滤、`--list`、`--dry-run`、`--strict`、`--jobs`。别名覆盖
  `mac/osx/darwin`、`win`、`x64/x86/amd64`、`armv8a/arm64-v8a`、`armv7/arm32`。
- **组合语义**：桌面原生直接 `cargo build`；跨架构先 `rustup target add`，产物落
  `target/<triple>/<profile>/`（不覆盖宿主库）；macOS 多架构自动 `lipo` 成
  universal（对齐预设里的 `architecture="universal"`）；Android 按 ABI 转发
  `android.py lib --abi`（`step_lib`/`step_export` 新增 `--abi` 过滤）。
- **预检**：Windows/Linux 目标在非对应主机上、Android `armv7`（oxijolt 只支持
  64 位）、缺 NDK，都会在编译前给出人话原因；默认**跳过并继续**编其它目标，
  `--strict` 才直接失败。
- **导出**：`--export` 时导出路径从 `export_presets.cfg` 读（不再写死），同一预设
  只导一次。
- 预检里补了一条 macOS 交叉编译的实测坑：只装 CommandLineTools 的机器缺 x86_64
  的 libc++ 头，Jolt（C++ 源码）会报 `'new' file not found`；现在 `--list` 和
  执行前就标成不可用，不用等 cmake 刷 30 行日志。
- 修了 `tui` 的一个真坑：读按键必须走 `os.read()`，`sys.stdin.read(1)` 会把整块
  输入吃进 Python 缓冲区，导致 `select()` 认为没有后续字节，方向键 `\x1b[B` 被
  判成「取消」。
- 附：本机 `~/.rustup` 工具链当时处于半安装损坏状态（`cargo` 缺失），已
  `rustup toolchain uninstall` + 重装修复；与脚本改动无关。

### 车辆库：修「返回」不可点 + 涂装并入车辆选择

- **返回按钮点不了**：`game/garage.tscn` 里的 `CloseButton` 写死了 `disabled = true`，
  脚本从头到尾没解开过——面板一打开就回不去（键盘/手柄的 Esc 还能用，所以不容易
  发现）。现在「返回」永远可用，只有「载入预览 / 重命名 / 删除 / 打开目录」跟选中项
  联动。`garage_smoke` 加了回归断言。
- **涂装并入车辆库**：`garage.tscn` 改成三列 —— 车模列表 / 车辆信息 / **涂装 + 预览**。
  选中一台车就列出它的 `skins/`（首项「原厂外观」），选中涂装当场写
  `GameSettings.skin_for_car()` 并刷新预览图与信息区里的「涂装：」行；没有额外
  涂装时标题变成「涂装（这辆车没有额外涂装）」。
- **大厅去掉独立的「涂装」按钮**：入口合并到「车辆库」。车辆库关闭时如果当前车的
  涂装变过，大厅会重建一次预览（`_livery_dirty` → `_on_garage_panel_closed`）。
  展厅（`main.tscn`）没有车辆列表，仍用它自己的 `livery_picker`。
- **验证**：`garage_smoke`（含返回按钮/涂装列断言）、`i18n_smoke`、`layout_smoke` PASS；
  截图确认三列布局、涂装预览图、信息区「涂装：Porsche AG · ROWE 4」；
  真车（Porsche 992 GT3 R）列出 19 套涂装，选中后 `GameSettings` 正确落盘。

### 移动端模组目录（Android 共享存储）

- **问题**：Android 上 `user://` 是应用私有目录（文件管理器进不去），`res://mods`
  又不会进 APK，真机上一个 mod 都扫不到。
- **做法**：新增 autoload `ModRoots`（`game/mod_roots.gd`）——玩家挑一个**空文件夹**
  当软件根目录（例如 `/storage/emulated/0/vettura`），游戏在里面创建 `mods/`，
  路径存 `user://settings.cfg` 的 `[mods] root`；`ModLibrary` 把它作为第一扫描根，
  并在 `root_changed` 时自动重建索引。导入的车模落到
  `<根目录>/mods/imported_cars/`（没设根目录时仍退回 `user://mods/imported_cars/`）。
- **为什么不用 SAF 目录直读**：`content://` 只有 Godot 认得，KN5/ACD/INI 的解析全在
  Rust `std::fs`；整包拷进私有目录还要双倍空间。所以走真实路径 +
  「所有文件访问」（`MANAGE_EXTERNAL_STORAGE`，`export_presets.cfg` 已声明）。
- **选目录用系统选择器**（修掉了首版自绘目录列表的体验问题）：
  `ModRoots.pick_root()` 调 `DisplayServer.file_dialog_show(OPEN_DIR)`——Android 上
  就是 SAF 的「选择文件夹」界面，桌面是原生对话框。SAF 回的
  `content://.../tree/primary%3Avettura` 由 `resolve_selected_path()` 映射回
  `/storage/emulated/0/vettura`（`primary:` = 内部存储，`downloads:` = 下载目录，
  `home:` = 文档，`1A2B-3C4D:` = SD 卡）。结果通过 autoload 上的
  `root_pick_finished` 信号回传，面板在对话框开着时被关掉也不会打到已释放节点。
- **UI**：`game/mod_root_picker.tscn/.gd` 简化成「当前根目录 + 一个主按钮
  （选择文件夹…）+ 清除根目录 + 状态提示」，Android 未授权时盖一层授权卡片
  （去授权 / 重新检查）；仅在平台没有原生对话框时才退回 Godot 自带的
  `FileDialog`。大厅新增「模组目录」按钮，Android 首次运行且没有任何 mod 时
  自动弹出。所有新文案补齐英文。
- **修「选完文件夹没进到下一步」**（真机反馈）：
  1. SAF 选择器默认落在「下载」，而老版本把 `downloads:` 卷整个拒绝，玩家在那儿
     新建的文件夹怎么选都不生效——现在按 `downloads:` → `<内部存储>/Download/…`、
     `home:` → `Documents/…` 映射；
  2. tree id 被 provider 再包一层 `/document/<同一个 id>` 时，整串映射会得到不存在的
     路径：改成 `candidate_paths()` 给多个候选，存在的优先；
  3. 没权限时 `stat` 失败会伪装成「文件夹不存在」：Android 上共享存储的目录在
     `permission_state() == denied` 时改报权限问题；
  4. 失败时面板追加两行「系统返回：…／解析为：…」，`[mod-root]` 日志同步打印，
     不再只有一句无从下手的原因；
  5. 大厅改成直接听 `ModRoots.root_changed` 刷新（不再依赖面板发 `root_selected`），
     activity 被重建、面板已经没了也能刷新；
  6. 从选择器切回前台 6 秒还没收到回调时，状态里会写明「系统没有返回选择结果」。
- **修「选完根目录但没建出 mods/」**（真机反馈）：
  1. `ensure_mods_dir_for()` 不再相信 `make_dir_recursive_absolute()` 的返回值
     （Android 上会返回 OK 却没建出来）：建完回读 `dir_exists_absolute()`，失败再
     用 `DirAccess.open(root).make_dir("mods")` 兜一次，仍失败就报新的
     `ERR_MODS_DIR`（和「没权限」区分开）；
  2. 权限判定从「能不能列目录」改成**真实写入探测**：列得出来 ≠ 写得进去，
     老实现会把未授权误判成已授权，玩家选完目录才发现建不出 `mods/`；
  3. 面板新增**自检行**（`ModRoots.diagnose()`）：权限 / 目录存在 / 可写 /
     `mods/` 状态 / 条目数，全部实测；
  4. 授权卡片加「仍然选择」，权限误判也不会把人锁死。
- **修「去授权按钮点了没反应」**（真机反馈）：
  1. 提示原来写到面板的 `_status`，而授权卡片盖在整张面板上 —— 玩家看不见，看着就像
     没反应。授权卡片里新增 `PermissionStatus` 行，所有授权反馈写在这里；
  2. `OS.shell_open("package:…")` 在 Android 上必失败（Godot 包成 `ACTION_VIEW`，
     `package:` 没有 Activity 能处理）。改成 JavaClassWrapper 构造
     `Intent(MANAGE_APP_ALL_FILES_ACCESS_PERMISSION, package:<包名>)`；
  3. `ActivityThread` 是隐藏 API，加了 `currentActivityThread().getApplication()` 与
     `AppGlobals.getInitialApplication()` 两条后路取 Context；
  4. 精确页在老系统 / 部分 ROM 上不存在（`startActivity` 抛异常在 GDScript 里看不见）：
     面板「离场」探测（`APPLICATION_FOCUS_OUT`）+ 2 秒计时器，没跳走就自动改开
     **应用详情页**，再不行把「设置 → 应用 → Vettura → 权限 → 所有文件访问」写清楚。
- **修「去授权不跳转」的真根因**：`JavaClassWrapper` 的方法表是**动态**的，
  `has_method()` 看不到里面的 Java 方法；而且 4.7 的 `JavaClass` 把构造器注册在
  **类简名**下（`Intent`），不是老文档的 `new`。之前用
  `has_method("new")` / `has_method("currentApplication")` 当守门，导致
  **一次 Java 调用都没执行过**，静默失败。现在：
  1. 新增 `_new_java()`（类简名构造 + `new` 兜底）与 `_java_has()`
     （用 `has_java_method()` 判断），所有 `has_method` 守卫清掉；
  2. 改为**Activity 上下文**（`Godot.getInstance(app).getActivity()`），和官方
     Kotlin 一致；拿不到时退回 Application + `FLAG_ACTIVITY_NEW_TASK`；
  3. 降级链补齐为 精确页 → 「所有文件访问」列表页 → 应用详情页（`GRANT_ACTIONS`）；
  4. 发 Intent 前先用 `PackageManager.queryIntentActivities()` 预检——`startActivity`
     抛 `ActivityNotFoundException` 会留下 pending 的 Java 异常，之后所有 JNI 调用
     都会报错；
  5. 每一步都记进 `grant_debug_text()`，失败时显示在授权卡片里（「（诊断：…）」）。
- **验证**：`game/mod_roots_smoke.tscn` 覆盖不存在/文件/非空/空目录、建 `mods/`、
  写入探针、持久化、`primary` / `downloads` / `home` / SD 卡 tree URI 映射、
  嵌套 `/document/` 变体、`file://` 与绝对路径、无卷标 provider 拒绝、面板实例化，
  以及模拟 SAF 回调后落盘 + 建 `mods/` + 面板自关；`mod_library_smoke` / `i18n_smoke` /
  `layout_smoke` 全 PASS；桌面上实测 `pick_root()` 会弹出 macOS 原生文件夹
  选择框。导出的 APK 用 `aapt2 dump permissions` 确认带上三项存储权限。
  **真机 SAF 链路仍未验证**（当前无连接设备）。

### Android 端 FMOD

- **SDK 拉取**（`scripts/fetch_fmod.py`）：新增 `--android`，下载
  `fmodstudioapi20222android.tar.gz` 并按 ABI 收集到
  `.cache/fmod/runtime/android/<abi>/`（`arm64-v8a` / `x86_64`）。`--all` 仍只覆盖
  桌面三平台，Android 必须显式指定。Distance Filter 插件用 NDK 的
  `<abi>-linux-android24-clang++` 编（Android 包里没有 `examples/plugins`，源码
  复用同版本桌面包，纯 C++ 与平台无关）；没有 NDK 时只提示、不阻断。
  `lib_root()` 改用扩展名判库，避免把 `api/core/lib/fmod.jar` 当成库目录。
- **链接**（`audio/build.rs`、`gdext/build.rs`）：按 `target_arch` 映射 ABI 目录
  （`aarch64`→`arm64-v8a` …），从 `api/{core,studio}/lib/<abi>/` 取库并加
  `link-search`，链接 `libfmod` / `libfmodstudio`；Android 上**不写 rpath**
  （bionic 从 APK 的 `lib/<abi>/` 解析 `DT_NEEDED`），`locate_runtime()` 改用
  `runtime/android/<abi>/`。
- **插件加载**（`audio/src/runtime/plugins.rs`）：Android 上 `current_exe()` 是
  `app_process64`、cwd 是 `/`，目录扫描无效；改为直接传裸库名
  `libfmod_distance_filter.so` 让 FMOD 走 `dlopen`（nativeLibraryDir 在默认搜索路径）。
- **打包进 APK**（`scripts/pack_fmod.py`）：新增 `--platform android`，把库以
  Stored（不压缩）写进 APK 的 `lib/<abi>/`，然后 `zipalign -f -p 4` 重排、
  用 Godot 导出时的同一把 debug keystore `apksigner sign` 重签（改包后原签名必然
  失效），最后 `apksigner verify` 校验；证书指纹与改包前一致，`adb install -r` 可
  直接覆盖安装。`--dest` 是目录时按 `<dest>/<abi>/` 铺开（jniLibs 风格）。
- **构建接线**（`scripts/android.py`、`scripts/build.py`）：新增 `--fmod`：
  编译期给 `vettura-godot` 开 `fmod` feature、注入 `FMOD_CACHE_DIR`，导出后自动注入
  APK；`doctor` 会报每个 ABI 的 FMOD 运行期库是否就位。不加 `--fmod` 时导出链路与
  以前完全一致，缺 Android SDK 不会让普通 APK 导出失败。
- **验证**：`fetch_fmod.py --android` 两个 ABI 的库与插件产出正常；
  `build.py android --fmod` 两个 ABI 的 `libvettura_native.so` 的 `DT_NEEDED` 含
  `libfmod.so` / `libfmodstudio.so` / `libc++_shared.so`；`build.py apk --fmod`
  导出的 APK 内 `lib/{arm64-v8a,x86_64}/` 共 6 个 FMOD 库，
  `zipalign -c -p 4` 通过、`apksigner verify` 通过。**真机听感尚未验证**（`mods/`
  不进 APK，真机默认没有 bank 可加载）。

### 移动端倾斜（陀螺仪）转向

- **重力→舵量重做**（`game/input/game_input.gd`）：原来用 `gravity.x * 2.2` 直接
  当舵量，死区/满舵点写死（0.06 / 固定增益），且与视角灵敏度共用一个系数。
  现在先归一化重力方向、用 `asin` 求相对校准中位的横向倾角，再过
  `steer_from_lean()`：灵敏度（满舵角度，100% = 30°）→ 死区（按满舵行程比例，
  死区外重新铺满，不跳变）→ 饱和度（输出上限）→ 速度（指数平滑，越大越跟手）。
- **轴与量纲**：Godot 的 Android 输入层会把三轴传感器按 `Surface.ROTATION_*`
  重排到屏幕坐标系，横屏下左右倾斜仍落在 `x`、前后俯仰落在 `y`；因此俯仰
  不再误判成转向（旧实现横屏时 `x` 是俯仰轴）。归一化后不再依赖设备报 1g
  还是 9.8 m/s²。
- **可调参数**：`[input] gyro_steer_speed / gyro_steer_sensitivity /
  gyro_steer_deadzone / gyro_steer_saturation`（`GameSettings` 默认值 + 夹紧范围），
  `GameInput` 提供 `set_gyro_steer_*()` / `gyro_steer_*()` /
  `reset_gyro_steer_params()` / `gyro_steer_full_lock_deg()`。
- **开关拆分**：总开关之下新增 `gyro_steer_enabled`（倾斜转向）与
  `gyro_look_enabled`（体感视角）；只想转向、不想镜头跟着晃的玩家可单独关掉。
  「反转倾斜方向」现在只作用于转向（镜头反向转只会让人晕）。
- **设置页**（`game/settings_popup.gd`）：四项滑杆 + 视角灵敏度 + 反转 + 校准 +
  「恢复默认」，并加了 **实时舵量** 预览（显示当前倾角与舵量，边倾斜边调）；
  无传感器/关掉总开关时子项置灰但值保留。校准会校验重力数据是否就绪
  （`calibrate_gyro()` 返回 bool），拿不到时提示玩家重试。
- **验证**：新增 `game/gyro_smoke.tscn`（映射曲线单调/死区连续性/饱和度上限/
  反转/越界夹紧/重力轴与量纲/设置页滑杆双向同步）；`i18n_smoke`、
  `layout_smoke`、`drive_smoke` 全过。

### 涂装（`skins/`）选择

- **扫描与命名**（`assets/src/car.rs`）：`CarFolder::skins()` 扫 `skins/<目录>/`，
  目录名作 id，显示名取 `ui_skin.json` 的 `skinname`，缺失用目录名；多套同名
  （Porsche 992 有 4 套都叫 `Porsche AG`）自动补 `· <目录名>`。预览图按
  `preview.jpg` / `preview.jpeg` / `preview.png` / `livery.png` 顺序找。
  `skin_dir()` 拒绝空串与路径分隔符，设置里存下来的 id 不会变成任意路径读取。
- **贴图覆盖**（`gdext/src/kn5/cache.rs`）：新增 `Livery` 覆盖表 +
  `acquire_with_livery()`。涂装里的同名贴图覆盖 KN5 内嵌贴图，其余保持原厂；
  文件名/stem 双索引 + 大小写不敏感，允许 `.png` 覆盖 `.dds`；解码失败回退
  内嵌并 warning。缓存键是 `(KN5 路径, 涂装目录)`，两台同款车不同涂装可同场，
  切回原厂不重复解码。
- **入口**：`AcCar.set_livery()/liveries()/livery_dir()/livery_name()`；
  `Kn5SceneBuilder.start_with_livery()`（大厅分帧加载也能套涂装）。
  `game/livery_picker.tscn` 列出涂装 + 预览图，大厅与展厅的「涂装」按钮打开；
  按车目录记忆在 `settings.cfg` 的 `garage/skins`，驾驶页生成车辆、展厅、
  GT7 HUD 车手卡片缩略图都读同一份选择。
- **验证**：`assets` 3 项单测（扫描/重名/路径穿越）、`gdext` 2 项单测
  （覆盖匹配/空目录）；`gdext/livery_probe.tscn` 用 Porsche 992 的
  `ROWE 4` 与 `#80 Rexy` 各截一张图，覆盖 30/32 个贴图文件，画面明显换装；
  `lobby_smoke`/`drive_smoke`/`i18n_smoke` 全过。

### HUD 构建选项与运行期风格切换

- **`scripts/build/hud_build.py`（新增）/ `build.py`**：新增 `--hud auto|gt7|classic|all`。
  构建时校验素材、把结果写进 `game/hud/build_manifest.cfg`；导出期把未选中的
  `game/hud/styles/<id>/` 临时追加到 `export_presets.cfg` 的 `exclude_filter`，
  导出后恢复——`--hud classic` 的包里既没有 GT7 代码也没有受限素材。
- **`game/hud/hud_registry.gd` / `hud_manager.gd`（新增，autoload `HudManager`）**：
  风格清单（id/脚本/必需素材）与可用性判断；`[ui] hud_style` 持久化，设置 →
  「界面」→「HUD 风格」或驾驶页 `F1`（`game_hud_next`）即时切换，只替换 HUD
  节点、不重置比赛。
- **`game/hud/styles/`**：GT7 全部模块移入 `styles/gt7/`；新增零素材的
  `styles/classic/` 轻量 HUD（圈速/速度/挡位/转速条/倒计时）作为许可证干净的
  兜底与「不带 GT7」构建的默认风格。
- **`game/drive.gd` / `drive.tscn`**：`Gt7` 节点改为 `HudHost`，HUD 由
  `HudManager.create_hud()` 动态创建/替换；`drive_smoke` 断言风格一致性。

### GT7 HUD 移植（仪表 / 排行榜 / MFD / 小地图 / 超车弹窗）

- **`game/hud/`**：把 AC 插件 GT7 HUD v1.3.1（CSP Lua）的版式与信息层级重写为
  Godot 原生 HUD：转速条 + 速度/挡位 + 油门刹车表 + 胎温胎耗 + TCS/ABS 图标、
  名次面板、圈速计时、排行榜、最近 10 圈、MFD 六页（TCS/ABS/FUEL/Session Best/
  Track Map/Radar）、右上小地图、超车弹窗、发车倒计时。全部按 2160 px 参考高度
  缩放并遵守安全区。
- **`gdext/src/vehicle_body.rs`**：新增 `telemetry()` 字典（胎温/胎压/磨损/刹车
  温度/燃油/涡轮/ERS/转向/断油转速）与 `set_redline_rpm`，供 HUD 读全量遥测。
- **`gdext/src/world/mod.rs`**：`ai_line_points()` / `ai_line_length()` /
  `track_progress()` 暴露 AI 线与投影进度；每辆车持有独立 `AiDriver`，
  `ai_controls(index)` 不再共用一份循迹状态（多车同场不串）。
- **`game/drive.gd` / `drive.tscn`**：生成 AI 对手（`[race] opponents`，默认 3）、
  每物理帧喂 AI 输入、发车倒计时锁输入、菜单按钮收纳视角/重置/设置/大厅，
  旧 Label HUD 由 `game/hud/` 取代；`drive_smoke` 改为断言 HUD 状态与倒计时。

### 整圈录像改为引擎直出视频（不再逐帧截图）

- **`gdext/ai_lap.gd`**：删除 GPU 回读 + JPEG 落盘 + 后台写帧线程（`AI_LAP_CAPTURE*`、
  `_process`、`_capture_*`），整圈录制交给引擎 MovieWriter——Godot
  `--write-movie <file>.avi` 边跑边把每个渲染帧写进**同一个 AVI**
  （MJPEG 视频 + PCM 音轨），跑完只得到一个连续文件，不存在「逐帧截图再拼接」、
  也不会因写盘积压丢帧。
- **`scripts/record_ai_lap.py` / `scripts/run_ai_lap_test.py`**：改为
  `--write-movie` 直录 + ffmpeg 转 H.264/AAC；`--every` / `--keep-frames` 换成
  `--fps` / `--keep-avi`。MovieWriter 按**根视口**录制，脚本在录制期间临时写
  `override.cfg`（viewport = `--resolution`、`stretch/mode=disabled`，带标记，
  取消/被 kill 时也会还原），结束后删除。新增「圈速无效（AI 失控被 reset）即
  中止」检查，避免成片里出现瞬移跳切。
- **声音**：FMOD 走独立 CoreAudio 输出，不经过 Godot 混音总线，MovieWriter 录到的
  音轨恒为静音；音轨仍由 `VETTURA_AUDIO_WAV` 写 WAV 后混流（音轨时长 ≈ 圈速，
  atempo 只在 ±2% 内微调）。顺带修掉 `-map` 夹在 `-i` 之间导致音轨被静默丢弃的
  参数顺序问题。
- **WAV 时间轴对齐**（`audio/src/runtime/engine.rs`）：`WAVWRITER_NRT` 每次
  `update()` 只写一个 DSP buffer，默认 512 帧配合 60 Hz 物理帧驱动只有 0.64 倍
  仿真时间（混流要 atempo 拉伸 1.56 倍，听感与画面脱节）。录制模式在
  `initialize()` 之前把 buffer 设成 `采样率/60`（48 kHz → 800 帧），每次
  `step_audio()` 推进 1/60 s，实测 10 s 圈得到 10.12 s 音轨。

### 显示管线与魔改引擎落点

- **统一显示管线**：新增 autoload `DisplayPipeline`
  （`game/render/display_pipeline.gd`），集中探测平台/后端/硬件能力并应用
  上采样、动态分辨率、VRS 与 XR。`RenderQuality` 不再直接写
  `scaling_3d_mode` / `scaling_3d_scale` / `vrs_*`。
- **上采样**：stock 4.7 支持 FSR1、FSR2、MetalFX Spatial、MetalFX Temporal；
  `auto` 在 macOS 用 MetalFX Spatial、其他 Forward+ 用 FSR1、移动端原生。
  显式选择不可用项会回退并记录一次 warning，不阻断画面。
- **VRS / XR**：`vrs_mode` 支持 `VRS_TEXTURE`（32×18 中心清晰密度图，
  `VRS_UPDATE_ONCE`）与 `VRS_XR`（XR 会话自动切换）；硬件/后端不支持时
  设置页标灰，Godot 侧忽略。
- **动态分辨率**：2 Hz 采样、5% 步进、降档 1s/升档 3s 滞回与冷却；目标
  帧率 `0=自动≤60`、`-1=跟随刷新率`；时域上采样最低比例固定 0.5。
- **魔改引擎落点**：新增 `engine/`（不是 crate）：Godot 4.7 补丁序列、
  `display_contract.json` 能力契约、`mods/*/manifest.json` 扩展模板。
  FSR3.1 通过补丁新增 `SCALING_3D_MODE_FSR3_1` 或 `VetturaEngineMod`
  桥接接入；没有补丁时自动回退。
- **设置页**：画面页新增「上采样」「可变着色率」「动态目标」三项与能力提示；
  设置键 `video/upscaler`、`video/vrs`、`video/dynamic_target_fps`。
- **冒烟**：新增 `game/display_smoke.tscn`，验证能力探测、回退、动态分辨率
  范围与 VRS 状态。

### 功能

- **输入系统重构**：新增 autoload `GameInput`（`game/input/game_input.gd`），
  运行时注册油门/刹车/转向/视角/车辆库/设置/返回/全屏动作；支持键鼠、手柄、
  触屏，以及手机陀螺仪/手柄体感（开关、灵敏度、反转、校准）。键位可在
  设置「输入」页重绑并持久化到 `user://controls.cfg`；手柄 UI 补 A/B 映射。
- **返回与焦点**：统一的返回栈（`push_nav_handler`）；Esc/手柄 Start 打开
  菜单，手柄 B/鼠标右键/Android 返回键关闭弹窗或返回上一页；大厅返回弹
  退出确认。驾驶页 HUD 不再抢手柄焦点（A 给油门），大厅加载完成后自动
  聚焦「开始驾驶」，车库/车库模组列表支持手柄确认。
- **显示模式**：`video/window_mode` 支持窗口 / 全屏 / 无边框（macOS 上无边框
  等价原生全屏），保存窗口尺寸；F11 / Alt+Enter / HUD 与大厅「全屏」按钮
  均可切换，启动时恢复上次模式。
- **驾驶页**：油门/刹车/转向改为模拟量，前轮可见转向；鼠标左键拖动、右摇杆、
  陀螺仪给相机自由视角；移动端底部新增触摸转向滑杆。

### 构建与平台

- 新增 macOS 导出预设（universal 模板，GDExtension 按本机架构）与
  `docs/build/build-guide.md` 的 macOS 导出步骤；导出产物 `Vettura.app` 与同级 `mods/`
  组成可玩目录。
- `ModLibrary` 在 macOS 导出版额外扫描 `.app` 同级的 `mods/`：AC mod 的
  `extension/*.lua` 放进 `.app/Contents/MacOS` 会被 `codesign` 当成嵌套代码，
  导致签名失败，所以 mod 目录保持在包外。

### 全屏性能

- **全屏自适应分辨率**：桌面全屏默认把 3D 内部渲染控制在屏幕宽度约 90%
  （上限 2880），再按帧率在 35%~100% 之间调整；macOS 用 MetalFX Spatial、
  其他 Forward+ 用 FSR1 上采样，UI/后处理保持原生分辨率。全屏 MSAA 从
  4x 降到 2x，后处理切性能模式（保留暗角/锐化，去掉色散/桶形畸变）。
  M1 大厅全屏从约 14 fps 提升到 50~60 fps。
- **全屏锐化/模糊修复**：后处理锐化的 `viewport_size` 改用真实屏幕纹理尺寸，
  不再按 1280 设计分辨率算 texel；全屏/Retina 下锐化半径不再放大 2~3 倍。
- **全屏窗口尺寸修复**：进入全屏前先把窗口铺到当前屏幕，避免 macOS 沿用
  1280×720 窗口并把 3D 放大成模糊的 720p；窗口尺寸被写坏到接近整屏时启动
  自动重置为 1280×720，防止后续窗口/全屏继续以超高内部尺寸渲染。
- **全屏雨系统不再覆盖自适应比例**：`RainSystem` 在桌面全屏自动分辨率开启
  时不再把 `scaling_3d_scale` 拉回 1.0，也不再叠 FXAA。

### 加载与 AI 性能

- **赛道静态网格合并改用批量缓冲**（`gdext/src/kn5/merge.rs`）。旧实现逐顶点
  调用 `PackedVector3Array::push`/`get`，每个元素都要穿过一次 FFI；现在在
  Rust `Vec` 里累积，最后由 `PackedArray::from(Vec)` 整体移交给 Godot
  （纯内存移动），源网格也直接用 `as_slice()` 借用。实测 Nürburgring
  （2177 个网格 / 733 万顶点）合并 2315 ms → **约 750 ms**，Daytona
  （2008 个网格 / 299 万顶点）1165 ms → **约 250–330 ms**（同机、同资产），
  整体降到原来的 1/3 左右。逐顶点算力本来不是瓶颈
  （700 万次变换 + 法线归一化只占约 0.3 s），真正贵的是每元素 FFI 调用与
  `Packed*Array` 打包，所以收益来自批量内存搬运而不是手写 SIMD；日志新增
  合并耗时和顶点数，下次能直接看出回归。
- **AI 每帧投影从全量扫描改为提示窗口**（`track/src/spline.rs`、
  `world/src/ai.rs`）。`AiSpline::project_near` 用上一帧的段索引开一个
  ±64 段窗口，Nürburgring 的 `fast_lane.ai` 有 13 323 个点，单次投影
  **42 µs → 0.44 µs（96×）**；20 台 AI 车每帧从约 0.84 ms 降到约 9 µs。
  首次调用、传送/重置后提示失效、最优点落在窗口边界、或离提示路段超过
  30 m 时自动退回全量扫描；提示段本身离车超过 12 m（例如传送、或以后多车
  共用一个 driver）也直接全量扫描。结果与 `project` 一致（平局取更小索引）。
  验证：Nordschleife 20 s AI 探针最大速度 83.9 km/h、位移 253.2 m，与旧
  实现逐字节相同；`track_module` 真赛道测试全过；另加
  `track/tests/real_spline.rs`，在真实 13 323 点线上做 20 000 次逐帧查询，
  断言提示结果与全量扫描完全一致。
- **新增可复现基准**：`cargo bench -p vettura-world --bench step`
  （`World::step_exact` 吞吐，支持真实赛道/真车）与
  `cargo bench -p vettura-track --bench spline`（AI 线投影全量/窗口对比）。

### 性能（既有）

- **相机远平面改平台视距（视锥剔除）**：新增
  `DisplayPipeline.view_distance_m()` / `apply_view_distance()`，桌面
  **2500 m**、Android/iOS **1800 m**；`drive` 在 `_ready` 应用，`ai_lap`
  探针也用同一值。M1 / 1280×720 / 纽北追逐视角实测 far 4000→2500：
  draw call **1500 → 1040**、每帧三角形 **6.3M → 4.4M**、**48 → 58 fps**
  （1800 m 为 950 / 4.1M / 60 fps）。2.5 km 处雾已遮住约 86% 远景。
  碰撞体在 Jolt 的静态三角网里，视觉剔除不影响碰撞。Godot 本身已在
  每个 `MeshInstance3D` 做视锥剔除，剔除单位是合并后的「材质 × 200 m」
  批次；试过按三角形再切块会把纽北批次从 1481 推到 1 万+、Daytona 三角形
  反而变多，已放弃。详见 `docs/rendering/rendering-pipeline-overview.md` §3.4。

- **去掉每帧重复的 FX/UI 工作（全平台）**：天气同步 5 Hz、赛道灯光能量 4 Hz、
  刹车盘发光 20 Hz；雨系统的灯光/粒子/雾/屏幕叠层按 5~10 Hz 刷新，干燥天气
  跳过整条更新；大厅环绕缓存设置值，主页面 HUD 10 Hz 刷新；天空
  `cloud_offset` 改为 10 Hz 写入，避免每帧触发 radiance cubemap 重算。
- **GrassFX 重建去字符串/重复查询**：新增
  `WorldBody.surface_sample_at(x, z)`（一次返回表面类型编号 + 高度）和
  `SurfaceKind::index/name`；回退撒点改为 1.25 m 网格候选点。Daytona 的
  草重建从 43~142 ms 降到约 30 ms，实测平均帧时间 19.3 ms → 17.6 ms
  （M1 / 2560×1600 / 暴雨 + 全 FX）。
- **屏幕后处理不再生成 mip 链**：`post_fx.gdshader` / `rain_refraction.gdshader`
  只采样 LOD 0，`filter_linear_mipmap` 改为 `filter_linear`，省掉每帧全屏
  纹理 mip 生成，采样结果不变。

### 修复

- **赛道边看台/帐篷“悬空/离地有缝”**（`gdext/src/world/track_models.rs`）。
  旧实现对赛道视觉模型整棵子树关投影（为消除起跑区路面 shadow acne），
  路边所有结构因此失去接触阴影：纽北 24h 营地帐篷、GP 看台、房车在明亮
  沥青/草地上看起来像浮在空中（用户实测反馈）。现在改成按材质分流：
  贴地/涂装层（路面、路肩、标线、草地、场坪、赛道胶、天空环、湿层）与
  小道具（底面短边 <1.5 m 且高 <1 m）保持不投射，其余结构按 KN5 的
  `cast_shadows` 正常投影；静态网格合并仍按「材质 × 投影标志 × 200 m 块」分组，
  不增加 draw call。判定抽成纯函数 `keeps_shadow_in()` 并加单测，覆盖
  路面/草地图层、纽北帐篷/看台、湿层与小道具。新增赛道渲染诊断探针
  `gdext/track_shots.tscn`（机位截图 / 射线拾取 / 悬空量化 / 材质与节点
  隐藏 A/B / 固定机位性能），Daytona 与纽北 GP/24h 逐帧对照确认路面无
  自遮挡条纹、营地帐篷有接触阴影。
- **起跑点雨天/夜晚出现滞留点光源**（`game/fx/lighting_fx.gd`）：LightingFX
  旧实现把赛道记录和车辆记录合在一起搜索，F1 车上的
  `[EMISSIVE_LIGHT_...] NAME=LED` 会匹配到起点附近几十个同名/同材质网格，
  给每个网格生成一盏默认 8 m 点光；车开走后灯留在起跑线。现在赛道记录只搜
  赛道、车辆记录只搜车辆；非 `LIGHT_SERIES` 只取一个代表网格；车灯直接挂到
  对应网格下跟随车辆移动，默认范围收到 2 m。

### 渲染

- **桌面切到 Forward+，移动端仍走 Mobile**（`project.godot`）。修正了
  `rendering/renderer/rendering_method` 与各向异性过滤键的错误前缀（旧值写成了
  `rendering/renderer/...`，实际落在 `rendering/rendering/...` 下，移动端覆盖
  从未生效）。新增
  `game/render/render_quality.gd`（autoload `RenderQuality`）按后端打开
  SSAO/SSIL/SSR/体积雾参数，避免把桌面专属特性写进共享 `.tres` 后在
  Android 上刷警告。
- 新增程序化天空 `game/render/sky.gdshader`：大气渐变 + 太阳盘/光晕 + 月亮 +
  云 + 夜间星空。云噪声改成预生成的 `NoiseTexture2D`（FastNoiseLite fBm），
  shader 从“每像素 20 层 value noise”降到桌面 4 次纹理采样、移动端 1 次；
  云层漂移改为每帧推进 `cloud_offset`（大厅/车库由 `RenderQuality` 推进），
  配合天空 cubemap 的 INCREMENTAL 更新，解决云彩 2 Hz 跳格和周期性卡顿。
  天气同步增加值死区（1% 湿度/雨量、0.05 m/s 风），不会因为物理层每帧的
  微小浮点变化反复重写天空/雾/体积雾参数。`game_environment.tres` 改用该
  天空，tonemap 切 ACES，glow/环境光/雾参数按 AC + CSP 天气 shader 的配方
  重调。
- 新增屏幕后处理 `game/render/post_fx.gdshader` + autoload `RenderFX`：
  暗角、径向色散、胶片颗粒、轻锐化、可选桶形畸变；层号低于 UI，不影响
  HUD。移动端默认关闭，`VETTURA_POST_FX=0` 可做 A/B。
- 材质层增强（`gdext/src/kn5/convert.rs`、`material.rs`）：
  `ksEmissive` / `*_emissive` 把 `txEmissive`（无则 `txDiffuse`）接进
  EMISSION，车灯/屏幕/招牌保留贴图细节；树叶/草/旗帜双面渲染；车窗在
  Forward+ 下开折射；车漆 clearcoat 重新调平，避免红色车漆被环境反射刷白。
- 湿路面（`game/fx/rain/rain_system.gd`）：桌面 Forward+ 下降低粗糙度、
  恢复部分介电高光并打开 SSR/体积雾，湿沥青能反射护栏/天空；金属度封顶，
  避免低角度太阳反射成过曝白斑。天气同步增加值比较，不再每帧重写环境。
- **GrassFX 参考 `acc-shaders`**：草卡片从硬 `discard` 改成
  `alpha_to_coverage`（`smoothA2C.hlsl` 的近似），叶片边缘随 MSAA 软化；
  加世界空间低频色斑（`txVariation` 的廉价版）；按 `WorldBody` 湿度同步
  `wetness`，湿草变暗、粗糙度降低并接住天空反射（`RAINFX_WET` /
  `RAINFX_REFLECTIVE` 的近似）。
- **RainFX 参考 `accRainDrops`**：雨丝增加深度软相交（`calculateSoft`
  的近似），靠近车/路面时淡出；加 Fresnel 环境反射色，边缘反射天空、
  中心偏背景折射色，不再整条纯白；保留软剖面、拖尾、逐滴差异和
  数量/粒径谱调整。
- **雨丝真实度**（`game/fx/rain/`）：雨滴不再用“满 alpha 的白棒”近似。
  横向改成二次方软剖面、纵向改成“亮头 + 渐隐拖尾”，每滴按实例 scale/位置
  散列改变长宽和亮度；`shutter_time` 从 1/60 提到 1/30，细/小雨滴占比提高，
  桌面总粒子 10000/16000（移动端约一半）；`exposure_gain` 从 8 降到 7，
  颜色从高饱和蓝白改为灰蓝。涟漪上限 6、透明度略增，让地面有雨滴反馈。
- **移动端专项**：桌面效果不硬塞给手机，但手机也有可见提升——
  - 移动端后处理改为 `post_fx_vignette.gdshader`：不读屏幕纹理，只做一层
    廉价径向暗角；
  - 天空云层移动端只采 1 次噪声纹理、128 辐射 cubemap，桌面 4 次采样/256；
  - 阴影降到 2 级 CSM / 64 m / 0.35° 软阴影，把预算让给雨/草/天空；
  - 草 medium 3200 / high 7200、半径 58 m，并按距离 alpha 淡出，近景密度
    基本不变、远景少 overdraw；
  - 湿路面在无 SSR 的移动端用 0.22~0.24 粗糙度 + 0.20 介电高光，靠天空
    cubemap 出湿亮高光，金属度仍封顶避免白斑。
- `gdext/desktop_probe.gd` 的赛道阶段改用工程默认环境（天空/环境光/后处理），
  探针截图与游戏观感一致。新增 [`docs/rendering/rendering-pipeline-overview.md`](docs/rendering/rendering-pipeline-overview.md)。

### 游戏大厅 / UI

- 新增 i18n：支持 **简体中文 / English**，默认跟随系统。autoload `I18n`
  （`game/i18n/i18n.gd`）以中文原文作为 key，向 `TranslationServer` 注册英文
  映射；静态 `.tscn` 靠 `auto_translate` 自动切换，动态文本走 `I18n.t()`。
  设置新增「界面 → 语言」，写入 `user://settings.cfg` 的 `[ui] language`；
  大厅/驾驶/展厅/车库/选择器/设置/输入绑定全部中英双语。新增
  `game/i18n_smoke.tscn` 验证运行时切换与映射完整性。
- 新增游戏大厅 `game/lobby.tscn`：用 AC 车库（track）模组做 3D 背景，
  把当前选择的车辆停在车库 `AC_PIT_0` / `AC_START_0` dummy 或室内地坪上，
  慢速环绕展示；支持拖动旋转与滚轮缩放。默认车库为
  `mods/ltk_csr_garage`，`project.godot` 主场景已切到大厅。
- 新增 `game/garage_mod.gd`：识别单 KN5 或 `models*.ini` 多模型车库，
  提供校验、展示名、预览图与 AC 放置帧 → Godot 帧转换；大厅按计划用
  `Kn5SceneBuilder` 分帧加载，55 MB 车库模型不会卡死首帧。
- 新增车库模组选择器 `game/garage_mod_picker.tscn`：列出 `ModLibrary`
  自动发现的赛道/车库，也可浏览任意目录；选择写入 `user://settings.cfg`，
  大厅立即重建。
- 新增游戏内设置弹窗 `game/settings_popup.tscn`：主音量、全屏、
  垂直同步、实时阴影、3D 分辨率、车库环绕速度/镜头距离、驾驶辅助与默认视角；
  大厅、驾驶页与 `main.tscn` 都可打开（`Esc` 亦可）。设置由 `GameSettings`
  autoload 统一应用并持久化。
- 新增赛道选择器 `game/track_picker.tscn`：按 `models_<layout>.ini` 展开布局，
  读取 `ui/<layout>/` 的预览/名称与 `<layout>/ai/` 的 AI 线/维修区；选择写入
  `GameSettings["race"]`。
- 新增真实驾驶页 `game/drive.tscn`：`WorldBody` 加载选中赛道与车辆，三种视角、
  圈速 HUD、ABS/TC、车辆重置、暂停设置、天气/FX、可选 FMOD 引擎声；
  键盘/手柄/触屏/体感输入全部复用 `GameInput`。大厅「开始驾驶」进入该页，
  「展厅预览」保留原 `main.tscn`。
- `ModLibrary` 赛道分类改为以 `models*.ini` 为准（WorldBody 的加载前提），
  并为每个赛道条目补充 `layouts` / `default_layout`；无 `models.ini` 的
  单模型目录归为展厅车库，不再出现在可驾驶赛道列表。
- 修复赛道视觉模型在未挂入场景树时做 AABB 合并导致的
  `!is_inside_tree()` 报错（`gdext/src/world/track_models.rs`）；
  `FmodSystem` 新增 `is_linked()`，无声构建可静默跳过 FMOD。
- 新增 `game/drive_smoke.tscn`：真实赛道 + 车、HUD、重置、暂停设置与
  1.5 秒油门移动验证。
- 新增 autoload `ModLibrary`（`game/mod_library.gd`）：把 `mods/` 作为统一
  mod 根目录，递归扫描 `res://mods`、`user://mods`（自动创建）与桌面导出版
  可执行文件旁的 `mods/`，自动分类为车辆 / 赛道 / 车库；车模库、车库模组
  选择器与大厅共用这份索引，导入的 mod 写入 `user://mods/imported_cars/`。
  默认车/默认车库缺失时会自动用库里发现的第一项。
- 车模库会自动列出 mods 目录下带 `data.acd`/`data/car.ini` 且有 `.kn5`
  的车，选择写回设置，大厅与 `main.tscn` 共用同一台车；`main.tscn` 增加
  「设置」「返回游戏大厅」按钮。新增 `lobby_smoke.tscn` 回归冒烟。

### 声效

- **修复引擎声几乎听不到 / 只有断续风噪**（`audio/src/runtime/engine.rs`、
  `audio/src/runtime.rs`、`gdext/src/fmod_system.rs`、`gdext/src/vehicle_body.rs`、
  `gdext/ai_lap.gd`）。直接根因：Core API `Channel::set_frequency` 的单位是 Hz，
  旧代码把 `rpm / 3000` 当倍率传进去，引擎采样被压到 0.35–3 Hz 次声波；
  同时 `Studio::update()` 后额外调了一次 `System::update()`，同一混音缓冲被
  推进两次，声音断续。改用 `Channel::set_pitch`（1.0=原速）并去掉重复 update，
  实测 WAV 频谱从 <20 Hz 占 99.8% 变成 200–1000 Hz 占 80%，`ai_lap` 实跑 8 s
  WAV rms 0.19、峰值仅 5 个采样触顶。
- fallback 从"第一个 FSB5 + 4 条固定采样"扩展成扫描所有 FSB5 块、按角色识别
  采样并随 rpm 交叉淡化：引擎 idle/on/off、风噪、胎噪、打滑、涡轮、换挡、
  回火、TC 都有独立音量。修掉 Porsche bank 的两个识别错误：`transmission_*`
  因含子串 `on_` 被误当成油门声、`acc*` 加速采样没被识别；现在 on 层是
  `acc1/acc_front/acc_rear_*` 等统一识别出的加速采样。
  `traction_control` 从逐帧一次性播放改成循环采样调音量，避免 60 Hz 下堆积
  上千个重叠 channel。没有转速标注的 bank 会均分到怠速..9000 rpm，不再统一
  估成一个参考转速导致低转整层静音。
- **修复声音发尖 / 变速箱声一直响**（`audio/src/runtime/engine.rs`）。三个根因：
  ① 引擎层把所有三角权重内的采样同时叠加，多份不同录音相加产生梳状滤波和
  尖锐感（Porsche 5 条 on 采样会一起响）；现在每层只交叉淡化相邻两条，单采样
  变调限制 0.75–1.20 倍，idle 在高转完全淡出。② 车外视角同时播放车头/车尾两套
  麦克风录音；现在优先车尾（`back`/`rear`），有车尾时排除 `front`。③ `upsh*` /
  `dwsh*` 是 30–90 秒的循环层，旧代码把它们当换挡一次性音效，每次换挡都启动
  一条几十秒的长采样，听起来像变速箱持续尖叫；现在换挡只播 `gearup*` /
  `geardn*` 短音效，`transmission_Nth` 仅在匹配挡位以 8% 音量循环播放。
  rpm 再做一阶低通，避免起步 0→红线跳变把 pitch 拉出尖啸。
- **声效算法统一化**（`audio/src/runtime/roles.rs` + `engine.rs`）。解析入口
  收敛为 `roles.rs` 里的单个 `classify()`：只依赖 AC bank 的通用命名、采样
  时长（`>=500 ms` 循环 / `<=1000 ms` 换挡一次性 / 回火可到 3 s）和
  `ext/int` 视角，不写任何车型分支；解析器带单元测试，可在没有 FMOD SDK 的
  机器上单独跑。交叉淡化、pitch 范围、音量映射对所有车一致，缺角色就静音。
  **音色完全来自 mod 自己的采样**：不合成换挡声、不做 EQ、不替换采样；
  一次性音效按视角选（车外 `EXT`、驾驶位优先 `INT`），不再在
  `gearup`/`gearupEXT` 之间轮换。F1 2008 没有换挡采样，因此没有换挡声，
  这是 mod 定义决定的。
- `VehicleParams` 新增 `gear` / `slip`，`VehicleBody` 暴露
  `max_wheel_slip_angle()` / `max_wheel_slip_ratio()`，`ai_lap.gd` 每帧喂入挡位
  和侧偏角；换挡声在 fallback 内部由挡位变化触发。`fmod_probe.gd` 同步改成
  8 参数调用。新增诊断例程 `audio/examples/fallback_probe.rs`（输出 WAV +
  打印选中的采样），用法与验收指标写进 `docs/audio/audio-integration.md`。
- 已知限制：F1 2008 bank 没有换挡采样，按“音色只取决于 mod”原则不做补音，
  因此该车没有换挡声；`game/main.tscn` 是静态模型预览页，没有接
  `FmodSystem`，只有 `ai_lap.tscn` / `fmod_probe.tscn` 有声。

### 渲染 / 天气

- **修复网格合并误删子节点（局部地面缺失/浮空的潜在根因）**（`gdext/src/kn5/merge.rs`）。
  合并时对原节点调用 `free()` 会连同整个子树删除；KN5 的节点树里 mesh 可能带
  子 mesh / dummy / 骨骼挂点，其中没被合并的（湿路面层、蒙皮、半透明）会跟着
  消失，表现为局部地面缺块、看起来悬空。现在删除前把子节点提升到父级并保持
  全局变换。验证：合并前后场景网格总数严格守恒（2943 - 2177 + 1472 = 2238）。
- **模型文件名单复数回退**（`gdext/src/world/track_models.rs`）：`models*.ini`
  写 `marshals.kn5`、目录里却是 `marshal.kn5` 时，自动尝试单复数互换再加载
  （Nürburgring 实测多救回 81 个工作人员网格），不再整块跳过。
- **`SurfaceMap::sample_height`**（`track/src/surface.rs`）：补上桥/贴地效果
  需要的便捷方法（转发到 `MeshSurfaceIndex::sample_height`）。
- **修复高速行驶时护栏渲染跟不上**（`gdext/src/kn5/merge.rs` 新增、`track_models.rs`）。
  实测 Daytona 全速时 draw call 828~1876、CPU 主线程 16~21 ms，已经贴着 60 fps
  的 16.7 ms 预算——高速时更多护栏进入视野就会掉帧/延迟。新增加载期**静态网格
  合并**：按「材质 + 200 m 空间块」把 2008 个 `MeshInstance3D` 合成 **773 个
  批次**，draw call 降到 858~915（高速时约为原来一半），同时保留空间剔除
  （prims 回到 119~132 万，不因合并而翻倍）。不合并湿路面层（天气要按节点
  切换）、蒙皮网格、半透明材质和隐藏节点；法线用
  `basis.inverse().transposed()` 烘焙。画面验证无误。
- **修复观众席看台浮空**（`gdext/src/kn5/mesh.rs`）。上一轮把 KN5 的
  `lod_in`/`lod_out` 直接映射成 `visibility_range` 是错的：AC 的这两个字段是
  “**当前这一级 LOD** 的可见距离”，超出时游戏会切换到下一级更简的 LOD 模型；
  我们只加载了主网格一份几何，按 `lod_out` 裁掉就变成整块网格凭空消失。
  Daytona 看台的分层网格 `gar_*_KSLAYER4` 的 `lod_out=400`，于是 400 m 外
  只剩上层结构、下半截消失，观众席看起来悬空。现在保留字段解析（模型信息 /
  未来真做 LOD 替换时用），但**不再参与渲染裁剪**。验证：追逐视角远处看台
  人群、分层结构、底部墙面全部完整。
- **赛道贴图细化：跨文件去重 + 法线全精度 + 可配置尺寸上限**
  （`gdext/src/kn5/{cache,texture}.rs`）。
  - **跨文件去重**：AC 赛道模组会把同一张贴图分别嵌进多个 KN5（Nürburgring
    的 `curb2`/`global_logos`/`walls_new` 等同时出现在 `fn_nurburgring.kn5` 与
    `gp.kn5`，`cmp` 确认字节完全相同）。按内容哈希共享同一份 `ImageTexture`：
    实测 Nürburgring 310 张贴图里 **60 张跨文件命中**，加载时间 4.7 s → **2.6 s**。
    去重表在切换赛道/引擎关闭时清空（`on_stage_deinit` 里清，否则退出时
    `Gd` 析构访问已销毁的引擎会 SIGABRT）。
  - **法线贴图全精度**：退化路径重压缩时，桌面上法线类贴图保留 RGBA8 不压
    BC3（BC3 的 RGB 端点插值会量化法线方向，高光/凹凸细节发脏）；漫反射仍压
    S3TC。移动端为显存仍压 ETC2。
  - **尺寸上限可配置**：`VETTURA_MAX_TEXTURE`（0/未设 = 不限，移动端默认
    1024）。Nürburgring 设 2048 时显存 **1596 MB → 1138 MB（-29%）**；
    修复了“`Image.resize` 对压缩图像无效”的坑（先解压再缩放再重压）。
  - 分析结论：Nürburgring 1125 MB 内嵌贴图**全部被材质引用**（0 张未使用），
    优化点只在重复与尺寸。
- **修复路面反光过度 / 像镜面不像沥青**（`gdext/src/kn5/convert.rs`）。路面材质名
  实测的 roughness 只有 0.08~0.33（AC 的 `ksSpecularEXP` 动辄 200+，换算后极
  光滑），在 Godot 里低角度看路面会把天空反射成一条刺眼白带。AC 沥青实际
  粗糙度 0.6~0.9，所以给路面类材质（名字含 `road`/`asph`/`tarmac`/`oval`/
  `line`/`kerb`/`apron`/`pitlane`/`safera` 或 `ksMultilayer_fresnel_nm` shader）
  设 roughness 下限 0.6。只影响路面/路肩，车漆/内饰的镜面感不变。
  验证：路面变为自然哑光沥青，Daytona / Nürburgring 两个赛道近景、低角度都正常。
- **贴图精度 + 各平台渲染效率优化**（`gdext/src/kn5/{texture,mesh}.rs`、
  `gdext/weather_visuals.gd`、`project.godot`）。
  - **显存**：修复链解压出的 RGBA8 贴图按平台重新压回 GPU 格式——桌面 S3TC
    (BC1/BC3)、移动 ETC2（Godot 运行时 `Image.compress`），失败则保留 RGBA8；
    原样加载成功的 DDS 仍保留原压缩格式，不走这条路径；
  - **移动端显存上限**：Android/iOS 上超过 1024 边的贴图等比降采样
    （LANCZOS），桌面保持原尺寸（精度优先）；
  - **LOD 距离**：KN5 的 `lod_in`/`lod_out` 以前解析后从未使用，现在映射到
    `visibility_range`（5 m 淡出余量），超距离网格不再提交绘制；
  - **按平台画质**：桌面 MSAA 4x + 8x 各向异性、移动端 MSAA 关 + 4x；
    `project.godot` 各向异性默认提到 8x（`anisotropic_filtering_level=4` 是
    16x 枚举，代码按平台覆盖）。终点线/标线在移动时的锯齿和摩尔纹明显减轻。
  实测（M1，Daytona roadcourse 全视觉模型）：加载 4.3 s、**58 FPS**、纹理显存
  445 MB、帧内 54 个渲染对象；Nürburgring Nordschleife：加载 4.7 s、**55.6 FPS**、
  516 个渲染对象、0 张贴图失败。
- **通用兜底：KN5 里的 PNG/JPEG 贴图 + Rust 侧 BC 块解码**（`kn5/src/dds.rs`、
  `gdext/src/kn5/texture.rs`），以 Nürburgring Nordschleife（`fn_nurburgring`）为
  试样、目标是覆盖更多赛道 mod。三处修复都是通用的：
  - **magic 检测**：新 mod 的 KN5 直接嵌 PNG/JPEG（如 Nordschleife 路面的
    `Road_base_work.png`），以前被当 DDS 白白跑一遍修复链再整体丢弃；现在按
    文件头分派给 Godot 的 `load_png/jpg_from_buffer`；
  - **BC 块解码兜底**（`decode_base_rgba`）：Godot 的 DDS 加载器对非 4 倍数
    宽度（`newPanels.dds` 2127x591）等头无论怎么修都拒绝——补一个 Rust 侧的
    BC1/BC2/BC3/BC4/BC5 → RGBA8 解码器（含 BC5 法线 z 重建、BC1 三色透明、
    未压缩通道掩码），所有修复路径失败后走它，附 5 个像素级单元测试；
  - **albedo 下限 0.35**：Nordschleife 路面 `asph_new` 的
    `ksDiffuse=0.12 / ksAmbient=0.23`（AC 靠 detail 层+envmap 提亮），旧下限
    0.05 让路面黑成一片；0.35 是“任何贴图都能读出来”的通用下限。
  验证：Nordschleife 加载后 0 张 "unusable"（修复前 7 张），路面/树墙/围挡/
  赛车正常；Nordschleife 橙色围挡为贴图本色（barrier1.dds 均值 0.43/0.33/0.33），
  非 bug。Daytona 回归（smoke/garage_smoke/整圈 AI）全部 PASS。
- **修复远处环境发黑 / 背光面像没被阳光照到**（`game_environment.tres`、
  `gdext/weather_visuals.gd`）。原因是环境光太弱：`AMBIENT_SOURCE_COLOR` 只用
  (0.55,0.6,0.68)×1.0，而看台、建筑、远处围栏朝赛道的面全部背光，只能靠环境光
  照亮 → 发黑。对照测试确认 `AMBIENT_SOURCE_SKY` 在 Godot 4.7 的资源文件方式下
  同样不产生环境光（人群直接全黑），因此改 `AMBIENT_SOURCE_COLOR` 为
  (0.72,0.77,0.85)×2.0；太阳能量从 1.4 恢复到 2.2（之前为压高光而降，高光已
  由 `metallic_specular` 修复，不必牺牲整体亮度）。整圈多点截图确认看台人群、
  建筑、围栏、路面都正常受光，且无白斑回归。
- **进一步抑制起跑区移动时的视觉抖动**（`project.godot`、`gdext/weather_visuals.gd`）。
  固定机位逐帧对比证明没有持续性的时间闪烁；移动时的差异主要来自黑白格/
  标线这类高频贴图的纹理 aliasing 和阴影边缘。启用 4x 各向异性过滤；太阳阴影
  从默认 2 级 CSM 改为 4 级、近景分割更细、开软阴影（`shadow_blur=1`），
  让起跑区大平面拿到更多阴影图分辨率、边缘不再沿像素网格跳。
- **修复路面反光过曝 / 大片纯白**（`gdext/src/kn5/{convert,material}.rs`）。起跑区
  右侧路面在低视角下反射日光变成一整片纯白（像素 1.0），盖过沥青纹理。根因：
  AC 的路面材质（`SAFERA` 等 `ksSpecular=1.0`、反射类 `ksPerPixelReflection`、
  多层 `ksMultilayer_fresnel_nm`）靠 envmap+fresnel 控制高光，我们没有 AC 的
  envmap，Godot 用默认天空+日光近似过强。逐材质/属性二分定位后修复：对这类
  材质关掉 Godot 4.7 的介电高光属性 `metallic_specular`（旧名 `specular` 的 setter
  在这版不写它），金属类（metallic>0.5）额外设粗糙度下限 0.3。草地
  (`ksSpecular=0`)、车漆 (0.3) 都不受影响。验证：白区像素 1.0→0.29，整块区域
  纯白占比从 ~50% 降到 0.02%，路面纹理恢复可见。
- **修复起点黑白终点线渲染错误**（`gdext/src/kn5/{convert,mesh}.rs`）。终点线
  （`startfinishline` → `sfline.dds`）有两个独立问题：① 网格与路面**完全共面**
  （AABB 一模一样），深度测试反复翻转 → 黑白格撕裂/缺角；② AC 的
  `ksDiffuse = 0.3` 在多层 shader 里是混合权重，被通用材质映射当 albedo 系数
  乘进贴图 → 白格变灰、黑格被偏蓝环境光染成深蓝。修复：终点线材质 albedo 固定
  1.0 保留贴图原色，网格沿局部 Y 微抬 4 mm 拉开深度差（实测 2 cm 太大会把黑格
  挡掉）。诊断确认贴图本身解码正确（256×2048 黑白格），对照实验证明抬升才是
  消除撕裂的关键、颜色调整单独无效。加了单元测试
  `start_finish_line_keeps_its_checker_colors`。
- **修复起跑区路面自遮挡条纹**（`gdext/src/world/{track_models,track_mesh}.rs`）。
  赛道视觉网格跨度数公里且近共面（Daytona `daytonamesh.kn5` 单文件 44 张路面），
  定向光阴影图的深度精度不够，路面投到自己身上形成细密条纹/闪烁；单纯抬
  bias/normal_bias 消不干净还会让车体阴影脱离地面。现在赛道网格只接收阴影、
  不投射，车辆照常投射，1920×1080 起跑区画面干净。
- **修复终点线前方路面移动时剧烈闪烁**（`gdext/src/kn5/mesh.rs`）。同一机位
  连抓帧发现：干燥时干/湿两套共面路面的 z-fighting 是主因——隐藏湿层后相邻帧
  差异从 126603 降到 38193（约 30%），不是此前误查的车身高光/阴影。最终方案：
  湿层**整体下移 3 mm**，不与干层共面（闪烁消除，实测差异 44892），同时保留
  几何——隐藏湿层虽然也能消除闪烁，但赛道边（路肩/缓冲区）往往只有湿层几何，
  隐藏后整圈消失、看起来悬空（用户实测反馈）。AABB 配对（命中率仅 5%）与
  "全部隐藏"两种方案均已废弃。
- **进一步抑制起跑区移动时的视觉抖动**
- `kn5-inspect --nodes` 输出补上 `visible` / `cast_shadows` 两个网格标志，便于
  排查这类渲染标志问题。
- **按 KN5 标记过滤不可渲染网格**（`gdext/src/kn5/builder.rs`）。`scene.rs` 文档一直
  要求 `active && is_visible && is_renderable` 才渲染，但 builder 只看了 `active`，
  把 `renderable=false` 的物理/辅助网格也画了出来：Nordschleife 的 `nords.kn5`
  护墙变成两侧橙色巨墙；Daytona 的 `daytonamesh` 物理路面叠在视觉路面上，也是
  之前起跑区条纹的来源之一。现在按标记过滤，两个赛道画面都正常。

### 验证 / 录像

- **整圈录制新增六种视角**（`gdext/ai_lap.gd`、`scripts/record_ai_lap.py`）：
  在原有 `chase`（车后）/ `cockpit`（驾驶位）之外加入 `hood` 前机盖、
  `bumper` 前保险杠低机位、`wheel` 轮胎特写、`drone` 无人机滞后跟随、
  `tcam` 赛道边定点机位追踪（车到点后切下一个机位，左右交替）、`orbit`
  环绕跟拍；别名 `bonnet` / `tyre` / `tv` / `fixed` 等自动折叠。机盖与保险杠
  机位按车模网格包围盒自动适配不同车型，可用 `AI_LAP_HOOD_*` /
  `AI_LAP_BUMPER_*` 覆盖；各镜头焦段/距离/高度均有 `AI_LAP_*_FOV` 等环境变量。
- 以 `--resolution 1920x1080` + `cargo build -p vettura-godot --features fmod`
  重跑 skill 110 单圈：Daytona roadcourse / Porsche 992 GT3 R 两段镜头（车后、
  驾驶位）均 PASS，圈速 168.05 s / valid。视频见 `build/ai_lap_110_hd/videos/`。
- **录制卡帧修复 + 环境兜底**（`gdext/ai_lap.gd`、`scripts/run_ai_lap_test.py`）：
  录制时每 2 帧同步做 1080p GPU 回读 + JPEG 编码 + 写盘，会卡住渲染循环，实时窗口
  看起来"停住"。现在 JPEG 编码/写盘放到后台线程（主线程只做回读），脚本两段默认
  **串行**、`--parallel` 仅作不推荐选项；QA 改用逐帧 `framemd5` 统计最长连续相同帧
  （成片实测 1–2 帧、无冻结；`freezedetect` 在赛道同色路面上会误报，已弃用）。
  另在 macOS 上检测 CLT 的 `usr/include/c++/v1` 是否缺头（本机只剩 3 个旧头），
  缺则用 SDK 的 libc++ 目录经 `CPLUS_INCLUDE_PATH` 兜底，避免 `cargo clean` 后
  Jolt 编不过。
- **整圈测试全流程脚本**（`scripts/run_ai_lap_test.py`）：一条命令完成
  `cargo clean` + workspace/fmod 编译 + test/fmt + 两段（车后/驾驶位）1080p 录像
  （JPEG 帧与 FMOD WAV 分开采集）+ atempo 对齐混流 + 两段合并 + 抽帧/音量 QA +
  `REPORT.md`。赛道、车辆、视角、难度、分辨率、相机（车后距离/高度/前视/FOV、
  驾驶位眼位/FOV）与天气均为参数，见 `--help` 与 `scripts/README.md`。
- **音视频分开采集后混流**（`audio/src/runtime/engine.rs`、`gdext/src/fmod_system.rs`、
  `gdext/ai_lap.gd`）：设 `VETTURA_AUDIO_WAV` 时 FMOD 用 WAVWRITER_NRT 把混音直接
  写成 WAV，GDScript 在每个物理帧调 `step_audio()`，音轨长度跟随仿真时间。AC 老
  bank 的事件引用 bank 外 bus，Studio 事件实际静音（`Bus not found`），因此录制
  模式下改从 bank 内嵌 FSB5 取真实采样（idle / onthrottle / wind / tyre_rolling），
  按 rpm/油门/车速经 Core API 驱动，常见于老 mod 的无 master bank 场景。正常游玩
  路径完全不变。实测发现 FSB5 的采样名带 mod 前缀（`056_ext_idle`、
  `056_ext_on_back_*`），旧代码用精确名匹配导致 fallback 初始化失败、WAV 全是
  静音；改为大小写无关的子串匹配（`ext_idle` / `ext_on` / `wind` / `tyre_rolling`）
  后录到真实引擎声（非静音样本占比 >99%）。

### 渲染 / 天气（历史修复）

- **修复赛道起点地面闪烁**（`gdext/src/kn5/{mesh,builder}.rs` + `game_environment.tres`）。
  两个根因叠加：① AC 赛道 KN5 把干/湿两套路面放在完全相同的坐标上（Daytona
  有 396 个 `_WET` 网格），以前两套全画 → 起跑线附近大面积 z-fighting；现在湿滑层
  打 `vettura_wet_layer` 元数据、默认隐藏，由天气系统按湿度只显示一套。② 太阳
  阴影自遮挡条纹（acne）——`shadow_normal_bias = 0.08` 修正。临时探针逐帧对比
  确认：修复后起点俯视机位的共面条斑完全消失。
- **补全天空 + 天气系统**（`gdext/weather_visuals.gd` / `.tscn`、`project.godot`、
  `gdext/src/world/mod.rs`）。根因是 `project.godot` 丢了
  `environment/defaults/default_environment`，且 `game_environment.tres` 把
  `ProceduralSkyMaterial` 直接当 `Sky` 用（Godot 3 写法），天空一直是 null →
  深灰。现在恢复默认环境并用 4.7 正确写法（`Sky` 包一层 `sky_material`），
  有蓝天渐变 + 太阳盘；新增天气视觉节点把 `vettura-track` 的物理天气映射到
  天色/日照/雾/雨粒子，`WorldBody` 新增 `get_weather()` / `set_weather()` 双向
  同步，`ai_lap.gd` 挂上该节点并支持 `AI_LAP_WEATHER=clear|overcast|rain|fog|night`。
  验证：晴/雨/雾/夜四组截图均正确切换，天空从深灰变蓝天。

### 赛道兼容

- **修复 `physics.kn5` 两位数字碰撞前缀被漏收**（`assets/src/track.rs`）。部分赛道
  （如 fn_nurburgring Nordschleife）把物理路面命名成 `01ROAD` / `02ASPH` / `01GRASS`
  这类两位数字材质组，旧逻辑只认 AC 的 `1` 前缀，导致 20.8 km 赛道只收到 610 个
  墙三角形，车辆一出生就下坠。现在 `physics.kn5` / `collision.kn5` 里的全部网格
  都参与碰撞，并用宽松表面键识别 `01ROAD` / `01GRASS` / `02CURB` 等。
  实测 Nordschleife 碰撞三角形 610 → **945,213**，车辆四轮接地正常行驶。
- **探针新增 `AI_LAP_SPAWN_GRID`**（`gdext/ai_lap.gd`，脚本对应 `--spawn-grid`，默认 1）：
  出生点正好在起跑线上时，首次越线要等整圈之后，第一圈不计时（Nordschleife 实测
  要 873 s 才开始计时）。默认改为在线后 8 m 的发车格出生，计时在起步后立即开始。

### AI / 物理性能

- **AI 配速倍率**（`world/src/ai.rs`、`gdext/src/world/mod.rs`、`gdext/ai_lap.gd`、
  `scripts/run_ai_lap_test.py`）：新增 `SkillProfile::pace` 与 `AiDriverTuning::pace`。
  110 档自带约 **1.65** 配速，同时放大 AI 线授权速度与规划横向包络（直道 ×pace、
  弯速约 ×√pace），100 档保持 1.0 不变；探针/脚本可用 `AI_LAP_PACE` / `--ai-pace`
  再乘外部倍率。实测：Nordschleife Porsche 992 GT3 R 869.83 → **596.83 s**（valid，
  最高 227 km/h）；Daytona roadcourse F1 144.4 → **137.74 s**（valid，311.6 km/h，
  最长腾空 0.97 s）。Nordschleife 再加 `--ai-pace 1.2`（有效约 1.98）可到
  **541.24 s**；但有效配速约 2.06 时 Daytona F1 会反复卡死（3 次救援）——所以
  110 档内置配速保持 1.65，更高倍率按车/赛道用 `AI_LAP_PACE` / `--ai-pace` 单独试。

- **辅助弹簧载荷并回轮胎摩擦**（`world/src/vehicle/{grip,mod}.rs`）。Jolt 给轮胎
  回调的 `suspension_impulse` 只含线性弹簧，而 AC 车有 53% 的角载荷由 heave/
  渐进弹簧以外力形式承担——轮胎一直只按 47% 载荷算抓地。现在每步把辅助弹簧
  载荷发布到轮胎回调，摩擦系数按 `总载荷/线性载荷` 放大（载荷敏感仍按总载荷
  算）。静态四轮载荷实测从 2769 N 恢复到车重 5945 N，4 个纯函数单测覆盖
  地板与钳位。
- **悬挂几何按 AC 止点重建**（`world/src/vehicle/constraint.rs` +
  `assets/src/physics_mapping.rs`）。`PACKER_RANGE` 和 `SPRING_RATE` 在真车上
  不自洽（总行程 0.04 m、静载压缩却要 0.037 m），静置就快顶到 bump stop，
  1 g 就顶死把车弹飞、两轮离地搁浅。改用 `BUMPSTOP_UP/DOWN` 作为真实止点，
  静置高度由力平衡决定，bump 可用行程恢复到 0.11 m。
- **AI 重标定与稳定性**（`world/src/ai.rs`）。刹车改成随速度变化
  （`μ·g·0.68 + 0.40·下压力/m` 与扭矩限制取小，再乘 0.85），不再用固定
  10 m/s²；侧偏补偿增益 0.0085 → 0.0015（载荷修复后轮胎只需很小侧偏角，
  旧值让 AI 在弯里反复摇摆）；110 档的「超人类加成」从放大抓地改为放大控制
  精度；新手晃动 3 → 2 m（3 m 会让车压路肩被弹飞后搁浅）。全程数据驱动，
  没有为单条赛道调参。
- **整圈实测**（Daytona 真 F1，600 Hz 物理 / 60 Hz AI / ABS+TC）：roadcourse
  0/50/100/110 = **196.0 / 165.9 / 145.9 / 144.4 s**（此前 207.6/176.0/154.7/149.4 s），
  100/110 档偏线仅 0.68/0.69 m、零腾空；oval 110 档 **61.8 s**（此前 68.6 s）。
- **车窗/挡风玻璃透光**（`gdext/src/kn5/convert.rs`）。AC 的车窗 shader
  （`ksWindscreen` / 名为 window/glass 的 `ksPerPixelReflection`）不写
  `ksOpacity`，Diffuse 贴图 alpha 也不是透明度，转换时被当成完全不透明，
  座舱里看出去是一整块黑板。现在给这类材质固定 0.30 alpha（同时让
  `alpha_blended` 生效、关闭金属度，避免半透明金属发黑）。判定只认 shader 名
  和材质名，不碰同样用 AlphaBlend 的赛道建筑（如 `mel_pit_building_b_02`）。
- **座舱相机刚性化 + 去掉终点标记牌**（`gdext/ai_lap.gd` +
  `gdext/src/world/track_models.rs`）。座舱相机原来是世界坐标每帧重算，车身
  俯仰时会相对座椅前后漂移、在 bank 上穿出车顶；现在作为车身节点的子对象
  固定局部变换，眼睛高度降到 1.00 m（座舱内、低于车顶），能看到方向盘按键、
  Porsche 仪表、A 柱。赛道视觉模型加载时跳过 `acstobjects.kn5`（AC 编辑器用
  的起终点/维修区标记，比赛视图里不显示）——它此前在终点附近渲染成一排
  巨大的黑底红禁止通行牌。
- **整圈录制支持驾驶位视角与换车**（`gdext/ai_lap.gd` + `scripts/record_ai_lap.py`）。
  录制脚本的 `--car` / `--track` / `--skill` 之前被 Godot 端硬编码吞掉；现在
  GDScript 真正读取这些环境变量（支持裸模组名 / `res://` 路径），新增
  `AI_LAP_VIEW=chase|cockpit` 与 `--view`，驾驶位相机按车的 `DRIVEREYES` 定位
  （可用 `AI_LAP_EYE_X/Y/Z` 覆盖）。Porsche 992 GT3 R + skill 110 实录两段：
  `build/ai_lap_porsche_992_gt3r_{chase,cockpit}.mp4`，均为 1280×720 30fps、
  165.2 s、圈速 165.14 s。
- **诊断探针**（`world/tests/{launch,longitudinal,steer}_probe.rs`）全部改为
  ignored 测试，测静载、自由落体、加减速包络、稳态圆；`ai_lap` 增加每轮
  横向 g 与授权线速列。

### 修复

- **单圈测试声效**（`gdext/ai_lap.gd` + `audio/src/runtime/engine.rs`）。整圈探针
  以前完全不碰 `FmodSystem`，窗口模式 / 录视频跑一圈一路静音；现在起一个
  `FmodSystem` 加载当前车的 `sfx/<car_id>.bank`，按视角循环播放 `engine_ext` /
  `engine_int`，每帧把 rpm / 油门 / 近似负载 / 车速喂给引擎事件，能听到随转速
  变化的引擎声。顺带修掉 `vettura-audio` 两处会让声效静默失效的坑：
  `EventDescription::get_parameter_description_*` 探测会让 `EventInstance` 变成
  invalid handle（改成固定候选名逐个尝试）；运行期不再设 3D 声源/听者，FMOD
  默认听者与事件都在原点，声音以固定音量持续播放（与 `fmod_probe` 一致）。
  `AI_LAP_AUDIO=0` 可关闭；没编 `--features fmod`、没 SDK 或 bank 兼容问题时
  只打 warning，不影响圈速 PASS/FAIL。
- **渲染：赛道贴图不全 / 局部发黑**（`gdext/src/kn5/texture.rs` +
  `kn5/src/dds.rs`）。根因不止一个，修法都拿 Daytona / F1 2008 的 274 + 50 张
  真实贴图逐张验过：
  - KN5 导出器的 DDS 头有的 mip 链被裁到 2x2、有的声明 5 级却塞了接近 12 级的
    尾随字节、有的 flags 没声明 PITCH/LINEARSIZE 值却非零、还有未压缩格式
    被裁链——这些 Godot 全部整张贴图拒收，模型退化成无贴图的纯色（看台/人群/
    护栏/棕榈树因此是黑的）。现在按顺序试：修头 → 原样加载 → 砍成“只有基础层”
    → 截 payload → 截到声明级数，并给失败贴图打名字+尺寸的 error；
  - `tex_audit` 实测同时证明：`main.tscn` 之外，页面场景以前没有 Environment
    ——太阳照得到的地方亮、照不到的地方死黑。新增 `game_environment.tres`
    （天空 + 恒定色环境光 1.2）并用 project.godot 的
    `environment/defaults/default_environment` 挂成工程默认；`ai_lap.gd` 的
    AI_LAP_CAM 模式不再自己建环境（运行时 `AMBIENT_LIGHT_SOURCE_SKY` 实测不产生
    任何环境光）。
- **渲染：闪烁**（`gdext/src/kn5/material.rs`）。`isAdditive == 1` 以前映射成
  `BlendMode::ADD`：AC 只在镜面通道叠加，整面改成 ADD 后 Daytona 33 个网格
  （沥青看台、护栏、碳纤维件）变成互相叠加的半透明层，画面出现闪烁/乱纹；现在
  不映射该值。另外 alpha 混合材质一律 `DepthDrawMode::DISABLED`，避免同网格多面
  排序抖动。
- **渲染：车模颜色 / 涂装 / 轮胎**。三个独立 bug：
  - 车漆的红色在 AC 里放在 `txDetail`（`f2008_top_2.dds`），`txDiffuse` 只是一张
    灰色底图；旧实现把 txDetail 接到 Godot 的 detail 层但没有 UV2，等于拿贴图
    左上角那个像素涂满全车（车漆直接变白）。现在按 AC 语义映射成
    detail(MULTIPLY) + `uv2_scale = detailUVMultiplier`，并给带 detail 材质的
    模型补一份 `TEX_UV2`（= UV1，按需生成，不给赛道白加显存）；
  - 车漆清漆层强度 1.0 → 0.35（1.0 会把环境光反射成一片白漆）；
  - `ksTyres`（胎纹/胎侧）的 `isAdditive == 2` 以前也当车漆，轮毂被清漆高光打成
    全白；现在按 shader 名排除轮胎。`AC_specular.dds`（纯白细节贴图）糊在白块
    上的问题随之消失。
  - `ksPerPixelReflection`（看台墙面、水面、护栏玻璃、车手玻璃）改映射成
    metal + 低 roughness：AC 里这类材质靠环境反射发亮，albedo 被刻意压暗。

### 新增

- **AI 难度档（AC 的 AI level，0..=110）**（`world/src/ai.rs` +
  `gdext/src/world/mod.rs`）。`AiDriverTuning.skill` 缩放的是司机的能力而不是
  车的性能：抓地使用率、规划减速、预瞄距离、方向盘可用行程、反馈权限、
  稳态侧偏补偿、贴线晃动、避让横移、出界恢复与油门/刹车前馈。`0` 是新手
  （晃动 3 m、只敢用 55% 锁角、晚刹），`100` 是职业（默认，即原先调好的水平），
  `110` 是 AC 社区那个抓地超出物理极限的「不可战胜」档。Godot 侧
  `WorldBody.ai_skill()` / `set_ai_skill(skill)` 运行时切换，
  `AiDriver::with_skill()` / `set_skill()` 方便链式构造。整圈实测（Daytona +
  真 F1，600 Hz 物理 / 60 Hz AI / ABS+TC）：roadcourse 0 → 226.7 s、40 → 199.7 s、
  80 → 172.6 s、100 → 169.5 s、110 → 165.4 s；oval 0 → 95.1 s、100 → 79.7 s、
  110 → 78.7 s。
- **AI 弯速/刹车改为逐点曲率 + 包络前馈**（`world/src/ai.rs`）。同一条规则跑
  两套完全不同的 Daytona 布局实测：roadcourse 169.5 s（偏线 2.3 m、10 次轻擦碰）、
  oval 79.7 s（偏线 2.4 m）。做法：
  - 规划器不再按固定 4 m 网格的切线差估曲率（会把 Daytona 半径 26 m 的回头弯
    平均成 40 m，等于把限速放宽两倍），改为逐点三点圆曲率 +
    `max_curvature_between()` 取区间极值，并且**带符号**；
  - 「现在必须维持的最小减速度」按弯速（而不是包络）算，车因此贴着刹车包络
    提前刹车，而不是等车速掉到目标以下才反应；
  - 弯速吃路面倾斜（`bank_assist_mps2`）：同一个 182 m 弯在 31° bank 上就是比
    平地上快，倾斜方向由带符号曲率决定；
  - 下压力份额 0.36（原 0.5），由 60–70 m/s 的真实横向包络标定——oval 的
    `fast_lane` 按 3.4 g 写成（79 m/s、最小半径 182 m，纳斯卡抓地），这台 F1
    物理上到不了，规划器于是自己降到 ~69 m/s 并贴线跑完，没有为 oval 改过任何
    数字（此前开过去 35 m 外抛、卡死）；
  - 规划目标乘 5% 余量：贴着极限进弯的车没有修正转向误差的余地。
  Roadcourse 整圈：**169.5 s、最大偏线 2.3 m、10 次轻微擦碰、无严重撞击**
  （此前 260+ s、外抛 18 m、撞墙）。
- `assets/tests/ai_lap.rs`：改为**任意赛道/任意车**（`AI_LAP_TRACK` /
  `AI_LAP_LAYOUT` / `AI_LAP_CAR` / `AI_LAP_SKILL`），不再写死 Daytona。
- **弯速吃路面倾斜**：bank 提供的横向加速度直接进限速模型（`bank_assist_mps2`
  + `road_right`），同一个 182 m 弯在 31° bank 上就是比平地上快；曲率改为
  带符号（`max_curvature_between()` 返回区间内最紧那一点的**带符号**曲率），
  规划器才知道倾斜是帮忙还是拖后腿。
- **全系统日志**（`gdext/src/logging/`，见 `docs/logging/logging-module-overview.md`）：`InitStage::Scene`
  安装全局 tracing subscriber；`user://log.cfg`（INI）驱动控制台（stdout）+
  滚动文件（`user://logs/vettura.<日期>.log`，daily × 7）两个 sink，环境变量
  `VETTURA_LOG`/`RUST_LOG` 优先。文件层走非阻塞 writer 线程，物理主循环不等 IO。
  业务 crate 只 `use tracing` 发事件；`kn5` 解析统计、`assets::track_load`
  span + 摘要、`audio` bank 失败 error 已插桩。
- **日志线索增强（Phase 2）**：RingSink 有界环形缓冲（默认 4096 条）+
  `VetturaLogger` GDScript 类（`reload` / `set_level` / `log_dir` / `recent` /
  `dump` / `dump_to_file`）；panic hook 把 panic 消息 + backtrace + ring 转储
  追加写 `user://logs/last-crash.log`（超 1MiB 重建）；`user://log.cfg` 级别类
  键热重载（mtime 0.5s 轮询，sink 结构变化只 warn）；WARN/ERROR 按 callsite
  5s 窗口聚合（per-sink gate，单聚合者发聚合行）。运行期换 filter 用自研
  `DynamicFilter`（0.3 无 `reloading` 模块）。
- `game/log_smoke.tscn`：`VetturaLogger` API 冒烟；`LOG_SMOKE_PANIC=1`
  触发真实 panic 验证 last-crash.log 链路。
- `kn5` / `audio` 引入 `tracing` 依赖（workspace 共享版本）。

- **整圈视频录制链路**（`scripts/record_ai_lap.py` + `gdext/ai_lap.gd`）。
  `AI_LAP_CAPTURE=1` 时探针每个渲染帧存一张 JPEG（连续编号，按
  `AI_LAP_CAPTURE_EVERY` 抽帧），Godot 的 `--fixed-fps 60` 让物理按固定步长
  走，所以视频时长就是圈速、不随机器快慢变化；脚本跑完再用 ffmpeg 编码成
  H.264。窗口模式补了反向补光灯并给追逐相机设了 FOV——以前单盏日光下车身
  背光面、看台内壁全在阴影里。`--no-run` 可只编码已有帧，`--keep-frames`
  保留过渡帧。默认 720p30 / CRF 24，175 秒整圈约 48 MB。

- **每个轮子一个的动态摩擦圆**（`world/src/vehicle.rs`）。原来每轮每步都算
  联合滑移的椭圆，但三个地方不完备：椭圆只在纵向/横向两个方向上各乘各的
  （`0.6 + 0.4·√(1−d²)` 的形式重复算了预算）、地板是常数 0.6、整段逻辑散在
  `friction()` 里没法单测。现在抽成纯函数 `combined_slip_circle` + `slip_floor`，
  并让地板**动态**：
  - 轮胎自己的衰减特性 `falloff_level`（AC 的 `FALLOFF_LEVEL`，3 倍峰值滑移
    还剩多少）——曲线越平，打滑时剩下的越多；
  - 本轮所压的路面（冰/雪地板更低，避免 bank 起步瞬间失去全部侧向力）。
  - 磨损、轮胎温度/压力、赛道温度、湿滑、橡胶沉积仍然照旧通过
    `tyre_window` / `environmental` / `groove` 缩放摩擦圆的**大小**——六个
    动态量现在各自只负责一个维度。
  - 6 个单元测试钉住：单方向不被误砍、椭圆单调让路、地板随路面/曲线变、
    松弛缩放、荒谬输入不发散、整圈不回归（skill 100/110 与 oval 布局逐项
    回归过）。
- **发动机热模型改成真节温器**（`world/src/vehicle.rs`）。原实现两个硬伤：
  冷却液更新式写成 `T + heat·(1−frac) + ambient·frac`——向环境温度插值写成了
  **加** `ambient·frac`，每一步都在把温度往上推；散热速率又是固定系数而不是
  按负荷定标，平衡点随负荷漂。结果冷却液一路冲到 250 °C 钳位、触发热保护，
  这台 F1 整圈只有 55% 功率。改成「有负荷就向工作温度设定点、收油就向环境
  温度」的恒定速率松弛后，冷却液稳在 100 °C、功率 0.89。整圈
  155.0 → **154.7 s**，oval 70.2 → 68.6 s。

## 0.0.1 —— 2026-11-10

第一个可运行版本：Rust workspace + Godot 4.7 GDExtension 打通
“读 AC 数据 → 物理 → 显示”，`gdext/baseline.tscn` 能在真实赛道 + 真实车上跑通。

### 新增

- **按文件共享的加载缓存**（`gdext/src/kn5/cache.rs`）：同一路径的 `.kn5` 只解析
  一次，每张内嵌 DDS 只解码一次，每个 KN5 材质只创建一份 `StandardMaterial3D`；
  同一 `Kn5File` / `AcCar` 的重复实例化因此快约 4 倍。
- **分帧加载器 `Kn5SceneBuilder`**：`start()` → 多次 `step(预算, parent)` →
  `root()`，带 `progress()` 与 `remaining_tasks()`，把一次长加载切成多帧小块
  （`scripts/load_probe.py` 可量化对比）。
- **合成模型生成器** `kn5/src/synth.rs`（合法 DXT1 DDS + 截断 mip 链），bench、
  测试与 `kn5-inspect --synth` 共用一个实现，加载探针不再依赖本地十几 GB 的真车
  资产。
- **加载探针场景** `gdext/load_probe.tscn`：分别测量解析、冷实例化、缓存命中、
  分帧加载四段耗时。
- `NodeKind::Mesh/SkinnedMesh` 改为 `Arc<Mesh>` / `Arc<SkinnedMesh>`：几何可在
  解析结果、任务列表、多个实例之间零拷贝共享。
- **桌面探针 `gdext/desktop_probe.tscn`**：两阶段检查「加载车辆模组」——
  阶段 1 在浮空预览页检查四个视角与油门/刹车；阶段 2 载入真实赛道，AI 沿
  `fast_lane.ai` 驾驶 16 s 再重刹 6 s，逐秒遥测 + 截图，以 `PASS`/`FAIL` 退出码验收。
- **`WorldBody.ai_controls(index)`**：把 `AiDriver`（`fast_lane.ai` 追踪控制器）
  桥接给 GDScript，返回 `[油门, 刹车, 转向]`；赛道没有 AI 线时降级为空数组。
- 预览页支持桌面键盘：`W`/`↑` 油门、`S`/`↓` 刹车、`C` 循环视角。
- **赛道真实视觉模型**（`gdext/src/world/track_models.rs`）：渲染侧按 `models.ini`
  逐个实例化非 collision 的 KN5（复用车模的按文件缓存与 `scene::instantiate`
  管线），放置变换与物理共用 `TrackModule` 的 Godot 帧矩阵；全部失败才回退
  原来的碰撞低模，缺失文件 warning 跳过不中断（Daytona 实测 6 模型 0.6 s
  加载，路面标线/看台/维修区/灯柱齐全）。
- `world` 新增真车回归测试 `real_car_gearbox`（`--ignored`，需 `mods/`）：
  全油门 12 s 必须正常升挡加速，静止满刹车不得倒车。

### 修复

- 预览页在本地缺少 `test/` 真车资产、或 GDExtension 尚未注册时不再刷一片
  ERROR，而是降级为警告并跳过模型加载（`--install-android-build-template` 等
  工程级命令不再被噪音淹没）。
- `game/smoke.tscn` 无车可测时只验证相机循环，输出 `PASS（部分）`
  而不是 `FAIL`。
- 合成 DDS 头改用 `DDSD_LINEARSIZE`：Godot 会拒绝“未声明线性长度却给了非零
  pitch”的压缩贴图，此前合成贴图全部加载失败（探针的 `albedo=0` 由此而来）。
- KN5 网格两处坐标缺陷一起修（车模轮位出现悬浮碎片的根因）：节点变换做
  `S·M·S` 而顶点保持 AC 原样，复合后顶点上多乘了一个轴镜像，顶点离原点越远
  偏得越狠（刹车盘、内胎全部飞出轮位）。顶点分量（位置/法线/切线）现在统一
  镜像，与物理挂点严格一致；同时翻转三角形绕序（KN5 顺时针正面 vs Godot
  逆时针，此前从车外看到的是内壁）。
- TC 与变速箱互相卡死：Jolt 升挡门槛（驱动轮 slip > 0.1 禁止升挡）撞上 TC
  目标 0.12，全油门永远升不了挡。`TC_SLIP_TARGET` 降到 0.08，`TC_MIN_FACTOR`
  降到 0——引擎惯性极小（AC `INERTIA=0.012`），两成油门就够把引擎钉死在
  限制器上持续烧胎。
- **重刹时 gear=-1、转速顶限制器**：Jolt 自动变速箱把负油门解释为“换倒挡”
  请求（`forward × gear < 0` 立即换向），而 `[COAST_REF]` 收油制动此前以负
  forward 发送——重刹立刻切倒挡，rpm 被拖到 19000，降挡补油/限速器再与倒挡
  互斗。现在油门永远 ≥ 0，coast 改为额外刹车踏板比例（`coast(rpm) × 挡位
  齿比 × 尾速比 ÷ 刹车总容量`），加在 ABS 与刹车衰减之后；空挡不注入。
- **DDS 孤儿 pitch 值**：部分导出器写出的头 flags 未声明 `PITCH`/`LINEARSIZE`
  却在 `dwPitchOrLinearSize` 留了非零值，Godot 整张贴图拒绝（Daytona 274 张
  贴图 42 张中招，看台/人群全黑）。`vettura-kn5::fix_orphan_pitch_value` 把
  孤儿值清零使头自洽，`decode()` 入口先修头（实测 67 条 ERROR → 0，313 张
  赛道+车模贴图 0 丢失）。
- ABS/TC 增加 < 2 m/s 低速护栏：静止抱死与爬行时滑移率虚高，辅助判定没有意义。
- `game/main.tscn` 的 `TouchOverlay` 没有铺满屏幕（塌缩到原点）：触摸
  区域实际不可用，按钮文字从左上角画出叠在 HUD 信息上。
- gdext 三个探针场景的资产路径 `res://test/…` 迁移到 `res://mods/…`；
  `desktop_probe` 截图前先把追逐相机摆到位，避免第一张拍到相机默认位置。

### 已知边界

- 冷路径首帧仍要解码全部贴图；把 DDS 解码搬进 Rust（BC1/BC3）以并行化/后台化，
  是下一个版本的首要候选。
- 显式倒挡输入属于后续工作（当前倒挡只能由 Jolt 在静止松油门时自动切入）。
- 少数贴图的 mip 链截断会让 Godot 打印 `Expected Image data size` 但仍返回
  可用图（赛道+车模模拟 decode 313/313 成功），属无害噪音，未处理。

## 真机验证记录（未定版，2026-11-11）

设备：Xiaomi 2211133C（HyperOS，Android 16 / API 36，arm64-v8a，1080x2400，
440dpi，Adreno 740，Vulkan Forward Mobile）。APK = `build/android/Vettura.apk`，
通过 `python3 scripts/build.py apk` 导出后用 `adb install -r -d` 安装。

### 已修（真机 logcat 里逐条对应）

- `dlopen failed: cannot locate symbol "__cxa_pure_virtual"` —— GDExtension 整个
  加载失败。原因是 Rust 侧没写 `libc++_shared.so` 的 DT_NEEDED；已由
  `.cargo/config.toml` 的 `-C link-arg=-lc++_shared` 修掉。
- `Unrecognized UID: "uid://bsg12huaf1u5i"` —— godot_mcp 写的 `MCPRuntimeProbe`
  autoload 指向被 `exclude_filter` 排除的 addons 脚本；已由导出期间临时摘除
  autoload + 插件项修掉。
- 车库面板被 HUD/TouchOverlay 盖住（CanvasLayer 层级问题）、按「返回」后导入
  按钮永久禁用——已修，真机复测面板正常显示、HUD 正确隐藏。

### 仍待处理

- `Feature register-docs is enabled in an exported (non-editor) build`：
  `god.setdefault` 的 `register-docs` 应改为仅桌面/开发构型启用（会减小包体）。
- 外部 Activity（系统文件选择器）打断后 Vulkan surface 丢失：
  `VK_ERROR_SURFACE_LOST_KHR` → 画面全黑；随后冷启动会
  `Couldn't create Android Surface (VK_ERROR_NATIVE_WINDOW_IN_USE_ANDROID)`，
  需要重启设备才恢复。真机旋转方向被锁死 + 息屏后 adb 无法唤醒，导致这条没能
  进一步定位。
- 大 zip 在主线程同步解压，无进度提示（既有待办）。
- MIUI「应用锁」会拦在系统文件选择器前面（设备配置问题，非代码缺陷）；
  导入回调本身正常（取消时能收到 `[garage] 导入已取消`）。

### 复现/验证命令

```sh
adb devices -l                                   # MIUI 需先打开「通过 USB 安装」
python3 scripts/build.py apk
adb install -r -d build/android/Vettura.apk
adb logcat -c && adb shell am start -W -n com.vettura.game/com.godot.game.GodotAppLauncher
adb logcat -d | grep -E " E godot"               # 引擎错误（应为空/仅已知项）
adb exec-out screencap -p > /tmp/s.png
```

## 仓库整理（未定版，2026-11-12）

在不改任何 crate 包名 / Rust imports / 构建产物的前提下，把代码树理顺（人类友好 + AI 友好）：

- **`test/` → `mods/`**：目录里放的本来就是本地 AC 车模/赛道资产（gitignore + `.gdignore`），
  原名"test"与测试代码严重混淆。同步更新所有引用：`.gitignore`、
  `game/main.gd` 的 `DEFAULT_CAR_DIR`、`world/assets/audio` 三个真实资产测试的路径、
  gdext 文档注释、README、docs/godot/godot-integration.md、docs/kn5/kn5-format-spec.md。
- **新增根级 `AGENTS.md`**：AI 助手仓库导航——目录是什么/不是什么、场景分工约定
  （`gdext/` 探针 vs `game/` 游戏页）、命令速查、提交约定、已知坑清单
  （MCP 导出摘除、`-lc++_shared`、FMOD 不进 APK、`--quit-after` 单位等）。
- **方案文档归档**：`主项目方案.md`（拟真赛车模拟器 v1.0 设计定稿，未入库）移入
  `docs/plans/`；其"自研 sim-* 物理核心"与 roadmap「非目标：不自研完整轮胎模型」
  是当前最大待决策分歧，先整理现状、后议物理路线。
- **docs 刷新**：`architecture.md` 总览图补上 `world/` / `audio/`（原图缺失）并增加
  场景分工表；`roadmap.md` 对齐 0.0.1 实际进度（加载缓存/分帧加载已勾、探针路径
  `godot/`→`gdext/`、相机与 HUD 在 game 已落地）。

## 风格化渲染子项目 stylized/（未定版，2026-11-12）

新增画面风格增强子项目：**纯 `.gdshader` + GDScript，不依赖 Rust 构建**，
按用途分类六类 + 公共工具：

- `glass/`：赛车玻璃（透射+菲涅尔+边缘辉光）、护栏玻璃（网格线）；
- `hud/`：圆角面板发光描边、270° 圆环仪表（超阈值变警告色）、扫描线/故障叠层；
- `color/`：HSV 车漆换色（带清漆）、遮罩分区涂装换色；
- `shape/`：反壳轮廓描边（推荐 next_pass）、植被风摆（世界空间顶点位移）；
- `lighting/`：边缘光叠层、卡通分档光照、流光假反射车漆（无 cubemap）；
- `post/`：暗角/调色/速度线/热浪/色差五个全屏滤镜 + `FxLayer` 滤镜链挂载器
  （后推的滤镜采样前面的输出，链式生效）；
- `common/`：noise / HSV / 菲涅尔三个 `.gdshaderinc`（函数统一 `vfx_` 前缀）。

四种集成方式按成本排序：`next_pass` 叠加（不动 KN5 材质）→ `material_override`
整件替换 → `Control.material`（HUD）→ `FxLayer` 全屏滤镜。全部 shader 规避了
spatial 侧读屏幕纹理，移动端 `mobile` 渲染器安全。

`showcase.tscn` 展示页：六类效果各一个展台 + HUD + 滤镜链，纯合成几何不依赖
`mods/`。展示页默认滤镜链只挂调色 + 暗角（速度线按需 `FxLayer.push` 启用）。
验证：headless 冒烟 + 桌面窗口实跑 300 帧零 shader 错误
（修正一处：Godot 4 无 `CLEARCOAT_GLOSS` 内建）。

## 实时遥测（未定版，2026-11-13）

新增网络遥测链路：`user://telemetry.cfg`（`ConfigFile`/INI）配置 →
`WorldBody` 逐帧采样 → 一行 JSON 经 **UDP / TCP** 发出，约 0.5 秒热更新。

- **核心 `world/src/telemetry.rs`**（headless，不依赖 godot-rust）：配置解析、
  三方向帧组装（`serde_json`）、`TelemetrySink`（UDP 数据报 / TCP 流 + 断线
  重连 + 指数退避）。workspace 新增 `serde_json` 依赖。
- **三个方向 + 细粒度子开关**：`vehicle`（pose/controls/powertrain/wheels/tyres/
  brakes/fuel）、`track`（weather/groove/impacts + `max_impacts`）、
  `timing`（laps/sectors/last_lap），各自 `enabled` 总开关。
- **采集范围 `scope`**：`ego`（主车）/ `all`（全场）/ `indices`（发车顺序下标列表），
  采样率 `rate_hz` 节流（首帧立即发）。
- **接线 `gdext` `WorldBody`**：`ready()` 读配置（缺失 = 静默禁用）、
  `physics_process` 末尾（step + `LapTimer::update` 之后）采样发送；碰撞用只读
  游标消费累积缓冲，不 `drain`；暴露 `reload_telemetry_config()` /
  `set_telemetry_enabled()` / `is_telemetry_enabled()` 给 GDScript。
- 文档：`docs/telemetry/telemetry-overview.md`（配置全表、帧格式、行为约定）。

## 依赖重构：赛道加载搬入 assets（未定版，2026-11-13）

按"插件只管算、结果回传主程序"的 NumPy 模式收紧编译期依赖图：全仓唯一一处
插件越级依赖（`world → kn5/acdata`）被断开。

- **`TrackModule` 及全部赛道解析**（`models*.ini` / `surfaces.ini` /
  `sections.ini` / 碰撞 KN5 → 三角网）从 `world/src/track.rs` 搬到
  `assets/src/track.rs`；`assets` 定位为 AC 资产编排层（车目录 + 赛道目录），
  新增依赖 `vettura-world` / `vettura-core`。
- **拆分中的类型归属**：`ColliderTriangle` / `MeshSurfaceIndex` /
  `triangle_height` → `world/src/surface.rs`（surface 反向依赖它）；
  `TrackSection` → `world/src/timing.rs`（`LapTimer` 用它）——否则成环。
- **新错误类型 `TrackError` / `TrackResult`**（`assets`）替代原
  `WorldError::TrackIo/TrackFormat` 在赛道路径上的使用；`WorldError::Kn5`
  变体删除，`world` 不再认识 kn5。
- **测试搬迁**：`world/tests/track_module.rs` → `assets/tests/track_module.rs`
  （命令改 `cargo test -p vettura-assets --test track_module -- --ignored`）；
  `world` 对 `assets` 仅保留 dev 依赖（`real_car_gearbox`），cargo 允许的
  dev-cycle，编译时已验证。
- **收益后的依赖图**：叶子插件（kn5/acdata/physics/audio/core）零内部依赖；
  `world → physics/core`；编排层 `assets → 全部解析插件 + world`、
  `gdext → 全部`。插件之间零边。
- **顺手优化**：删除 `gdext` 每帧每车多余的 `VehicleSnapshot::clone()`
  （33 字段，改传引用）。
- 文档同步：`docs/architecture/architecture-overview.md`（crate 图、职责、赛道数据流）、
  `world/README.md`、`assets/README.md`、`AGENTS.md`（仓库地图、测试命令、
  crate 边界规则）。

## 依赖重构：赛道数据拆出 vettura-track（未定版，2026-11-17）

在「赛道加载搬入 assets」之后继续收紧边界：`world` 里混着三层东西——
赛道/环境纯数据、Jolt 仿真内核、控制律/观察层。这次把**不需要 Jolt** 的
第一层拆成独立 crate：

- **新 crate `track/`（`vettura-track`）**：`SurfaceMap` / `SurfaceTable` /
  `MeshSurfaceIndex` / `ColliderTriangle`（`surface.rs`）、`GrooveMap`
  （`groove.rs`）、`Weather`（`weather.rs`）、`AiSpline` 与点/采样/投影类型
  （`spline.rs`，原 `world/src/ai.rs` 的解析半边）、`TrackSection`
  （`section.rs`，原 `world/src/timing.rs`）。
- **错误类型归位**：新增 `TrackError` / `TrackResult`（`Io` / `Format`），
  `WorldError::TrackIo/TrackFormat` 删除，改为
  `WorldError::Track(#[from] TrackError)`；`assets::TrackError` 新增
  `Data(#[from] vettura_track::TrackError)`。
- **`world` 保留**：`World`、`VehicleRuntime`、`debris`、`backend`、`frame`
  （依赖 Jolt 帧）、`AiDriver` 控制律、`LapTimer`、`telemetry`。
  `world/src/lib.rs` 重导出 `vettura_track` 的全部类型，`assets` / `gdext` /
  测试的 `vettura_world::SurfaceMap` 这类旧路径依旧可用。
- **`assets` 依赖调整**：赛道纯数据类型改从 `vettura_track` 取；`World` /
  `AiDriver` / `LapTimer` / `TrackObjectId` 仍来自 `vettura_world`。
- **拆分细节**：`AiSpline` 的格式版本公开为 `SPLINE_VERSION`（测试构造
  合成线不再复制魔数）；`SurfaceMap::table_arc` 由 `pub(crate)` 改 `pub`；
  `ai.rs` 的 21 个单测按归属拆到两个 crate（spline 7 例、driver 14 例），
  `world_physics` 的 63 例集成测试不变。
- **验证**：`cargo test --workspace` 全绿（`vettura-track` 25 例、
  `vettura-world` 55 例 + 63 例集成）。
- 文档同步：`track/README.md`（新）、`world/README.md`、`docs/architecture/architecture-overview.md`、
  `README.md`、`AGENTS.md`。

## crate 整合：`vettura-core` 并入 `vettura-physics`（未定版，2026-11-17）

收紧编译期依赖图的下一步：一个整 crate 只有一个函数被真正调用的，不配单独

存在。删除 `vettura-core`（crate 目录已移除）。

- **搬入 `vettura-physics`**：`core/src/coords.rs` → `physics/src/coords.rs`
  （`ac_to_godot` / `godot_to_ac` / 六个轴常量），`core/src/units.rs` →
  `physics/src/units.rs`（`GRAVITY = 9.806_65`，原 `units` 里的
  km/h 换算与单位别名全仓零调用，随 crate 一起删除，不搬死代码）。
  `physics::coords` / `physics::units` 成为公开模块，`GRAVITY` 重导出。
- **glam 再导出删除**：`vettura_core::glam` 的唯一意义是避免各 crate 版本漂移，
  而 workspace 的 `glam` 本来就锁同一版本；各 crate 直接 `use glam::…`。
- **收益后的依赖图**：`kn5` / `acdata` / `audio` 零内部依赖 → `physics`
  → `track` → `world` → `assets` → `gdext`。叶子插件比之前少一个，
  且没有 crate 依赖一个"只提供两个函数"的中间层。
- `docs/architecture/architecture-overview.md`、`physics/README.md`、`README.md`、`AGENTS.md`
  同步（crate 清单、"共享约定"小节、仓库地图）。
- **验证**：`cargo test --workspace` 全绿，无新增警告。

## `world/src/vehicle.rs` 按职责拆子模块（未定版，2026-11-17）

不新开 crate——`world` 的模块边界靠目录就能表达清楚，多一个 workspace 成员
只会让"每个 crate 一个顶层目录"的地图变糊。

- **拆分结果**（原单文件 3690 行）：
  - `vehicle/mod.rs`（~2590 行）：`VehicleRuntime` 生命周期、每步子系统的
    推进顺序、快照组装；
  - `vehicle/constraint.rs`：spec → Jolt `wheeled vehicle` 尺寸换算
    （悬架几何、刹车力矩分配、变速箱/差速器、整车惯量、合法性校验）；
  - `vehicle/friction.rs`：逐轮动态摩擦圆（纵横向共享抓地预算 + 随路面与
    轮胎衰减特性变的全滑移保底）；
  - `vehicle/grip.rs`：Jolt 轮胎回调的共享输入；
  - `vehicle/thermal.rs`：三层胎温与刹车盘面/核心温度的纯演化函数；
  - `vehicle/aids.rs`：ABS / TC 闭环。
- **拆分原则**：共享状态留在 `mod.rs`，纯函数与纯数据下沉；跨模块访问
  `pub(crate)` 显式重导出。`grip.rs` 的原子量只暴露
  `publish_water_film` / `publish_tyre_window` / `scale_tyre_window` /
  `publish_relaxation` / `publish_groove` 五方法，其它子系统不再直接写位模式。
- **行为等价性**：拆分前先把原始 3620 行文件存为基准，用符号集合对比核对
  ——105 个原符号一个没丢，新增只有 5 个 publisher 方法。
  `world_physics` 63 例集成测试 + `vettura-world` 55 例单测全绿。
- 踩到并修掉一个自己引入的行为回归：轮胎窗原本是"先绝对值写入、再按平点/
   camber 比例缩放"，第一版把两步都换成 scale 导致窗口每步累积衰减、
  9 例集成测试失败；已恢复为 publish + scale 两个语义。
- 文档同步：`world/README.md` 模块地图、`docs/architecture/architecture-overview.md`（车辆子模块表）、
  `docs/physics/physics-overview.md` 路径引用。
