# 探针场景（probes/）

这里只放 **Rust / 桌面验证探针**（GDScript 场景），不再包含任何 Rust 代码。
Rust 扩展已经拆到 `ext/`（每个 crate 一个独立 `.gdextension`）：

| 扩展 | 目录 | 注册的类 |
| --- | --- | --- |
| `vettura-ext-kn5` | [`ext/kn5/`](../ext/kn5/) | `Kn5File`、`Kn5SceneBuilder` |
| `vettura-ext-sim` | [`ext/sim/`](../ext/sim/) | `AcCar`、`VehicleBody`、`WorldBody`、`VetturaLogger` |
| `addons/fmod` | [`addons/fmod/`](../addons/fmod/) | `FmodServer` / `FmodEvent`（fmod-gdextension 插件） |
| `vettura-ext-render` | [`ext/render/`](../ext/render/) | `AcVisualCompat` |

构建：`python3 scripts/build.py host`（或逐个 `cargo build --manifest-path ext/*/Cargo.toml`）。

## 探针场景

| 场景 | 验证什么 |
| --- | --- |
| `baseline.tscn` | 真实赛道 + 真实车 20 s（需 `mods/`） |
| `kn5_probe.tscn` | 三台真实 mod 车实例化：节点/网格/材质/挂点统计 |
| `fmod_probe.tscn` | FMOD bank 播放（需 `--features fmod`） |
| `ai_lap.tscn` | AI 遥控整圈：赛道 → AI → 物理 → 计时 → 遥测；窗口模式下支持 `chase`/`cockpit`/`hood`/`bumper`/`wheel`/`drone`/`tcam`/`orbit` 八种录制视角，`AI_LAP_LIVERY="#80 Rexy"` 可指定涂装，并经 `FmodAudio`（fmod-gdextension，Godot Audio Bus + On Demand）播放车模引擎声（`AI_LAP_AUDIO=0` 可关）；MovieWriter 直录的 AVI 自带 PCM 音轨 |
| `load_probe.tscn` | 解析 / 冷实例化 / 缓存命中 / 分帧加载分段计时 |
| `desktop_probe.tscn` | 桌面窗口两阶段视觉验收：`game/main.tscn` 四视角截图 + 真实赛道追逐/AI 行驶截图 |
| `upscaler_shots.tscn` | 上采样视觉验收：真车 + 真赛道跑 AI，按 `SHOT_VIEWS` 截 PNG，并打印 `DisplayPipeline` 的 requested/active/scale/MSAA |
| `track_shots.tscn` | 赛道渲染诊断：只加载赛道（不带车/FX），按 `SHOTS` 机位截图、`PICK` 射线拾取网格材质、`FLOAT_SCAN` 量化悬空缝隙、`HIDE_MATS`/`HIDE_NAMES` 做 A/B、`PERF` 测帧时间与 draw call |
| `livery_probe.tscn` | 涂装（`skins/`）验证：原厂/两套涂装各截一张图对照，打印可用涂装列表与覆盖文件数 |
| `weather_visuals.tscn` | 天气视觉：天空/雾/雨/湿层与物理天气双向同步 |
| `input_map_probe.tscn` | 输入链路：打印四个驾驶动作的 InputMap 事件，再**用合成事件**走一遍「键盘 / RT / LT / 左摇杆 → `InputHub`」。没有手柄也能验轴映射与 profile 是否生效（手柄真机另说） |

> 主游戏场景（大厅/车库/触摸/多视角）在 `game/`，**不要**加到本目录。
