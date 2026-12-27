# 车模音频管线方案（AC1）

> **2026-12-13 决策变更**：本文档的 A 路线（自建 Core 混音）**已废弃**，B 路线
> （Studio 直通）成为唯一路径。`bundled/audio/common.bank` 已随包提供，实测
> 992 / 官方 z4 都能起播，`fmod_probe` 峰值 −6.5 dBFS 不削波。
> 下文保留为决策过程记录；当前实现见 [`../audio/audio-integration.md`](../audio/audio-integration.md)，A 路线的格式
> 逆向结论见 [`../audio/audio-references.md`](../audio/audio-references.md)。
> 废弃原因：A 路线需要一份"哪个采样在哪个转速"的目录，而 bank 里没有（层叠与
> 音量自动化在 `CTRL`/`CURV` 里，由 FMOD 解释），只能猜——修到"中低转对、高转
> 偏一个八度"就再也收敛不了。

分支：`dev/void1666`（音频部分）

目标：**AC1 车模开箱有声，且转速 / 油门 / 换挡 / 回火听感与 AC 一致**。
所有分层、区间、方向、阈值都来自 bank 与车模数据，**不靠采样名猜**；名字规则只
作为没有数据时的兜底。

约束：

- 不分发 Kunos / FMOD 资产（EULA）；不要求玩家有 AC 安装；
- 没找到 FMOD SDK 时，`vettura-audio` 仍需以 stub 编译通过（现有约定）；
- 不逆向 `acs.exe`，只读资产格式。

## 一、已验证的事实（设计前提）

| 事实 | 依据 |
| --- | --- |
| AC1 的运行时是 **FMOD Studio 1.08.12** | 2014-06 官方公告 + v1.9 changelog |
| 车 `.bank` 是 **Studio bank**，容器 `RIFF …. FEV ` | 实测 992：`FMT=0x50`、`LIST/BNKI`、`SNDH`、`SND`(148 MB, 1 份 FSB5) |
| `common.bank` / `common.strings.bank` **随游戏本体安装**，在 `<AC 安装>/content/sfx/`；mod 只带自己那一份 `<car>.bank` + `GUIDs.txt` | `content\sfx\GUIDs.txt` 是原厂车的主表（~72 KB），mod 各带一份；社区替换 bank 的 mod 也直接覆盖这两个文件 |
| 缺 `common.bank` / `common.strings.bank` 时 Studio 播不响 | 实测车 bank `getBusCount()==0`，`start()` 后 `invalid handle (30)`；master bus 与路径表在 common 里（推断，基于 bus 数为 0） |
| 事件 ↔ 采样由 `PMLB` 给出：`0x00` 参数、`0x20` 事件 GUID、`0x34` 起「乐器 + 区间」 | `audio/src/bank.rs`，真车测试断言 `engine_ext` 18 槽 / `engine_int` 7 槽 |
| `gear_*` 的 `state`：**0 = 降挡，1 = 升挡** | 官方 Audio Pipeline 1.9 + bank 里 0–0.5 / 0.5–1.0 两段 |
| 992 这个 bank **没有任何音高自动化**（89 组 `CTRL`/`CURV` 全是音量） | 实测；autopitch 缺失属 mod 数据缺口 |
| 992 的 `gear_int` 两个方向都指向 `gearup` | 车内没有降挡录音，mod 缺口 |
| `[BACKFIRE]` 默认 `MINRPM=3500 MAXRPM=15000 MAXGAS=0.4 TRIGGERGAS=0.8` | 官方 `data/sounds.ini` |

## 二、两条路线（已决策）

| | **A. 自建 Core 混音**（默认） | **B. 官方 Studio 事件**（可选） |
| --- | --- | --- |
| 依赖 | 只要车 bank（mod 自带） | 还要**本体安装**里的 `content/sfx/common.bank` + `common.strings.bank` |
| 保真度 | 我们按 `PMLB` 重建；autopitch 要自己算 | 官方混音树 + 事件自动化，autopitch 有就生效 |
| 可控性 | 全在我们手里，可 headless 测 | 黑盒，参数语义靠文档 |
| 风险 | 混音模型与 AC 有偏差 | EULA、路径探测、Kunos 版本差异 |
| 工作量 | 已在跑 | 一套 backend + 开关 + 双份验证 |

**决策：A 是唯一必须维护的路径，B 作为 P4 的可选实验**（开关
`VETTURA_AUDIO_BACKEND=core|studio`，默认 `core`）。理由：992 这类 mod 根本没挂
autopitch，B 的核心收益当场打折；而 B 引入的外部依赖会污染"开箱即用"。

## 三、阶段

### P0 已完成

