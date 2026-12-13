# 车模声浪集成

> 分阶段方案与验收标准见 [`plans/audio-pipeline.md`](plans/audio-pipeline.md)。
> 本文档只描述**当前实现**与格式事实。

## 结论先行：直接把 bank 交给 Studio

AC1 的音频运行时是 **FMOD Studio 1.08.12**，`sfx/<car_id>.bank` 就是一份 Studio bank
（容器 `RIFF …. FEV `，Studio 与已停产的 Designer 共用这个 form type）。所以正确的
播放方式不是"拆开自己混"，而是**按 AC 的方式加载**：

1. `load_plugin(FMOD Distance Filter)` —— 车 bank 里写着这个 DSP，缺了会以
   `ERR_PLUGIN_MISSING` 加载失败；
2. `load_bank(common.bank)` —— master bus 与混音树在这里。只加载车 bank 时
   `getBusCount() == 0`，事件能建实例但 `start()` 几帧后失效（`invalid handle 30`）；
3. `load_bank(<car>.bank)` —— 事件本体；
4. `getEventByID(GUIDs.txt 的 GUID)` → `createInstance` → 每帧 `setParameterByName`。

`common.strings.bank` 是可选的：它只登记**官方车**的事件路径，mod 车按 GUID 查事件，
不需要路径表（`getEvent(path)` 在 992 上返回 74，在 z4 上命中）。

### 为什么放弃了"切 FSB5 自己混"

那条路走了很久，卡点始终是同一类：**bank 里没有"哪个采样在哪个转速"的目录**。

- `INST` 只给 rpm 区间与 autopitch 根；
- 层怎么叠、交叉多宽、给油层权重多少，全在 `CTRL`/`CURV` 的自动化曲线里，由 FMOD 解释；
- 992 这个 bank 的 89 组 `CTRL`/`CURV` 全是音量曲线（y 只有 0/1 或 dB），**没有任何音高
  自动化**，所以 rpm→pitch 只能靠我们自己推。

结果就是"中低转对上了、高转偏一个八度"，而且每换一辆车都要重新标定一次。这些细节
逆向结论保留在 [`audio-references.md`](audio-references.md)，运行时不再使用。

## 链路

```text
GUIDs.txt ──► SoundManifest { car_id, bank_path, events }
                        │
Studio::create ──► initialize(max_channels)
               ──► load_plugin(Distance Filter)
               ──► load_bank(common.bank [+ common.strings.bank])  ← bus:/ 在这里
               ──► load_bank(<car>.bank)                           ← 19 个事件在这里
               ──► 每个常驻事件 createInstance + start
                        ▲
每帧 ───────────────────┘  rpms / throttle / speed / drivetrain_speed / boost / state
```

`AudioEngine::update()` 每帧做三件事：回收放完的一次性实例 → 推常驻事件参数与音量 →
`Studio::update()`。**不要再调 `System::update()`**（同一缓冲推两次会断续）。

## 事件与参数（真实 dump）

`studio_probe --dump` 会加载三份 bank 后逐条回查 `GUIDs.txt` 里的事件，打印它**自己
声明**的参数范围。992 GT3 R：

| 事件 | 参数 |
| --- | --- |
| `engine_ext` | `throttle[0..1] rpms[0..20000]` + **内置** `Event Cone Angle[0..180] Distance[0..500]` |
| `engine_int` | `rpms[0..15000] throttle[0..1]` |
| `skid_ext` / `skid_int` | **无**（AC 用实例音量/音高控制，不给参数） |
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

官方 z4 除了没有 `turbo`（自然吸气）之外与 992 相同，`rpms` 上限 16000。

带 `(内置)` 的是 Studio 的**只读参数**（`FMOD_STUDIO_PARAMETER_READONLY`）：由 3D 属性
算出来，`setParameterValue` 会被拒。后端收参数表时就把它们剔掉，只转发可写的那几个。

