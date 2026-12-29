# 车模声浪集成

> 分阶段方案见 [`plans/audio-pipeline.md`](../plans/audio-pipeline.md)。本文档描述**当前实现**。

## 结论先行：FMOD Studio 插件直通（fmod-gdextension）

原来的 Rust 音频扩展（`ext/audio` 的 `FmodSystem`、`audio` crate 的 `AudioEngine` /
`StudioBackend`、WavWriterNRT 录制）已被替换：

- **播放**：`addons/fmod` 是 utopia-rise/fmod-gdextension 的魔改版本（含我们提交上游的
  `FmodEvent.velocity_3d/2d` 补丁，PR #472）；GDScript 运行时在
  [`game/audio/fmod_audio.gd`](../../game/audio/fmod_audio.gd)。
- **输出**：项目设置 `[Fmod]` 走 **Godot Audio Bus + On Demand**（`Mixer/output/routing=1`、
  `godot_audio_bus="Master"`、`godot_bus_mixing=1`、`sync_to_godot_mix_rate=true`），
  FMOD 混音直接进入 Godot 的 Master 总线，游戏正常回放与 MovieWriter 录制走同一条链路。
- **录制**：MovieWriter 的 AVI **自带 FMOD 的 PCM 音轨**（48000 Hz、stereo、s16，按录制帧
  拉取），`scripts/tools/record_ai_lap.py` / `run_ai_lap_test.py` 直接转码 mp4，不再录
  单独 WAV、不再 `atempo` 对齐或二次混流。
- **纯 Rust 保留**：`audio/` 只剩 `sfx/GUIDs.txt` 与 bank 定位（`SoundManifest`），供
  `AcCar` 诊断用，不链接 FMOD；`ext/audio` 整个已删除。

AC1 的音频运行时是 **FMOD Studio 1.08.12**，`sfx/<car_id>.bank` 是一份 Studio bank。播放
仍按 AC 的方式加载：先注册 `FMOD Distance Filter` 与 master bank（含 `common.strings.bank`），
再加载车 bank，事件用 `GUIDs.txt` 的 GUID 查，每帧转发可写参数，音色/分层/交叉淡入全部
交给 Kunos 的工程。

## 链路

```text
GUIDs.txt ──► SoundManifest { car_id, bank_path, events }（audio crate，仅诊断）
                         │
GDScript FmodAudio.load_car_path()
   ├─ FmodPluginsSettings 在引擎初始化时加载 libfmod_distance_filter（各平台）
   ├─ FmodServer.load_bank(common.strings.bank)  ← 必须先于 master bank！
   ├─ FmodServer.load_bank(common.bank)           ← 23 条总线在这里
   ├─ FmodServer.load_bank(<car>.bank)            ← 19 个事件
   ├─ create_event_instance_from_description() + start()
   └─ 每帧：rpms / throttle / speed / drivetrain_speed / boost / state
                         │
Godot AudioServer（On Demand 拉取）──► Master 总线 ──► 声卡 / MovieWriter AVI PCM
```

- **插件加载顺序**（实测）：`common.strings.bank` 必须先于 `common.bank`。插件的
  `FmodCache` 在 bank 加载时用 wrapper 的 `getPath()` 建 `路径→GUID` 表；先加载 master
  时总线路径为空，后续 `get_bus("bus:/…")` 全部找不到。上游测试也是按
  `Master.strings → Master` 顺序加载。
- **Distance Filter**：通过 `addons/fmod/vettura_plugins.tres`（`FmodPluginsSettings`，
  `plugins_base_path="res://addons/fmod/plugins"`、`dynamic_plugin_list=["fmod_distance_filter"]`）
  在 FMOD 初始化时由生成的 `addons/fmod/plugins` 加载；插件与官方运行库不随仓库提交。
- **Studio update**：由插件自带的 `FmodRuntime` 每帧调用 `FmodServer.update()`；GDScript
  `FmodAudio` 只负责推参数/3D/音量，不再手动调用 `Studio::update()`。**WavWriterNRT 与
  `step_audio()` 已删除。**

## 事件与参数（真实 dump）