- [x] `bank.rs`：读 `PMLB@0x20` 事件 GUID → `sheets_for_event()`（事件→参数→采样区间）
- [x] `engine.rs`：`EngineSet`/`EngineLayer`，车外 / 车内各一套层，`set_view` 换整套
- [x] 覆盖权重朝外淡出、等功率归一、车尾优先、换挡包络
- [x] 换挡过渡层**按方向**发声（`upsh*` 只在上挡、`dwsh*` 只在下挡）
- [x] 同一次录音的多麦克风副本合并（`layer_base` + `mic_rank`）
- [x] signals：limiter 挂 master（拉转不再削波）
- [x] `gear_*` 按 `state` 表分池；回火按官方 `sounds.ini` 默认值
- [x] 事件按**类型**绑定（`engine_ext_xxx` 也能绑上）；非 AC1 bank 明确报错
- [x] 诊断工具：`fsb_dump` / `sample_render` / `fallback_probe` / `lap_probe`

### P1 数据化收尾（不依赖 AC 安装）

- [x] **`sounds.ini` 进 `SoundConfig`**（落在 `audio`，不污染 `VehicleSpec`）：
      `SoundConfig::for_car_dir()` 先读 `data/`、再从 `data.acd` 解密取，解析
      `[SKIDS] [WIND] [TYRE_ROLLING] [BACKFIRE] [BODY_WORK] [GEAR_EXT] [ENGINE]`；
      风/胎用官方速度曲线，打滑用 `MIX_VOLUME`/`PITCH_*`，回火用 `MINRPM/MAXRPM/
      MAXGAS/TRIGGERGAS`。992 实测：`MINRPM=6500 MAXRPM=12000`、风噪只有线性项。
- [ ] **`VehicleParams` 增 `air_pressure` 与 `tyre_load`**：只在真的要用时才加。
      官方 `sounds.ini` 的 `[WIND]` 用的是 **速度**（`SPEED_GAIN_0/1`，m/s），不是
      文档里说的 air_pressure，所以风噪这条**不需要** AP；打滑的 `ENTRY_POINT`
      判的是轮胎载荷，才需要 `tyre_load`。
- [ ] **风噪由 `air_pressure` 驱动**（官方 v1.9：AP<1 = 尾流），速度只做底噪；
      `wind_draft` 采样走尾流判定而不是被 `draft→Ignored` 吃掉。
- [x] **打滑由 `tyre_load` 的 `ENTRY_POINT` 判定**，`slip` 保留为兜底：
      `VehicleBody::tyre_load_norm()`（`wheel_load ÷ (mass·g/4)`）→ `VehicleParams.tyre_load`
      → 音频门控 `(load − entry)/(1 − entry)`；世界模式在 `WorldBody::spawn` 里写入静态载荷。
- [ ] 换挡"机械咔"与过渡层分轨：`gear_*` 一次性（193 ms 纯低频）与
      `upsh*`/`dwsh*` 层（5400–9000 换挡摩擦）各管一段，音量比例按实测对齐。

### P2 音高：先把 bank 自带的 autopitch 根接上（听感最大的一块）

**已确认**：FMOD 工程的 `AutopitchModulator.root`（官方 XML）编译后落在 `INST` 块
`@69` 的 f32，单位 rpm。官方 bank 与 992 mod 都有（992: 11 个，z4_gt3: 16 个）。
**差一步**：`INST → WAIB → WAV → 子采样` 的关联。INST 载荷里没有任何 GUID 引用，
`PMLB` 条目指向 WAIB，WAIB 的第二段 GUID 又落不到 `WAV` 表 —— 所以现在拿不到
"这条采样对应哪个根"。

- [x] 名字兜底：采样名里带 3–5 位转速时直接用（官方 z4/FA01 的
      `ext_z4gt3_on_2500` / `5531b` / `7570a_off`），`VETTURA_AUDIO_ROOTS=1` 可核对
- [x] 顶层区间外推到 15000 rpm（官方 `engine.ini` 的 `OUT=15000`），超转不再静音
- [ ] 解 `INST ↔ WAIB` 关联（候选：`PMLB` 条目顺序、`BEFB`/`GBSB`、INST 里的索引字段）
- [ ] 关联打通后：`FsbSample::bank_root` 直接用 `INST@69`，启发式只做兜底
      （代码已就位，只等喂数据）
- [ ] 验收：`VETTURA_AUDIO_ROOTS=1` 打印的 root 不再等于区间推出来的值；
      官方 z4 在 1000–8000 rpm 的基频比应正比于 rpm（现在 5000 以上开始偏）

下面的标定工具只在"根确实缺失"时才需要：

问题：`root_rpm` 只能按层类型估（区间上界 / 下界 / 中点），实测 7000 rpm 以上
仍偏低 ~12%，因为 mod 没挂 autopitch。

做法（**用混音反推，不用单采样 FFT**——单采样 FFT 在这批长循环上不稳，三种估计器
互相差一个八度）：