**`rpms` 上限各车不同**（992 车外 20000 / 车内 15000，z4 16000）——"红线两倍"只是近似，
真值就在事件参数里，所以后端不再自造 15000 外推。

## 后端怎么用这些参数

常驻事件在加载时建实例并起播，之后每帧：

| 事件 | 驱动 |
| --- | --- |
| `engine_ext/int` | `rpms`、`throttle`；按视角切电平，车外那条再乘车体遮挡 |
| `skid_ext/int` | 无参数 → 实例音量 = `MIX_VOLUME × slip × 载荷门控`，音高 `PITCH_BASE + PITCH_GAIN × 速度` |
| `wind` | `speed`、`air_pressure`（标准大气 1.2102）；音量 `SPEED_GAIN_0·v + SPEED_GAIN_1·v²` |
| `wheel` | `speed`、`brake`（真实刹车踏板）；音量同 `[TYRE_ROLLING]` 公式 |
| `transmission` | `drivetrain_speed`、`throttle` |
| `turbo` | `boost = clamp(turbo_bar / MAX_BOOST)`（`engine.ini [TURBO_n]`；没写就按 1.5 bar）|

一次性事件按边沿触发：挡位变化 → `gear_ext/int` 的 `state`（1 升 0 降）；油门从
`TRIGGERGAS` 掉到 `MAXGAS` 以下且 rpm 在 `[MINRPM, MAXRPM]` → `backfire_ext/int`；
`rpm >= 断油转速` → `limiter`（每 120 ms 重触发一次，模拟限转的"连续弹"，红线由
`set_redline_rpm` 从车辆 spec 传入）。喇叭/车门这类由游戏侧决定时机的，用
`FmodSystem.trigger_event("horn")`。

`sounds.ini` 与 `engine.ini` 的解析在 [`sound.rs`](../audio/src/sound.rs)，字段含义见该
文件的表；缺字段用官方默认值。

## 空间化：距离 / 锥角 / 遮挡

三者都靠 **3D 属性**驱动，不再手设参数（`Distance` 与 `Event Cone Angle` 是内置参
数，手设无效）：

| 项 | 怎么给 | 落在哪 |
| --- | --- | --- |
| 距离衰减 | 车 / 相机位置 + `distance_scale` | `System::set3DSettings(1, 1, rolloff)`；**越大衰减越快**（1.0 默认，60 m 处 7.0 直接静音） |
| 锥角 | 实例 + 监听者的 `forward` / `up` | Studio 自己算 `Event Cone Angle` |
| 多普勒 | 车 / 相机的速度 | 位置差 / 时间差每帧估，卡顿帧记 0 |
| 遮挡 | 车体近似盒 + `set_occlusion` | 音量乘 `(1 - 遮挡)`，与 AC 的 `(1 - direct) × base` 同义 |

引擎声的挂点（AC 的 `computeTransforms`）：

- 车外：车心沿车头方向 **±2.4 m**（保险杠外），方向由 `[ENGINE] POSITION` 决定
  （`rear` = 朝车尾）；
- 座舱：听者前 / 后 **0.5 m**；
- 风噪 / 胎噪 / 传动 / 打滑：车心。

**遮挡分两层**（AC 用 FMOD 几何 `getGeometryOcclusion`，我们不上传几何，用两条替代）：

1. **环境遮挡（真实）**：`WorldBody.occlusion(from, to, vehicle)` 走 Jolt 射线
   （`World::occlusion_between`，`cast_ray` + `exclude_body` 排除被听的车），命中赛道/
   护栏/别的车就返回 1。`drive.gd` 每帧车外机位查一次，命中按 0.7 传给
   `set_occlusion()`（约 −10 dB）。
2. **车体自遮挡（近似）**：4.4 × 1.9 × 1.1 m 的盒子，听者与挂点的连线穿过盒子就算
   挡住，强度 0.55（`VETTURA_AUDIO_BODY_OCCLUSION` 可改，设 0 关掉）。挂点本来就在
   车身里（风噪/胎噪）或听者本来就在车里（座舱）时不判。

