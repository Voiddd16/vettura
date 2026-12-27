# AC 车模音频：外部项目评估与格式事实

> 2026-12-13 全网检索 + 源码核对 + 本地 992 bank 实测的结果。
> 目的是回答两件事：**别人怎么做的**、**我们那三个缺口到底怎么补**。
> 当前实现见 [`audio-integration.md`](audio-integration.md)，方案见 [`plans/audio-pipeline.md`](../plans/audio-pipeline.md)。
>
> **运行时已不再使用本文的解析结论**：自混音路线已废弃，改为 Studio 直通。本文留作
> bank 格式的逆向记录（`INST`/`WAIB`/`MUIB`/`PLST`/`WAV` 的字节布局与实测数字），
> 需要重新碰格式时再查。

## 结论先行

1. **"解析 bank 自己混音"这条路上，没有现成的 Rust 项目可抄。** FEV/Studio 的元数据
   只有 `FModBankParser`（C#）解到字段级；Rust 侧只有 `fsbex`（只管 FSB5 采样，不管事件）。
2. **真正把 AC 车声跑起来的那两个项目，都不解析 bank**：它们加载 AC 自己的
   `content/sfx/common.bank` 当 master bank，走 Studio API + `GUIDs.txt` 的 GUID
   查事件。这条路的音质上限最高，但**必须有玩家自己的 AC 安装**。
3. 我们卡住的三处，**全部是"关联键取错"和"少解析一类乐器"**，不是格式没吃透：

   | 缺口 | 真因（已实测确认） | 补法 |
   | --- | --- | --- |
   | `INST@69` autopitch 根挂不上 | `INST` 体的头 16 字节是 **timeline GUID**，与乐器 GUID 交集 **0/64** | 用"同层前一个 `WAIB`/`MUIB` 的 BaseGuid"当键 |
   | 20 条一次性音效（回火/打滑/涡轮/喇叭）没成员表 | 容器乐器是 `MUIB` + `PLST`（容器内部已通）；但 **`event → 乐器` 这一跳没解** | 见下文"还没闭环"第 1 条 |
   | 换车响度不统一 | `INST@16` 是 dB 音量，`0.00` = 单位增益（992 全是 0；R8 是 −6/−3） | 关联到采样后按 dB 乘进去 |

4. `audio-integration.md` 里"WAIB 第二段 GUID 落不到 `WAV` 表上"这句**已经不成立**：实测 62/62 全部命中。

## 候选项目

### FModBankParser — 保留（唯一的格式规格来源）

- 仓库 <https://github.com/Masusder/FModBankParser> · Apache-2.0 · C# · 16★ / 0 fork
- 2025-09 建仓，**2026-08-14 最后推送**，1 个 open issue；主打 FModel 的 UE 音频侧。
- 价值：`Nodes/Instruments/*`、`Nodes/WaveformResourceNode.cs` 把 FMOD Studio bank 的
  字段级布局写清楚了，并且**带版本门限**（`>= 0x82` / `>= 0x46` / `>= 0x50`）。
  AC1 的 bank 是 `0x50`，正好卡在它 `AutoPitchAtMinimum` 的引入版本上。
- 边界：它自己**不处理 `LWAV`**（流式波形），也不保证 `0x50` 在它的验证矩阵内
  （README 列的是 0x33/0x3E/0x40/0x44/0x4A/0x87/0x8E/0x92）。
- 用法：**当规格读，不当依赖**（C# 跨语言、且我们只要十几个字段）。Apache-2.0 允许
  移植，保留声明即可。

### rustyAC — 保留（AC 原版行为的对照基准，禁止拷代码）

- 仓库 <https://github.com/thesupersupersigma/rustyac> · **GPL-3.0-or-later**（游戏与物理；
  只有 `crates/` 里的小工具是 MIT OR Apache-2.0）· Rust
- 注意：GitHub 侧栏把许可证识别成 `Apache-2.0`（仓库根同时放了三份 LICENSE），
  实际以 `LICENSING.md` / README 为准。别因为侧栏就去拷代码。
