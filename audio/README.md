# vettura-audio

AC 车模音频：bank 发现 + **FMOD Studio 直接播放**。

AC1 的 `.bank` 就是 FMOD Studio bank。运行时按 AC 自己的方式加载：先 `common.bank`
（master bus + 混音树），再车 bank，事件用 `sfx/GUIDs.txt` 的 GUID 查，每帧转发参数。
音色、分层、交叉淡入全交给 Kunos 的工程。

**不再做**"切 FSB5 自己混音"：那条路要维护一份"哪个采样对应哪个转速"的目录，而
bank 里没有这份目录（`INST` 只给区间与音高根，层怎么叠在 `CTRL`/`CURV` 里，由 FMOD
解），只能猜。历史上一直对不准的就是这部分。

## 模块地图

| 文件 | 职责 |
| --- | --- |
| `guids.rs` | 解析 `sfx/GUIDs.txt`：事件名 ↔ GUID 表 |
| `manifest.rs` | `SoundManifest`：定位 `sfx/<car_id>.bank`、事件表 |
| `sound.rs` | `data/sounds.ini` + `sfx/engine.ini`：打滑/风/胎/回火/车身的混音语义 |
| `runtime.rs` | `AudioEngine` 门面：start / master bank / load / view / state / update |
| `runtime/studio.rs` | **后端**：插件 → master bank → 车 bank、事件实例、参数转发、3D/距离/遮挡、电平表 |
| `examples/studio_probe.rs` | 加载真实 bank，逐 rpm 打印播放状态与峰值；`--dump` 打参数表 |
| `examples/sounds_dump.rs` | 打印 `sounds.ini` / `engine.ini` 原文与解析结果 |
| `error.rs` | `AudioError`（含 `NotLinked`） |

## 链路

```text
GUIDs.txt ──► SoundManifest { car_id, bank_path, events }
                        │
System::create ──► load_plugin(FMOD Distance Filter)
              ──► load_bank(common.bank [+ common.strings.bank])   ← 总线在这里
              ──► load_bank(<car>.bank)                            ← 事件在这里
              ──► getEventByID(GUID) ──► createInstance ──► start
                        ▲
每帧 ───────────────────┘  rpms / throttle / speed / drivetrain_speed / boost / state
```

常驻事件（引擎 ext/int、打滑 ext/int、风、胎、传动、涡轮）加载时就起播，靠参数与
实例音量驱动；一次性事件（回火、换挡、喇叭…）按边沿触发，放完自己停。

## 事件与参数（真实 dump，不是推断）

`studio_probe --dump` 把 bank 里登记的事件逐条回查，打印它**自己声明**的参数范围：

| 事件 | 992 GT3 R | 官方 z4 GT3 |
| --- | --- | --- |
| `engine_ext` | `rpms[0..20000] throttle[0..1] Distance[0..500] Event Cone Angle[0..180]` | 同（`rpms` 上限 16000） |
| `engine_int` | `rpms[0..15000] throttle[0..1]` | 同（16000） |
| `skid_ext/int` | **无参数**（靠实例音量/音高） | 同 |
| `wind` | `speed[0..500] air_pressure[0.8..1.5]` | 同 |
| `wheel` | `speed brake suspension_damage inflation` | 同 |
| `transmission` | `drivetrain_speed[0..350] throttle` | 同 |
| `turbo` | `boost[0..1] bov[0..1] bov_decay[0..10]` | 无该事件（自然吸气） |
| `gear_ext/int` | `state[0..1]`（0 降挡 / 1 升挡） | 同 |
| `backfire_ext` | `throttle Event Cone Angle` | 同 |
| `backfire_int` | `throttle` | 同 |
| `limiter` / `tractioncontrol_*` | `decay[0..1]` | 同 |
| `door` | `state[0..1]` | 同 |
| `bodywork` | `susp_travel_speed[0..1]` | 同 |