实测（992，8 m 处）：车尾视角 −7.1 dBFS，车头视角（被车体挡住）−13.2 dBFS，关掉
遮挡回到 −6.3 dBFS。现有的座舱 / 机盖 / 车后三个机位都在盒内或盒后，所以这层遮挡
只在外部前视（TV / 回放）时生效；要看效果用 `FMOD_PROBE_CAM=front`。

距离：60 m + rolloff 7 直接静音（`-inf`），同一位置 rolloff 1 是 −22 dBFS——`distance_scale`
确实进了 FMOD，不是摆设。

## 增益（gain staging）

AC 的逐总线电平在 `system/audio.ini [LEVELS]`，不随车模分发，本机也没有。当前做法：

- `bus:/` 固定 **−3 dB**（`DEFAULT_MASTER_GAIN_DB`，`VETTURA_AUDIO_GAIN_DB` 可覆盖）；
- 引擎实例电平乘 `engine.ini [HEADER] MIX_VOLUME`（车外 1.0 / 车内 0.75）；
- `fmod_probe` 用 master 电平表验收：`-40 < peak < 0 dBFS`。

实测（992 GT3 R）：

| 场景 | 峰值 |
| --- | --- |
| 原始总线 0 dB，`engine_ext` 8000 rpm | +1.9 dBFS（削波） |
| 直通 + `bus:/` −3 dB，8500 rpm | **−6.5 dBFS** |
| 直通 + `bus:/` −3 dB，6000 rpm | −5.6 dBFS |

拿到真实 `audio.ini` 后应把固定余量换成逐总线读数，`VETTURA_AUDIO_GAIN_DB` 就是为
这一步留的临时旋钮。

## 版本与链接

| 项目 | 锁定 |
| --- | --- |
| FMOD Engine SDK | **2.02.22**（libfmod crate 最新只到 `2.222.6`） |
| rust 绑定 | `libfmod = "~2.222"` |
| 链接方式 | **动态链接**，SDK 二进制**不入库** |

SDK 由 `scripts/fetch_fmod.py` 拉到 `.cache/fmod/runtime/<os>/`；
`FMOD_SDK_PATH` / `FMOD_CACHE_DIR` 可覆盖。没找到 SDK 时 `vettura-audio` 以 stub 编译：
`AudioEngine` API 完整，`start()` 返回 `NotLinked`，`FmodSystem.is_linked()` 为 `false`。

> 想升到 FMOD 2.03/2.04 需要自己 fork `libfmod` 重新 bindgen，和听感无关，
> 不要为了"声音不对"去动版本。

## 资源放哪

| 文件 | 位置 | 说明 |
| --- | --- | --- |
| `common.bank` | `bundled/audio/` | master bus + 混音树（43.8 MB，FEV `0x50`） |
| `common.strings.bank` | `bundled/audio/` | 官方车路径表，可选 |
| `GUIDs.txt` | 随车模 `sfx/` | 事件 GUID 表（每辆车自带） |

`bundled/` 的内容不入库、`--no-bundle` 出包不带；内置资源运行时落到
`user://mods/bundled/audio/`，`FmodSystem.use_bundled_master_bank()` 会先找它，再退回
`res://bundled/audio/`，最后是 `.cache/ac/sfx/`（开发机）。

## Godot 侧（`FmodSystem`）

