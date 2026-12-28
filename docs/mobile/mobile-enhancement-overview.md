# 移动端增强总览

> **移动端适配的总入口与现状索引**。三份文档分工明确：
> - 本文：平台能力矩阵、已落地/待推进指针、验收方式与文档地图；
> - [`plans/ios-port.md`](../plans/ios-port.md)：iOS 移植历史方案与实测依据（**已搁置档案**，不实施）；
> - [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md)：全项目优先级排序与逐项勾选状态。
>
> 具体参数、实现细节和踩坑记录只维护在对应专题文档里，本文不复制第二份。

## 1. 一句话现状

Android 已能出 APK 并在真机运行（移动渲染档位、触屏踏板/滑杆、体感输入、手机 HUD、SAF 模组根目录、ADB 真机自动化测试）；2026-12-26 在小米 13（Android 17 / arm64-v8a）完成移动端增强回归：赛道/车辆视觉与合批分帧、大厅预热、取消加载、Android 返回键与触屏油门均实测通过。**已知遗留**：FMOD 2.02.22 在该机 `Studio::create` 返回 error 28（进入 drive 无音频，游戏照常运行），待升级 SDK 复测。**iOS 适配已搁置（保留但不做）**，当前不具备适配能力，历史方案见 [`plans/ios-port.md`](../plans/ios-port.md) 顶部决策。

当前移动端增强聚焦 **Android 与移动端通用功能**，执行顺序以 [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) 的「优先级总览」为准（Phase 11 为已搁置的 iOS 存档，不参与排序）。

## 2. 平台能力矩阵

