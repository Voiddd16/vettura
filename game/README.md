# `game/` — 主游戏场景

GDScript 游戏流程、UI 与场景编排。只认识 Godot 节点和 `probes/` 暴露的类
（`AcCar` / `Kn5File` / `Kn5SceneBuilder` / `WorldBody` / `VehicleBody`）；
KN5/ACD 解析、赛道装配与物理都在 Rust crate 里。

## 场景

| 场景 | 作用 |
| --- | --- |
| `lobby.tscn` | **`project.godot` 主场景**：可替换的车库（track）模组 + 当前车辆 + 慢速环绕镜头；「开始游戏」打开完整开赛菜单 |
| `race_setup.tscn` | 开始游戏菜单：一次性选择车辆、涂装、赛道/布局、天气、AI 对手与模式（含周末清单），保存设置后进入驾驶页 |
| `drive.tscn` | 单人比赛：WorldBody 加载真实赛道 + 车辆 + AI 对手，HUD 由 `HudManager` 按所选风格渲染（默认 GT7：仪表/排行榜/MFD/小地图/超车弹窗/倒计时；手机小屏走紧凑信息板，见 [`hud/README.md`](hud/README.md)），多种视角、触屏/手柄/体感、暂停设置、天气/FX、FMOD 引擎声；右上角控制菜单大按钮展开时自动暂停 |
| `track_picker.tscn` | 赛道选择：列出 `models_*.ini` 布局，显示 AI 线 / 维修区 / 布局预览 |
| `main.tscn` | 车辆浮空预览/展厅：触摸油门刹车、四视角、HUD、车模导入 |
| `garage.tscn` | 车模库（车辆库）：列出 `mods/`，导入到 `<模组根>/mods/imported_cars/`，支持选择/重命名/删除/搜索；**右侧一列是这台车的涂装**（选车即列出 `skins/`，带预览图，选中当场落盘） |
| `garage_mod_picker.tscn` | 车库模组选择：列出 `ModLibrary` 自动发现的赛道/车库，也可浏览任意目录 |
| `mod_root_picker.tscn` | 模组根目录设置：一个按钮拉起**系统**的文件夹选择器（Android = SAF，桌面 = 原生对话框），选中后校验并在里面建 `mods/`；Android 上附带「所有文件访问」授权引导 |
| `settings_popup.tscn` | 游戏内设置弹窗：音频/画面/输入/驾驶辅助/车库镜头，所有场景共用 |

## 共享脚本

| 脚本 | 作用 |
| --- | --- |
| `game_settings.gd` | autoload `GameSettings`：读写 `user://settings.cfg`，应用音量/窗口模式（窗口/全屏/无边框）/VSync/画面色彩（亮度/对比度/饱和度）/3D 分辨率/上采样/VRS/动态目标帧率，发 `changed` 信号 |
| `render/display_pipeline.gd` | autoload `DisplayPipeline`：FSR1/FSR2/MetalFX/FSR3.1 能力探测、动态分辨率、VRS/XR；设置「画面」页的显示选项都走它 |
| `i18n/i18n.gd` | autoload `I18n`：zh_CN / en 双语，中文原文作为 key；静态 `.tscn` 靠 `auto_translate`，动态文本用 `I18n.t()` |
| `input/game_input.gd` | autoload `GameInput`：菜单导航与键位绑定（运行时注册 `game_*` 动作、可重绑 `user://controls.cfg`（v3：按动作记「玩家改过没有」，没改过的跟随当前默认）、返回栈 `push_nav_handler()`）＋陀螺仪传感器采样 |
| `controls/input_hub.gd` | autoload `InputHub`：**驾驶输入/反馈的唯一出口**。把键盘/手柄/触屏/体感的原始值塞进 `ControlHub`（`vettura-controls`），场景只读 `throttle/brake/steer/look` 与 `frame`；反馈经 `compose_feedback()` 合成后统一下发 |
| `mod_roots.gd` | autoload `ModRoots`：玩家自选的模组根目录（Android 共享存储）校验/创建/持久化、共享存储权限探测与系统设置跳转 |
| `mod_library.gd` | autoload `ModLibrary`：递归扫描 mods 目录（含 `ModRoots.mods_dir()`），自动分类为车辆 / 赛道 / 车库，提供列表、计数与预览图 |
| `garage_mod.gd` | 车库目录校验、单 KN5 / `models*.ini` 加载计划、展示名与预览图路径、AC→Godot 放置帧转换 |
| `safe_area.gd` | 把刘海/挖孔/系统栏安全区换算成 `MarginContainer` 边距 |
| `hud/` | 可切换的 HUD：注册表 + `HudManager` + 16 种风格（`gt7`、`classic` 以及 14 个遥测家族风格）；构建期用 `--hud` 筛选，游戏内设置或 F1 切换；手机小屏布局见同目录 README。详见 [`hud/README.md`](hud/README.md) |

