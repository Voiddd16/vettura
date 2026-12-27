# `game/hud/` — 可切换的 HUD 风格

HUD 由「注册表 + 管理器 + 每风格一个目录」组成，风格既能作为**构建选项**筛选，
也能在**游戏内切换**。

```
game/hud/
├── hud_registry.gd      # 风格清单（id / 脚本 / 必需素材）与可用性判断
├── hud_manager.gd       # autoload `HudManager`：当前风格、切换、实例化
├── build_manifest.cfg   # 构建脚本生成（gitignore）；没有则按素材自动判断
├── shared/              # 风格共用：RaceHudState / CarState
└── styles/
    ├── gt7/             # GT7 HUD（见下）
    ├── telemetry/       # 遥测 HUD（见下，零外部素材）
    ├── broadcast/       # 转播（下三分之一 + 计时塔）
    ├── retro/           # 复古琥珀单色
    ├── endurance/       # 耐力（大速度、少信息）
    ├── irdashies/       # iRacing 风格（右塔 + 输入轨迹）
    ├── h2h/             # 头对头（前车/自己/后车）
    ├── blocks/          # 积木信息墙
    ├── grandprix/       # 大奖赛
    ├── trackside/       # 赛道边计时屏
    ├── racevision/      # 转播叠加（塔 + 输入 + 速度）
    ├── pitwall/         # 数据墙（无速度表）
    ├── blade/           # 细长版
    ├── f1like/          # F1 下三分之一
    ├── racingline/      # 走线/头对头
    └── classic/         # 轻量兜底 HUD（零外部素材）
```

## 构建选项

```bash
python3 scripts/build.py host --hud auto       # 默认：全部零素材风格 + 有素材的 GT7
python3 scripts/build.py apk  --hud classic    # 只带经典：不打包 GT7 代码与素材
python3 scripts/build.py apk  --hud telemetry  # 只带遥测：零外部素材
python3 scripts/build.py apk  --hud all        # 全部风格，游戏内可切换
python3 scripts/build.py apk  --hud gt7        # 只带 GT7（缺素材时直接报错）
```

- 构建脚本把结果写进 `build_manifest.cfg`，`HudManager` 只枚举这里声明的风格；
- 导出时未选中的 `styles/<id>/` 会被临时加入 `export_presets.cfg` 的
  `exclude_filter`，导出结束恢复——GT7 素材不会进「不带它」的包；
- 新增风格：在 `hud_registry.gd` 的 `STYLES` 与 `scripts/build/hud_build.py` 的
  `STYLES` 各加一条，再建 `styles/<id>/` 目录即可。

## 游戏内切换

- 设置 →「界面」→「HUD 风格」（`自动 / GT7 / 遥测 / 转播 / 复古 / 耐力 / iDash / 头对头 / 积木 / 大奖赛 / 赛道边 / RaceVision / Pit Wall / Blade / F1 / Racing Line / 经典`，只列本次构建包含的）；
- 驾驶页 `F1` 直接循环切换（`game_hud_next` 可在输入页重绑）；
- 切换只替换 HUD 节点，不重置比赛、不重新倒计时；HUD 自己的**会话显示**
  （本次会话累计时间、最近 10 圈）会从零开始，引擎的圈速/计时不受影响。
- 设置写入 `user://settings.cfg` 的 `[ui] hud_style`，空值 = 跟随构建默认；
  风格不可用（被构建排除或素材缺失）时自动回退到默认风格；
- 录制/截图脚本可以用环境变量 `VETTURA_HUD_STYLE=telemetry` 临时覆盖设置，
  不必改玩家的 `user://settings.cfg`。

## 风格接口

风格根脚本必须是 `Control`，并实现：

```gdscript
func setup(world: Object, cars_meta: Array) -> void   # [{node,name,brand,model,car_path,is_player}]
func set_drive_input(throttle: float, brake: float, steer: float) -> void
func start_countdown(seconds: float) -> void
func countdown_active() -> bool
```

可选的 `func hint_suffix() -> String` 决定驾驶页顶部提示的最后一行：GT7 用它
提示 MFD 翻页，遥测风格返回空串（它没有 MFD）。

## 风格家族

遥测部件（`styles/telemetry/tm_*.gd`）是共享的；新风格只写一个根节点，继承
`telemetry_hud.gd`，在 **`_layout_desktop()`** 里重新排布/隐藏模块。这样 14 个遥测家族
风格共用同一套数据与绘制，不会出现「这个风格有胎压、那个没有」的分叉。