- 43★ / 5 fork，2026-10 建仓，**2026-12-12 仍在推送**；自家说法是"AC 的逐位重写"。
- `crates/rustyac-audio/` 是 `CarAudioFMOD` 的移植，它等于把 AC 的音频**行为**公开了：
  - 事件路径模板 `event:/cars/{unix_name}/{name}`，`engine_ext/int`、`gear_*`、`wheel`、
    `skid_*`、`wind`、`bodywork`、`horn`、`backfire_*`、`turbo`、`limiter`、`transmission`；
  - 参数名全表：`rpms` / `throttle` / `speed` / `air_pressure` / `boost` / `bov` /
    `bov_decay` / `decay` / `state` / `drivetrain_speed` / `impact_speed` /
    `susp_travel_speed` / `inflation` / `suspension_damage` / `dirtiness` / `brake`；
  - 打滑**不吃参数**，只用 `set_base_pitch` + `set_base_volume`；
  - 距离衰减 `1 − distance × 0.0133`，外加 `get_geometry_occlusion` 遮挡；
  - **只加载 `common.bank`**，不碰 `common.strings.bank`——靠 `GUIDs.txt` 走
    `getEventByID`，正好绕开缺 strings bank 的问题；
  - 无 bank 的车直接 `Ok(None)`（没有声音对象），可选事件用 `has_event()` 探测，
    `backfire_ext/int` 必须成对存在才启用。
- 风险：`rustyac-audio` 是 GPL，**代码不能进闭源产品**；`things/` 与 `docs/` 截图另有版权。
  只能读行为、自己重写。
- 平台（2026-12-13 核 README）：**Windows 10/11 x64（D3D11）**、**Linux x64**
  （v1.1.7 起，glibc 2.35+、Vulkan、WebKitGTK 4.1；无 YEBIS 后处理/Python apps/VR/
  TrackIR/CSP）、**浏览器**（WASM + WebGPU，无 YEBIS）。**macOS 只是计划中，
  Android / ARM 完全没有**。对我们的 macOS+arm64 / Android 目标没有可借的东西。
- 对我们最直接的一条：`wind` 的 `air_pressure` 取自物理帧 `air_density`（NaN 回退 1.2102）
  ——我们 `VehicleParams` 里加个字段就够，不用猜曲线。

### gta-fmod — 仅参考（历史验证，无许可证）

- 仓库 <https://github.com/chrystianfarias/gta-fmod> · **license: null** · C++
- 39★ / 11 fork，**2022-05-09 最后推送**，20 个 open issue，实际已停更。
- 价值：2022 年就把 AC 的 bank 搬进 GTA SA 跑通了，证明"AC bank + `common.bank`
  当 master bank"这条路可行；wiki 里有 bank INI 与建库流程。
- 风险：无许可证 = 保留所有权利，**一行代码都不能抄**；且停更 4 年。

### fsbex — 保留（可选依赖：无 SDK 读 PCM）

- 仓库 <https://github.com/astral4/fsbex> · Apache-2.0 · Rust · 8★
- 2024-05-31 停更，只支持 FSB5 的 **PCM / Vorbis**（FADPCM 等不支持）。
- 唯一用处：**不依赖 FMOD 也能把采样解成 PCM**，用来做"每条循环采样测 RMS 做响度归一"
  （`audio-integration.md` 里那条"要读 PCM"的补救）。用之前先确认 AC 这批 bank 的编码是不是 Vorbis。

### vgmstream — 放弃（已经等价覆盖）

- ISC；`src/meta/fsb5_fev.c` 只做到"在 RIFF/FEV 里定位 FSB5 的 offset/size"
  （`SNDH` → offset/size），事件/总线/参数一律不碰。
- 我们的 `fsb_chunks()` 已经在做同一件事，接它没有增量。

### engine-sim — 对照方向（未核许可）

- <https://github.com/ange-yaghi/engine-sim>：不采样、直接合成引擎声。
  是"没有素材也能出声"的另一条路，和 AC 兼容不兼容无关。此处只登记，不推荐。

## 格式事实（源码 + 实测双重确认）

来源：`FModBankParser`（`Nodes/Instruments/InstrumentNode.cs`、`WaveformInstrumentNode.cs`、
`WaveformResourceNode.cs`、`MultiInstrumentNode.cs`、`PlaylistNode.cs`、`Objects/FPlaylistEntry.cs`、
`Enums/ERIFFID.cs`、`FModReader.ReadElemListImp`），并在 992 bank 上实测。

### 块 ID 对照（别再靠猜）

| 4CC | 含义 |
| --- | --- |
| `INST` | 乐器**实例**体（挂在 timeline 上） |
| `WAIB` | 波形乐器体（乐器身份 + 波形 GUID） |
| `MUIB` | 多重乐器体（只有 BaseGuid，子项在紧跟的 `PLST`） |
| `PLST` | 播放列表（容器的成员表） |
| `WAV ` | 波形资源（GUID + soundbank 序号 + 子采样序号） |
| `PMLB` | 参数表（参数 → 乐器区间） |
| `PRMB` | 参数**定义**体（不是 programmer 乐器） |
| `LWAV` | 流式波形（`FModBankParser` 也没解） |