## 输入与导航

- 动作在 `GameInput` 里运行时注册，不把键位写死进场景：油门/刹车/转向/视角/
  车辆库/设置/返回/全屏；
- 键盘：W/S 油门刹车、A/D 转向、C 视角、G 车辆库、Esc 设置、F11 全屏；
- 手柄：RT/LT 油门刹车、左摇杆转向、Y 视角、LB 车辆库、Start 设置、B 返回；
- 触屏：踏板布局两选一（设置 →「输入」→「踏板布局」）——
  `双按钮`（默认，左右下角两个圆按钮，按住生效，屏幕其余区域留给滑杆/视角）与
  `半屏`（左右半区整块可点，目标大但会吃掉整屏触摸）；底部转向滑杆在按钮风格下
  自动收窄让位。两种布局都只往 `InputHub` 写值，手感由 `vettura-controls` 决定；
- 体感输入（移动端 / 带体感手柄）：
  - **四选一模式**：`关 / 转向 / 视角 / 叠加（转向+视角）`，由 `GameInput.set_gyro_mode()`
    单一入口控制；老配置的两个 bool（`gyro_steer_enabled` / `gyro_look_enabled`）
    自动迁移为模式（都假=关，只转=转向，只看=视角，都真=叠加）；**默认「转向」**
    （转向联动视角默认 50% 开着，不能再默认叠加自由视角）；旧配置里
    视角/叠加与转向联动同时开时，保留转向联动、把模式降为转向/关；
  - **倾斜转向**：重力方向 → 横向倾角 → 舵量，四项可调参数
    「响应速度 / 灵敏度 / 死区 / 上限（对应 AC 的饱和度）」在设置 →「输入」→
    「陀螺仪 / 体感」，旁边有实时舵量预览；参数存 `settings.cfg` 的
    `[input] gyro_steer_*`，老配置文件自动补默认值；
  - **体感视角**：转头看侧后方，带反转与校准；`gyro_sensitivity` 只管视角，
    转向的四项参数另算；车后视角下是**绕车身轴公转**（相机绕车转、车留在画面
    同一位置），座舱/前机盖下是眼位原地转头；
  - **转向联动视角（看弯心）**：相机 yaw 跟随转向/倾斜输入（仅座舱视角），
    强度可调（0 = 关，默认 50%）。只消费最终生效的 `_steer`（含倾斜转向的死区/
    灵敏度/平滑），外加 **10% 中心死区 + smoothstep 柔化 + 慢一阶低通**（建立 2/s、
    回中 3/s）；不再混入原始未滤波的 `GameInput.tilt`。
    **与手动/体感自由视角互斥**：配置层开启体感视角（`look`/`both`）会自动把
    转向联动强度归零，调高转向联动又会把模式降为 `steer`（`look` 则降为 `off`）；
    运行时座舱内一旦开启转向联动，鼠标拖动/右摇杆/体感自由视角输入全部不接收
    （`_look_offset` 清零），不会两套偏航相加。车后/前机盖仍可自由环视；
  - **自动回中**：无角速度持续一段时间或松手后 `_look_offset` 平滑回零；
  **Android 必须在 `project.godot` 的 `[input_devices]` 里打开
  `sensors/enable_gravity` 与 `sensors/enable_gyroscope`**（Godot 4.4 起默认关闭，
  关闭时读传感器只有零向量且不报错）；`GameInput.gyro_available` 走
  `sensors_configured()`，漏配置时设置页会置灰并说明原因，`gyro_smoke` 会红；
