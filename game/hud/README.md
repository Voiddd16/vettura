# `game/hud/` — 可切换的 HUD 风格

HUD 由「注册表 + 管理器 + 每风格一个目录」组成，风格既能作为**构建选项**筛选，
也能在**游戏内切换**。

```
game/hud/
├── hud_registry.gd      # 风格清单（id / 脚本 / 必需素材）与可用性判断
├── hud_manager.gd       # autoload `HudManager`：当前风格、切换、实例化
├── build_manifest.cfg   # 构建脚本生成（gitignore）；没有则按素材自动判断
└── styles/
    ├── gt7/             # GT7 HUD（见下）
    └── classic/         # 轻量兜底 HUD（零外部素材）
```

## 构建选项

```bash
python3 scripts/build.py host --hud auto       # 默认：有 GT7 素材就带 GT7+经典
python3 scripts/build.py apk  --hud classic    # 只带经典：不打包 GT7 代码与素材
python3 scripts/build.py apk  --hud all        # 两套都带，游戏内可切换
python3 scripts/build.py apk  --hud gt7        # 只带 GT7（缺素材时直接报错）
```

- 构建脚本把结果写进 `build_manifest.cfg`，`HudManager` 只枚举这里声明的风格；
- 导出时未选中的 `styles/<id>/` 会被临时加入 `export_presets.cfg` 的
  `exclude_filter`，导出结束恢复——GT7 素材不会进「不带它」的包；
- 新增风格：在 `hud_registry.gd` 的 `STYLES` 与 `scripts/hud_build.py` 的
  `STYLES` 各加一条，再建 `styles/<id>/` 目录即可。

## 游戏内切换

- 设置 →「界面」→「HUD 风格」（`自动 / GT7 / 经典`，只列本次构建包含的）；
- 驾驶页 `F1` 直接循环切换（`game_hud_next` 可在输入页重绑）；
- 切换只替换 HUD 节点，不重置比赛、不重新倒计时；HUD 自己的**会话显示**
  （本次会话累计时间、最近 10 圈）会从零开始，引擎的圈速/计时不受影响。
- 设置写入 `user://settings.cfg` 的 `[ui] hud_style`，空值 = 跟随构建默认；
  风格不可用（被构建排除或素材缺失）时自动回退到默认风格。

## 风格接口

风格根脚本必须是 `Control`，并实现：

```gdscript
func setup(world: Object, cars_meta: Array) -> void   # [{node,name,brand,model,car_path,is_player}]
func set_drive_input(throttle: float, brake: float, steer: float) -> void
func start_countdown(seconds: float) -> void
func countdown_active() -> bool
```

## GT7 风格（`styles/gt7/`）

把 AC 插件 **GT7 HUD v1.3.1**（CSP Lua）的版式与信息层级重写为 Godot 绘制。
**没有**逐行翻译 Lua：CSP 的 `ac.*` / `ui.*` 即时模式 API 在 Godot 里不存在。

| 文件 | 职责 |
| --- | --- |
| `gt7_hud.gd` | 根节点：状态、按安全区排版、倒计时 |
| `gt7_theme.gd` | 字体/贴图缓存、参考像素换算、文本工具 |
| `race_hud_state.gd` / `car_state.gd` | 遥测、名次、圈速事件、超车队列 |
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
- GT7 风格**代码**不单独授权，随项目整体许可（仓库当前未声明 LICENSE，
  默认保留所有权利）；公开构建请用 `--hud classic`。

## 经典风格（`styles/classic/`）

零外部素材：圈数/圈速/上一圈/最快圈 + 速度/挡位/转速条 + 倒计时。按 720p 设计、
等比放大，作为「不带 GT7 素材」的默认包与许可证干净的兜底。