> 注意重写的是 `_layout_desktop()`，不是 `_layout()`：`_layout()` 负责算缩放、判定
> 平台，桌面布局之后还会在手机上叠一层 `_layout_phone()`。重写错层会让手机布局
> 整段被跳过，而这个错误在桌面上完全看不出来（`game/hud_mobile_smoke.tscn` 守这条）。

### 手机布局

`game/hud/shared/screen_profile.gd` 判定「手机小屏」（移动端 + 物理短边 ≤ 4.2"，
平板不算；DPI 拿不到时退回逻辑画布高度）。手机模式下：

- 桌面那些 8–11 px 小字面板（计时塔 / 轮胎墙 / 状态 MFD / 分段 / 输入轨迹 / 单圈卡 /
  事件流）全部收起——在 6 寸屏上换算完不到 2 mm，且右下雷达、左下轨迹正好压在
  触屏踏板下面；
- 换成一块紧凑信息板 `tm_phone.gd`：名次 + 圈数/圈速/差值、挡位、速度与转速条、
  四轮温度；基准高度 900（不是 1080），等于整块 HUD 再放大一档；
- 事件类模块（旗语 / 赛会消息 / 倒计时灯 / 完赛成绩）保留，位置按手机重排；
- 信息板底部留 120 px 给转向滑杆，不会压在滑杆上。

调试/回归用环境变量：`VETTURA_HUD_MOBILE=1|0` 强制手机/桌面布局，
`VETTURA_FORCE_TOUCH=1` 用于在桌面上预览整套移动端控件（同时会走手机 HUD 布局）。

`gt7` 与 `classic` 是独立实现，没有接这套手机布局。

| 风格 | 版式 | 取舍 |
| --- | --- | --- |
| `telemetry` | 左计时塔 + 右轮胎/状态/雷达 + 底部速度 + 左下输入 | 信息最全 |
| `broadcast` | 左侧计时塔 + 左下下三分之一 + 右下速度 | 电视字幕，隐藏输入轨迹/状态墙 |
| `retro` | 右侧计时塔 + 左侧轮胎 + 底部速度，整体琥珀色 | 单色复古 |
| `endurance` | 右上轮胎/状态 + 中央大速度 | 耐力赛，去掉塔/雷达 |
| `irdashies` | 右塔 + 左轮胎 + 左下输入 + 右下速度 | iRacing 黑盒 |
| `h2h` | 前车/自己/后车三行 + 右上轮胎 + 底部速度 | 只看身边战斗 |
| `blocks` | 左栏塔/分段/事件流 + 右栏轮胎/状态 + 底部速度 | 方块信息墙 |
| `grandprix` | 左塔 + 右上轮胎 + 底部大速度 | 开轮式/转播视线 |
| `trackside` | 左塔/分段 + 右上轮胎 + 右下速度 | 赛道边计时屏 |
| `racevision` | 左塔 + 右上轮胎 + 左下输入 + 右下速度 | 转播叠加 |
| `pitwall` | 左塔/分段/事件流 + 右轮胎/状态 | 数据墙，无速度表 |
| `blade` | 左塔 + 右上轮胎 + 底部速度 | 细长版 |
| `f1like` | 左塔 + 下三分之一 + 右下速度 | F1 转播 |
| `racingline` | 头对头 + 右上轮胎 + 底部速度 | 只看走线 |

## 赛会接口（HUD 只读，不判定）

HUD 不判定旗帜/判罚。它只读 `WorldBody.race_info()` 返回的字典；服务器或自动化
脚本用 `WorldBody.set_race_feed(info)` 推送同一份字典，`clear_race_feed()` 关闭。
字段：

```text
active, phase ("GREEN"/"YELLOW"/"VSC"/"VSC ENDING"/"RED FLAG"/"CHEQUERED"),
total_laps, leader_lap, checkered, sectors (PackedInt32Array, 0/1/2),
message, tone ("info"/"warn"/"bad"/"gain"),
player { position, laps, blue, in_pit, pit_requested, pit_serviced, pit_elapsed_s,
         pit_progress, pit_in_box, pit_service_progress, penalty_s, strikes,
         lap_invalid, finished, retired, speed_limit_kmh },
standings [{ car, position, laps, last_lap_s, best_lap_s, penalty_s, finished,
             retired, finish_position, finish_time_s, gap_leader_s }],
events [{ text, tone, at_s, kind, car }]
```