### `INST` 体（`0x50`，`Flags` 是 u8）

```text
0   .. 16   TimelineGuid        ← 不是乐器 GUID！
16  .. 20   Volume   f32        ← dB，0.0 = 单位增益
20  .. 24   Pitch    f32
24  .. 28   LoopCount i32
28          Flags    u8
29  .. 33   Offset3DDistance f32
33  .. 37   TriggerChancePercent f32
37  .. 53   TriggerDelay + Quantization
53  .. 69   ControlParameterGuid (16)   ← autopitch 参数 GUID
69  .. 73   AutoPitchReference f32      ← 我们一直读的 @69，值对，键错
73  .. 77   InitialSeekPosition f32
77  .. 81   MaximumPolyphony i32
81  ..      FRoutable
            PolyphonyLimitBehavior i32   (≥ 0x35)
            LeftTrimOffset         u32   (≥ 0x47)
            InitialSeekPercent     f32   (≥ 0x48)
            AutoPitchAtMinimum     f32   (≥ 0x50)  ← 我们漏了这个
```

### `WAIB`

```text
0  .. 16  BaseGuid            ← 乐器身份（PMLB 的条目就指它）
          LegacyLoadingMode u32（仅 < 0x46，0x50 没有）
16(或20) .. +16  WaveformResourceGuid
```

### `WAV `

```text
0  .. 16  BaseGuid
16 .. 18  payload size u16
18 .. 22  SoundBankIndex i32     ← 多 FSB5 的 bank 要按它选容器
22 .. 26  SubsoundIndex  i32     ← 是 i32，不是 u16（小序号读低 2 字节碰巧对）
26 .. 30  LoadingMode u32（≥ 0x46）
```

### 容器：`MUIB` + `PLST`

```text
MUIB:  BaseGuid(16)
PLST:  PlayMode i32 | SelectionMode i32
       count u16（= 原始值 >> 1）| payload size u16        ← 注意这 2+2 个 u16
       条目 × count： Guid(16) + Weight f32     （共 20 字节）
```

> 踩坑记录：`payload size` 这个 u16 容易漏，漏了条目就整体错 2 字节，GUID 里会
> 出现 `…3f80…` 这种像 float 1.0 的碎片。第一版探针就是这么错的。

### 本地 992 GT3 R 实测（149 MB / FEV 0x50）

```text
叶子块 900  WAIB 62  MUIB 2  INST 64  WAV 53  PMLB 12  PRMB 29
① INST[0:16] ∩ WAIB BaseGuid = 0 / 64
② 同一 LIST 内 INST 紧跟 WAIB/MUIB = 64 / 64
③ 12 张 sheet 的条目 → 采样：未解析 0 条
④ WAIB.WaveformGuid → WAV 命中 62 / 62
⑤ INST@69 有效根（>100）21 / 64
⑥ 按 ② 挂接后：engine_ext rpms 18 条有 13 条带根（5760 / 6247 / 7450…），
   engine_int 7 条有 5 条，throttle 1 条有 1 条
⑦ MUIB 展开：9 个子 WAIB → 采样 [26,50,31,43,30,41,28,15,20]
              5 个子 WAIB → 采样 [8,47,21,35,13]
```

**顺手发现**：这个 bank 里还有 `air_pressure`(wind)、`drivetrain_speed`(transmission)、
`speed`/`inflation`/`suspension_damage`(wheel)、`susp_travel_speed`(bodywork)、
`state`(gear/door) 的 sheet。它们都能解析——也就是说风噪、传动、轮胎这些参数化层
**是数据里现成的**，只是我们没读。

## 两条路线

| | A：Studio + AC `common.bank`（rustyAC / gta-fmod 走法） | B：自切 FSB5 自混音（现状） |
| --- | --- | --- |
| 音质 | 原作级（分层/音高/效果器全由 kunos 工程决定） | 接近，但层交叉/效果器是我们自己拟的 |
| 依赖 | 玩家自有 AC 安装，`common.bank` 不可分发 | 自足，只要车 bank |
| 工作量 | 小（`getEventByID` + 16 个参数名 + 3D/遮挡） | 大（bank 元数据全解 + 混音律） |
| 风险 | 缺 AC 的车没声；FMOD EULA | 元数据解错就整层跑偏 |

