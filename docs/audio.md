# 车模声浪集成

> 分阶段方案与验收标准见 [`plans/audio-pipeline.md`](plans/audio-pipeline.md)。
> 本文档只描述**当前实现**与格式事实。

## 结论先行：AC1 是 FMOD Studio，但只给车 bank 不够

AC1 的音频运行时是 **FMOD Studio 1.08.12**（2014-06 官方公告改用 Studio；v1.9
changelog 写明 "Fmod updated to 1.08.12"）。`sfx/<car_id>.bank` 就是一份
**Studio bank** —— 容器同样是 `RIFF …. FEV `，Studio 与已停产的 Designer 共用这个
form type，所以"看到 FEV 就说是 Designer"是错的。

实测 992 这个 mod 的 bank：

| 事实 | 值 |
| --- | --- |
| 容器 | `RIFF` + size + `FEV ` |
| `FMT` | **`0x50`**（vgmstream 记作 2017 年的格式版本，比 AC1 自带的 1.08.12 新；说明这个 mod 不是用 1.08.12 构建的） |
| 顶层块 | `LIST`（内含 `BNKI` 与一堆事件 LIST）、`SNDH`、`SND`（148 MB，内嵌 1 份 FSB5） |
| 事件 | 19 个，与 `GUIDs.txt` 一一对上 |

**为什么 Studio 播不响**（我们实测过）：AC1 除车 bank 还会加载
`content/sfx/common.bank` 与 `common.strings.bank` —— 前者持 master bus 与混音树，
后者持事件路径表。只加载车 bank 时 `Bank::getEventCount()` = 19、`getBusCount()` = 0，
`getEventByID` + `createInstance` 返回 `Ok`，但 `start()` 几帧后变
`invalid handle (30)`：事件没有可挂的总线。

所以准确说法是"**缺 master bank 时不能用 Studio 播**"，不是"AC 不用 Studio"。
将来若允许玩家指向自己的 AC 安装目录，把 `common.bank` + `common.strings.bank`
一起加载，走 `getEventByID(GUIDs.txt 的 GUID) → setParameterValue("rpms", v)` 是官方
支持的路径；但 Kunos 的 bank 不能随我们分发（Kunos/FMOD EULA），所以默认路径仍
是"自己切 FSB5、自己混音"。

唯一能自足的路径：从 bank 里切出 FSB5，按事件参数表分层，用 Core API 自己混音。

### 官方管线（AC Audio Pipeline 1.9）说了什么，我们对应怎么做

| 官方规定 | 我们的实现 |
| --- | --- |
| 每个采样由 `rpms` 参数触发，并挂**与自己录制转速对应的 autopitch** | autopitch 根就在 `INST@69`。运行时优先用它（`FsbSample::bank_root`），拿不到才按区间推（见"混音规则"）。**目前还差 INST → WAIB → 子采样的关联没解开**：INST 载荷里没有任何 GUID，`PMLB` 条目指向的是 WAIB，而 WAIB 第二段 GUID 落不到 `WAV` 表上 —— 所以 992 和官方 z4 现在都还在走启发式，`VETTURA_AUDIO_ROOTS=1` 可以确认（打印出的 root 全是区间推出来的值） |
| `rpms` 范围设成红线 rpm 的**两倍**，超转也还有声音 | 门控用 bank 里的实际区间，不做两倍外推；区间外靠 120–300 rpm 淡出兜住 |
| load / coast 两条轨由 **throttle 音量曲线**交叉，不是互斥 | 一致：`engine_int` 的 `throttle` 表把 `onthrottle` 挂 0.2–1.0，`decel` 常驻 |
| `gear_ext` / `gear_int` 的参数 **`state`：0 = 降挡，1 = 升挡** | 已改成直接读 `state` 表分池（`sheet_gear_pools`），不再按采样名猜方向 |
| `[BACKFIRE] MINRPM=3500 MAXRPM=15000 MAXGAS=0.4 TRIGGERGAS=0.8`（`data/sounds.ini`） | 已改用这组官方默认值（原来写的是"油门 0.35 → 0.10 且 rpm>5000"，3500–5000 rpm 永不回火） |
| 风噪音量由 **`air_pressure`** 驱动（AP<1 = 尾流），v1.9 重做 | 还没做：现在只看速度；要做得给 `VehicleParams` 加 `air_pressure` |
| `engine_ext` 距离衰减 6 m → 350 m；track/free 相机整体 ×7（42 / 2450 m） | 还没做：我们是非空间化播放，只有一条总线 |
| `[SKIDS] ENTRY_POINT`（按轮胎载荷）`MIX_VOLUME=0.7` `PITCH_BASE=0.43` `PITCH_GAIN=0.12` | 用的是 slip 阈值（0.05–0.35），语义不同；载荷还没进 `VehicleParams`。官方开发车实际是 `ENTRY_POINT=0.45` |
| `CROSSFADE_RANGE`（层交叉宽度，车外 500 / 车内 400）、`OUT=15000`（顶层上界=红线两倍）、`PEDAL_MIX GAMMA=0.5 / COAST_GAMMA=1.1`、`MIX_VOLUME`（车外 1.0 / 车内 0.75） | **已接入**：`SoundConfig::for_car_dir()` 读 `sfx/engine.ini` / `sfx/engineINT.ini`（车模没有就用官方默认 500/400、1.0/0.75、0.5/1.1）。淡出宽度 = `CROSSFADE_RANGE/2` 每侧；给油层权重 = `归一化油门^GAMMA`；车内电平乘 `MIX_VOLUME`。`COAST_GAMMA` 不参与（`decel` 常驻，没有 coast 门控） |
| 产品须署名 "FMOD" + "Firelight Technologies Pty Ltd." | 发行前要加进 credits，见 `docs/audio.md` 末节 |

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
- **覆盖权重**：区间内 1.0，区间**外**两侧各 `CROSSFADE_RANGE/2` 线性淡出
  （车外 250 rpm、车内 200 rpm，来自 `sfx/engine.ini` / `engineINT.ini`）。淡出必须朝外：
  朝内的话相邻两层的交界点（A 的 end == B 的 start）会同时变 0，实测整段掉 5 dB。