本地赛会跑在 `vettura-race-control`（独立 crate，服务端同一份代码）：
`drive.gd` 在绿灯时调用 `WorldBody.set_race_ruleset()` + `start_race(laps)`
（有 AI 对手才起），赛规与圈数取 `[race] ruleset` / `[race] laps`。
服务器接入只需要把网络消息写进 `set_race_feed()`，HUD 与风格不用改。

## GT7 风格（`styles/gt7/`）

把 AC 插件 **GT7 HUD v1.3.1**（CSP Lua）的版式与信息层级重写为 Godot 绘制。
**没有**逐行翻译 Lua：CSP 的 `ac.*` / `ui.*` 即时模式 API 在 Godot 里不存在。

| 文件 | 职责 |
| --- | --- |
| `gt7_hud.gd` | 根节点：状态、按安全区排版、倒计时 |
| `gt7_theme.gd` | 字体/贴图缓存、参考像素换算、文本工具 |
| `shared/race_state.gd` / `shared/car_state.gd` | 遥测、名次、圈速事件、超车队列（所有风格共用） |
| `hud_module.gd` | 模块基类（每帧重绘） |
| `hud_positions.gd` | 左上：名次 / 参赛数 / 时钟 / 圈数 |
| `hud_leaderboard.gd` | 左侧：排行榜 + 最快圈 |
| `hud_timer.gd` | 顶部：当前圈速、BEST / 差距 / FINAL LAP |
| `hud_laps.gd` | 右侧：最近 10 圈 |
| `hud_tach.gd` | 底部：转速条、速度、挡位、油门/刹车表、胎温胎耗、TCS/ABS |
| `hud_mfd.gd` | 右下 MFD：TCS / ABS / FUEL / Session Best / Track Map / Radar |
| `hud_map.gd` | 右上独立小地图 |
| `hud_session.gd` | 左下：会话累计时间 |
| `hud_overtake.gd` | 超车弹窗 |
| `hud_countdown.gd` | 发车倒计时 |
| `assets/` | 原 mod 的字体/贴图/音效（许可证限制，见其 README） |

### 数据来源

- 车辆：`VehicleBody.telemetry()`，含胎温/胎压/磨损/刹车温度/燃油/涡轮/ERS/转向/
  断油转速。
- 名次：`WorldBody.track_progress(position)` 投影到 `fast_lane.ai`，排序键是
  `圈数 + 进度`；玩家圈速取引擎 `LapTimer`。
- 地图：`WorldBody.ai_line_points(step)` 采样的 AI 线 2D 投影自绘。
- 对手：`drive.gd` 用 `WorldBody.ai_controls(index)` 驱动，每辆车有独立 `AiDriver`。

### 已知取舍

- 自由驾驶没有赛程长度，位置面板显示 `LAP n` 而不是 `n / N`。
- 车距按「AI 线进度差 ÷ 玩家车速」估算，不是真实计时差——引擎没有每车独立计时器。
- 建议挡位、盲区提示、涡轮压力表、模拟表盘没有移植：前者需要弯道预测，后者依赖
  AC 的 `turboWastegate` / 表盘贴图系列。
- 刹车分配（BB）页没做：`VehicleSpec` 没有可调刹车分配量。
- 素材已替换为可分发版本（Barlow Semi Condensed / OFL、自绘遮罩、合成音效），
  见 `styles/gt7/assets/README.md` 与 `THIRD_PARTY_NOTICES.md`。
- GT7 风格**代码**不单独授权，随项目整体许可（MIT + NO CLAUDE License，
  MITNC-1.0，见仓库根 `LICENSE`）；公开构建请用 `--hud telemetry` 或 `--hud classic`。

## 经典风格（`styles/classic/`）

零外部素材：圈数/圈速/上一圈/最快圈 + 速度/挡位/转速条 + 倒计时。按 720p 设计、
等比放大，作为「不带 GT7 素材」的默认包与许可证干净的兜底。

## 遥测风格（`styles/telemetry/`）