- [ ] `audio/examples/pitch_cal.rs`：
      1. 找每层"独占 rpm 区间"（该 rpm 上其他层权重为 0）；
      2. 用 `AudioEngine` 渲染该 rpm 2 秒，FFT 取主峰 `f_meas`；
      3. 物理真值 `f_true = rpm / 20`（6 缸；缸数从 `VehicleSpec` 取，
         取不到就退化成"保持相对比例"）；
      4. `root_new = root_current × f_meas / f_true`。
      独占点找不到的层（例如 `idle` 与 `decel` 在 1000–1200 重叠）标记为
      "未标定"，运行时不改。
- [ ] 输出 `<car_id>.pitch.toml`（每层一个 `root_rpm` + bank 的 size/mtime 作为 key）。
- [ ] 运行时：有标定文件且 key 匹配 → 用它；否则退回三分支规则。
      key 不匹配（mod 更新过）→ 忽略并 warn，不静默用旧值。
- [ ] 验收：rpm 台阶（1000/2000/…/8600）主峰与 `rpm/20` 误差 **< 3%**，
      换挡 8600→6200 主峰降 **≥ 4 个半音**。

### P3 空间与总线

- [x] `engine_ext` 距离衰减 **6 m → 350 m**，`SpatialState.distance_scale` 对应
      track / free 相机的 ×7；衰减乘在车辆总线上，`drive.gd` 每帧传车/机位坐标。
- [ ] **多车音源**：现在只有玩家车有声（`AudioEngine` 只有一个 `FallbackAudio`）。
      要做的话：每车一个 `ChannelGroup` + 一套 `FallbackAudio`，共享 `System`，
      按距离排序并限制同时发声的车数（官方默认 23 辆 AI 时 FMOD 占 ~15–24% CPU）。
- [ ] 车内视角切换时同时切 `set_view` 与低通（隔音感），现在只切层。

### P4 可选：官方 Studio 事件 backend（实验）

- [ ] 探测 AC 安装（找 `content/sfx/common.bank` + `common.strings.bank`；Steam 库多盘、
      非 Steam 版都要覆盖），找不到就整个 backend 不可用；
- [ ] 注意：这两个文件是**本体资产**，只能读玩家本机的，不能随包分发；
      kerb / grass / sand 等**全局事件**也在这个 bank 里，P4 顺带能补上路面音；
- [ ] 加载三个 bank → `getEventByID(GUIDs.txt 的 GUID)` → `setParameterValue`；
- [ ] 开关 `VETTURA_AUDIO_BACKEND`，默认 `core`，失败自动回退 core 并报原因；
- [ ] 只在有 AC 安装的机器上跑，CI 不覆盖；不分发任何 Kunos 文件。

## 四、验收（可量化，每次改音频都跑）

```bash
# 1. rpm 台阶：主峰 vs rpm/20
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example studio_probe -- \
  mods/trr_porsche_992_gt3r /tmp/sweep.wav 1.0

# 2. 整圈：换挡掉音、回火、无静音段、无削波
cargo run -q --manifest-path audio/Cargo.toml --features fmod --example lap_probe -- \
  mods/trr_porsche_992_gt3r /tmp/lap.wav ext

# 3. 静态检查
cargo clippy --manifest-path audio/Cargo.toml --all-targets --features fmod -- -D warnings
cargo clippy --manifest-path audio/Cargo.toml --all-targets -- -D warnings
cargo test  --manifest-path audio/Cargo.toml --features fmod
```

判据：

| 项 | 阈值 |
| --- | --- |
| rpm 台阶主峰误差（P2 后） | < 3% |
| 换挡 8600→6200 掉音 | ≥ 4 个半音，且方向正确 |
| 峰值 | ≤ −1 dBFS（limiter ceiling），`flat factor = 0` |
| 空洞 | 除起步前，0.25 s 窗口 RMS 不低于 −60 dB |
| 回火 | 3500–5000 rpm 也能触发（现在不会） |
| 单测 | ≥ 30，两种特性下 clippy 干净 |

## 五、风险

| 风险 | 处理 |
| --- | --- |
| mod 数据缺口（无 autopitch、`gear_int` 占位） | 兜底规则 + 文档标注，不改 mod |
| `data.acd` 打包，`sounds.ini` 拿不到 | 走 `acdata`；解析失败就用官方默认值并 warn |
| 标定表与 mod 版本错配 | bank 的 size + mtime 做 key，不匹配就忽略 |
| 缸数未知（4/6/8/10/12 缸） | 从 `VehicleSpec` 取；取不到只做相对标定（保比例保听感，不保证绝对音高） |
| 空间化改造影响现有 HUD/物理 | P3 单独分支，先在 `drive` 场景验证再合并 |

## 六、不做

- 不逆向 `acs.exe`，不 hook、不代理 DLL；
- 不分发 Kunos / FMOD 资产；
- 不解析 AC EVO 的 Studio bank（另立项；格式与 `PMLB` 完全不同）；
- 不做"按名字猜层"的扩展（现有 `roles.rs` 只服务没有参数表的容器事件）。
