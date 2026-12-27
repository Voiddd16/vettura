# rustyAC 项目评估：优点、缺点与我们能拿走的

> 2026-12-13 核对：README（v1.1.9）、`LICENSING.md`、`docs/port/*`（63 篇）、`docs/csp/*`（30 篇）、
> `docs/platform_differences.md`、仓库 tree 与 GitHub API（44★ / 5 fork / 3 open issues / 1 watcher /
> 1618 commits / 1 位贡献者 / 2026-10-06 建仓）。
>
> 渲染细节的逐项对照在 [`rendering-vs-rustyac-comparison.md`](../rendering/rendering-vs-rustyac-comparison.md)；
> AC/CSP 的参数语义在 [`rendering-references.md`](../rendering/rendering-references.md)。

## 0. 事实基线

| 项 | 数字 |
| --- | --- |
| 版本 / 节奏 | v1.1.9，建仓 2 个月，**1618 commits，1 位贡献者**（README 自述 “hobby project…much of the code is written with AI help (Claude)”） |
| 代码 | **15 个 crate**（physics/render/audio/gui/launcher/net/lua/python/ode/content/dxbc/math/gateway/web/game），**693 个 `.rs`**，约 14 MB 源码 |
| 文档 | **156 篇 md / 5.9 MB**（`docs/port` 63、`docs/csp` 30、`docs/atlas` 16…） |
| 验证 | 发布门：**275/275 proof 用例一致**；渲染器 **257/257**；单帧曾做到 **276 万像素 0 差异 + 18,468 次 D3D 调用逐行相同** |
| 平台 | Windows x64(D3D11) / Linux x64(Vulkan) / 浏览器(WebGPU+WASM)；**macOS 在建**（Metal/wgpu，未上真机） |
| 许可 | **GPL-3.0-or-later**（游戏与物理）、小库 MIT OR Apache-2.0、ODE 移植 BSD-3、FMOD 例外 |
| 分发 | 发布物里**不含任何 Kunos 资产**，shader/贴图/模型/bank 全从玩家安装读 |

## 1. 优点

1. **验证方法论是这个项目最值钱的东西。** 它不是“照着感觉做像”，而是把 `acs.exe` 映进同一进程、
   调它的函数、把自己和它的返回值/命令流/像素逐位比对（物理、渲染、音频、网络、Launcher 各有 oracle）。
   每完成一块就进发布门，退化立刻红灯。
2. **结果可信度碾压同类。** “276 万像素 0 差异、1.8 万条 D3D 调用逐行相同”这种表述，在没有源码的
   逆向工程里等于给出了**可复现的等价性证据**。
3. **资产零转换。** 直接吃 AC 的 `.fxo` 编译着色器、`.dds`、`.kn5`、FMOD bank、HUD 和 Launcher
   → 视觉/UI/手感的一致性成本极低，**所有原版 mod 自动可用**（119/123 车、44 条布局）。
4. **覆盖广度吓人。** 物理（含 TC/ABS/ERS/DRS/损伤）、碰撞（ODE 0.13.1 移植 + 原版线程池）、
   AI/赛规/进站/维修区/回放（真 `.acreplay`）/幽灵车、真 AC 服务器多人、共享内存（SimHub/CrewChief）、
   Python apps、VR/三联屏/TrackIR/力反馈/罗技转速灯、像素级 HUD 与 Launcher。
5. **一份物理跑三种后端**：D3D11 / Vulkan / WebGPU，浏览器直接可玩（rustyac.com）。
6. **文档纪律近乎偏执**：每个 task 一份报告，含 proof 表、`shortcuts.md`（哪里偷懒+裁决）、
   `differences.md`（故意不一致处）、`leftovers.md`（已知缺口+工作量）、`proof_honesty.md`
   （**哪些比对其实是手工步骤**）。这在个人项目里极罕见。
7. **工程产出效率**：2 个月 15 个 crate、近 700 个源文件，crate 边界干净
   （content/vfs、math、physics、render、audio、net…），且每步都有对照物。
8. **对用户资产有边界感**：从不写游戏目录和 `Documents`；生成的假阴影放自己的缓存目录并带
   `stamp.txt` 校验来源；AC 自己会崩/死循环的地方它做得更稳（`docs/port/differences.md`）。
9. **许可写得清楚**：主程序 GPL、工具 MIT/Apache、ODE 部分 BSD、FMOD 例外单列；发布物不含 Kunos 资产。
10. **它是最好的 AC 行为字典**。`docs/csp/rendering_config.md`（8.4 万字符）把 CSP 的 section/键/
    默认值/热更新语义全公开了——我们做雨天/草地时就是靠它定的参数语义。

## 2. 缺点与风险

1. **法律风险是结构性的。** 逆向 `acs.exe` 到函数地址级 + GPL 发布 + FMOD 商业库 → EULA/DMCA 灰区，
   不能闭源商用，也不能保证哪天不被下架。它靠“不打包任何 Kunos 资产”降低风险，但没消除。