- 返回：弹窗先消费（`push_nav_handler`），否则驾驶页回大厅、大厅弹退出确认；
  Android 系统返回手势也走同一条链路；
- 全屏：设置里窗口/全屏/无边框三档，F11 / Alt+Enter / 手柄 Start 之外也可
  直接点大厅与驾驶页的「全屏」按钮；
- 全屏自动分辨率：3D 在 35%~100% 之间按帧率调整，macOS 用 MetalFX Spatial、
  其他 Forward+ 平台用 FSR1 上采样；UI/后处理保持原生分辨率。设置 → 画面
  可关闭自动分辨率，改用「3D 分辨率」滑杆固定比例。
- 画面色彩：设置 → 画面可调亮度（50%~200%）、对比度（70%~150%）、饱和度
  （0%~200%），默认 100%。`RenderFX.apply_environment_adjustment()` 把用户倍率
  叠在天气/雨/ExtraFX 基准上写进 3D `Environment.adjustment_*`，即时生效、只影响
  3D 画面（不动 HUD/菜单文字），配置落盘 `[video] brightness/contrast/saturation`；
  驾驶页车后自由视角的安全角度为 ±0.35 rad 偏航、+0.30 / -0.12 rad 俯仰。

## mods 目录

`ModLibrary` 按顺序扫描：

1. **`ModRoots.mods_dir()`**：玩家在「模组目录」里选的根目录下的 `mods/`
   （Android 共享存储，例如 `/storage/emulated/0/vettura/mods`；桌面也可自选）；
2. `res://mods`：工程/开发期目录；
3. `user://mods`：游戏可写目录（启动时自动创建）；Android 上它在
   `/data/data/com.vettura.game/files`，**文件管理器进不去**，只能放导入产物
   （`mods/imported_cars/`）；
4. 桌面导出版可执行文件旁的 `mods/`；
5. macOS `.app` 同级的 `mods/`（包内放 AC mod 的 `extension/*.lua` 会破坏
   代码签名，所以导出包保持 app 与 mods 同级）。

### 移动端：用户自选根目录

Android 上「共享存储里的车模」只有一条可行路径：拿**真实路径**直读。
SAF 给的 `content://` URI 只有 Godot 认得，Rust 的 `std::fs`（KN5/ACD/INI、贴图）
读不了；整包拷进应用私有目录又要双倍空间（车模动辄几 GB）。所以：选目录用
系统选择器（`DisplayServer.file_dialog_show(OPEN_DIR)` → SAF 的「选择文件夹」），
把返回的 `content://.../tree/primary%3Avettura` 在 `ModRoots.resolve_selected_path()`
里映射回 `/storage/emulated/0/vettura`，再交给 Rust 读。映射按 tree id 的卷标来：

| tree id | 真实路径 |
| --- | --- |
| `primary:vettura` | `<内部存储>/vettura` |
| `downloads:vettura`（选择器默认落在「下载」） | `<内部存储>/Download/vettura` |
| `home:cars` | `<内部存储>/Documents/cars` |
| `1A2B-3C4D:cars` | `/storage/1A2B-3C4D/cars`（SD 卡） |

一个 URI 会给出多个候选路径（有的 provider 把 tree id 再包一层 `/document/…`），
`candidate_paths()` 全部试一遍，存在的优先。选目录失败时面板会多显示两行
「系统返回：…／解析为：…」，日志里同时有 `[mod-root]`；排查真机问题先看这两行。

