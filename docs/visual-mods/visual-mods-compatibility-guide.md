# 视觉模组兼容指南

本文面向两类人：

- **玩家**：把 AC 视觉模组放进 `mods/`，想知道哪些能直接用、哪些会降级；
- **视觉模组作者**：想为 Vettura 贡献 shader / 材质 / FX。

> 设计原则：**素材和参数可热加载；shader 与渲染行为进源码。**
> 不运行 CSP `.fx`，不执行任意（未沙箱）Lua，不做运行时替换；
> 沙箱白名单 Lua 的支持分层见 [`../plans/csp-support.md`](../plans/csp-support.md) §6.1。
> 模组脚本**默认只允许正常权限**；任何本机内容访问（IO、系统、网络、原生扩展等）
> 默认禁止，必须由用户在系统设置中显式开启，未开启时运行前显式报错阻止加载
> （见 [`../plans/csp-support.md`](../plans/csp-support.md) §6.2）。

> CSP 全栈支持目标、官方文档与配置键地图见
> [`../plans/csp-support.md`](../plans/csp-support.md)。

## 1. 兼容分级

| 档位 | 用户做什么 | 是否需要改源码 |
| --- | --- | --- |
| **T0 素材** | 皮肤、贴图、PP LUT、天气预设 | 否 |
| **T1 声明式** | `ext_config.ini`、`visual.toml` 参数覆盖 | 否 |
| **T2 源码扩展** | 新 shader / 新 FX 模块 / RenderFeature | 是（PR 或 fork） |
| **T3 Fork** | 深度改渲染管线 | 是 |

不做 T4：运行时 shader / 代码注入。

## 2. 现在能自动处理什么

### 2.1 材质

`render/data/recipes.toml` 覆盖常见 AC shader：

- `ksPerPixel` / `ksPerPixelNM` / `ksPerPixelMultiMap`
- `ksPerPixelReflection` / `ksMultilayer_fresnel_nm`
- `ksWindscreen` / `ksGlass`
- `ksEmissive`
- `ksBrakeDisc`
- `ksTyres`
- `ksTree` / `ksGrass` / `ksFlags`
- `ksSkidMarks` / `ksDecal`

未知 shader → fallback + 报告，不阻断加载。

材质层现在还会：

- 把 `ksEmissive` / `*_emissive` 的 `txEmissive`（没有则 `txDiffuse`）接进
  EMISSION，车灯/屏幕/招牌保留贴图细节；