数据密集的「工程遥测」版面，不依赖任何外部字体/贴图，用系统等宽字体 + 即时
绘制。版式与部件参考浏览器模拟器 LibreCorsa 的 telemetry / broadcast HUD
（AGPL，未复制代码）；所有数值都来自本项目自己的 `RaceHudState`。

| 文件 | 职责 |
| --- | --- |
| `telemetry_hud.gd` | 根节点：1080p 设计坐标排版、紧凑模式、倒计时 |
| `tm_theme.gd` | 配色/字体缓存/面板/进度条/时间与温度格式 |
| `tm_module.gd` | 模块基类：整块缩放 + `_paint()` |
| `tm_session.gd` | 左上：圈数、本圈时钟、LAST / BEST |
| `tm_delta.gd` | 实时 delta ±1 s 条 + 趋势三角（0.5 s 变化率、死区 0.025、跳变重置） |
| `tm_tower.gd` | 计时塔：名次 / 车名 / 与前车差 / 最快圈；行首色条是胎耗 |
| `tm_splits.gd` | 三个分段芯片（相对个人最佳，紫色 = 最快） |
| `tm_tyres.gd` | 四轮卡片：胎体/表面温度、胎压与最优差、剩余胎面、刹车盘温度 |
| `tm_status.gd` | 车辆状态：燃油与剩余圈数、ERS、胎耗、刹车、水温油温、天气、路面 |
| `tm_radar.gd` | 30 m 近距离雷达：真位置/真朝向、并排重叠弧、赛道走向 |
| `tm_speed.gd` | 换挡灯、挡位、速度、转速、油门/刹车/ERS 条 |
| `tm_pedals.gd` | 最近 5 s 油门/刹车/转向轨迹 + 当前双柱 |
| `tm_banner.gd` | 顶部比赛消息（低油量、胎耗、刹车温度、最后一圈） |
| `tm_lights.gd` | 五灯发车架 + GO |
| `tm_lapcard.gd` | 完成一圈后的摘要卡（圈速、差值、三段、有效/无效） |
| `tm_toast.gd` | 超车提示（车名 + 新名次） |
| `tm_flags.gd` | 顶部分段旗帜条 / VSC / 蓝旗 / 判罚 / 名次圈数 |
| `tm_feed.gd` | 赛会事件流；进站时切换成进站面板 |
| `tm_results.gd` | 格子旗后的成绩单 |
| `tm_broadcast.gd` | 转播风格的下三分之一 |
| `tm_h2h.gd` | 头对头三行 |

### 数据与判定

- **实时 delta**：`RaceHudState` 记录本圈与最佳圈的 `(进度, 圈内时间)` 表，
  按进度二分插值；最佳圈换了参考后自动切表。没有参考圈时显示 `--.---`。
- **圈速可信度**：短于 `track_length / 120`（夹在 10–60 s）的「圈」不算最佳圈、
  不刷新分段——发车格在线后立刻跨线的那 3 秒不会污染计时（LibreCorsa 的
  `lap-plausibility` 思路）。
- **车距**：AI 线进度差 ÷ 玩家车速（引擎没有每车独立计时器）；发车后 2.5 s 内
  不报超车，且只认「稳定领先过 1.5 s」的对手，避免生成顺序抖动。
- **胎温**：引擎有胎核/胎体/表面三层真实温度（不是周向三带）；卡片用大数字
  显示胎体，下面写 `C`（胎核）与 `S`（表面），不伪造三带数据。
- **天气/路面**：`WorldBody.get_weather()` 每 0.5 s 取一次快照；
  `surface_kind_at()` 每 0.25 s 取玩家脚下路面。
- 没有 DRS：车没有 DRS 执行器，HUD 不画 DRS 状态。
- 旗帜/VSC/判罚/进站来自赛会接口；自由驾驶（0 对手）不启动赛会，因此不显示。

### 验证

```bash
# 假世界跑两圈：截图 + 断言 delta/圈速卡都出现过
godot --path . res://probes/hud_harness.tscn --resolution 1920x1080

# 真实车辆/赛道：跑 9 秒并检查遥测不是全零
godot --path . res://probes/hud_drive_probe.tscn --resolution 1920x1080
```

输出 `build/hud_harness_*.png` 与 `build/hud_drive_<style>.png`，最后一行 `PASS`。
`VETTURA_HUD_STYLE=broadcast|retro|endurance|irdashies|h2h|blocks|grandprix|trackside`
可以逐个截图。