面板里还有一行**自检**（`ModRoots.diagnose()`）：权限、目录是否存在、能不能写、
`mods/` 建没建出来、几个条目，全部以磁盘实测为准。建 `mods/` 也是「以磁盘结果
为准」——`DirAccess.make_dir_recursive_absolute()` 在 Android 上会返回 OK 却没建
出来，所以建完一定回读，失败再换 `DirAccess.open(root).make_dir("mods")`。权限
判定同样改成真实写入探测（能不能列目录 ≠ 能不能写）。Android 上授权卡片有
「仍然选择」，避免权限误判把人锁死。

「去授权」的反馈写在**授权卡片里面**（`%PermissionStatus`）——卡片盖在整张面板上，
写到面板的 `_status` 会被挡住，看起来就是按钮没反应。打开系统页走
JavaClassWrapper 构造 Intent（`OS.shell_open("package:…")` 在 Android 上必然失败）。

**Java 互操作有三个坑（都踩过）**：
1. `JavaClass` 的方法表是动态的，`has_method()` **看不到** Java 方法 —— 只能用
   `has_java_method()` 判断，或者直接调、按返回 null 处理。用 `has_method("new")`
   当守门会让整段 Java 代码一次都不执行；
2. 4.7 把构造器注册在**类简名**下：`intent_class.call("Intent")`，不是 `new()`；
3. `JavaObject::callp()` 会沿父类链找方法，所以 `activity.startActivity(intent)`
   能落到 `ContextWrapper.startActivity` —— 但**静态入口必须是类自己声明的**
   （`Godot.getInstance(Context)` 是 public static，可以用）。

因此顺序是：`Godot.getInstance(app).getActivity()` 拿真 Activity →
`GRANT_ACTIONS` 里逐个 action（精确页 → 所有应用列表 → 应用详情页）→ 每个都先
`PackageManager.queryIntentActivities()` 预检，避免 `startActivity` 抛异常留下
pending 的 Java 异常。全都失败就把手动路径 + `grant_debug_text()` 诊断串写到卡片上。

1. 首次进入大厅会自动打开 `mod_root_picker`；也可以随时点「模组目录」；
2. Android 11+ 需要「所有文件访问」（`MANAGE_EXTERNAL_STORAGE`）。面板上的
   「去授权」会尽量拉起系统的那个开关，打不开就去 设置 → 应用 → Vettura →
   权限；授权后切回游戏会自动复查；
3. 点「选择文件夹…」弹出**系统**的文件夹选择器（不是游戏自己画的列表）：在
   「内部存储」里新建一个**空文件夹**（例如 `vettura`）并选中它；游戏会在里面
   创建 `mods/`。选到非空目录会被拒绝并提示原因（重选即可）；
4. 之后把车包/赛道放进 `mods/`，回大厅「重新扫描」；
5. 选择结果存在 `user://settings.cfg` 的 `[mods] root`，卸载重装会丢；
   「清除根目录」只改配置，不动磁盘。

扫描是同步的（`ModLibrary.rescan()` 里打 `[mod-library] N 个扫描根 / M 个 mod /
X ms` 日志）；车包特别多时启动会慢一点，日志里能直接看到耗时。

扫描是递归的：包目录（例如 `某车包/assettocorsa/content/cars/xxx`）会继续向下找，
识别到 mod 根后停止下钻。分类规则：

- `car`：有 `data.acd` / `data/car.ini` 且有 `.kn5`；
- `track`：有 `models.ini` / `models_<layout>.ini`（WorldBody 的加载前提；布局从文件名读取）；
- `garage`：有 `.kn5` 但不是车/赛道（适合大厅展示）；外层包装目录若只有预览 `.kn5`、子树里还有车辆/赛道元信息，不会被判成车库并停止递归。

大厅、赛道选择、车模库都直接使用这份索引；导入的档案写到
`<模组根目录>/mods/imported_cars/`（没设根目录时退回 `user://mods/imported_cars/`）。赛道的每个 `models_<layout>.ini` 会作为独立行，
预览/AI 线/维修区按 `<layout>/` 子目录查找（Daytona/Nürburgring 都是这种结构）。