`studio_probe` 已随旧 Rust 运行时删除；下表是历史真实 dump，GDScript 后端仅转发事件自己
声明且**非只读**的参数（`FmodEventDescription.get_parameter_count()/get_parameter_by_index()` +
`is_read_only()`）。992 GT3 R：

| 事件 | 参数 |
| --- | --- |
| `engine_ext` | `throttle[0..1] rpms[0..20000]` + 内置 `Event Cone Angle[0..180] Distance[0..500]` |
| `engine_int` | `rpms[0..15000] throttle[0..1]` |
| `skid_ext` / `skid_int` | **无**（靠实例音量/音高） |
| `wind` | `air_pressure[0.8..1.5] speed[0..500]` |
| `wheel` | `brake suspension_damage speed inflation` |
| `transmission` | `drivetrain_speed[0..350] throttle` |
| `turbo` | `boost[0..1] bov[0..1] bov_decay[0..10]` |
| `gear_ext` / `gear_int` | `state[0..1]`（`gear_int` 另有内置 `Distance[0..20]`） |
| `backfire_ext` | `throttle Event Cone Angle` |
| `backfire_int` | `throttle` |
| `limiter` | `Event Cone Angle decay[0..1]` |
| `tractioncontrol_ext/int` | `decay[0..1]` |
| `door` | `state[0..1]` |
| `bodywork` | `susp_travel_speed[0..1]` |

`rpms` 上限各车不同，后端只设事件声明过的参数。

## 混音与驱动

- **常驻事件**（`engine_ext/int`、`skid_ext/int`、`wind`、`wheel`、`transmission`、`turbo`）
  加载时建实例并 `start()`，之后每帧改参数/实例音量/音高。
- **一次性事件**按边沿触发：换挡 → `gear_ext/int`；油门从 `TRIGGERGAS` 掉到 `MAXGAS`
  以下且 rpm 在 `[MINRPM, MAXRPM]` → `backfire_ext/int`；`rpm >= 红线的 25 rpm` 内 →
  `limiter`（120 ms 重触发）。喇叭/车门由游戏侧调用 `trigger_event` / `start_event`。
- **混音语义来自车模自己的 ini**：`FmodSoundConfig`（`game/audio/sound_config.gd`）是原
  `sound.rs` 的 GDScript 移植，读 `data/sounds.ini`（`data/` 未打包优先；否则通过
  `AcCar.read_data_text("sounds.ini")` 从 `data.acd` 拿解密文本）与 `sfx/engine*.ini`。
  字段与默认值和原实现一致（`[SKIDS]`、`[WIND]`、`[TYRE_ROLLING]`、`[BACKFIRE]`、
  `[BODY_WORK]`、`[GEAR_EXT]`、`[ENGINE] POSITION`、`[HEADER]`、`[PEDAL_MIX]`、`[TURBO_n]`）。
- **音量分组**：`FmodAudio.set_volume(group, 0..1)` 的 `engine/tyres/effects` 写 FMOD 分组
  总线；`master` 在 **Godot Master 总线**（`GameSettings._apply_master_volume`）承担，不再
  在 FMOD `bus:/` 上重复乘一次。FMOD `bus:/` 保留固定 −3 dB 余量（`VETTURA_AUDIO_GAIN_DB`
  可覆盖）。若把路由切回独立设备（`routing=0`），`master` 会重新作用到 `bus:/` 上。

音量分组对应的 FMOD 总线（`common.bank` 23 条）：

| 组 | 总线 |
| --- | --- |
| `engine` | `grp_engine_ext/int`、`grp_gear_ext/int`、`grp_transmission`、`grp_turbo`、`grp_limiter` |
| `tyres` | `grp_skid_ext/int`、`grp_wheel_open/closed`、`grp_surfaces` |
| `effects` | `grp_backfire_ext/int`、`grp_horn`、`grp_door`、`grp_bodywork`、`grp_collisions`、`grp_tractioncontrol_ext/int` |

## 空间化：距离 / 锥角 / 遮挡

- 车/相机位姿通过 `set_spatial(car: Transform3D, listener: Transform3D, distance_scale)`
  传入；事件用 `transform_3d = Basis.looking_at(car_forward, up)` + `velocity_3d`（我们的
  魔改补丁；用每秒米位置差估计，限制 ±200 m/s）。