- 树叶/草/旗帜类 shader 双面渲染（KN5 里常见单面卡片）；
- 车窗保持固定半透明，不用屏幕空间折射移动玻璃后的景物（避免座舱视角错位）；
- 湿路面由 RainSystem 运行时恢复部分介电高光（细节见
  [`docs/rendering/rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md)）。

### 2.2 `ext_config.ini`

CSP 的 `ext_config.ini` 用的是 **INIpp 方言**（官方 MIT 实现
`ac-custom-shaders-patch/inipp`），不是普通 INI。`render/src/inipp.rs` 先将其
展平为标准 INI，再交给下面的解析与绑定：

- 已展开：`...` / `…` 自动索引（`[SHADER_REPLACEMENT_...]`、`PROP_...`）、
  `[A, B]` 共享键值、引号/转义/续行/行内注释、`[INCLUDE]` / `[INCLUDE: path]`
  原地展开与变量传参、`$Var` / `${Var}`（子集、`:count` / `:exists` / `:vecN` 等）、
  `[DEFAULTS]`、`[@INIPP]`、`ACTIVE = 0`；
- 未展开（产出逐行诊断，不静默吞掉）：`$"Lua"` 表达式、`[FUNCTION:]` /
  `[USE:*.lua]`、`[TEMPLATE:]` / `[MIXIN:]` / generator。前两类按项目安全边界
  不执行任意 Lua；模板类需第二阶段补齐。

已解析/映射：

- `[SHADER_REPLACEMENT_...]`
- `[TEXTURE_OVERRIDE_...]`
- `[MATERIAL_...]` / `[EMISSIVE_...]`
- `[LIGHTING]` / `[LIGHT_SERIES_...]` / `[LIGHT_POLLUTION]` / `[EMISSIVE_LIGHT_...]`
- `[EXTRA_LIGHT_...]`
- `[PARTICLES_...]` / `[SMOKE_...]`
- `[RAIN_FX]`
- `[WIND]` / `[WEATHER_FX]`
- `[GRASS_FX_...]`
- `[TYRES_FX_...]`
- `[BRAKE_DISC_FX]`
- `[EXTRA_FX]` / `[EXTRA_FX_SSAO]` / `[EXTRA_FX_SSR]` / `[EXTRA_FX_BLOOM]` / `[EXTRA_FX_DOF]` / `[EXTRA_FX_MOTION_BLUR]` / `[EXTRA_FX_SHARPEN]`
- 其他 `*_FX*` section → `vettura.fx.generic` 兜底记录
- `[CONDITION_...]`（简单条件）
- `[INCLUDE]`（递归、防环）

已识别但暂未接入渲染：

- `[ANIMATION_...]`
- `[MODEL_REPLACEMENT_...]`
- `[DRIVER3D_...]`
- `[SCRIPTABLE_DISPLAY_...]`
- `[DASH_...]`
- `[CAMERA_...]`

视觉范围外：

- `[PHYSICS]` / `[TYRES]`
- `[AUDIO]` / `[SOUND]`
- `[GUI]` / `[UI]`
- `[SCRIPT_...]` / 任意 Lua

未知 section 会进入报告，不会静默吞掉。

### 2.3 FX 模块

| 模块 | 当前实现 |
| --- | --- |
| Weather | 复用 `weather_visuals.gd`，同步 WorldBody 天气 |
| Rain | `game/fx/rain/`：GPUParticles 双层雨丝、湿材质、水花、MultiMesh 涟漪、可选屏幕雨痕 |
| Grass | 按 `GRASS_MATERIALS` 三角形分块 + 确定性流式撒草 + 图集 MultiMesh 草 + 手写 LOD；有符号风浪/Flutter、渐变与假 AO、湿草、车/玩家推草；`ultra` 不再有全赛道常驻层 |
| Lighting | LIGHT_SERIES / EMISSIVE_LIGHT → Omni/SpotLight3D |
| Particles | SMOKE / PARTICLES → GPUParticles3D |
| Brake Disc | 刹车盘温度 → emission |
| Tyres | TYRES_FX 贴图替换（含 `extension/textures` zip） |
| Extra | Bloom/tonemap/adjustment，桌面 Forward+ 的 SSAO/SSIL/SSR；体积雾由天气开 |
| Generic | 未识别 `*_FX*` section 的兜底记录 |

入口：把 `game/fx/fx_runtime.tscn` 放到 `WorldBody` 同级；它会自动 attach。
详见 [`game/fx/README.md`](../../game/fx/README.md) 与 [`docs/fx/fx-architecture.md`](../fx/fx-architecture.md)。

### 2.4 涂装（`skins/`）

车模目录下的 `skins/<涂装名>/` 是 AC 的标准涂装结构，现在已经能被选择和应用：

- **扫描**（`assets/src/car.rs` 的 `CarFolder::skins()`）：目录名就是涂装 id；
  显示名取 `ui_skin.json` 的 `skinname`，缺失用目录名；多套同名（Porsche 992
  有 4 套都叫 `Porsche AG`）自动补 `· <目录名>` 区分。隐藏目录跳过。
- **预览**：`preview.jpg` / `preview.jpeg` / `preview.png` / `livery.png`，
  选择面板右侧显示，HUD 车手卡片也用它（优先当前涂装）。
- **贴图覆盖**（`godot/kn5/src/cache.rs` 的 `Livery`）：涂装目录里的同名文件
  覆盖 KN5 内嵌贴图，其余贴图（轮胎、内饰、车手）保持原厂。匹配不区分大小写，
  并且按文件名与去扩展名的 stem 各建一份索引——涂装用 `.png` 覆盖 `.dds`
  也能命中。覆盖贴图解码失败会回退内嵌贴图并打 warning，不会把整车变白。
- **缓存**：贴图/材质缓存键是 `(KN5 路径, 涂装目录)`，同一台车不同涂装可以
  同时在场（玩家 + AI），切回原厂也不用重新解码。
- **入口**：大厅「车辆库」面板右侧的涂装列（`game/garage.tscn`，选车即列出这台车
  的 skins，选中当场写 `GameSettings.skin_for_car()`）；展厅仍用独立的
  `game/livery_picker.tscn`（那里没有车辆列表）。按车目录
  记忆在 `settings.cfg` 的 `garage/skins`；驾驶页生成车辆、展厅预览、HUD
  缩略图都读同一份选择。

不支持：涂装里的 `data_override/`（物理参数覆盖）与皮肤级 `ext_config.ini`
shader 替换——前者属于物理数据链，后者按本文的 T2 规则走源码扩展。


## 3. 用户：怎么检查一个 mod

```bash
cargo run --manifest-path tools/render-inspect/Cargo.toml -- "mods/某车包"
cargo run --manifest-path tools/render-inspect/Cargo.toml -- "mods/某车包" --json
```

报告示例：

```text
kind: car
kn5:   1/70 parsed
materials: 19/23 mapped (82.6%), 4 unknown
  unknown shaders:
    ksPerPixelMultiMap_NMDetail: 3
ext_config: 335 sections, 24/335 supported
  material overrides: 2, texture overrides: 0, fx patches: 0
fx: 8 enabled, 4 disabled (quality medium)
warnings: ...
```

看到未知 shader 时：

1. 先确认它是否影响主要视觉（车身/玻璃/路面）；
2. 在 `render/data/recipes.toml` 加配对；
3. 如果是复杂自定义 shader，提交 T2 PR 或在报告里标记为降级。

游戏内也可以通过 `AcVisualCompat` 调：

```gdscript
var compat := AcVisualCompat.new()
print(compat.inspect_text("res://mods/某车包"))
```

## 4. 作者：三条贡献路径

### 路径 A：只做皮肤/贴图/PP/天气

- 按 AC 习惯放 `skins/`、贴图、PP LUT、天气配置；
- 确保引用路径在 mod 目录内；
- 跑 `render-inspect` 检查覆盖率；
- 不需要改源码。

### 路径 B：做材质/视觉配置

- 用 `ext_config.ini` 的声明式 section，或提供 `visual.toml`；
- 不要依赖 `[SCRIPT_...]` / 任意 `.fx`；
- 参数必须能映射到已注册材质家族/FX 配置；
- 未知项会在报告里列出。

### 路径 C：做新 shader / 新 FX（源码）

1. 材质：在 `render/data/recipes.toml` 加 recipe；shader 实现放 `render/shaders/`（后续）并接到 `gdext` 材质创建；
2. FX：在 `render/src/fx/modules.rs` 加 `FxDefinition`，声明 scope/依赖/质量/成本；
3. 在 `ext/render/src/fx` 实现渲染桥（材质/灯光/粒子/SubViewport）；
4. 加测试：启用、依赖、质量门槛、快照；
5. 更新 `docs/fx/fx-architecture.md`。

## 5. 为什么不支持 `.fx`

`.fx` 是 HLSL/Effect 风格 shader，依赖 CSP 注入的：

- `PS_IN`（`Tex`/`PosH`）
- `g*` uniform（`gTint`/`gTexel`/`gColor`…）
- `tx*` 纹理槽
- `sam*` 采样器
- render state / technique / pass

跨平台没有成熟的 `.fx` Effects 运行时；运行任意 shader 也有安全/性能/许可问题。
所以：

- 简单 `.fx` 可以人工/离线对应到 `.gdshader`；
- 复杂 `.fx`（车模预览、后处理）用原生 SubViewport/WorldEnvironment 重新实现；
- 未知 `.fx` → 降级 + 报告，不执行。

## 6. 许可

- 不要提交别人的车模/贴图/声音/shader 到仓库；
- 只接受原创或宽松许可的贡献；
- CSP 是闭源商业软件，不能复制其代码/资源；
- GT7 HUD 等 Strict 许可模组不能分发衍生作品；
- 游戏运行时读取用户本地 `mods/`，不随包分发内容。