## 驾驶流程

1. 大厅「开始游戏」打开开赛菜单：车辆、涂装、赛道/布局、天气、AI 对手、模式都在这里选；「车库模组」只影响大厅背景；
2. 菜单点「开始游戏」进入 `drive.tscn`，由 `WorldBody` 加载赛道并把车放到发车格，并按选择写入物理/视觉天气；
3. 驾驶页：`C` 切换车后/驾驶位/前机盖，`R` 重置车辆，`Esc`/Start 暂停并打开设置，
   `B`/鼠标右键/Android 返回回大厅；触屏有左右踏板与底部转向滑杆；
4. HUD 由 `game/hud/` 负责：圈速取 `WorldBody` 的 `LapTimer`，名次/地图取
   `fast_lane.ai` 投影；默认生成 3 台 AI 对手（设置 `[race] opponents`，0 = 纯自由
   驾驶）。没有 `fast_lane.ai` 的赛道仍可自由跑，只是没有 AI、名次与小地图；
   HUD 风格在设置 →「界面」或驾驶页 `F1` 切换，可用风格由构建选项
   `--hud auto|gt7|classic|all` 决定（见 `scripts/README.md`）；
5. 发车倒计时 3 秒，期间玩家与 AI 输入都被锁住；`R` 重置会重新倒计时。天气/FX
   由 `WeatherRig` + `FxRuntime` 自动接入；
6. FMOD 只在 `--features fmod` 构建里启用；无声构建会静默跳过，不阻塞驾驶。

## 国际化（i18n）

目前支持 **简体中文 / English**。设置 →「界面」→「语言」可切换「跟随系统 /
简体中文 / English」，选择写入 `user://settings.cfg` 的 `[ui] language`。

实现取巧但可靠：**中文原文就是翻译 key**。

- 静态 `.tscn` 的 `text` 不用改成 `UI_KEY`：Godot Control 的 `auto_translate`
  默认开启，注册 `中文 → English` 后英文界面自动生效；
- 动态文本（名字/数字、对话框、`ItemList`/`OptionButton` 条目）必须写
  `I18n.t("中文模板", [参数])`；
- 新增任何可见文案时，必须同时在 `game/i18n/i18n.gd` 的 `EN` 字典补英文；
- 调试/日志里的中文不需要翻译。

## 常用命令

```bash
# 主场景（大厅）
/Applications/Godot.app/Contents/MacOS/Godot --path . res://game/lobby.tscn

# 无头回归
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/i18n_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/mod_library_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/mod_roots_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/lobby_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/drive_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/gyro_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/controls_smoke.tscn   # ControlHub 字典契约
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/touch_pedals_smoke.tscn  # 触屏踏板几何与接线
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/hud_mobile_smoke.tscn     # 手机 HUD 布局收起与留位
VETTURA_FORCE_TOUCH=1 godot --path . res://game/drive.tscn   # 桌面预览移动端控件（同时走手机 HUD 布局）
VETTURA_HUD_MOBILE=0 VETTURA_FORCE_TOUCH=1 godot --path . res://game/drive.tscn  # 控件是手机版、HUD 用桌面版
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/garage_smoke.tscn
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/layout_smoke.tscn
```

## 边界

- 不写 KN5/ACD/INI 解析——用 `probes/` 的 `Kn5File`、`AcCar`、`Kn5SceneBuilder`；
- 不做赛道碰撞与车辆物理——用 `WorldBody` / `VehicleBody`；
- 本地 AC 资产只从 `res://mods/...` 或 `user://` 读，不把大文件放进本目录；
- Rust 侧探针放 `probes/`，不要为了测 Rust 往 `game/` 加场景。

## 相关文档

- [`docs/godot/godot-integration.md`](../docs/godot/godot-integration.md)：Godot 集成、场景与冒烟
- [`docs/architecture/architecture-overview.md`](../docs/architecture/architecture-overview.md)：crate 边界与数据流
- [`README.md`](../README.md)：运行方式与本地 `mods/` 结构