- `distance_scale` 映射到 `FmodServer.set_spatialization(1.0, scale)`（rolloff/distance scale）。
- 听者用 `FmodServer.set_listener_transform_3d(0, …)`。插件此版本没有 listener velocity
  setter，多普勒只计声源（车）速度、不计听者速度；对固定机位/座舱正确，对移动相机略有差异。
- 遮挡：游戏给的显式遮挡 + 车体近似盒（半长 2.2 m / 半宽 0.95 m / 半高 0.55 m，中心离地
  0.55 m；听者和挂点都在盒外且连线穿盒 → 0.55），取两者较大值。挂点：车外引擎朝
  `POSITION` 方向偏 2.4 m，座舱偏 0.5 m。
- 单实例音量上限等逻辑与原 Rust 一致（一次性实例上限 48，超了丢最老的）。

## GDScript API（`FmodAudio`）

`FmodAudio extends Node`，`new()` + `add_child` 用法与原 `FmodSystem` 基本一致：

| 方法 | 用途 |
| --- | --- |
| `start(max_channels = 96)` | 检查插件已加载并登记就绪（插件在模块初始化时已按 `[Fmod]` 启动） |
| `is_linked()` / `is_ready()` / `last_error()` / `summary()` | 诊断 |
| `use_bundled_master_bank()` / `set_master_bank(path)` | 用 `_find_master_bank()` 自动查找（见下节「master bank 查找」）或指向显式路径 |
| `load_car_path(car_root, ac_car = null)` | 发现 `GUIDs.txt` / bank、加载、建常驻实例；`ac_car` 用于读 ACD 内 `sounds.ini` |
| `stop()` | 停止/释放当前车所有实例（插件此版未绑定 `unload_bank`，旧 bank 留在缓存里） |
| `set_view(cockpit)` | 座舱用 `_int`、车外用 `_ext` |
| `set_vehicle_state(dict)` | 每帧一次；缺键沿用上一帧 |
| `set_volume(group, 0..1)` | `master` / `engine` / `tyres` / `effects`（见上） |
| `set_paused(bool)` | 暂停/恢复 FMOD `bus:/` |
| `set_spatial(...)` / `set_occlusion(0..1)` | 见上 |
| `set_redline_rpm(rpm)` | 断油转速，驱动 `limiter` |
| `start_event(name)` / `stop_event(name)` | 按住播放（喇叭） |
| `trigger_event(name)` | 一次性事件 |
| `peak_db()` | 读 Godot Master 总线峰值（headless 下单声道，取左声道通道 0） |
| `car_id()` / `event_count()` / `event_names()` / `event_name(i)` / `event_guid(i)` / `soundbank_path()` | 诊断 |

`set_vehicle_state` 的键：`rpm`、`throttle`、`load`、`speed`(**km/h**)、`gear`（-1/0/1…）、
`slip`（弧度）、`brake`(0..1)、`tyre_load`（归一化，1.0=静态单角载荷）、`turbo_bar`（bar）。
`SPEED_GAIN_*` 用 m/s，由 `FmodSoundConfig` 内部从 km/h 换算。

实际接入点：`game/drive.gd`、`game/main.gd`、`probes/ai_lap.gd`、`probes/fmod_probe.gd`。

## master bank 查找（桌面 + Android 共享模组目录）

`_ensure_master()` 在未显式 `set_master_bank()` 时调用 `_find_master_bank()`，按以下顺序找
`common.bank`（`use_bundled_master_bank()` 复用同一个查找器，避免误报「已就绪」）：

1. **命中缓存**：`static _master_bank_cache` 非空且文件仍存在时直接返回（跨 `FmodAudio`
   实例复用；文件被移走后自动回落重新查找）。
2. **固定候选**：`user://mods/bundled/audio/common.bank`、`res://bundled/audio/common.bank`、
   可执行文件旁的 `bundled/audio/common.bank` / `common.bank`、`res://.cache/ac/sfx/common.bank`。
