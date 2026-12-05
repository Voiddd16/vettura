# 车模声浪集成

## 结论先行：AC 的 bank 不能用 Studio 播放

AC 的 `sfx/<car_id>.bank` 是 **FEV/Designer 容器**（文件头 `RIFF … FEV `，块里是
`BUS ` / `INST` / `EVNT` / `PMLB`），不是 FMOD Studio 的 bank。实测
`trr_porsche_992_gt3r.bank`：

| 查询 | 结果 |
| --- | --- |
| `Bank::getEventCount()` | 19 |
| `Bank::getBusCount()` | **0** |
| `Bank::getStringCount()` | 0 |
| `System::getBus("bus:/")` | `ERR_EVENT_NOTFOUND (74)` |
| `System::getEvent("event:/…")` | `ERR_EVENT_NOTFOUND (74)`（没有 Master.strings） |
| 按 GUID `create_instance()` + `start()` | `Ok`，状态 `Starting`，几帧后 `invalid handle (30)` |

Studio 的 `bus:/` 混音树和路径表都在 `Master.bank` / `Master.strings.bank` 里，
AC 从不发布这两个文件；它自己的 FMOD Ex event system 直接读 FEV 的 `BUS` 节点。
所以**任何基于 Studio 事件的播放（包括第三方 `FmodEventEmitter3D`）在这类 bank
上都出不了声**，`FmodSystem` 也不再暴露事件接口。

唯一能出声的路径：从 bank 里切出 FSB5，按角色分层，用 Core API 自己混音。

## 版本与链接

| 项目 | 锁定 |
| --- | --- |
| FMOD Engine SDK | **2.02.22**（libfmod crate 最新只到 `2.222.6`） |
| rust 绑定 | `libfmod = "~2.222"` |
| 链接方式 | **动态链接**，SDK 二进制**不入库** |

SDK 由 `scripts/fetch_fmod.py` 拉到 `.cache/fmod/runtime/<os>/`；
`FMOD_SDK_PATH` / `FMOD_CACHE_DIR` 可覆盖。没找到 SDK 时 `vettura-audio` 以
stub 编译：`AudioEngine` API 完整，`start()` 返回 `NotLinked`，
`FmodSystem.is_linked()` 为 `false`，其余子系统照常编译/测试。

> 想升到 FMOD 2.03/2.04 需要自己 fork `libfmod` 重新 bindgen，和听感无关，
> 不要为了"声音不对"去动版本。

## 链路

```text
GUIDs.txt ──► SoundManifest { car_id, bank_path, events }     （只用于诊断）
                    │
                    ▼
Bank 字节 ──► fsb_chunks()            切出 bank 内所有 FSB5
          ──► 临时 .fsb 文件           放在 cache 目录（Android 必须可写）
          ──► System::create_sound()   每条 FSB 一个容器
          ──► classify(name, duration) 角色：idle/on/off/wind/…/one-shot
          ──► ChannelGroup("vettura-car") ──► Limiter(-1 dB) ──► 输出
                 ▲
每帧 ────────────┘  rpm / throttle / speed / gear / slip
```

`AudioEngine::update()` 每帧只做一次：先按车辆状态刷所有 channel 的音量/音高，
再 `System::update()`。

## 混音规则

- **按角色分增益**（引擎 on/off 0.55/0.45、怠速 0.34、风 0.20、胎 0.22、打滑
  0.55、传动 0.07……），总线 `MASTER_GAIN = 2.0`，末端 limiter ceiling **-1 dB**：
  多层叠加不再削波，也不靠把每层压到听不见来防爆。
- **引擎层只混相邻两条采样**，权重是**等功率**（`cos/sin`），不是线性相加，
  避免两条不同录音同响时的梳状/拍频。
- **pitch = rpm / 录制转速**，范围 **0.60–1.60**。AC 的 autopitch 本来就是宽
  范围；之前夹到 0.75–1.20 会让高转"上不去"。
- 录制转速优先级：bank 的 autopitch 根 > `PMLB` 区间中点 > 名字里的
  `6halfK` / `12halfK` / `14Kish` > `low/mid/high` > 均分到怠速..9000。
- **rpm 区间是门控**：`1000..7000` 的采样不会在 8000 rpm 还响；全都不匹配时
  退回全集，不静音。
