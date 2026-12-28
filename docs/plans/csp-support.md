# CSP（Custom Shaders Patch）支持方案与调查资料

> 状态：**调研与方案，尚未落地新代码**。本文回答「本项目要支持 CSP 该怎么做」。
> 相关现状见 [`../visual-mods/visual-mods-compatibility-guide.md`](../visual-mods/visual-mods-compatibility-guide.md)、
> [`../rendering/rendering-references.md`](../rendering/rendering-references.md)
> 与 [`../architecture/architecture-overview.md`](../architecture/architecture-overview.md)。

## 结论先行

1. **CSP 本体不可能在 Godot 项目里直接运行或移植**：它是 Ilja Jusupov（x4fab）为
   《Assetto Corsa》1.16 64 位 Windows 开发的**闭源原生 DLL 补丁**（`dwrite.dll`，
   与 `acs.exe`、DX11/YEBIS 深度耦合），通过 DLL 代理加载并 hook AC 内部函数；
   核心无公开源码授权，应视为专有软件，禁止再分发/反编译。
2. **「支持 CSP」在本项目的准确含义是：兼容 CSP 生态制作的 AC 车/赛道 mod**——
   读取其配置文件与声明式参数、映射可在 Godot 复现的视觉与物理行为、
   对引擎独有/需任意代码执行的部分给出明确降级与诊断报告，而不是跑 CSP 本身。
3. **本项目已有相当基础**：`render/` 已实现 INIpp 预处理、官方用例对照、
   `ext_config.ini` 声明式子集解析 → `BindingPlan`、模块化 FX 框架与 `render-inspect`
   兼容报告；下一步是把覆盖从「部分视觉 section」扩到完整配置链、扩展物理子集与
   明确的降级契约。

## 1. CSP 事实核查

| 项 | 事实 |
| --- | --- |
| 定位 | AC 原生扩展，从动态光照起步，现含 Lighting FX / Extra FX / WeatherFX / RainFX / 材质与模型调整 / 扩展物理 / Lua&Python app / 新回放 |
| 运行条件 | AC v1.16.3/4 64 位 Windows；`dwrite.dll` 与 `extension/` 与 `acs.exe` 同目录；Content Manager 可自动安装，但 CSP 不依赖 CM |
| 版本线 | `0.1.x`（末公开 0.1.79，ID 2144）→ `0.2.x`（0.2.11，ID 3465）→ `0.3.x`（0.3.1，ID 4302，0.3.2 preview）；用递增 build ID 做依赖检查 |
| 许可 | 核心闭源无源码授权；公开的配套仓在 <https://github.com/ac-custom-shaders-patch>（各仓 MIT / Unlicense / GPL-2.0 或无 license），着色器 <https://gitlab.com/ac-custom-shaders-patch/public/acc-shaders>（MIT），Lua SDK <https://github.com/ac-custom-shaders-patch/acc-lua-sdk>。rustyAC 的 CSP 文档是逆向行为观测（GPL-3.0-or-later），**只读行为，不拷代码** |
| 官方资料 | <https://acstuff.club/patch/> · <https://docs.acstuff.club/>（94 篇文档；[机器可读键索引 `keys.json`](https://docs.acstuff.club/keys.json) 含 259 个键 → 文档 URL）· [CSP builds](https://docs.acstuff.club/general/csp-builds/) · [Reference configs](https://docs.acstuff.club/configs/reference-configs/) · 中文镜像 <https://docs.assetto.cn/> |

## 2. 支持层级定义（先定范围）