| 方法 | 用途 |
| --- | --- |
| `start(max_channels)` | 启动 Studio；默认 96 |
| `use_bundled_master_bank()` | 指向内置 `common.bank`；找不到返回 `false` |
| `set_master_bank(path)` | 显式指定 `common.bank` |
| `load_car_path(path)` | 加载车 bank + 建常驻实例 |
| `set_view(cockpit)` | 座舱用 `_int`、车外用 `_ext` |
| `set_vehicle_state(dict)` | 每帧一次；键见下，缺键沿用上一帧 |
| `set_volume(group, 0..1)` | 音量分组：`master` / `engine` / `tyres` / `effects` |
| `start_event(name)` / `stop_event(name)` | 按住播放（喇叭）：按下起、松开停 |
| `set_paused(bool)` | 暂停整条 `bus:/`（设置页、切后台） |
| `set_spatial(car: Transform3D, listener: Transform3D, distance_scale)` | 车 / 相机的位姿（朝向要一起给） |
| `set_occlusion(0..1)` | 额外的直达声遮挡（环境遮挡由 `WorldBody.occlusion` 提供） |
| `set_redline_rpm(rpm)` | 断油转速，驱动 `limiter` 事件 |
| `trigger_event(name)` | 一次性事件（喇叭/车门） |
| `stop()` | 卸载（换车） |
| `is_linked()` / `is_ready()` / `last_error()` / `summary()` / `peak_db()` | 诊断 |

`set_vehicle_state` 的键（都可省略，缺键沿用上一帧，所以可以只推变化的量）：

| 键 | 单位 / 范围 | 说明 |
| --- | --- | --- |
| `rpm` / `throttle` / `load` | rpm / 0..1 / 0..1 | 转速、油门、发动机负载 |
| `speed` | **km/h** | 对应事件参数 `speed` / `drivetrain_speed`（`[0..500]` / `[0..350]`） |
| `gear` | `-1` 倒挡、`0` 空挡、`1..` 前进挡 | 换挡事件的边沿判定 |
| `slip` | 弧度 | 四轮最大侧偏角 |
| `brake` | 0..1 | `wheel` 事件的刹车啸叫 |
| `tyre_load` | 归一化，`1.0` = 静态单角载荷 | `[SKIDS] ENTRY_POINT` 判的就是它 |
| `turbo_bar` | bar | `0` = 无涡轮，退回"油门 × 转速"近似 |

> 注意 `speed` 走 km/h，而音量曲线里的 `SPEED_GAIN_*` 用 **m/s**——两者不是同一个量，
> 别把 `params.speed` 直接拿去做曲线（`SoundConfig::wind_volume` 内部会换算）。

`probes/fmod_probe.tscn` 是冒烟：起播 + 半秒后量峰值。`game/drive.gd` 与
`probes/ai_lap.gd` 是实际接入点（每帧 `set_vehicle_state`，WAV 模式下额外 `step_audio()`）。

## 前端接线

| 入口 | 行为 |
| --- | --- |
| 设置 → 音频 | 四档滑杆：主音量（`audio/master_volume`，同时作用于 Godot 总线）+ 引擎 / 胎噪 / 特效（`engine_volume` / `tyres_volume` / `effects_volume`）。改一项 → `GameSettings.changed` → 驾驶/展厅的 `set_volume()` → FMOD 总线组 |
| 喇叭 | `game_horn`（H / 手柄 R3）按住 → `start_event("horn")`，松开 `stop_event("horn")`；开设置、离开场景时主动松开，避免卡住 |
| 暂停 | 打开设置（`get_tree().paused = true`）时 FMOD 不会自己停，显式 `set_paused(true)`；关闭恢复 |
| 切后台 | `NOTIFICATION_APPLICATION_FOCUS_OUT/IN` 暂停/恢复总线 |
| 展厅（`main.tscn`） | 加载车模时同步启动音频，怠速 1200 rpm，踩油门（触屏/键盘）拉到 6200；换涂装不重复加载 bank |
| 录视频 | `VETTURA_AUDIO_WAV=<path>` 把输出切成 `WavWriterNrt`，DSP buffer 设成 1/60 s；GDScript 每帧 `step_audio()` 推进一帧，WAV 长度与仿真/视频长度天然一致。`scripts/record_ai_lap.py` 用它混流出带声 mp4 |

音量分组落到哪些总线（名字来自 `common.bank` 的 23 条）：