2. **单点项目。** 1 位作者 / 1618 commits / 1 个 watcher / 3 个 open issue；README 自己说更新是
   “bursts”。一旦作者停手，15 个 crate 的维护没人接得动（见第 9 条）。
3. **内容依赖锁死。** 必须自备 AC 1.16：不能独立分发内容、不能做移动端、macOS 至今“在建”。
4. **平台矩阵爆炸且大量“未上真机”。** Windows D3D11 / Linux Vulkan / macOS Metal / WebGPU 四套后端，
   外加 SDL3、WebKitGTK、FMOD 2.03 与 1.08 的映射；方向盘、转速灯、共享内存在 macOS 上是
   “built, unproven”，Linux 上靠内核 `lg4ff` 没有 damper。每多一格就多一组无法自动化的验证债。
5. **功能矩阵到处缺角。** Linux 没有 Python apps / VR / TrackIR / Steam 成就；**所有非 Windows 平台
   没有 YEBIS 后处理**；浏览器没有方向盘与力反馈。
6. **架构绑死 D3D11。** `kgl` 本质是 D3D11 的薄封装，换平台要另写 `kgl_wgpu`/`fw1`，双份维护；
   AC 的“3 张阴影图 + 固定 pass 顺序”被当成契约固化下来。
7. **技术债是继承来的，但被冻结了。** 位级一致 = 永久绑定 AC 1.16 的老渲染器（无现代 HDR/IBL/
   延迟管线）。想升级就得破坏自己唯一的卖点（“逐像素相同”），这是个死结。
8. **CSP 生态缺位。** CSP 的图形/雨/草/Lua/APP 全不支持；CSP 车要 `--csp`，physics 只有实验开关
   且**不是 CSP-exact**。今天绝大多数好看的 mod 都依赖 CSP——这一块它比我们弱。
9. **可维护性差。** 巨型单文件（`csp_oracle/main.rs` 193 KB、`desktop.rs` 185 KB、`chassis.rs` 156 KB、
   `yebis.rs` 150 KB），14 MB Rust 里混着大量逆向常量与表；新人上手成本接近“重读一遍 acs.exe”。
10. **“275/275 一致”外部无法独立验证。** oracle 需要正版 `acs.exe` + Windows + WARP 软件光栅，
    CI 跑不了 proof（只能跑 cargo test/lint）。所以这个数字是**作者自证**，社区只能信或不信。

## 3. 中立的取舍（不算优缺点）

| 取舍 | rustyAC 的选择 | 代价 | 收益 |
| --- | --- | --- | --- |
| 保真策略 | 位级复刻（跑 AC 的 shader） | 绑死 AC 安装 + D3D11 + 老管线 | 视觉/手感/UI 与原作完全一致 |
| 资产策略 | 只读玩家安装 | 不能独立发行、移动端无解 | 零转换成本、mod 全兼容 |
| 验证策略 | 二进制等价（命令表/像素） | 依赖私有资产、外部不可复现 | 差异可量化、回归可拦截 |
| 范围策略 | 全覆盖（物理到 Launcher） | 单作者 + 平台债务爆炸 | “完整游戏”而不是“渲染 demo” |

## 4. 对我们（Vettura）的意义

**可以借的（按性价比）**

1. **验证思路**：他们用“同帧像素差 + 事件流差”当门槛；我们已经有截图 A/B，差的只是
   *阈值化的自动判定*（例如固定机位 `SSE/差异像素比例` 进冒烟）。
2. **车底假阴影**：`body_shadow.png` + `tyre_0..3_shadow.png` + `ambient_shadows.ini` 的
   `WIDTH/LENGTH`，比我们现在的程序化 SDF 更像车（第 2.2 节）。
3. **车辆细节**：`lods.ini` 四档、轮毂模糊贴图、悬架摆臂、方向盘——这是“像不像 AC”的大头。
4. **文档三件套**：`shortcuts` / `differences` / `leftovers` 的结构，正好治我们“近似实现没说清边界”的毛病。
5. **AC/CSP 行为字典**：任何“AC 到底怎么算”的问题，先查他们的 `docs/csp` 与 `docs/port`，比翻 mod 强。

**不该借的**

- D3D11 绑定、必须装 AC、位级契约——这三条直接和我们“macOS arm64 + Android + 不需要 AC”的目标冲突。

**关系定位**

不是竞品：他们玩的是 AC 的内容，我们做自己的游戏。他们是**最好的 AC 行为参照物**，
但**不是**架构模板（我们已经在 Godot 上，回头成本远大于收益）。

## 5. 一句话

rustyAC 是“用可证明的一致性复刻一个 2014 年渲染器”的教科书级工程：
**它的优点几乎都来自“可信”，它的缺点几乎都是为“可信”付的代价**——而它最值得我们学的那一条，
不是哪段代码，而是“每个结论都必须有一个能自动跑的对照物”。