建议：**两条都留**。B 继续修（缺口已经很窄），A 作为"检测到玩家 AC 安装就升级"的
可选后端——这本来就是 `plans/audio-pipeline.md` 的 P4，现在有两个项目证明它能跑。

## Studio 路径已实测跑通（2026-12-13）

用 `.cache/ac/sfx/` 里那份资源（`common.bank` 43.8 MB + `common.strings.bank` 128 KB）
实测，探针是 `audio/examples/studio_probe.rs`：

```bash
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example studio_probe -- \
  mods/trr_porsche_992_gt3r/sfx/trr_porsche_992_gt3r.bank \
  .cache/ac/sfx/common.bank .cache/ac/sfx/common.strings.bank engine_ext
```

| 项 | 结果 |
| --- | --- |
| `common.bank` | `bus=23`、`event=17` |
| 车 bank（992）单独看 | `bus=0`、**`event=19`**（bus 为 0 正是单 bank 播不响的原因） |
| 事件 | `getEventByID` 命中，参数 4 个：`throttle[0..1]`、`Event Cone Angle[0..180]`、`rpms[0..20000]`、`Distance[0..500]` |
| 实例 | `Playing` + `is_valid()==true`，连续 8 秒不失效（历史故障是几帧后 `invalid handle (30)`） |
| 电平 | rpm 1000..8000 全部有声 |

**三个必须知道的坑：**

1. **必须先加载 `FMOD Distance Filter` 插件**。车 bank 里写着这个 DSP 名，不先
   `load_plugin()` 就报 `A requested output, dsp unit type or codec was not available (54)`。
   编译好的库在 `.cache/fmod/runtime/<os>/libfmod_distance_filter.*`（源自 FMOD SDK
   自带的 `api/core/examples/plugins/fmod_distance_filter.cpp`，属 EULA 1.4 的示例代码）。
   **顺序是：初始化 → load_plugin → common.bank → 车 bank。**
2. **官方车能按路径查事件，mod 车不能**。z4 的 `event:/cars/bmw_z4_gt3/engine_ext`
   直接命中；992 报 74（找不到）——因为路径表在 `common.strings.bank` 里，只有官方车
   登记过。所以 mod 车**必须**走 `GUIDs.txt → getEventByID`，这也正好解释了
   `common.strings.bank` 的真实作用。
3. **992 的 `engine_ext` 会削波**：峰值 `+1.9 dBFS`（rpm 1000）、`+0.4`（7000）。
   官方 z4 是 −16 ~ −20 dBFS，992 座舱 `engine_int` 是 −10 ~ −20。所以缺的不是
   "能不能播"，是 **gain staging**：AC 运行时还会用 `audio.ini` 的 `[LEVELS]` 和每个
   事件的音量把电平压下来，我们一个都没设。

交叉验证的 `rpms` 上限各不相同：992 ext `0..20000`、992 int `0..15000`、
z4 ext `0..16000`——**"红线两倍"是近似的，真值在事件参数里**，不需要我们的 15000 外推。

### 自混音 vs Studio 的 A/B（2026-12）

`studio_probe --render <out.wav> [--rpm N]` 把 FMOD **原生**播放渲成 WAV，等于拿到
"AC 本来该是什么音高"的基准；`fallback_probe` 渲自混音，同一套自相关基频估计对比：

| rpm | Studio（FMOD 原生） | 自混音·开根 | 自混音·关根（旧启发式） |
| --- | --- | --- | --- |
| 3000 | **80 Hz** | **78 Hz** | 146 Hz |
| 5000 | **131 Hz** | **132 Hz** | 245 Hz |
| 8000 | **211 Hz** | 432 Hz | 356 Hz |

两条结论：

1. **中低转的根挂接是对的**（78 vs 80、132 vs 131），旧启发式在那两档高了将近一个
   八度——之前"按区间中点推"把宽带层推成了两倍速。
2. **高转还不对**：8000 rpm 我们比 Studio 高一个八度。`7000..9000` 这一段有
   `root` 5760 / 6247 / 7450 / 8500 四种不同的层，说明**层的选择**和 FMOD 不一致
   （不是根算错）。下一步要核对 `INST` 体与乐器的配对：992 是 62 `WAIB` + 2 `MUIB`
   = 64 个乐器体，`INST` 也是 64，数量对得上，但个别配对可能错位。

顺带量到：Studio 渲染下 992 的 `engine_ext` 峰值 `+1.1 dBFS`（8000 rpm），和自混音
的削波结论一致——AC 自己靠事件/总线音量压下来，这两条路都缺 gain staging。

### 所以 P4 的剩余工作是可枚举的