3. **模组根目录候选**（`_master_bank_bases()`）：`/root/ModRoots` 的 `mods_dir()` 与 `root()`
   （玩家自选的共享存储模组根目录），以及存在时的 `user://mods`、`res://mods`、
   `<exe_dir>/mods`。每个根目录下依次找：
   - `<base>/bundled/audio/common.bank`
   - `<base>/mods/bundled/audio/common.bank`
   - `<base>/audio/common.bank`
   - `<base>/content/sfx/common.bank`
   - `<base>/assettocorsa/content/sfx/common.bank`
4. **有界递归兜底**：对每个模组根目录做 `_find_common_bank_recursive()`，深度上限 8、跳过
   隐藏目录，覆盖 `mods/<车包>/assettocorsa/content/sfx/` 这类深层车包布局。

找到后 `common.strings.bank` 从 master bank **同目录**查找并先于 `common.bank` 加载（见
「坑」第 1 条）。找不到时 `last_error()` 返回可读提示：

> `MissingBank: 找不到 common.bank（master bank）；请把 bundled/audio/ 或 AC 的 content/sfx/common.bank + common.strings.bank 放到 <模组根目录>/mods/bundled/audio/，或随车包放在 content/sfx/ 下`

> **Android 注意**：CI 的 `--no-bundle` 包不带 `bundled/audio/common.bank`，而 `user://` 在
> Android 是应用私有目录、文件管理器进不去；玩家需要把 `bundled/audio/` 或 AC 的
> `content/sfx/` 放进共享模组根目录（由 `ModRoots` 指向），查找靠上面第 3、4 步完成。

## 录制（MovieWriter + Godot Bus + On Demand）

- 项目 `[Fmod]` 设 `routing=1`、`godot_audio_bus="Master"`、`godot_bus_mixing=1`（On Demand）、
  `sync_to_godot_mix_rate=true`。
- `--write-movie --fixed-fps 60` 时，Godot 每录制帧向 On Demand 的 FMOD 输出拉取对应采样数；
  FMOD 时间轴跟随 Godot 录制帧，AVI 的 PCM 音轨自带引擎声，无需按墙钟对齐。
- `scripts/tools/record_ai_lap.py`：去掉 `VETTURA_AUDIO_WAV` 与单独 WAV；转码时从同一 AVI
  取 `0:v:0` + `0:a:0`，`--best-lap` 同时对同一输入做 `trim` 与 `atrim`；仍做电平检查
  （静音 < −50 dB 报错）。`run_ai_lap_test.py` 同理，不再 `atempo`、不再混流第二条音轨。
- `probes/ai_lap.gd` / `game/drive.gd` 中所有 `step_audio()` 与 `VETTURA_AUDIO_WAV` 分支已删。
- 2026-12-27 本机短录冒烟（640×360、8 s chase）：AVI PCM 48 kHz stereo s16 48000；
  转码 mp4 mean −13.3 dB、peak 0.0 dB（volumedetect），脚本 PASS。峰值到 0 dB 与旧实现
  的 −3 dB 余量阈值相同；需要更大余量可设 `VETTURA_AUDIO_GAIN_DB`（如 −6）或降低游戏内
  主音量。

## 版本、插件来源与平台

| 项目 | 当前 |
| --- | --- |
| 插件 | `utopia-rise/fmod-gdextension`（master `9c58e89` 基线）+ 我们的 `feat/event-velocity` 提交 `9ed6926`（PR #472） |
| 生成与运行库 | `addons/fmod` **不入库**；`python3 scripts/prepare_fmod_addon.py` 从官方 FMOD **2.03.16** SDK（SHA-256 锁在 `scripts/audio/fmod.lock.json`）编译固定插件提交 `9ed6926`，macOS 已实测 `fmod_probe` 通过；Windows/Linux 走原生 CI 准备矩阵 |
| Android 插件 | `python3 scripts/prepare_fmod_addon.py --platform android`（Linux/macOS 宿主，需 Android SDK/NDK + JDK 17）交叉编译 GDExtension 并由插件仓库 `android-plugin` 的 Gradle 工程产出 `fmod-{debug,release}.aar`；CI 由 `prepare-fmod.yml` 的 Android job 生成制品 |
| FMOD Distance Filter | `addons/fmod/plugins/<os>/<arch>/…`，由准备脚本从官方 2.03.16 源码随宿主原生工具链编译 |
| 旧 Rust SDK | FMOD 2.02.22 + `libfmod ~2.222` 已随 `ext/audio` / `audio` 的 FMOD 模块删除 |