- 怠速层只在 `idle_ref` 以上 45% 的窗口内淡出，不参与高转混音。
- on/off 之间按油门做等功率交叉：0 = 纯收油录音，1 = 纯给油录音。
- **一次性音效以暂停态创建**，设好 pitch/音量再 `set_paused(false)`：
  否则第一个混音块按 1.0 音量出声，回火就是"啪"一下。
- 车外视角优先车尾（`back`/`rear`）录音，同时有前后两套时排除车头。
- 所有 `set_volume` / `set_pitch` 都**忽略单条失败**：声道被回收时不打断整帧，
  否则剩余层会停在上一帧的音量。

采样分类规则只有一处入口 `roles.rs::classify()`（名字 + 时长），不含车型分支；
`upsh*` / `dwsh*` 这类几十秒的长循环不会被当成换挡一次性音效。

## Godot 侧（`FmodSystem`）

| 方法 | 用途 |
| --- | --- |
| `start(max_channels)` | 启动 FMOD；建议 96（每条循环采样常驻一个 channel） |
| `set_cache_dir(path)` | FSB 解包落点；**Android 必须传 `OS.get_cache_dir()`** |
| `load_car_path(path)` | 定位 bank + 建立混音层 |
| `set_view(cockpit)` | 座舱用 `_int`、车外用 `_ext` 采样 |
| `set_vehicle_state(rpm, throttle, load, speed, gear, slip)` | 每帧推一次 |
| `stop()` | 卸载混音层（换车） |
| `is_linked()` / `is_ready()` / `last_error()` / `fallback_summary()` | 诊断 |

`probes/fmod_probe.tscn` 验证加载与层数；`game/drive.gd` 与 `probes/ai_lap.gd`
是实际接入点（每帧 `set_vehicle_state`，WAV 模式下额外 `step_audio()`）。

## 验收：rpm 台阶 + WAV

```bash
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example fallback_probe -- \
  mods/trr_porsche_992_gt3r /tmp/fb.wav 0.5     # 第三个参数是油门
```

每段 1 秒、rpm 1000→8000 每 1000 一段。用 ffmpeg 逐段量：

```bash
i=0; for rpm in 1000 2000 3000 4000 5000 6000 7000 8000; do
  ffmpeg -hide_banner -nostats -ss $i -t 1 -i /tmp/fb.wav -af astats -f null - 2>&1 \
    | grep -E "Peak level dB|RMS level dB" | sed 's/.*: //' | tr '\n' ' '
  echo " rpm=$rpm"; i=$((i+1));
done
```

2026-12 实测（Porsche 992 GT3R，油门 0.5 / 1.0）：

| rpm | 峰值 (0.5) | RMS (0.5) | 峰值 (1.0) | RMS (1.0) |
| --- | --- | --- | --- | --- |
| 1000 | -10.3 | -23.5 | -9.0 | -22.5 |
| 3000 | -8.8 | -21.6 | -7.5 | -20.2 |
| 5000 | -7.7 | -20.4 | -6.8 | -19.0 |
| 8000 | -6.5 | -18.4 | -6.7 | -15.7 |

验收标准：无削波（`Flat factor = 0`）、相邻段响度差 < 3 dB、没有静音段。

## 已知坑

1. Core API 的 `Channel::set_frequency` 单位是 **Hz**，不是倍率；用 `set_pitch`
   （1.0 = 原速）。
2. 不要在 `Studio::update()` 之后再调 `System::update()`（同一缓冲推两次会断续）；
   现在只用 Core，`update()` 只有一处。
3. `std::env::temp_dir()` 在 Android 沙箱通常不可写：FSB 解包会静默失败 → 整机
   无声。必须 `set_cache_dir(OS.get_cache_dir())`。
4. 一次性音效必须 `play_sound(..., paused=true)` 起播，不能先播再设参数。
5. `get_parameter_description_*` 不会让 handle 失效——之前的判断是 bus 缺失导致
   实例被销毁，误归因到了参数查询上。

## 打包 / 发行

`scripts/pack_fmod.py` 会把 `libfmod*.dylib` / `.so` / `.dll` 复制进导出目录，
GDExtension 的 rpath 带 `@loader_path`、`@loader_path/../Frameworks`（macOS）与
`$ORIGIN`、`$ORIGIN/../lib`（Linux）。Android 的库落在 `lib/<abi>/`，由 bionic
默认搜索路径加载。

Distance Filter 插件现在**不再需要**（不加载 Studio bank），脚本仍会打包，
留着是为了以后可能重新引入 Studio 路径时不用改脚本。
