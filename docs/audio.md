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

### AC EVO 是另一套（官方文档已确认）

[AC EVO 音频模组管线](https://wiki.acmods.cn/evo/car/audio/)（FMOD Studio 2.03.13）
给的是 `master_bank.bank` + `master_bank.strings.bank` 两个文件，事件在编辑器里
按**类型**绑定（`EngineInt` / `EngineExt` …，事件名自由，官方例子叫
`engine_int_ks_modded_car`）。所以：

- **格式**：EVO = Studio bank（`*.strings.bank` 是配套的字符串表）；AC1 = 单个
  FEV 容器。`SoundManifest::discover()` 会检查文件头 `RIFF….FEV `，不是就直接报
  `UnsupportedBank`（同目录有 `*.strings.bank` 时提示"AC EVO / FMOD Studio 布局"），
  而不是静默没声音。
- **绑定方式**：两边都是"按事件**类型**绑，事件名自由"，所以 `event_guid_for_type()`
  接受 `engine_ext` / `engine_ext_xxx` / `xxx_engine_ext` 三种写法，不再要求名字
  完全相等。
- 本文档其余部分（PMLB、FSB5、混音规则、录制转速）只适用于 **AC1 的 FEV bank**；
  EVO 的 bank 还没解析，要支持得另写 Studio bank 的读取（事件/参数/自动化都在
  Studio 自己的元数据里，跟 FEV 的 `PMLB` 完全不是一回事）。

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

引擎层**按 bank 的事件参数表**建，不再按采样名猜 idle/on/off：

- `PMLB` 表头就是挂钩：`0x00` 参数 GUID、`0x20` **事件 GUID**、`0x34` 起是
  「乐器 GUID + start + length」。所以 `engine_ext` 与 `engine_int` **各有一套采样**，
  `set_view()` 是切换整套层，而不是筛掉带 `_int` 后缀的采样名
  （这个车的车内采样根本不用 `_int` 命名）。
- 每层 = 表里的一条（子采样 + rpm 区间）；同一采样占多个 layer 槽
  （`idle`×5 / `decel_rear`×3）时按子采样归并、区间取并集。
- **同一次录音的多个麦克风副本只留一条**：`engine_ext` 的 18 个槽里有
  `acc_front` / `acc_rear_3` / `acc_rear_far3` 这种"同一段演奏、不同话筒"的三胞胎，
  区间完全一样。两条一起播就是两个差几个百分点的基频同时响（实测 334 Hz +
  351 Hz），听感是拍频和变薄。合并规则：同 `layer_base`（去掉 front/rear/far/
  视角/编号）内部按 `mic_rank`（车尾近麦 → 车尾远麦 → 车头 → 未标注）保留最靠前
  的那条，再用它吞掉同 base 更窄的副本。只删副本，不跨 base 合并 —— `on_low`
  与 `on_high` 这种真正不同的层不会被误伤。
- **覆盖权重**：区间内 1.0，区间**外**两侧各 120–300 rpm 线性淡出。淡出必须朝外：
  朝内的话相邻两层的交界点（A 的 end == B 的 start）会同时变 0，实测整段掉 5 dB。
- `engine_int` 的 `throttle` 表把 `onthrottle` 挂在 **0.2–1.0** 上 → 给油层随油门淡入、
  收油层（`decel`）常驻。AC 的原始设计**不是** on/off 互斥交叉；旧代码在
  `throttle=0.5` 时把两层各压一半，正好把车外引擎压薄。
- `upsh*` / `dwsh*` 是 `rpms` 表里的**换挡过渡层**：只在换挡后 14 帧内发声，
  且**必须和换挡方向一致**（`upsh*` 只在上挡响、`dwsh*` 只在下挡响）。过渡层是
  瞬态，所以只吃"方向 + 包络"，**不吃 rpm 区间** —— `upsh*` 录的是 5200–7400，
  但 8600 升挡时同样要响。方向判定是全链路唯一保留的采样名判定（FEV 里没有
  单独开关，`BEFB`/`LCNT` 那层还没解）。
  这条曾经缺失，导致**升挡时响的全是 `dwsh*`**（降挡摩擦声，听起来像打滑）：
  采样表里 `upsh*` 与 `acc*` 同挂 7000–9000 附近，方向一错就正好顶替了本该响的那条。
- 同一 rpm 覆盖多层时**等功率归一**（`1/√Σw²`），再乘 `GAIN_ENGINE` 与转速增益
  `0.55 + 0.45 × (rpm−900)/7600`；车外视角有车尾麦时丢掉车头麦（避免梳状滤波）。
- **录制转速**按层的类型分三种取法：
  - 区间锚在 0（怠速录音 `0..1200`）→ **上界**：取中点 600 会让怠速永远 1.6 倍速；
  - 下界 ≥ 4000 的高转层（`acc_*` 7000–9000、`dwsh_*` 6800–9000）→ **下界**：
    这些是低转录、靠变调拉到高转的层。取中点会让 pitch 在 7000–9000 停在 1.0
    附近，**转速拉高音调不动**，升挡也就听不出掉音；
  - 其余跨中低转的宽带层（`decel` 1000–7000）→ **中点**（实测验证：4000 与录音
    基频推算一致）。
- 实测（`fallback_probe` 的 rpm 台阶，主峰 Hz，括号内为 6 缸理论 rpm/20）：

  | rpm | 1000 | 2000 | 3000 | 4000 | 5000 | 6000 | 7000 | 8000 |
  |---|---|---|---|---|---|---|---|---|
  | 改前 | 69 | 102 | 147 | 198 | 247 | 298 | 271 | 305 |
  | 改后 | 69 | 102 | 147 | 198 | 247 | 298 | 309 | 351 |
  | 理论 | 50 | 100 | 150 | 200 | 250 | 300 | 350 | 400 |

  6000 以下误差 <2%，7000 以上仍偏低约 12%（`acc` 层真实录制转速比它的区间下界
  还低约 12%），但已经是单调上行；换挡掉音从「听不出」变成 8600→6200 掉 2.5 个
  半音（370 → 320 Hz，理论 5 个半音）。
- 这个 bank **没有任何音高自动化**：89 组 `CTRL`/`CURV` 全是音量曲线（y 只有 0/1
  或 dB），`INST` 也没有 autopitch 根。所以 rpm→pitch 是我们自己在算，上面三条
  就是全部依据。要更准只能做每车标定：把每条层单独按 pitch 1.0 渲染、测基频，
  反推录制转速存成 `<car>.pitch.toml`，运行时读到就用（见"待办"）。
- pitch 夹 **0.32–1.60**（`decel` 一条覆盖 1000–7200，低转需要 0.24 才算物理正确）。
- 没有事件参数表的老 bank（或 `VETTURA_AUDIO_LEGACY=1`）退回旧路径：按名字分
  idle/on/off 三层 + 等功率 on/off 交叉。

非引擎层（风/胎/打滑/涡轮/传动）仍按角色分增益（风 0.20、胎 0.22、打滑 0.55、
传动 0.07……），车辆总线 `MASTER_GAIN = 1.5`（+3.5 dB）。limiter（ceiling **-1 dB**）
挂在 **master channel group** 上而不是车辆总线：挂在车辆总线上时，group 音量会在
限幅之后再把信号抬 6 dB，实测拉转整段顶到 0 dBFS 削波。
一次性音效**暂停态起播**，设好 pitch/音量再放，回火不会"啪"一下。
换挡的一次性音效本身是**纯低频的机械闷响**（`gearup` 45 Hz / `gearupEXT` 51 Hz，
1 kHz 以上低 36 dB），所以每次换挡峰值会被它顶一下，这是素材特性，不是层叠问题。
所有 `set_volume` / `set_pitch` 都**忽略单条失败**：声道被回收时不打断整帧。

采样分类规则只剩一处入口 `roles.rs::classify()`，现在只服务**没有参数表的容器
事件**（回火 / 打滑 / 涡轮 / 喇叭 —— 这 20 条在 bank 里只挂容器乐器，成员列表
还没解析出来）。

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