- `engine_int` 的 `throttle` 表把 `onthrottle` 挂在 **0.2–1.0** 上 → 给油层随油门淡入、
  收油层（`decel`）常驻。AC 的原始设计**不是** on/off 互斥交叉；旧代码在
  `throttle=0.5` 时把两层各压一半，正好把车外引擎压薄。
  淡入曲线是 `((throttle − 0.2)/0.8)^GAMMA`，`GAMMA` 取 `sfx/engineINT.ini` 的
  `[PEDAL_MIX] GAMMA`（官方 0.5 → 开方）。throttle 0.4 时权重 0.5，线性只有 0.25，
  给油音色提前进来。等功率归一化会把总响度拉回 1，所以 **GAMMA 改的是 on/off 比例，
  不是总音量**。车内总电平另乘 `MIX_VOLUME=0.75`（车外 1.0）。
- `upsh*` / `dwsh*` 是 `rpms` 表里的**换挡过渡层**，但**必须同时是窄区间**
  （宽度 ≤ 3000 rpm，992 的 `upsh1` 1530 / `dwsh` 2000）：R8 V10 有一条
  `upshift` 覆盖 2000–7800（5800 宽），那是稳态层，名字撞上了 `upsh` 而已 ——
  只按名字判会把 2000–7800 整段稳态清空。只在换挡后 14 帧内发声，
  且**必须和换挡方向一致**（`upsh*` 只在上挡响、`dwsh*` 只在下挡响）。过渡层是
  瞬态，所以只吃"方向 + 包络"，**不吃 rpm 区间** —— `upsh*` 录的是 5200–7400，
  但 8600 升挡时同样要响。方向判定是全链路唯一保留的采样名判定（FEV 里没有
  单独开关，`BEFB`/`LCNT` 那层还没解）。
  这条曾经缺失，导致**升挡时响的全是 `dwsh*`**（降挡摩擦声，听起来像打滑）：
  采样表里 `upsh*` 与 `acc*` 同挂 7000–9000 附近，方向一错就正好顶替了本该响的那条。
- 同一 rpm 覆盖多层时**等功率归一**（`1/√Σw²`），再乘 `GAIN_ENGINE` 与转速增益
  `0.55 + 0.45 × (rpm−900)/7600`；车外视角有车尾麦时丢掉车头麦（避免梳状滤波）。
- **录制转速**按优先级取：① bank 自带的 `INST@69`（= FMOD 的 `AutopitchModulator.root`）；
  ② 采样名里的 3–5 位转速（官方 bank 的 `ext_z4gt3_on_2500` / `5531b` / `7570a_off`）；
  ③ 下面这套按区间推的兜底规则。
- 兜底规则（`root_rpm`）按层的类型分三种取法：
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
- **顶层区间外推到 15000 rpm**：bank 的 `PMLB` 只写到红线附近（992 是 9000），直接用会在
  9300 以上静音；官方 `engine.ini` 的顶层采样写的就是 `OUT=15000`（红线两倍），
  所以断油回弹、超转都还有声。
- pitch 夹 **0.32–4.00**。下限：`decel` 一条覆盖 1000–7200，低转需要 0.24 才算
  物理正确。上限：**换车实测出来的** —— R8 V10 的 `3229c` 覆盖 5600–20000、录在
  3229，拉到 8500 需要 2.63 倍；夹在 1.6 时 7000/8000 rpm 的主频只有理论的一半
  （291 / 583、333 / 667），放到 4.0 后回到 580 / 667（误差 <1%）。992 的层 root
  来自区间规则（最大需求 9000/7000 = 1.29），不受影响。
- 没有事件参数表的老 bank（或 `VETTURA_AUDIO_LEGACY=1`）退回旧路径：按名字分
  idle/on/off 三层 + 等功率 on/off 交叉。