- gain staging：`audio.ini [LEVELS]` + 事件/总线音量（否则 992 削波）
- 3D：`set_3d_attributes`（位置/速度/朝向）+ 每帧 `listener` 更新
- `Distance` / `Event Cone Angle` 两个参数喂给 Distance Filter，遮挡用
  `get_geometry_occlusion`
- 事件实例池（rustyAC 是 `engine_*` 常驻 + 表面事件 12 个缓存复用）

## 建议动作

1. `bank.rs`：把 `automation_by_subsound` 的 `instrument_root` 键从 `INST[0:16]`
   改成"同层前一个 `WAIB`/`MUIB` 的 BaseGuid"（`riff_chunks` 已按文件序返回叶子，
   加一个 `last_instrument: Option<[u8;16]>` 就够）。→ 立刻拿到 18 个真根。
2. `bank.rs`：`WAV ` 的 `SubsoundIndex` 改读 i32，并把 `SoundBankIndex` 带上，
   多 FSB5 的 bank 才不会串采样。
3. `bank.rs`：补 `AutoPitchAtMinimum`（`≥0x50` 才读），低转层的下限有官方值。
4. 新增 `container`：`MUIB` + `PLST` 解出子 `WAIB`——**但先要解 `event → 容器` 那一跳**，
   否则知道成员表也不知道该给哪个事件用。这一条是唯一还需要做逆向的。
5. `INST@16` 的 dB 音量挂到采样上，换车响度就不靠全局 `GAIN_ENGINE` 硬扛。
6. 把 `air_pressure` / `drivetrain_speed` / `susp_travel_speed` 从 sheet 读出来，
   风噪与传动改成参数驱动（`VehicleParams` 各加一个字段）。
7. 更新 `audio-integration.md`：删掉"WAIB 落不到 WAV"、"INST→WAIB 缺一跳"两条已经不成立的说法。

## 还没闭环的

**1. `event → 乐器` 这一跳没解（影响 20 条一次性音效）。**

探针 #3 拿 `GUIDs.txt` 的每个事件 GUID 回查 bank：命中位置所在的**最小容器只有
144–210 字节，里面零个乐器 GUID**。也就是说事件头（GUID + 名字偏移 + 少量字段）里
不含成员表，链接在 `EVTB` / `SUBE` / 子树映射那一层，**没解**。
已通的只是"容器内部"：`MUIB → PLST → 子 WAIB → WAV`。
两件事常被混为一谈：知道回火是个容器，不等于知道回火这个**事件**用哪个容器。

**2. `AutoPitchAtMinimum` 只知道位置，不知道语义。** `≥0x50` 才有、在
`InitialSeekPercent` 之后，但它是"参数取最小值时的根"还是别的含义，没有文档可对。
而且 992 有 **43/64 个 `INST` 体根本没有 @69 根**（值 1.0 或 0），26 条引擎 rpms
条目里只有 18 条能拿到根——剩下那些的音高**仍然只能靠启发式**。

**3. `CTRL` / `CURV` 的音量自动化没解。** 这个 bank 里 89 组 `CTRL`/`CURV` 全是音量
曲线，AC 用它给每层做增益；我们现在用自己的 `0.55 + 0.45×(rpm−900)/7600` 顶替。
这是"能听"和"像原版"的差别，不是 bug。

**4. `INST@16` 音量只确认了布局，没实现也没试听验证。** 992 这个 bank 的引擎层全是
`0.00`（单位增益），也就是说**修好对 992 听感没影响**；只有 R8 这类给了 −6/−3 dB 的
车才有变化。

**5. 风/传动/轮胎的 sheet 能解，但语义没接。** `air_pressure`、`drivetrain_speed`、
`susp_travel_speed` 这些参数在 bank 里是现成的，可 `VehicleParams` 还没有这些字段，
触发条件与混音比例也没定。

## 证据等级

- 源码阅读（未运行）：FModBankParser、rustyAC、gta-fmod、fsbex、vgmstream 的上述文件。
- 本地实测：992 GT3 R（149 MB，`0x50`）与 R8 LMS Evo II（26 MB，`0x50`）两个 bank 上的
  只读探针，未改动任何仓库文件、未链接 FMOD。R8 复现同一组结论：
  `INST[0:16] ∩ WAIB = 0/53`、`INST 紧跟乐器体 = 53/53`、`WAIB → WAV = 51/51`、
  有效根 24/53——说明修法**与车无关**。
- 未验证：`0x50` 之外的版本；`LWAV` 是否出现在别的 bank；官方 z4 未跑。