后端只设**表里存在**的参数：不同车的参数表不一样，没有就跳过。`rpms` 上限各车不同
（992 车外 20000 / 车内 15000，z4 16000），所以"红线两倍"只是近似，真值在事件里。

## 混音语义来自车模自己的 ini

`SoundConfig` 读 `data/sounds.ini`（打包的 `data.acd` 会先解密）与 `sfx/engine.ini`：

| 段 | 用途 |
| --- | --- |
| `[SKIDS]` | `ENTRY_POINT`（按轮胎载荷门控）、`MIX_VOLUME`、`PITCH_BASE/GAIN` |
| `[WIND]` | `SPEED_GAIN_0/1`、`VOLUME_GAIN`、`PITCH_REFERENCE/GAIN` |
| `[TYRE_ROLLING]` | 同上（对应 `wheel` 事件） |
| `[BACKFIRE]` | `MINRPM/MAXRPM/MAXGAS/TRIGGERGAS`、`VOLUME_IN/OUT` |
| `[BODY_WORK]` | `MIN`、`GAIN` |
| `[ENGINE] POSITION` | `rear` → 引擎声挂在车尾（当前只记录，3D 仍用车体坐标） |
| `engine.ini [HEADER]` | `MIX_VOLUME`（车外 1.0 / 车内 0.75）作为引擎实例电平 |

992 的实际值：`[SKIDS] MIX_VOLUME=0.65`、`[WIND] VOLUME_GAIN=0.70 / SPEED_GAIN_1=0`、
`[BACKFIRE] MINRPM=6500 / MAXRPM=12000`。

## 增益（gain staging）

AC 的逐总线电平在 `system/audio.ini [LEVELS]`，不随车模分发，本机也没有。所以先给
`bus:/` 一个固定余量 `DEFAULT_MASTER_GAIN_DB = -3 dB`（`VETTURA_AUDIO_GAIN_DB` 可覆盖），
把实测削波压回去：

| 场景 | 峰值 |
| --- | --- |
| 原始（总线 0 dB，992 `engine_ext` 8000 rpm） | **+1.9 dBFS**（削波） |
| Studio 直通 + `bus:/` −3 dB（`fmod_probe` 8500 rpm） | **−6.5 dBFS** |

验收线：`fmod_probe` 要求 `-40 < peak < 0 dBFS`。

## 版本与链接

| 项目 | 锁定 |
| --- | --- |
| FMOD Engine SDK | **2.02.22**（`libfmod ~2.222`） |
| 链接 | **动态链接**，SDK 二进制**不入库** |

`scripts/fetch_fmod.py` 把 SDK 拉到 `.cache/fmod/`；没找到时 `vettura-audio` 以 stub
编译：API 完整、`start()` 返回 `NotLinked`、`FmodSystem.is_linked()` 为 `false`。

## 无 SDK 也能编译

```bash
cd scripts && python3 fetch_fmod.py
cargo build --manifest-path ext/audio/Cargo.toml --features fmod
```

## 边界（不放入）

- 音频解码与混音（FMOD 负责）；这里只做加载、查事件、转发参数；
- Godot 节点封装（`ext/audio/src/fmod_system.rs`）；
- 车目录结构（`assets/`）。

## 验证

```bash
cargo test --manifest-path audio/Cargo.toml --features fmod

# 真实 bank：逐 rpm 播放状态 + 峰值，`--dump` 打事件参数表
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example studio_probe -- \
  mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank \
  bundled/audio/common.bank bundled/audio/common.strings.bank engine_ext \
  .cache/fmod/runtime/macos/libfmod_distance_filter.dylib --dump

# Godot 侧：起播 + 峰值验收（-40 < peak < 0 dBFS）
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_RPM=8500 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
FMOD_PROBE_CAM=front /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn   # 车体遮挡
FMOD_PROBE_CAM_Z=60 FMOD_PROBE_DIST=7 /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
```

细节与实测数据见 [`docs/audio.md`](../docs/audio.md)；bank 格式的逆向结论留在
[`docs/audio-references.md`](../docs/audio-references.md)（运行时已不使用）。
