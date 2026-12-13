# vettura-audio

AC 车模音频：bank 发现 + **FSB5 采样分层混音**。

AC1 用的是 **FMOD Studio 1.08.12**，`.bank` 是 Studio bank，容器是 `RIFF….FEV `；
没有配套的 `common.bank` / `common.strings.bank` 时拿不到 master bus（实测
`Bank::getBusCount() == 0`，事件实例几帧后变 invalid），Studio 事件在这类 bank
上永远无声。所以这一层不走 Studio：切出 bank 内嵌的 FSB5，按采样名分配角色，
用 Core API 的 channel 自己混音。

## 模块地图

| 文件 | 职责 |
| --- | --- |
| `guids.rs` | 解析 `sfx/GUIDs.txt`：事件名 ↔ GUID 表（诊断用） |
| `manifest.rs` | `SoundManifest`：定位 `sfx/<car_id>.bank` |
| `bank.rs` | 只读解析 `PRMB` / `PMLB` / `WAIB` / `WAV ` / `INST`：子采样 → rpm 区间与 autopitch 根 |
| `runtime.rs` | `AudioEngine` 门面：start / load / set_view / set_vehicle_state / update |
| `runtime/engine.rs` | **混音器**：FSB 解包、ChannelGroup + Limiter、等功率交叉、一次性音效 |
| `runtime/roles.rs` | 采样分类（名字 + 时长 → 角色），不含车型分支，带单测 |
| `examples/fallback_probe.rs` | rpm 台阶渲染 WAV，配合 ffmpeg 量峰值/RMS |
| `examples/bank_roots.rs` | 不需要 SDK：打印真实 bank 的逐采样 rpm 区间 |
| `examples/fsb_dump.rs` | 需要 SDK：逐子采样打印名字 / 时长 / 采样率 / rpm 区间（"这辆车有哪些声音"） |
| `examples/sample_render.rs` | 需要 SDK：把每条子采样渲染成 WAV，用来单听某一条或量基频 |
| `error.rs` | `AudioError`（含 `NotLinked`） |

## 路线图

分阶段方案（P1 数据化 → P2 音高标定 → P3 空间化 → P4 可选 Studio backend）与
验收阈值见 [`docs/plans/audio-pipeline.md`](../docs/plans/audio-pipeline.md)。

## 混音要点

- **引擎层来自 bank 的事件参数表**（`PMLB` 表头 `0x20` 就是事件 GUID）：
  `engine_ext` / `engine_int` 各一套采样，`set_view()` 切换整套，不再按 `_ext`/`_int` 名字筛；
- 覆盖权重按 rpm 区间算，**区间外**朝外淡出 `CROSSFADE_RANGE/2`（车外 250 / 车内 200，
  来自 `sfx/engine.ini`；朝内淡出会让交界处塌掉）；
- 给油层权重 `((throttle−low)/(high−low))^GAMMA`（官方 0.5，开方）；车内电平乘
  `MIX_VOLUME=0.75`；
- `engine_int` 的 `throttle` 表把 `onthrottle` 挂在 0.2–1.0 → 给油层随油门淡入、收油层常驻
  （不是 on/off 互斥交叉）；
- `upsh*`/`dwsh*` 是换挡过渡层：只在换挡窗口内、且**方向一致**时响
  （升挡只响 `upsh*`，降挡只响 `dwsh*`）；过渡层是瞬态，不吃 rpm 区间；
- **同一次录音的多麦克风副本只留一条**（`acc_rear_3` / `acc_rear_far3` / `acc_front`
  区间相同）：两条一起播等于两个差几个百分点的基频同时响，听感是拍频 + 变薄；
- 同一 rpm 多层覆盖时等功率归一，再乘转速增益；车外视角有车尾麦就丢车头麦；
- 录制转速：区间锚在 0 取上界、下界 ≥4000 的高转层取下界、其余取中点；
  pitch 夹 0.32–4.00（R8 V10 的高转层需要 2.63 倍，夹 1.6 会让主频砍半）；
- 采样 → 车辆总线 `ChannelGroup("vettura-car")`（×1.5）→ master 上的 `Limiter(-1 dB)`；
  limiter 不能挂在车辆总线上（group 音量在限幅之后生效，会再抬 6 dB 直接削波）；
- 一次性音效**暂停态起播**，设好参数再放；单条 channel 操作失败不打断整帧。

没有事件参数表的老 bank 退回"按名字分三层 + on/off 交叉"，可用
`VETTURA_AUDIO_LEGACY=1` 强制走这条路径做听感对照。

细节与实测数据见 [`docs/audio.md`](../docs/audio.md)。

## 版本与兼容

- 锁定 FMOD Engine SDK **2.02.22**（`libfmod ~2.222`，crate 最新只到 2.222.6）；
- 只动态链接，SDK 二进制不入库：`scripts/fetch_fmod.py` 拉到 `.cache/fmod/`。

## 无 SDK 也能编译

没找到本地 SDK 时，build.rs 输出 `fmod_sdk_missing`：`AudioEngine` API 完整保留，
`start()` 返回 `AudioError::NotLinked`。因此默认构建在任何机器都能编译/测试。

```bash
cd scripts && python3 fetch_fmod.py                    # 拉 SDK（一次性）
cargo build --manifest-path ext/audio/Cargo.toml --features fmod
```

APK 发行包默认**不含** FMOD 动态库（`scripts/pack_fmod.py` 负责打进导出目录）。

## 边界（不放入）

- 音频解码与最终混音（FMOD 负责）；Rust 只切 FSB5、按角色设音量/音高；
- Godot 节点封装（`ext/audio/src/fmod_system.rs` 的 `FmodSystem`）；
- 车目录结构（`assets/`）。

## 验证

```bash
cargo test --manifest-path audio/Cargo.toml
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example fallback_probe -- \
  "mods/trr_porsche_992_gt3r" /tmp/fallback.wav 0.5      # 需 SDK + mods/ 真车
godot --headless --path . res://probes/fmod_probe.tscn   # 需 --features fmod + 真车
cargo run -q --manifest-path audio/Cargo.toml --example bank_roots -- \
  "mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank"    # 区间表（无 SDK）
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example fsb_dump -- \
  "mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank"    # 采样清单（需 SDK）
```