非引擎层（风/胎/打滑/涡轮/传动）的音量曲线、音高与触发阈值**来自车模自己的
`data/sounds.ini`**（`SoundConfig::for_car_dir`：先读未打包的 `data/`，否则从
`data.acd` 解密取；读不到用官方默认值）。分工是：**曲线形状取官方值，绝对电平仍用
我们的分层配比**（官方给的是各自总线上的比例，直接当总线增益会把风噪放大近 5 倍）。

实测 992 的 `sounds.ini` 与官方默认不同：`[SKIDS] MIX_VOLUME=0.65`、
`[WIND] VOLUME_GAIN=0.70 / SPEED_GAIN_1=0`（只保留线性项）、
`[TYRE_ROLLING] VOLUME_GAIN=0.80`、`[BACKFIRE] MINRPM=6500 / MAXRPM=12000`、
`[ENGINE] POSITION=rear`。所以回火窗口按车走，不再是我们拍的 3500–15000。

其余配比（风 0.20、胎 0.22、打滑 0.55、传动 0.07……），车辆总线 `MASTER_GAIN = 1.5`（+3.5 dB）。limiter（ceiling **-1 dB**）
挂在 **master channel group** 上而不是车辆总线：挂在车辆总线上时，group 音量会在
限幅之后再把信号抬 6 dB，实测拉转整段顶到 0 dBFS 削波。
一次性音效**暂停态起播**，设好 pitch/音量再放，回火不会"啪"一下。
换挡的一次性音效本身是**纯低频的机械闷响**（`gearup` 45 Hz / `gearupEXT` 51 Hz，
1 kHz 以上低 36 dB），所以每次换挡峰值会被它顶一下，这是素材特性，不是层叠问题。
所有 `set_volume` / `set_pitch` 都**忽略单条失败**：声道被回收时不打断整帧。

采样分类规则只剩一处入口 `roles.rs::classify()`，现在只服务**没有参数表的容器
事件**（回火 / 打滑 / 涡轮 / 喇叭 —— 这 20 条在 bank 里只挂容器乐器，成员列表
还没解析出来）。

## 换车交叉验证（992 GT3 R vs R8 LMS Evo II）

拿第二辆车跑同一条链路，用来发现"只在一辆车上成立"的假设：

| 项 | 992 GT3 R | R8 LMS Evo II | 结论 |
| --- | --- | --- | --- |
| bank | 149 MB / FEV 0x50 | 25 MB / FEV 0x50 | 同格式，链路直通 |
| 事件 | 19 | 13（无 `turbo`，自然吸气） | 按类型绑定都命中 |
| 采样 | 53 | 46 | — |
| 引擎层 | ext 5 / int 6 | **ext 9 / int 14** | 层数完全由 bank 决定 |
| 录制转速来源 | 区间规则（名字无数字） | **全部来自采样名**（`3229c` / `8236e` …） | 名字解析是真数据 |
| `transmission` 层 | 3 条 | **0 条**（只有一条 `transmission`，无档位后缀） | 数据缺口，不猜 |
| `sounds.ini` | 读到了 | **一开始读不到，已修**：ACD 的 key 用**小写 car id**，而目录名是 `TRR_GT3_...`；`from_path` 现在先按小写派生、再用「解出来像不像文本」校验 | 修完 R8 读到 `MINRPM=5500`（默认是 3500），992 不受影响 |
| 整圈峰值 / RMS | −3.2 dBFS / −19.3 dB | **−1.0 dBFS / −11.9 dB** | R8 采样母带 RMS −9 dB，比 992 响 7 dB |

三处**因为换车才暴露**的问题（前两个已修）：

1. **pitch 上限 1.6 把高转砍半**：R8 的 `3229c` 需要 2.63 倍 → 7000/8000 rpm 主频
   只有理论的一半。改成 4.00 后回到 580 / 667 Hz（<1%）。
2. **`upshift` 被误判成过渡层**：R8 那条是 2000–7800 的稳态层，按名字判会让整段静音。
   改成"名字匹配 + 区间宽度 ≤ 3000"。
3. **R8 响度顶满 limiter**：这是采样母带电平，不是混音问题。AC 靠 bank 里
   `INST@16` 的乐器音量（R8 有 −6/−3 dB）压回来，而那个字段还没和采样关联上。
   目前**没有自动校准**（见"已知坑"）。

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

- **车模之间的响度不统一**：GAIN_ENGINE 是全局的，采样母带电平差多少，输出就差多少
  （R8 −11.9 dB vs 992 −19.3 dB）。AC 的正确做法是 `INST@16` 的乐器音量 +
  engine.ini 的 `MIX_VOLUME`；前者还没关联到采样（`INST → WAIB → 采样` 缺一跳），
  后者 R8 这类 mod 根本没提供。可选的补救：加载时测每条循环采样的 RMS 做归一化
  （要读 PCM），或加一份 per-car 标定增益。
- **`data.acd` 的 key 是「小写 car id」**，不是目录名原样。目录名带大写（`TRR_GT3_…`）
  时用原样派生会解出二进制乱码 —— 而且结构完全合法，只是内容是垃圾。`from_path`
  现在先试小写、再用「第一个条目按 UTF-8 解是否像文本」校验，失败才回退原样。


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