| 组 | 总线 |
| --- | --- |
| `master` | `bus:/`（并乘固定 −3 dB 余量） |
| `engine` | `grp_engine_ext/int`、`grp_gear_ext/int`、`grp_transmission`、`grp_turbo`、`grp_limiter` |
| `tyres` | `grp_skid_ext/int`、`grp_wheel_open/closed`、`grp_surfaces` |
| `effects` | `grp_backfire_ext/int`、`grp_horn`、`grp_door`、`grp_bodywork`、`grp_collisions`、`grp_tractioncontrol_ext/int` |

## 验收

```bash
# Godot 侧（需 --features fmod + 真车）：PASS 要求 -40 < peak < 0 dBFS
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_RPM=8500 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_CAM=front /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn   # 车体遮挡
FMOD_PROBE_CAM_Z=60 FMOD_PROBE_DIST=7 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn   # 距离衰减

# 事件参数表 / 总线表（真实 dump）
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example studio_probe -- \
  mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank \
  bundled/audio/common.bank bundled/audio/common.strings.bank engine_ext \
  .cache/fmod/runtime/macos/libfmod_distance_filter.dylib --dump
```

## 已知边界

- **一次性事件的成员表不需要了**：`event → 乐器` 那一跳原本是自混音路线的缺口，
  Studio 直接播事件，绕开它。
- **Android 未验证**：`libfmod_distance_filter.so` 在 APK 里由 `pack_fmod.py` 注入，
  但没跑过真机；插件加载失败时车 bank 会报 54。
- **遮挡只有"通视 / 挡住"两档**：Jolt 射线没有材质信息，命中就按 0.7（−10 dB），
  不分混凝土墙和铁丝网；车体自遮挡仍是近似盒。
- **`turbo` 的 `bov` / `bov_decay` 没接**：AC 的 `bov` 来自物理帧（`turbo_bov`），
  我们只有 `turbo_bar`，凭空造一个"收油就放气"会变成猜，所以先留默认值。
- **`engine.ini` 的 `DISTANCE_SCALE` 故意没用**：它是车模数据，但语义是"衰减多陡"，
  实测 60 m 处 ×6 基本静音；我们只有玩家自己一辆车、最近的机位 6 m，跟随它只会让
  外部机位莫名变小声，所以 `distance_scale` 仍由调用方按机位给。
- **车模之间的响度仍有差**：`bus:/` 是全局的，R8 的采样母带比 992 响约 7 dB；要拉平得
  逐车标定或读 `INST` 的乐器音量（Studio 路线下由 bank 自己带，实测 992 全 0 dB、
  R8 有 −6/−3 dB，所以差异已经比自混音小）。

## 打包 / 发行

`scripts/audio/pack_fmod.py` 把 `libfmod*.dylib` / `.so` / `.dll` 与
`libfmod_distance_filter.*` 复制进导出目录：GDExtension 的 rpath 带 `@loader_path`、
`@loader_path/../Frameworks`（macOS）与 `$ORIGIN`、`$ORIGIN/../lib`（Linux）；Android 的
库落在 `lib/<abi>/`。**Distance Filter 现在是必需项**——缺了它车 bank 直接加载失败。

发行还需署名：

> FMOD is a trademark of Firelight Technologies Pty Ltd. FMOD Sound System,
> copyright Firelight Technologies Pty Ltd.

## 坑（都是实测踩出来的）

1. **插件顺序**：`initialize → load_plugin → common.bank → 车 bank`。插件放在 bank 之后
   加载不会补，车 bank 已经失败了。
2. **mod 车没有路径表**：`getEvent("event:/cars/.../engine_ext")` 返回 74，只能走 GUID。
   官方车（z4）两种都行。
3. **`set_metering_enabled` 要 input + output 都开**，只开 input 时 `peaklevel` 恒为 0，
   会被误判成"没出声"。
4. **实例音量是线性倍率**，不是 dB；`mix_volume` 直接乘。
5. **`get_parameter_description_*` 不会让 handle 失效**——之前在自混音路线上的判断是
   把 bus 缺失误归因到了参数查询上。