- **支持目标**：macOS arm64、Windows x86_64/arm64、Linux x86_64/arm64、Android arm64/x86_64。
  `fmod.gdextension` 中 iOS/Web 条目已移除（本项目暂无这些导出目标；Web 的 Godot Bus 也不可用）。
- **Android 打包**：`export_presets*.cfg` 的 `gradle_build/use_gradle_build=true`；AAR 由
  `addons/fmod/FmodAndroidExportPlugin.gd` 在导出时带入，GODOT 走 Gradle 构建。旧的
  `pack_fmod` 注入/重签脚本已删除；APK 不压缩内置资源的签名逻辑内聚在 `bundle_resources.py`。
- **本地无 FMOD 凭证**：凭证只需放 GitHub Secrets 供 `prepare-fmod.yml` 使用；本地用 `python3 scripts/prepare_fmod_addon.py --from-github --platform <平台>` 下载并校验 Actions 生成的 addon 制品（仅需 `gh auth login`，GitHub Secret 不可回读）。
- **仍需真机验证**：小米 13 / Android 17 上插件 AAR 的启动、权限、音频焦点与延迟；此前
  记录的 error 28 属于旧 Rust 注入路径，迁移后尚未复测。桌面已通过 `fmod_probe` 与短录。
- **已知限制**：FMOD→Godot 输出固定 stereo（3D 定位仍在 FMOD 内部完成，但不支持 7.1 环绕）；
  听者速度不参与多普勒；`FmodServer.unload_bank` 未绑定，换车会保留旧车 bank 在 Fmod
  缓存（全新 `FmodAudio` 进程无影响）；On Demand 在 Godot 音频线程混音，重场景建议实测
  是否需改回 `Mix Ahead`。

## 验收

```bash
# 扩展与插件冒烟：PASS 要求 -40 < peak < 0 dBFS（peak 来自 Godot Master 总线）
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_RPM=8500 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_CAM=front /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_CAM_Z=60 FMOD_PROBE_DIST=7 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn

# 录制冒烟（窗口模式；当前机器 8 s / 640×360 / chase 约 50 s）
python3 scripts/tools/record_ai_lap.py --car res://bundled/cars/trr_porsche_992_gt3r \
  --track res://bundled/tracks/daytona_2017 --layout roadcourse \
  --max-s 8 --resolution 640x360 --out /tmp/vettura_test_record.mp4 --keep-avi
```

## 坑（迁移后仍成立）

1. **strings bank 必须先加载**：`common.strings.bank → common.bank → 车 bank`，否则插件缓存
   里没有总线路径、`get_bus("bus:/…")` 返回空、设置音量全被静默跳过。
2. **Godot Bus 的 master 不重复**：Godot Master 已在放 `GameSettings.audio/master_volume`，
   `FmodAudio` 不再把 FMOD `master` 乘进 `bus:/`；否则主音量被平方。
3. **mod 车没有路径表**：只能按 GUID 查事件；`FmodServer.check_event_guid()` 先判再取可避免
   无效 GUID 刷错误日志。
4. **`AcCar.read_data_text()`**：`sounds.ini` 可能在 `data.acd` 里，纯 GDScript 读不到加密
   ACD；由 `ext/sim` 的 `AcCar.read_data_text(name)` 解出 lossy UTF-8 文本（GBK 注释安全）。
5. **`get_all_banks` / `unload_bank`**：我们用的 PR #472 插件二进制里 `get_all_banks` 有绑定，
   `unload_bank` 没有；不要写 `FmodServer.unload_bank()`。
6. **`FmodEvent.start()` 返回 void**（不是 Error）：失败只能看 `get_playback_state()`；停止枚举
   是 `FmodEvent.StudioStopMode.IMMEDIATE`、`FmodEvent.StudioPlaybackState.PLAYBACK_STOPPED`。
7. **`peak_db()` 读 Godot 总线**：headless 下 Master 只有 1 个声道，读右声道会越界；且读数
   包含 Godot Master 音量与 FMOD −3 dB 余量，与旧 Rust 的 FMOD 原生电平表不是同一测量点。