| 层 | 含义 | 本项目目标 |
| --- | --- | --- |
| **L0 文件级** | 能扫描/加载 CSP mod 的目录结构、`ext_config.ini`（INIpp）、`data.acd`、`extended-` 版本标记，不崩溃并输出诊断 | ✅ 必做 |
| **L1 声明式视觉** | 把静态材质/贴图/灯光/草/雨/颜色分级等参数映射到 Godot 材质与 FX 模块 | ✅ 必做（扩覆盖） |
| **L2 扩展物理子集** | 识别并选择性实现 AC/CSP 扩展物理参数（悬架/TC/气动 MAP/碰撞参数等） | ⚠️ 按边界挑选（见 §6） |
| **L3a 沙箱表现类 Lua** | 只读车/赛道状态 + 受控视觉/仪表/输入映射（CSP `script_render.lua`、Lua app、仪表脚本） | ✅ 第二阶段（复用现有 Lua 沙箱，见 §6.1–6.2） |
| **L3b 沙箱受控物理 Lua** | 固定步 `script.update(dt)` 白名单输入（`controllerInputs`、`ac.addForce` 夹紧） | ⚠️ 谨慎评估（确定性/权限，见 §6.1–6.2） |
| **L3c 任意代码与引擎 hook** | CSP `.fx` HLSL、INIpp `$"Lua"` / `[FUNCTION:]` / `[USE:*.lua]`、LuaJIT `ui.*`/`physics.*` 全 API、YEBIS/DLSS/FSR3 hook | ❌ **不做**（安全、许可、跨平台；见 §9） |

与已有兼容分级对齐：[`docs/visual-mods/visual-mods-compatibility-guide.md`](../visual-mods/visual-mods-compatibility-guide.md)
的 T0 素材 / T1 声明式 / T2 源码扩展 / T3 Fork，以及本方案的 L3a/L3b 沙箱脚本；
不做 T4 / L3c 任意运行时代码与着色器注入。

## 3. 本仓库现状盘点（代码级）

| 模块 | 已实现 | 缺口 |
| --- | --- | --- |
| `render/src/inipp.rs` | CSP INIpp 方言展平为标准 INI：`...` 自动索引、`[A,B]` 共享键、引号/续行/注释、`[INCLUDE]`/`[INCLUDE: path]` 与变量传参、`$Var`/`${Var}` 子集、`[DEFAULTS]`、`[@INIPP]`、`ACTIVE=0`；有 `render/tests/inipp_oracle.rs` 对照官方 MIT `ac-custom-shaders-patch/inipp` 用例 | `$"Lua"` 表达式、`[FUNCTION:]`/`[USE:*.lua]`、`[TEMPLATE:]`/`[MIXIN:]`/generator 未展开（产出逐行诊断） |
| `render/src/ext_config.rs` | `ExtConfigKind` 30+ 分类 → `BindingPlan`；已接入 ShaderReplacement / Material / Emissive / TextureOverride / GrassFx / Weather / RainFx / Smoke / Lighting / LightSeries / LightPollution / EmissiveLight / ExtraLight / Particles / TyresFx / BrakeDiscFx / ExtraFx / GenericFx / Animation / Condition / Include；ModelReplacement / Driver3d / ScriptableDisplay / Dash / Camera 仅识别保留数据；Physics / Audio / Gui 标记不在视觉范围 | 未覆盖 CSP 全量 259 键；条件表达式仅静态求值；`[MATERIAL_ADJUSTMENT_n]` 动态 `KEY_n/VALUE_n` 映射有限 |
| `render/src/fx/*` + `game/fx/` | Weather / Rain / Grass / Extra / Lighting / Particles / Brake Disc 模块化 FX，按质量与依赖排序；草地/雨天按 CSP 行为图谱修正过（见 `rendering-references.md`） | `PUDDLES_MATERIALS` / `SMOOTH`/`ROUGH`/`SOAKING_MATERIALS` 按材质分类未做；`[GRASS_FX_AREA_n]`/`MASK_*`、雨雾遮挡未做 |
| `render/src/report.rs`、`tools/render-inspect`、`ext/render` | 扫描 mod 输出材质覆盖率、ext_config 绑定、FX 模块与 warnings；Godot 侧 `AcVisualCompat` | 报告尚未按官方 `keys.json` 标出「缺失键 → 对应 CSP 文档」 |
| `physics/src/spec/*`、`assets/src/*` | AC 原生参数映射（`aero.ini [WING_n]` LUT、`drivetrain.ini`、`tyres.ini` 等） | 未解析 `VERSION=extended-` / `[_EXTENSION]` 与 CSP 扩展物理文件 |