| 维度 | Android（已支持） | iOS（已搁置，仅留记录） | 桌面 | 详细文档 |
| --- | --- | --- | --- | --- |
| 渲染后端 | Mobile | Mobile | Forward+ | [`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) §1 |
| 渲染档位 | `RenderTier`：非低端像素预算 1920 px / 动态 80%~100%，低端 1600 px / 50%、2 级 CSM/64 m、glow 2 级、双线性上采样、非低端 2x MSAA + FXAA | 同左 | 完整屏幕空间效果 + 动态分辨率/上采样/VRS | [`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) §3.1–3.4、[`game/render/README.md`](../../game/render/README.md) |
| 进赛道加载 | 物理先就绪；赛道/车辆视觉与合批分帧、加载页可取消；大厅预热解析/AI 线；加载期间关闭 3D 渲染并隐藏触屏控件 | 同左（未验证） | 同左（桌面 8 ms/帧预算；移动端 14 ms/帧） | [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §13 |
| 贴图与网格 | 超 1024 边降采样、ETC2、4× 各向异性、运行时 LOD（默认「平衡」） | 同左 | 不限尺寸、S3TC、8× 各向异性、LOD 默认关 | [`godot-integration.md`](../godot/godot-integration.md)、[`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) §3.7 |
| 输入 | 多点触屏（双按钮/半屏踏板 + 转向滑杆）、倾斜转向/体感视角四模式、震动、外接手柄 | 同左；传感器真机未验证 | 键鼠、手柄、方向盘/踏板 | [`game/README.md`](../../game/README.md)、[`plans/controls-interface.md`](../plans/controls-interface.md) §5、[`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §14 |
| 传感器开关 | `project.godot` 必须显式开 `sensors/enable_gravity` 与 `enable_gyroscope`，否则恒为零向量 | 同左（待真机验） | — | [`AGENTS.md`](../../AGENTS.md) 已知坑 12 |
| 模组与用户数据 | SAF 选空根目录 +「所有文件访问」；`user://` 为应用私有目录 | `user://` 落在「文件」App 可见的 `Documents`，不需要 SAF | `user://` 直接可见 | [`user-data-directory.md`](../user-data/user-data-directory.md)、[`logging-channels-reference.md`](../logging/logging-channels-reference.md)、[`plans/ios-port.md`](../plans/ios-port.md) §1–2 |
| 音频 | FMOD 默认开启，运行期 `.so` 注入 APK `lib/<abi>/`；**真机实测 SDK 2.02.22 在 Android 17 `Studio::create` 失败（error 28），当前无音频；且这两个预编译库仍为 4 KiB ELF 对齐**，待升级 SDK | 首版不开 FMOD，引擎内置音频兜底；静态链接留到 P4 | FMOD 动态库旁置 | [`audio-integration.md`](../audio/audio-integration.md)「已知边界」、[`plans/ios-port.md`](../plans/ios-port.md) §6 |
| 安全区与返回 | `SafeArea` + `TouchPedals` 安全区 insets；Android 返回键进统一导航栈 | Home 指示条避让与返回手势待验 | 无安全区 | [`godot-integration.md`](../godot/godot-integration.md) 注意事项、[`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §16 |
| HUD | 16 种风格，`tm_phone.gd` 手机紧凑布局（底部为滑杆留位）；`gt7`/`classic` 为独立实现，未接手机布局 | 同左 | 全风格可用 | [`game/hud/README.md`](../../game/hud/README.md) |
| 构建产物 | `python3 scripts/build.py apk` → `build/android/Vettura.apk`；CI 出 dev 包 | 导出 Xcode 工程，签名打包在 Xcode（尚未实现） | 平台可执行包 | [`build-guide.md`](../build/build-guide.md)、[`plans/ios-port.md`](../plans/ios-port.md) §4 |

> iOS 列只保留历史方案设想，**均未实施、不排期、不作为开工前置或验收项**。

## 3. 现状与待推进（只做指针）

**已落地**

- 渲染：移动端档位集中到 `RenderTier`、像素预算动态分辨率、不读屏暗角、`VETTURA_FORCE_MOBILE` 桌面模拟 —— [`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) §3.1–3.2
- 界面与输入：手机 HUD 布局、触屏踏板/转向滑杆、安全区避让、体感模式与转向联动视角、座舱仪表盘 —— [`game/hud/README.md`](../../game/hud/README.md)、[`game/README.md`](../../game/README.md)、[`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §12、§14、§16
- 加载：大厅预热 + 物理先就绪 + 赛道/车辆视觉与合批分帧 + 协作式取消 + 首帧预热；Android 真机已回归 —— [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §13
- 真机验证：`scripts/android_device_test.py` ADB 全流程测试（五组用例；真机结果见 [`CHANGELOG.md`](../../CHANGELOG.md)）—— [`scripts/README.md`](../../scripts/README.md)「Android 实机自动化测试」

**待推进**（按 [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) 优先级总览）

1. Android FMOD：升级 SDK 解决 `Studio::create` error 28 与 16 KB ELF 对齐，再验真机声音 —— [`roadmap §17`](../roadmap/project-roadmap.md)、[`audio-integration.md`](../audio/audio-integration.md)「已知边界」
2. 性能分析续项：网格上传 / 物理 step 分段（真机已发现加载 3D 渲染争用并修，见 §13）—— [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §8
3. GDScript 平台条件编译迁移与 `platform/<tag>/` 收敛 —— [`platform/README.md`](../../platform/README.md)、[`build-guide.md`](../build/build-guide.md) §5.7、[`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §15
4. 自定义 HUD、电子后视镜 —— [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) §10、§12

> iOS 适配整组已搁置，不计入本清单；见 [`plans/ios-port.md`](../plans/ios-port.md) 顶部决策。

## 4. 验收与真机测试

**桌面冒烟（可覆盖大部分移动端分支）**

把下面的 `godot` 换成本机引擎路径（macOS 如 `/Applications/Godot.app/Contents/MacOS/Godot`）：

```bash
# 手机 HUD 布局 / 触屏踏板几何与安全区 / 体感模式与迁移 / 布局与显示管线
godot --headless --path . res://game/hud_mobile_smoke.tscn
godot --headless --path . res://game/touch_pedals_smoke.tscn
godot --headless --path . res://game/gyro_smoke.tscn
godot --headless --path . res://game/layout_smoke.tscn
godot --headless --path . res://game/display_smoke.tscn
```

桌面模拟移动端控件与档位用环境变量：`VETTURA_FORCE_MOBILE=1`、`VETTURA_MOBILE_LOW_END=0|1`、`VETTURA_FORCE_TOUCH=1`、`VETTURA_HUD_MOBILE=1|0`、`VETTURA_MAX_TEXTURE`、`VETTURA_MESH_LOD=0|1`（各变量的生效范围见 [`game/render/README.md`](../../game/render/README.md)、[`game/hud/README.md`](../../game/hud/README.md)）。

**Android 真机**

```bash
python3 scripts/android_device_test.py --apk build/android/Vettura.apk
python3 scripts/android_device_test.py --list-cases
```

覆盖预检、生命周期、界面（黑屏/安全区/横竖屏/基准对比）、功能交互、稳定性五组用例；报告落在 `build/android_test/<时间戳>/`。用法与坐标校准见 [`scripts/README.md`](../../scripts/README.md)。

2026-12-26 实测（小米 13 / 2211133C / Android 17 / API 37 / arm64-v8a / 1080×2400）：
`21 PASS / 0 FAIL / 3 WARN / 3 SKIP`（WARN 为展厅环绕镜头运动、全屏 3D 场景边缘像素、
LC04 文本格式；SKIP 为未提供基准图、系统方向锁导致横竖屏用例跳过、发行包无 headless
冒烟标记）。该机真机还验证了：Baku GP 2022（4.6M 顶点）分帧进 drive、大厅预热命中、
加载页「返回大厅」取消、Android 返回键回大厅、触屏油门长按使车速从静止升到 21 km/h；
同时暴露并修复了返回键退出整个 Activity、加载期间 3D 渲染争用、加载页仍显示触屏踏板、
APK 仅 4 KB 对齐等真机问题。逐项数据见 [`CHANGELOG.md`](../../CHANGELOG.md)「真机验证」。

**iOS（已搁置）**

不做 iOS 适配与真机验收；[`plans/ios-port.md`](../plans/ios-port.md) 的阶段路线与待验证清单仅作历史档案保留。

## 5. 文档地图

| 想查什么 | 去哪看 |
| --- | --- |
| 移动端优先级与逐项进度 | [`roadmap/project-roadmap.md`](../roadmap/project-roadmap.md) |
| iOS 移植历史方案与实测事实（已搁置，不作为开工依据） | [`plans/ios-port.md`](../plans/ios-port.md) |
| 移动渲染档位、动态分辨率、LOD、VRS | [`rendering-pipeline-overview.md`](../rendering/rendering-pipeline-overview.md) |
| 贴图降采样、材质兼容、模组根目录、Godot 4.8 安全区坑 | [`godot-integration.md`](../godot/godot-integration.md) |
| 手机 HUD 与风格构建选项 | [`game/hud/README.md`](../../game/hud/README.md) |
| 触屏/体感输入、设置项与输入链路 | [`game/README.md`](../../game/README.md)、[`plans/controls-interface.md`](../plans/controls-interface.md) |
| Android 构建、导出、权限与常见问题 | [`build-guide.md`](../build/build-guide.md) |
| 模组/日志/配置在移动端的落点 | [`user-data-directory.md`](../user-data/user-data-directory.md)、[`logging-channels-reference.md`](../logging/logging-channels-reference.md) |
| 平台目录裁剪与条件编译机制 | [`platform/README.md`](../../platform/README.md)、[`build-guide.md`](../build/build-guide.md) §5.7 |
| 真机自动化测试与报告 | [`scripts/README.md`](../../scripts/README.md) |
| 真机验证历史记录 | [`CHANGELOG.md`](../../CHANGELOG.md) |


## 方向盘面与暂停

- 驾驶页右上角控制菜单按钮 60×60、菜单项高 56，按安全区避让刘海；展开菜单自动暂停整棵树与 FMOD，继续后恢复。
- 开始游戏菜单统一选车辆/涂装/赛道/天气/AI/模式，避免旧大厅分散入口。