## 4. CSP 配置体系地图（纠偏与真实入口）

### 4.1 加载优先级与语法

- 优先级：`extension/config/general.ini` / `loaded/*.ini` → 模组
  `content/{cars,tracks}/<id>/extension/ext_config.ini`；`[INCLUDE]` 原地展开并支持变量传参。
- 语法是 **INIpp**（[`ac-custom-shaders-patch/inipp`](https://github.com/ac-custom-shaders-patch/inipp)，MIT），
  不是普通 INI；`[DEFAULTS]`、`[TEMPLATE:]`/`[MIXIN:]`、`[FUNCTION:]`/`[USE:*.lua]`、
  `$"Lua"` 表达式属于预处理/代码层。

> **纠偏**：`[CONFIG]`、`[MATERIALS]`、`[SKY]`、`[FX]`、`[GRASS]`、`[RAIN]`、
> `[SHADOWS]`、`[POST_PROCESS]`、`[WATER]`、`[MIRRORS]` **不是** `ext_config.ini`
> 标准 section。`MATERIALS` 是节内过滤键；`[POST_PROCESS] ENABLED` 属 AC 原生
> `video.ini`；天空/水/镜由 WeatherFX、`[Material_Water]`、`[SMART_MIRROR]` 承担。

### 4.2 常见真实 section 与映射状态

| CSP 真实 section / 键 | 语义 | Godot/Vettura 对应 | 状态 |
| --- | --- | --- | --- |
| `[LIGHTING] LIT_MULT / SPECULAR_MULT / BOUNCED_LIGHT_MULT / EMISSIVE_MULT` | 光照强度与自发光倍率 | Godot 光能/材质 emission 缩放 | 已解析 |
| `[SHADER_REPLACEMENT_...]` `MATERIALS/MESHES/SHADER/PROP_n/RESOURCE_n/BLEND_MODE` | 静态材质/贴图/参数替换（`smCarPaint`、`nePBR_MultiMap` 等） | `recipes.toml` 材质家族 + `BindingPlan` | 已解析子集 |
| `[MATERIAL_ADJUSTMENT_n] KEY_n/VALUE_n/CONDITION` | 逐帧动态材质参数 | `fx/profile` 合并与 uniform 更新 | 部分 |
| `[TEXTURE_OVERRIDE_n]`、`[MODEL_REPLACEMENT_n]` | 贴图/模型替换 | 贴图覆盖已接；模型替换仅识别 | 部分 |
| `[GRASS_FX] GRASS_MATERIALS / SHAPE_SIZE / TEXTURE_GRID / MASK_*` | 程序化风格化草叶 | `game/fx/grass_fx.gd` + `grass_blade*.gdshader*`（公共实现 `grass_blade_common.gdshaderinc`） | 已接主体（分块流式、手写 LOD、渐变/AO、风浪、车/玩家推草）；`MASK_*`/`AREA_n`、curl 风未做 |
| `[RAIN_FX] PUDDLES_MATERIALS / SMOOTH / ROUGH / SOAKING / LINES_MATERIALS` | 按材质分类湿滑与积水 | 当前单一 `wetness` + 噪声 mask | **未做分类** |
| `[LIGHT_SERIES_n]` / `[LIGHT_POLLUTION]` / `[EMISSIVE_LIGHT]` | 动态灯光系列 | `fx/modules.rs` Lighting | 已解析子集 |
| `[EXTRA_FX]`、`[CONDITION_n]` | 屏幕空间效果与条件门控 | `FxProfile` 条件静态求值 | 部分 |
| `[EXT_COLOR_GRADING] FILE` / `[EXT_COLOR_CORRECTION_n]` / `[EXT_AUTO_EXPOSURE]` | YEBIS 后处理扩展、HaldCLUT/CM 16×1 LUT、自动曝光 | Godot tonemap + 自定义 ColorRect/gdshader LUT | 未做（T0 LUT 可先接） |
| `[SOL]` / `[SOL2]` / WeatherFX `weather_fx.ini` | Sol/Pure 天气与视觉微调（Sol 是独立 mod，`CONTROLLER=sol`） | `track::Weather` + `WeatherFrame` | 见 [`atmosphere-weather.md`](atmosphere-weather.md) |
| `[Material_Water] Type=POND/LAKE/POOL/SEA/OCEAN`、`[SMART_MIRROR]` | 水面与后视镜 | 水面 shader / `car_mirror.gd` | 未做/部分 |

参考：[Reference configs](https://docs.acstuff.club/configs/reference-configs/)、
[Shader replacements](https://docs.acstuff.club/configs/shader-replacements/)、
[Grass FX](https://docs.acstuff.club/tracks/grass-fx/)、
[RainFX](https://docs.acstuff.club/tracks/rainfx/)、
[Extra options](https://docs.acstuff.club/post-processing/extra-options/)、
[rustyAC `docs/csp/rendering_config.md`](https://github.com/thesupersupersigma/rustyAC/blob/master/docs/csp/rendering_config.md)（只读行为）。

## 5. 扩展物理体系（车与赛道）

**开关机制**：车 `data/car.ini [HEADER] VERSION=extended-2`（或 `extendedV2-N`，原版因无法解析整数而
主动拒绝加载，CSP 拦截并置扩展标记），可加 `[_EXTENSION] REQUIRED_VERSION=<CSP build ID>`；
赛道 `data/surfaces.ini [SURFACE_0] WAV_PITCH=extended-0`；全局
`extension/config/general.ini [PHYSICS_EXPERIMENTS] EXTENDED_PHYSICS=1`。
Car 数据没有统一的 `[PHYSICS]` 节，CSP 是在 AC 原版 13 个 ini/LUT 与 `data.acd` 内追加
`[_EXTENSION*]` 与扩展文件（[Enabling extended physics](https://docs.acstuff.club/cars/physics/enabling-extended-physics/)）。

| 文件 / 节 | 扩展语义 | 与本项目关系 |
| --- | --- | --- |
| `suspensions.ini` `TYPE=COSMIC`/DWB2、`BODY_n`、`[_EXTENSION_FLEX]`；`dampers.ini`、`bumpstops.ini` | 多刚体/柔性悬架 | `physics::spec::suspension` 当前为 AC 原生；与 v3 后端分层/损伤几何偏移有交集 |
| `tyres.ini` `LATERAL_RAYS/MAX_RAY_ANGLE`、`[THERMAL_MODEL] VERSION=4`、多射线接地 | 分层热模型与多射线 | 项目非目标「不自研完整轮胎模型」，只选择性兼容数据、不照搬求解器 |
| `electronics.ini [TRACTION_CONTROL_2] / [TC_CONTROLLER_n]` | 1D/2D LUT 控制器 | `world/src/vehicle/aids.rs` 已有 ABS/TC，可扩展数据来源 |
| `aero.ini [MAP_n]` / `[FAN_n]`、`engine.ini [FUEL_CONSUMPTION]`/`[TURBO_n]` | 双轴气动 MAP、燃油与涡轮扩展 | `physics/src/spec/aero.rs`、`engine.rs` 可按需扩展 |
| `surfaces.ini [_EXTENSION]`、`[COLLISION_PARAMS_*]`、`[COLLIDER_CAPSULE/CYLINDER/SPHERE/BOX/PLANE_*]`、`AC_POBJECT_*`、`CUSTOM_RAYCASTER` | 赛道碰撞参数、几何碰撞体、动态物体 | 与 [`physics-collision-design.md`](../physics/physics-collision-design.md) 的 `WorldBackend`、碰撞分层/CCD 直接对应 |
| `ctrl_*.ini`、`setup.ini [CUSTOM_SCRIPT_ITEM_n]` | 35 个新动态输入 `SCRIPT_0..255` | 与 [`physics-events-design.md`](../physics/physics-events-design.md) 的事件契约可衔接 |

## 6. Lua、Python 与服务器/回放

- `content/cars/<id>/data/script.lua`：**333 Hz 物理线程**，`script.update(dt≈0.003)` / `script.reset()`，
  无 IO；`ac.accessCarPhysics()` 可改踏板/挡位/转速/损伤/胎压，`ac.addForce`，
  `controllerInputs[0..255]` → `SCRIPT_n`；可选 `script_render.lua`。通用 API 为
  `ac.*` / `ui.*`（Dear ImGui）/ `physics.*`（约 107 函数，受赛道权限门控）。
  App 位于 `apps/lua/<App>/manifest.ini` + `<App>.lua`（[Physics scripts](https://docs.acstuff.club/cars/physics/physics-scripts/)、
  [Lua apps](https://docs.acstuff.club/lua/lua-apps/)、[Lua SDK](https://github.com/ac-custom-shaders-patch/acc-lua-sdk)）。
- **不执行 Lua**：本项目安全边界明确「不运行任意 Lua」。社区车（如 VRC Formula Alpha 等
  重度依赖 `script.lua` 实现 ECU/控制器的车）无法等价运行，**必须在兼容报告中标出并降级**。
  常见脚本语义（数字仪表、灯光、雨刷、换挡保护）按节点名约定或数据驱动规则替代，
  如 Phase 12 仪表盘已用 `RPM_NEEDLE` / `LIGHT_1` 节点名实现（见 roadmap）。
- Python app、CSP-only 服务器 flags、CSP 新回放格式（`docs.acstuff.club/general/replay-format/`）
  属周边生态，当前不在范围内；但回放格式文档可作为未来回放解析的参考。

### 6.1 沙箱 Lua 模组支持方案（L3a / L3b）

**现成基础**：[`race-control/src/script.rs`](../../race-control/src/script.rs) 已用
`mlua 0.12`（`lua54` + `vendored` + `send`）落地确定性沙箱，约束见
[`docs/rules/ruleset-bundle-guide.md`](../rules/ruleset-bundle-guide.md) §4.3–4.5：
只开 `string`/`table`/`math`/`utf8`；不开 `os`/`io`/`package`/`debug`/`require`/`load`/`dofile`；
不提供 `pairs`/`next`（避免 Lua 5.4 表哈希随机导致跨端不一致，改给 `keys_sorted()`）；
`math.random` 按 `(tick, car)` 播种；单次调用 20 万条 VM 指令预算 + `set_global_hook`；
脚本摘要折入规则摘要，出错整场停用并报 error。这套模型可直接复用到 mod 脚本。

**落地步骤**：

1. **抽出共用纯 Rust 沙箱库**（如顶层 `script-host/`，遵循「新纯库→顶层新目录」）：
   把 `ScriptHost` 的 `Lua::new_with`、harden、指令预算、确定性 PRNG、失效脚本追踪
   从 `race-control` 抽出，两边共用；`race-control` 与 `world`/`game` 不互相依赖。
2. **定义 mod 脚本清单**：在 mod 的 `extension/` 下声明入口、权限等级（`visuals` / `controls`）、
   API 版本与源码摘要；摘要与脚本内容一起校验，变更即失配并警告。清单**只声明需求、不授予权限**，
   特权一律走 §6.2 的系统设置显式授权与运行前门禁。
3. **L3a 表现类脚本（先做）**：在渲染/60 Hz 帧调用（不进 600 Hz 物理步），
   只读暴露 `ac.getCarState` / `ac.getTrackState` 的纯数据投影（含 `VehicleSnapshot`、
   `PhysicsEvent` 只读视图），只允许写**视觉参数**（仪表贴图/灯光/雨刷/动画/显示文本），
   对应 CSP `script_render.lua`、Lua app 与仪表脚本。输出不回写物理状态，
   不改变 `DamageState` 与 golden replay。
4. **L3b 受控物理脚本（第二阶段，需确定性评审）**：
   - CSP `script.lua` 是 333 Hz 物理线程，本项目固定 1/600 s；须明确步长换算与
     `script.update(dt)` 对齐策略（建议每物理步驱动、dt=1/600，或按 333 Hz 分频并留文档）。
   - 只开白名单 API：`controllerInputs[0..255]` → `Controls`（`target_gear`、DRS/ERS/手刹）、
     `ac.addForce`（作用点与力大小夹紧后进入 `world` 统一施力）、只读车况；
     **禁止** `ac.accessCarPhysics()` 直接改 `rpm`/`gear`/`damage`/`tyre_pressure`——
     否则会绕过 `Controls::clamped`、[`physics-events-design.md`](../physics/physics-events-design.md)
     的事件流与 [`physics-damage-design.md`](../physics/physics-damage-design.md) 的损伤闭环。
   - 预算收紧（600 Hz 下建议 2 万指令/步）、内存上限、按车隔离；脚本源码摘要折入
     golden replay hash；脚本抛错或超预算即整场停用并降级为原生控制，HUD/日志可见。
5. **明确不做 L3c**：LuaJIT 专有语法、CSP `ui.*`（Dear ImGui）、`physics.*` 107 个
   AC 内部函数、文件 IO/热重载、任意 `ac.accessCarPhysics()` 写通道。依赖这些的
   重度脚本车（如高阶 F1 模组）在兼容报告中标为「脚本不兼容/降级」，不假装支持。

### 6.2 权限模型与运行前安全门禁（强制策略）

> **总原则：默认最小权限；任何触及本机内容的权限一律默认禁止，必须由用户在系统设置中显式开启；
> 未开启时运行前检测必须显式报错并阻止加载/开赛，禁止静默忽略、降级后继续运行或弹 warning 了事。**

#### 默认允许的「正常模组权限」（白名单）

| 方向 | 允许内容 |
| --- | --- |
| 只读 | 本车 / 赛道 / 会话的纯数据投影（`VehicleSnapshot`、`Weather`、`PhysicsEvent`、计时、旗语） |
| 受控写 | `Controls`（含 `target_gear`）、`controllerInputs[0..255]`、经夹紧的 `ac.addForce`、有效参数乘子（扭矩/气动）；`DamageState` / `EngineEvent` 等只通过事件与受控通道表达 |
| 表现层 | 仪表贴图 / 灯光 / 雨刷 / 动画 / HUD 文本等视觉输出，不回写物理状态 |

全部运行在 §6.1 的 `mlua` 沙箱内：确定性、指令预算、禁用 `os`/`io`/`package`/`debug`/`load`/
`dofile`/`pairs`/`next`。

#### 特权权限（默认一律禁止）

凡**访问或影响本机内容**的操作都归入特权集，**不默认允许**：

- 文件与目录：`io`、`os`、`require`、`load`/`loadfile`/`dofile`、读写用户目录/mod 文件/存档、
  目录列举、本地文件热重载；
- 系统与进程：环境变量、时间与系统信息、进程/子进程、注册表/系统设置、剪贴板、原生 DLL/FFI 加载、
  任意内存访问；
- 网络：socket、HTTP、上传下载、联机消息；
- 越界控制：修改其它车辆/全局物理（`physics.*`）、修改游戏安装目录或其它 mod、任意
  `ac.accessCarPhysics()` 裸写通道。

mod 的清单（manifest）**不能自行提权**；声明了特权能力也不会自动生效。

#### 用户显式授权方式

- 唯一授权入口是**游戏内系统设置页**（`game/settings_popup.tscn`，持久化到 `user://settings.cfg`），
  按权限逐项独立开关，例如「允许模组脚本访问本机文件」「允许模组脚本使用网络」，
  **默认值全为 `false`**；CLI 参数、环境变量、mod 配置均不能绕过。
- 每个开关需附明确风险说明与 zh_CN / en 双语文案；关闭开关立即撤销对应能力。
- 即使开启，也只按**最小权限**授予：仅对显式声明并校验源码摘要的该 mod 生效，
  文件访问限制在该 mod 自身目录内，路径越界立即拒绝并报错。

#### 运行前检测与显式报错（Pre-run Gate）

1. **加载/开赛前扫描**：由 `ScriptHost` 与 mod 清单做静态能力审查（已引用的 API、清单声明的特权项、
   摘要校验）。只要脚本请求了任一未在系统设置中开启的特权权限，**立即返回明确的加载错误并中止
   该 mod / 该会话**，不得静默忽略、自动降级后继续或只打一条 warning。
2. **报错必须包含**：mod 名称、脚本路径、请求的权限项、未开启的设置项名称与打开路径
   （例：`模组脚本请求“本机文件访问”，未启用。请到 设置 → 模组脚本权限 → 允许本机文件访问
   后重试`），同时写入日志（`error` 级）与 HUD/弹窗提示（i18n）。
3. **运行期兜底**：若脚本通过动态构造等途径在运行期触达特权 API，同样立即终止该脚本并显式报错、
   记录 error，不静默吞；若设置了对应开关但访问越界（路径不在该 mod 目录），同样显式报错。
4. **不得绕过**：`render-inspect` 等离线诊断工具只报告权限需求，不提供提权开关；
   回放/联机加载同样执行同一门禁，保证两端权限判定一致。

#### 验收用例

- 默认设置下加载含 `io.open` 的 Lua mod → 运行前显式报错并阻止开赛，日志有 error，不进入比赛；
- 关闭开关时运行期动态触达 `io`/`os` → 立即终止并显式报错；
- 开启「允许本机文件访问」后仅能读写该 mod 自身目录，访问 `user://` 其它路径或系统目录 → 拒绝并报错；
- 关闭开关立刻失效；所有提示与设置项具备 zh_CN / en 文案。

## 7. 分阶段引入路线

| 阶段 | 内容 | 验收 |
| --- | --- | --- |
| **P0 配置链补全** | 用官方 [`keys.json`](https://docs.acstuff.club/keys.json) 的 259 键建立覆盖清单；补全 INIpp 模板/`[TEMPLATE:]`/`[MIXIN:]` 安全子集；按官方优先级链合并 `general.ini` / `loaded/*.ini` / mod `ext_config.ini`；识别 `data.acd` 优先于 `data/` 与 `extended-` 标记 | 扫真实 mod 输出「支持/降级/不支持」键清单与对应官方 doc URL；未知项不静默吞 |
| **P1 视觉映射深化** | `[GRASS_FX_AREA_n]`/`MASK_*`、`[RAIN_FX]` 材质分类（`PUDDLES`/`SMOOTH`/`ROUGH`/`SOAKING`）、`[EXT_COLOR_GRADING]` LUT、动态 `[MATERIAL_ADJUSTMENT_n]`、`[SMART_MIRROR]` 参数 | 选 2–3 个真实 CSP 赛道对比截图与降级报告；草地/雨天参数随材质生效 |
| **P2 扩展物理子集** | 识别 `VERSION=extended-` / `[_EXTENSION]`；在 `WorldBackend` 契约下支持 `surfaces.ini` 碰撞参数与几何碰撞体；按项目边界择取 `electronics.ini` TC、`aero.ini [MAP_n]`、`engine.ini` 涡轮扩展 | 与 [`physics-collision-design.md`](../physics/physics-collision-design.md) TC-006～010 一起验收；不触碰「不自研完整轮胎模型」非目标 |
| **P3 报告与作者指南** | `render-inspect` 增加 CSP 依赖/降级清单、`keys.json` 覆盖率与 `script.lua` 使用检测；更新 [`visual-mods-compatibility-guide.md`](../visual-mods/visual-mods-compatibility-guide.md) 与 i18n 文案 | mod 作者能据报告判断需要改哪些声明式参数或哪些脚本会降级；玩家能看到明确原因 |
| **P4 沙箱 Lua（L3a → L3b）** | 抽共用 `script-host` → §6.2 权限模型与系统设置开关 → 运行前门禁/显式报错 → L3a 只读表现脚本 → 评审后 L3b 白名单物理脚本 | 复用 `race-control` 的确定性沙箱测试；§6.2 全部验收用例通过；超预算/报错整场停用；golden replay 一致；未授权特权 API 明确报错并阻止加载 |

## 8. 风险与边界

- **法律**：不分发/逆向 CSP `dwrite.dll`；公开 MIT 着色器与 INIpp 可借鉴但保留版权声明；
  rustyAC 的 CSP 文档为 GPL 项目行为观测，只读不拷代码。
- **跨平台**：本项目目标含 macOS-arm64 与 Android，CSP 的 DX11/YEBIS/Windows hook 完全不可用；
  一切映射必须落在 Godot 4.8 Forward+/Mobile 与纯 Rust 可 headless 测试的能力内。
- **安全**：不执行任意（未沙箱）Lua、`.fx` HLSL 与任意 INIpp `$"Lua"`；
  沙箱 Lua 只允许 §6.2 默认白名单；本机内容相关权限（IO/系统/网络/原生扩展）默认禁止、
  仅由用户在系统设置逐项显式开启，未开启时运行前显式报错阻止加载（§6.2）；
  所有配置与脚本输出数据化并夹紧阈值，
  与 `Controls::clamped` 同一原则。
- **确定性/性能**：扩展物理参数进入固定 1/600 s 与 golden replay；大文件扫描只发生在加载/诊断期，
  不在每帧运行（沿用 `render` 边界）。
- **预期管理**：明确告知用户「CSP mod 可加载 ≠ 与 AC+CSP 逐像素/逐物理一致」，
  重度 Lua/ExtraFX/WeatherFX compute 依赖的 mod 必然降级。

## 9. 权威资料索引

- CSP 官方文档与键索引：<https://docs.acstuff.club/> · <https://docs.acstuff.club/keys.json> · <https://docs.acstuff.club/general/csp-builds/>
- CSP 官网与 CM：<https://acstuff.club/patch/> · <https://acstuff.club/app/>
- 官方配套仓库：<https://github.com/ac-custom-shaders-patch> · <https://github.com/ac-custom-shaders-patch/acc-extension-config> · <https://github.com/ac-custom-shaders-patch/inipp> · <https://github.com/ac-custom-shaders-patch/acc-lua-sdk> · <https://gitlab.com/ac-custom-shaders-patch/public/acc-shaders>
- 行为观测（GPL，只读）：<https://github.com/thesupersupersigma/rustyAC/blob/master/docs/csp/rendering_config.md> · <https://github.com/thesupersupersigma/rustyAC/blob/master/docs/csp/physics_config_and_api.md>
- 中文镜像：<https://docs.assetto.cn/> · 参考配置实例：<https://github.com/ac-custom-shaders-patch/acc-extension-config/blob/master/config/tracks/ks_brands_hatch.ini>
- 本仓库相关：[`../rendering/rendering-references.md`](../rendering/rendering-references.md) · [`../visual-mods/visual-mods-compatibility-guide.md`](../visual-mods/visual-mods-compatibility-guide.md) · [`../fx/fx-architecture.md`](../fx/fx-architecture.md) · [`../physics/physics-collision-design.md`](../physics/physics-collision-design.md)
