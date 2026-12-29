# 编译指南

本文档列出编译本项目不同产物所需的命令。所有命令默认在工程根目录
（`project.godot` 所在目录）下执行。**没有 cargo workspace**：每个 crate 是
独立工程，命令统一用 `cargo ... --manifest-path <crate>/Cargo.toml`；所有工程
共享根 `target/`（见 `.cargo/config.toml`）。

## 1. 环境准备

| 依赖 | 要求 | 检查命令 |
| --- | --- | --- |
| Rust | stable ≥ 1.101（当前 stable 为 1.101.0；各 crate 的 `rust-version` 同步为 1.101） | `rustc --version` |
| Cargo | 随 Rust 安装 | `cargo --version` |
| rustfmt / clippy | 由 `rust-toolchain.toml` 声明 | `cargo fmt --version` / `cargo clippy --version` |
| Xcode Command Line Tools（macOS） | 编译 dylib 与链接需要 | `xcode-select -p` |
| Godot | 4.8（工程 `config/features` 为 `"4.8"`），仅运行扩展时需要 | `godot --version` |
| Python（可选） | ≥ 3.10，仅 `scripts/` 下的工程脚本需要；只用标准库，无需 pip/uv | `python3 --version` |

首次拉取仓库后，建议先确认工具链：

```bash
rustup show
```

如果 `rustc` 版本低于 1.101，先升级（项目使用 Rust 1.101 稳定的 `#[optimize]`）：

```bash
rustup update stable
```

## 2. 产物与命令速查

| 想得到什么 | 命令 | 产物位置 |
| --- | --- | --- |
| 日常检查（check + clippy，逐 crate） | `python3 scripts/build.py check` | 无 |
| 单元测试（逐 crate） | `python3 scripts/build.py test` | 无 |
| 单个库 crate | `cargo build --manifest-path kn5/Cargo.toml` | `target/debug/libvettura_kn5.rlib` |
| 4 个 Rust 扩展（调试） | `python3 scripts/build.py host` | `target/debug/libvettura_ext_*.dylib` |
| 4 个 Rust 扩展（发布） | `python3 scripts/build.py -p macos+arm64 --flavor release` | `target/release/libvettura_ext_*.dylib` |
| 导出 dev 包（给志愿者） | `python3 scripts/build.py -p macos+arm64 --flavor dev --export` | 预设里的 `export_path` |
| 导出 release 包 | `python3 scripts/build.py -p macos+arm64 --flavor release --export` | 同上 |
| 单个扩展 | `cargo build --manifest-path ext/kn5/Cargo.toml` | `target/debug/libvettura_ext_kn5.dylib` |
| KN5 检查工具 | `cargo build --release --manifest-path tools/kn5-inspect/Cargo.toml` | `target/release/kn5-inspect` |
| ACD 检查工具 | `cargo build --release --manifest-path tools/acd-inspect/Cargo.toml` | `target/release/acd-inspect` |

> **关键区别**：没有 workspace，`cargo build` 必须在某个 crate 目录里（或带
> `--manifest-path`）。扩展清单见 `scripts/build/extensions.py`；`scripts/build.py`
> 会按清单逐个编译并收集产物。

### 2.1 构建风味（flavor）

`--flavor dev|release` 是唯一入口，一条轴派生 cargo profile、Godot 导出模板、
`custom_features`、日志策略、大厅构建戳：

| | `dev`（默认） | `release` |
| --- | --- | --- |
| cargo profile | debug | release |
| 导出模板 | `--export-debug` | `--export-release` |
| 日志 | **强制开启** + info（地板 warn） | 默认 error，可完全关 |
| 大厅右下角 | 显示 `dev · 构建时间 · commit` | 不显示 |
| 用途 | 发给志愿者收集 bug 数据 | 发给玩家 |

`--release` 仍可用（= `--flavor release`）。想在两种语义间混搭，用
`--profile` / `--export-mode` 单独覆盖，例如「dev 语义 + release 模板」测性能：

```bash
python3 scripts/build.py -p macos+arm64 --flavor dev --export-mode release --export
```

设计取舍见 [`plans/build-flavor.md`](../plans/build-flavor.md)。

## 3. 纯 Rust 部分

### 3.1 检查与编译

```bash
# 逐 crate 做 check + clippy（等价于旧的 workspace 三连）
python3 scripts/build.py check

# 只改了一个 crate 时，直接对它跑
cargo check --manifest-path kn5/Cargo.toml
cargo build --manifest-path assets/Cargo.toml
```

纯库 crate（`kn5` / `acdata` / `physics` / `track` / `world` / `assets` / `audio` /
`render`）与胶水库（`godot/common` / `godot/kn5`）默认只产出 `rlib`。

### 3.2 只编译某一个 crate

```bash
cargo build --manifest-path kn5/Cargo.toml
cargo build --manifest-path acdata/Cargo.toml
cargo build --manifest-path assets/Cargo.toml
cargo build --manifest-path physics/Cargo.toml
# Chrono 后端（需要 CMake / C++ 工具链，见第 8 节）
cargo build --manifest-path physics/Cargo.toml --features chrono
```

### 3.3 清理

```bash
# 所有工程共享根 target/：清全部
cargo clean

# 只清某个 crate 的产物
cargo clean --manifest-path ext/sim/Cargo.toml
```

## 4. Godot GDExtension

4 个 Rust 扩展各自一个 cdylib 与一个 `.gdextension`，**互不依赖**：
`ext/kn5`（Kn5File / Kn5SceneBuilder）、`ext/sim`（AcCar / VehicleBody /
WorldBody / VetturaLogger）、`ext/render`（AcVisualCompat）、`ext/controls`（ControlHub）。
FMOD 音频由 `addons/fmod`（fmod-gdextension 插件，Godot Audio Bus + On Demand）与
GDScript `FmodAudio` 提供，不再作为 Rust 扩展编译。

### 4.1 调试版（开发默认）

```bash
python3 scripts/build.py host          # 等价于 --flavor dev 的编译部分
```

产物（macOS）：

```
target/debug/libvettura_ext_kn5.dylib
target/debug/libvettura_ext_sim.dylib
target/debug/libvettura_ext_render.dylib
target/debug/libvettura_ext_controls.dylib
```

4 份 Rust 扩展描述文件：`ext/kn5/vettura_kn5.gdextension`、`ext/sim/vettura_sim.gdextension`、
`ext/render/vettura_render.gdextension`、`ext/controls/vettura_controls.gdextension`；
音频另由生成的 `addons/fmod/fmod.gdextension` 提供（先运行 `python3 scripts/prepare_fmod_addon.py`）。
`ext/*/vettura_*.gdextension` 已把 `macos.debug` 指向这些路径，例如：

```ini
macos = "res://target/debug/libvettura_ext_kn5.dylib"
```

`res://target/...` 直接可解析，不需要软链接；`target/` 里放了 `.gdignore`，
Godot 会跳过整个构建目录。

### 4.2 发布版

```bash
python3 scripts/build.py -p macos+arm64 --release
```

产物：

```
target/release/libvettura_ext_kn5.dylib
target/release/libvettura_ext_sim.dylib
target/release/libvettura_ext_audio.dylib
target/release/libvettura_ext_render.dylib
target/release/libvettura_ext_controls.dylib
```

`.gdextension` 中已有对应的 `macos.release` 配置：

```ini
macos.release = "res://target/release/libvettura_ext_kn5.dylib"
```

### 4.3 其他平台产物名

| 平台 | 产物 |
| --- | --- |
| macOS | `libvettura_ext_*.dylib` |
| Linux | `libvettura_ext_*.so` |
| Windows | `vettura_ext_*.dll` |

`.gdextension` 已包含三个平台的 debug/release 路径。跨平台编译时还需要
`rustup target add <target>` 以及对应的链接器（例如 Windows GNU 需要 MinGW）。

### 4.4 验证扩展能否加载

```bash
# 在工程根目录执行
godot --headless --path . --editor --quit
```

如果扩展加载失败，优先检查：

1. `target/debug/libvettura_ext_*.dylib` 是否真的存在；
2. `.gdextension` 中的路径是否与 `target` 目录一致；
3. `godot` crate 的 feature 是否为 `api-4-7`（在各扩展 crate 的 `Cargo.toml` 中，如 `ext/kn5/Cargo.toml`）；
4. Godot 版本是否为 4.8。

> 不要随意设置 `CARGO_TARGET_DIR`。`.gdextension` 写死了
> `res://target/...`，改变 target 目录会导致 Godot 找不到库。
> 如确需修改，请同步修改 `.gdextension`。

### 4.5 macOS 导出（.app）

`export_presets.cfg` 的 `macOS` preset 使用 **universal** 模板（Apple Silicon
原生 + Intel 兼容），GDExtension 仍是本机架构。导出前先编 release 扩展：

```bash
python3 scripts/build.py -p macos+arm64 --flavor dev --export --no-bundle --yes
```

导出（`addons/godot_mcp/*`、`addons/vettura_bundle/*` 被 exclude；`addons/fmod` 必须保留，
导出期间需临时摘掉 `MCPRuntimeProbe` autoload，否则包内会引用不存在的 UID）：

```bash
# 1) 让 Godot 先完成资源导入
godot --headless --path . --editor --quit

# 2) 导出（按需先备份/恢复 project.godot 的 MCPRuntimeProbe 行）
godot --headless --path . --export-release "macOS" build/macos/Vettura.app

# 3) FMOD 运行期库与 Distance Filter 插件由 addons/fmod 的导出插件自动带入，无需 pack_fmod

# 4) mods 放在 .app 同级（不要放进 .app，AC 的 extension/*.lua 会破坏代码签名）
mkdir -p build/macos/mods
ditto "mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari" \
  "build/macos/mods/F1 2008/assettocorsa/content/cars/cim_2008_ferrari"

# 5) ad-hoc 签名（本地可运行；未做 Apple 公证）
find build/macos/Vettura.app/Contents/Frameworks -name '*.dylib' \
  -exec codesign --force --sign - {} \;
codesign --force --sign - build/macos/Vettura.app
```

`ModLibrary` 会扫描 `.app` 同级的 `mods/`（以及 `user://mods` 和可执行文件
旁的 `mods/`），所以移动时把 `Vettura.app` 和 `mods/` 放在同一个文件夹即可。

## 5. 命令行工具

两个工具都支持 `cargo run` 直接运行，也支持单独编译后执行。

### 5.1 `kn5-inspect`

```bash
# 直接运行（调试版）
cargo run --manifest-path tools/kn5-inspect/Cargo.toml -- <path/to/car.kn5> \
  --textures --materials --nodes --depth 2

# 导出内嵌 DDS 贴图
cargo run --manifest-path tools/kn5-inspect/Cargo.toml -- <path/to/car.kn5> \
  --extract-textures ./out-textures

# 编译发布版二进制
cargo build --release --manifest-path tools/kn5-inspect/Cargo.toml
./target/release/kn5-inspect <path/to/car.kn5>
```

常用参数：

| 参数 | 作用 |
| --- | --- |
| `--textures` | 列出内嵌贴图 |
| `--materials` | 列出材质与贴图槽 |
| `--nodes` | 打印节点树 |
| `--depth N` | 节点树最大深度，默认 3 |
| `--extract-textures DIR` | 把内嵌 DDS 写到目录 |

### 5.2 `acd-inspect`

```bash
# 列出 data.acd 内所有文件（key 从父目录名推导）
cargo run --manifest-path tools/acd-inspect/Cargo.toml -- <path/to/data.acd>

# 打印其中一个文件
cargo run --manifest-path tools/acd-inspect/Cargo.toml -- <path/to/data.acd> --print car.ini

# 全部解包到目录
cargo run --manifest-path tools/acd-inspect/Cargo.toml -- <path/to/data.acd> --extract ./data-unpacked

# 手动指定 key
cargo run --manifest-path tools/acd-inspect/Cargo.toml -- <path/to/data.acd> --key <folder-name>

# 编译发布版二进制
cargo build --release --manifest-path tools/acd-inspect/Cargo.toml
./target/release/acd-inspect <path/to/data.acd>
```

常用参数：

| 参数 | 作用 |
| --- | --- |
| `--key <KEY>` | 覆盖从父目录名推导的 key |
| `--print <NAME>` | 输出指定文件内容 |
| `--extract <DIR>` | 解包全部文件 |
| `--quiet` | 不打印逐文件列表 |

## 5.5 nightly 构建（GitHub Actions）

`.github/workflows/nightly.yml`：每晚 UTC 19:00（北京 03:00）跑一次，也可在
Actions 页面手动触发。目的只有一个——**每天都有一次「从干净 checkout 能编出来」
的证据**，不含任何 mod 内容。

| job | runner | 内容 |
| --- | --- | --- |
| `check` | ubuntu-latest | `build.py check` + `build.py test`（**不需要 Godot**，最先给结论） |
| `desktop` | macos-latest / ubuntu / windows 矩阵 | macOS 与 Linux 导出包；**Windows 只编库**（导出验证在 dev-build） |
| `android` | ubuntu-latest | `android+arm64` 编译并导出 APK |

三条约定，改 workflow 前必须知道：

1. **不带 mod 内容**。`mods/` 与 `bundled/` 都在 `.gitignore` 里，CI 上本来为空；
   仍显式传 `--no-bundle`——它表达的是「这份产物可以公开分发」，而本地能玩的
   内容不等于有分发权（见 `bundled/README.md` 的「分发边界」）。
2. **`export_presets.cfg` 不入库**（每台机器的 SDK / 证书路径不同）。CI 每个 job
   先 `cp export_presets.example.cfg export_presets.cfg`。新克隆仓库后也这么做。
3. **Windows 有导出预设**（`export_presets.example.cfg` 的 `Windows Desktop`，
   导出到 `build/windows/Vettura.exe`），但 nightly 只编库——Windows 的导出验证
   放在 dev-build，nightly 保持「最快给出能不能编」的定位。
4. **FMOD 插件生成、不入库**：`scripts/prepare_fmod_addon.py` 用官方 2.03.16 SDK 准备桌面三平台与 Android 的 `addons/fmod`（Android 在 Linux/macOS 交叉编译并打 AAR）；归档哈希在 `scripts/audio/fmod.lock.json`，凭证走 `.fmod.env` 或 Secrets。
   两个 workflow 已移除 FMOD SDK 拉取步骤，`--fmod`/`--no-fmod` 只是兼容旧命令的空参数。
   Android 导出改为 Gradle 构建（预设 `gradle_build/use_gradle_build=true`），AAR 由
   `FmodAndroidExportPlugin.gd` 带入，不再导出后注入运行期 `.so` 或重签。

CI 上没装 Godot，用 `scripts/fetch_godot.py` 拉一份：

```bash
python3 scripts/fetch_godot.py --version 4.8 --dest .cache/godot
# 末行打印 "[godot] 可执行文件：<path>"，workflow 用 sed 取出来传给 --godot
```

它按 Godot 官方 release 的命名约定拼地址。**4.8 起 macOS 官方包按架构拆成
`macos.arm64` / `macos.x86_64`（`macos.universal` 已 404）**，脚本会按本机/runner
架构挑，并逐个候选试到能下为止；Linux `linux.x86_64`、Windows `win64.exe` 的命名没变。
官方再改名时会 404 并把试过的完整 URL 打出来，用 `--url <zip>` 覆盖即可，不用改代码。

> `build.py` 的 `--godot` 默认值在找不到 Godot 时不再直接退出，只有真正导出才由
> `require_godot()` 报错。所以 `check` / `test` / 只编库在没有 Godot 的机器上也能跑。

## 5.6 dev-build（推 dev 分支出可下载的包）

`.github/workflows/dev-build.yml`：**推到 `dev` / `dev/**` 就出 Windows / Linux /
Android 的 dev 包**，Actions 页面也能手动触发。产物名带构建时间（北京时间，如
`vettura-dev-linux-x86_64-20261207-2340`），保留 **1 天**后自动清除。

| job | runner | 产物 |
| --- | --- | --- |
| `meta` | ubuntu-latest | 统一时间戳（各平台用同一个名字，下载时好归组） |
| `desktop` | ubuntu / windows 矩阵 | Linux 可执行目录、Windows `Vettura.exe` |
| `android` | ubuntu-latest | `Vettura.apk` |

**不含 macOS**：macOS 标准 runner 在公开仓库有单独的并发子额度，排队常常二十
分钟起步（实测两次），把「推完就能下」的反馈周期拖没了；首轮还被平台在排队阶段
取消过一次。macOS 包仍在本地出：`python3 scripts/build.py -p macos+arm64 --export`。

四条约定：

1. **失败静默重试 3 次**（首次 + 3 次重试，共 4 次）：构建步骤用
   `nick-fields/retry`，`max_attempts` 一处可改；`warning_on_retry: false`
   让中间失败不刷 annotation，只有最终仍失败才发通知。
2. **连续 push 取消上一次未跑完的构建**（`concurrency.cancel-in-progress`），
   不必排一串过期的构建。
3. **公开仓库上标准 runner 免费、不限分钟**，产物只留 1 天。
4. 依旧 `--no-bundle`、依旧从 `export_presets.example.cfg` 复制预设——
   和 nightly 同一套纪律。

**iOS / iPadOS 不产出（已搁置）**：当前不具备 iOS 适配能力，不排期、也不补
导出模板或构建目标。历史方案与实测依据见 `docs/plans/ios-port.md` 顶部决策，
不作为开工依据。

> 下载后的包没有签名：Linux 要 `chmod +x Vettura.x86_64`，Windows 首次运行可能弹
> SmartScreen（「更多信息 → 仍要运行」）。这是**未签名 dev 包**的固有代价，不是 CI 的错。
>
> dev 包的库是 release 编的、导出却用 debug 模板，而 `.gdextension` 的 debug 路径写的是
> `target/debug/`。干净 checkout 上那里是空的，所以 `build.py` 在导出前会把库同时复制一份
> 到 `target/debug/`（`mirror_debug_libs`）；本机能导出只是因为之前跑过 debug 编译。

## 5.7 平台专用目录（`platform/<tag>/`）

GDScript **没有预处理器**（没有 `#if` / `#define`），所以"编译期去掉某个平台的代码"
只能靠**导出期排除**。约定：

```
platform/<tag>/...     只有 <tag> 匹配本次导出才进包
platform/common/...    永远进包
```

`<tag>`：`android` / `ios` / `macos` / `windows` / `linux` / `desktop`
（`desktop` = 任何非 mobile 导出，macOS/Windows/Linux 的通用差异放这里）。

实现**不是**导出插件，而是每个预设的 `exclude_filter`：

```
Android     排除 platform/ios|macos|windows|linux|desktop/*
Linux/X11   排除 platform/android|ios|macos|windows/*
macOS       排除 platform/android|ios|windows|linux/*
```

### 为什么不用 `EditorExportPlugin._export_file`

实测（Godot 4.7 时测的，本项目默认 `script_export_mode=2` 二进制 tokens）：

| 文件类型 | `_export_file` 能裁吗 |
| --- | --- |
| `.tres` / `.json` / 场景等资源 | ✅ 能，`skip()` 生效 |
| `.gd`（脚本） | ❌ **看不到**——脚本被编译成 `.gdc` 后绕过钩子，照样进包 |

把 `script_export_mode` 改成 `0`（文字模式）后钩子才看得到 `.gd`，代价是源码进包、
加载变慢，不值得。而 `exclude_filter` 对脚本、场景、资源、**嵌套目录**一视同仁
（`platform/android/*` 也覆盖 `platform/android/sub/x.gd`），所以统一用它。

### 硬约束：只能动态加载

被排除目录里的文件**不能**被 `.tscn` 或 `preload()` 静态引用——导出后是悬空路径，
**运行时才炸**。门面里按平台 `load()`：

```gdscript
return load("res://platform/%s/mod_picker_impl.gd" % tag)
```

### 两条检查（提交前 / CI）

```bash
python3 scripts/check_platform_excludes.py   # 每个预设是否排除了别的平台目录
python3 scripts/check_platform_refs.py       # 有没有被 .tscn / preload() 静态引用
```

规则写在 `export_presets.example.cfg`（真 `export_presets.cfg` 不入库），
改了模板记得 `cp export_presets.example.cfg export_presets.cfg`。

## 5.8 运行时读的非资源文件（`include_filter`）

`export_filter="all_resources"` 只带走 **Godot 认得的资源**（`.tscn` / `.tres` /
`.gdc` / 贴图 / 字体…）。`.toml` / `.txt` / `.json` / `.cfg` 这些**没有资源类型**
的文件默认**不进 PCK**——`FileAccess.file_exists()` 与 `DirAccess.open()` 在发行包
里直接返回空，而且不会在导出时报任何错。

本项目当前依赖它们的地方：

| 文件 | 谁在运行时读 | 缺了会怎样 |
| --- | --- | --- |
| `game/controls/profiles/*.toml` | `game/controls/input_hub.gd` → `ControlHub.load_profiles()` | 两台虚拟设备拿到空 profile，**所有轴恒为 0**：菜单里手柄还能导航（引擎自带 `ui_*` 映射），一进比赛油门/刹车/转向全无响应 |

所以三个预设与 `export_presets.example.cfg` 都写了：

```
include_filter="game/controls/profiles/*.toml"
```

新增任何"运行时用 `FileAccess`/`DirAccess` 读的普通文件"都必须补进这一行，
**并在导出的包里验一次**（编辑器里永远是对的，这类 bug 只在发行包复现）：

```bash
# 1) PCK 里有没有这些文件
strings -a build/macos/Vettura.app/Contents/Resources/Vettura.pck | grep controls/profiles

# 2) 运行时有没有报"没读到任何内置 profile"
./build/macos/Vettura.app/Contents/MacOS/Vettura --headless --quit-after 600 2>&1 \
  | grep '\[controls\]'

# 3) 每帧流的端到端契约（含 profile 是否随包可用）
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/controls_smoke.tscn
```

`input_hub.gd` 在"一个 profile 都没读到"时会**报错并退到内置兜底**
（`FALLBACK_PROFILES`），保证包缺文件也不至于整车不可控；`controls_smoke`
会因为 `InputHub.fallback_active` 为真而红，别把这条检查删掉——它就是为这次
「编辑器正常、发行包车不动」留的探针。

## 6. 测试、格式与静态检查

```bash
# 代码格式检查 / 自动格式化（逐 crate，与 scripts/build/extensions.py 的 ALL_CRATES 一致）
for d in kn5 acdata physics track controls race-control race-weekend world assets audio render \
         godot/common godot/kn5 ext/kn5 ext/sim ext/render ext/controls \
         tools/kn5-inspect tools/acd-inspect tools/render-inspect; do
  cargo fmt --manifest-path "$d/Cargo.toml" -- --check
done

# check + clippy（逐 crate，警告视为错误）
python3 scripts/build.py check

# 单元测试 + 集成测试 + 文档测试（逐 crate）
python3 scripts/build.py test
```

`vettura-assets` 包含集成测试 `assets/tests/car_folder.rs`，
它会读取测试车目录；没有测试数据时相关用例会跳过。

`vettura-kn5` 有一个可选的真实样例测试。设置环境变量后会额外解析该文件：

```bash
VETTURA_KN5_SAMPLE="/path/to/car.kn5" \
  cargo test --manifest-path kn5/Cargo.toml
```

### 性能测试（bench）

`vettura-kn5` 自带一个不依赖 criterion 的 bench，使用 `std::time::Instant`
测量解析延迟、吞吐和节点遍历速度：

```bash
# 使用内置合成模型（128 网格 × 1024 顶点，32 张贴图）
cargo bench --manifest-path kn5/Cargo.toml

# 测试真实 KN5 文件（也可用 VETTURA_KN5_SAMPLE 指定）
cargo bench --manifest-path kn5/Cargo.toml -- "/path/to/car.kn5"
```

可用环境变量调整规模：

| 变量 | 默认值 | 说明 |
| --- | --- | --- |
| `VETTURA_BENCH_ITERS` | 20 | 正式迭代次数 |
| `VETTURA_BENCH_WARMUP` | 3 | 预热次数 |
| `VETTURA_BENCH_MESHES` | 128 | 合成模型网格数 |
| `VETTURA_BENCH_VERTS` | 1024 | 每个网格顶点数 |
| `VETTURA_BENCH_TEXTURES` | 32 | 合成模型贴图数 |
| `VETTURA_BENCH_TEXTURE_KB` | 64 | 每张贴图大小（KiB） |

输出包含最快、中位、平均、p95、最慢耗时，以及 `MiB/s` 和
`M 三角形/s`。当前 bench 会分别测量：

- `解析（零拷贝共享输入）`：`parse_shared`
- `解析（含输入复制）`：`parse(&[u8])`
- `遍历节点树`
- `解析（含文件读取）`：`from_path`

> `cargo bench` 使用 `bench` profile，默认带优化，不需要手动加 `--release`。

`vettura-world` 与 `vettura-track` 也各带一个不依赖 criterion 的 bench：

```bash
# 物理步进吞吐（默认合成平地；可用真实赛道/真车）
cargo bench --manifest-path world/Cargo.toml --bench step
VETTURA_TRACK_ROOT=mods/daytona_2017 \
  VETTURA_CAR_ROOT="mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_forceindia" \
  VETTURA_CARS=4 cargo bench --manifest-path world/Cargo.toml --bench step

# AI 线最近点投影：全量扫描 vs 上一帧索引提示窗口
cargo bench --manifest-path track/Cargo.toml --bench spline
VETTURA_AI_LINE="$PWD/mods/fn_nurburgring/nordschleife/ai/fast_lane.ai" \
  cargo bench --manifest-path track/Cargo.toml --bench spline
```

`step` 的环境变量：`VETTURA_STEP_DT`（默认 1/600）、`VETTURA_STEP_ITERS`
（6000）、`VETTURA_STEP_WARMUP`（600）、`VETTURA_STEP_RUNS`（5）、
`VETTURA_CARS`（车辆数）、`VETTURA_TRACK_ROOT` / `VETTURA_CAR_ROOT`。
`spline` 的环境变量：`VETTURA_AI_LINE`、`VETTURA_SPLINE_SAMPLES`（2000）、
`VETTURA_SPLINE_WINDOW`（64，每侧段数）、`VETTURA_SPLINE_ITERS`（20）。

> 物理步进在 M1 上默认车/平地约 **9 µs/step**（600 Hz 下约 0.5% 单核）；
> 加载与缩放问题优先看赛道网格合并、贴图解码和 AI 查询，而不是物理内核。

## 7. 文档

```bash
# 生成某个 crate 的 Rust API 文档
cargo doc --manifest-path kn5/Cargo.toml --no-deps

# 生成后打开
cargo doc --manifest-path kn5/Cargo.toml --no-deps --open
```

## 8. Chrono::Vehicle（`vettura-physics` 的 `chrono` feature）

Chrono 适配器**不再是独立 crate**，而是 `physics/src/backends/chrono/`，
由 cargo feature `chrono` 门控，默认关闭；重量级的 C++ 源码统一放在仓库根的
`third_party/chrono/`（见 [third_party/README.md](../../third_party/README.md)）。

只有在能找到 Chrono 时才会真正链接它：`build.rs` 按
`CHRONO_ROOT` > 仓库根 `third_party/chrono` 的顺序定位，两者都没有时改链
`cpp/chrono_bridge_stub.cpp`（同一个 ABI 的空实现，返回 `NotLinked`），
因此命令始终可跑：

```bash
cargo build --manifest-path physics/Cargo.toml --features chrono
cargo test --manifest-path physics/Cargo.toml --features chrono
```

Chrono 源码就位（`third_party/chrono/CMakeLists.txt` 存在，或 `CHRONO_ROOT` 指向
CMake 源码树 / 安装目录）后第一次构建会跑 CMake，需要 **CMake ≥ 3.15 + C++17
工具链**；之后就是普通的增量编译。

### 8.1 胶水层选型：C ABI（不是 cxx）

桥接层是 `physics/cpp/chrono_bridge.h` 声明的 `extern "C"` 接口，
Rust 侧手写 `unsafe extern "C"` 声明。选 C ABI 的原因：

- 要跨边界的东西全是 POD（`vettura_chrono_spec/pose/controls/state`）加一个
  不透明句柄，用不到 cxx 的类型安全；
- C ABI 是所有编译器/平台唯一共识的契约，Chrono 可以用任意 C++ 工具链编出来；
- 契约是一个可 review 的头文件，不依赖代码生成，也没有 cxx 与 Rust 版本的耦合。

### 8.2 让不同编译器结果一致的编译选项

这些 flag 不是为了性能，是为了**逐位一致的浮点结果**（clang/gcc 默认
`-ffp-contract=fast` 会融合 FMA，MSVC 不融合，这是最常见的 divergence 来源）：

| 编译器 | C++ flag |
| --- | --- |
| clang / gcc | `-ffp-contract=off -fno-fast-math -fno-unsafe-math-optimizations -fno-reciprocal-math -fno-finite-math-only -fno-math-errno` |
| x86 额外 | `-mno-fma -mno-avx2 -mno-avx512f`（不同机器的向量化宽度会改变 Eigen 分块顺序） |
| MSVC | `/fp:strict`（不要 `/fp:fast`；MSVC 路径 build.rs 里还是 TODO） |
| 通用 | 不用 `-Ofast`；`CMAKE_BUILD_TYPE=Release`；`ENABLE_OPENMP=OFF` |

Chrono 侧 CMake 实际选项（`build.rs` 写死）：

- `-DENABLE_OPENMP=OFF`（多线程归约顺序会让结果随核数变化）；
- `-DCH_ENABLE_MODULE_VEHICLE=ON`，其余模块全部 OFF；
- `-DBUILD_DEMOS=OFF -DBUILD_TESTING=OFF -DBUILD_BENCHMARKING=OFF -DBUILD_SAMPLES=OFF`
  （Chrono 10 的开关名是 `BUILD_*`，旧的 `ENABLE_DEMOS` 之类会被静默忽略）；
- `-DCMAKE_POSITION_INDEPENDENT_CODE=ON`（要链接进 cdylib）。

> **保证范围**：Chrono 自己的 `cmake/FindSIMD.cmake` 会在 clang≥15 / gcc 上追加
> `-march=native`，且排在 `CMAKE_CXX_FLAGS` 之后，没有 CMake 选项能关掉。所以
> “逐位一致”的准确说法是**同一台机器、不同编译器**（同一个 `-march=native`）。
> 跨机器（M1 vs M3、不同 x86）还需要锁基线 ISA：临时办法是
> `-DCMAKE_CXX_COMPILER_TARGET` 或给 FindSIMD 打补丁，长期方案见 §8.5。

验证分两层：

1. **同进程确定性**：`identical_inputs_produce_bit_identical_states` 已随
   `chrono` feature 跑，守住「后端自身不引入不确定性」。
2. **跨编译器对拍**：`golden_replay_hash_is_stable` 把固定场景（怠速 → 半油门 →
   全油门左转 → 刹车，共 2400 步）的 `VehicleState` 位模式压成 FNV-1a 哈希：

   ```bash
   # 编译器 A：拿到哈希
   cargo test --manifest-path physics/Cargo.toml --features chrono golden_replay -- --nocapture
   # 编译器 B：比对（不一致会打印 vettura_chrono_build_id()）
   VETTURA_GOLDEN_HASH=<hash> cargo test --manifest-path physics/Cargo.toml --features chrono golden_replay
   ```

   哈希依赖 Chrono 版本与机器 ISA，所以不写死在仓库里；它验证的是
   「同一台机器 + 不同编译器」这条承诺。

### 8.3 build.rs 的行为

`physics/build.rs`（feature 打开时执行，不开时直接返回）：

| 步骤 | 内容 |
| --- | --- |
| 定位 Chrono | `CHRONO_ROOT` → 仓库根 `third_party/chrono`；找不到就转 stub |
| CMake | §8.2 的选项 + `CMAKE_POSITION_INDEPENDENT_CODE=ON`；`CMAKE_CXX_FLAGS` 就是 §8.2 那张表；x86 额外 `-DSIMD_USE_AVX2=OFF -DSIMD_USE_AVX=OFF` |
| 编译胶水 | `cpp/bridge.cpp` + `cpp/vettura_vehicle_spec.cpp` → `.o` → `ar` 成 `libvettura_chrono_bridge.a`（不引入 `cc`/`cmake` crate，直接调本机 `clang++`/`g++`） |
| 链接 | 扫 CMake 产物（`<build>/` 和 `<build>/lib/`）里的 `libChrono_*`：`.a` 走 `static=`、`.dylib` 走 `dylib=`，依赖方在前、`Chrono_core` 兜底最后；再加 `c++`/`stdc++` |
| JSON 冒烟 | 编译并运行 `cpp/bridge_dump.cpp`，断言顶层车辆 JSON 含 `Chassis/Axles/Steering Subsystems/Wheelbase/Driveline/Powertrain` 且各子系统文件落盘——Chrono 换个版本改了 schema，这里立刻失败而不是运行时 |

环境避坑：本机 CLT 的 `usr/include/c++/v1` 可能是坏的（只剩 3 个文件），
build.rs 会先编译探测一次 `#include <string>`，失败就自动
`-nostdinc++` + `-isysroot` 指向 SDK 里完整的 libc++，并提示你
重新安装 CLT。Chrono 首次构建约 10 分钟（`NUM_JOBS` 控制并行度）。

### 8.4 诊断探针（`cpp/chrono_probe.cpp`）

不参与 `cargo` 构建的独立程序：生成默认 spec 的 JSON、手搭
`FlatTerrain + WheeledVehicle`，按阶段（静置 / 加速 / 左转 / 刹车）打印
车身位姿、四轮轮心位置、轮胎全局力、滑移率，用来定位「接地 / 轮位 / 转向」
一类只有真跑 Chrono 才暴露的问题。

```bash
BUILD=$(ls -d target/debug/build/vettura-physics-*/out/chrono-build | head -1)
SDK=/Library/Developer/CommandLineTools/SDKs/MacOSX.sdk   # 本机 CLT 头损坏时的兜底
c++ -std=c++17 -O2 -w -nostdinc++ -isysroot "$SDK" -I"$SDK/usr/include/c++/v1" \
  -Iphysics/cpp -Ithird_party/chrono/src -I"$BUILD" \
  -isystem /opt/homebrew/include/eigen3 \
  physics/cpp/chrono_probe.cpp \
  physics/cpp/vettura_vehicle_spec.cpp \
  -L"$BUILD/lib" -lChrono_vehicle -lChrono_core -o /tmp/vettura-probe
DYLD_LIBRARY_PATH="$BUILD/lib" /tmp/vettura-probe /tmp/vettura-probe-json
```

### 8.5 待办

- MSVC `/fp:strict` 路径（build.rs 目前只实现 clang/gcc）；
- 跨机器基线 ISA：绕开 Chrono `FindSIMD` 的 `-march=native`；
- golden replay：固定 spec + 输入序列 → 比对 `VehicleState` 位模式，clang vs gcc。


## 9. 按场景组合命令

FMOD 音频现在由 `addons/fmod`（fmod-gdextension，Godot Audio Bus + On Demand）与
GDScript `FmodAudio` 提供；插件由 `prepare_fmod_addon.py` 从官方 2.03.16 SDK 生成，不入库。
不需要 `--features fmod` / `pack_fmod.py`，`--fmod` 与 `--no-fmod` 都只是
兼容旧命令的空参数。`fmod_probe` / `ai_lap` 直接可跑（车模库由 `bundled/` 或 mods 提供）。

```bash
python3 scripts/build.py host                  # 4 个 Rust 扩展
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn

# Android：Gradle 构建；先装带 android_source.zip 的导出模板并配置 SDK/JDK
python3 scripts/build/android.py templates --godot /Applications/Godot.app/Contents/MacOS/Godot
python3 scripts/build.py apk                   # 导出 build/android/Vettura.apk（插件 AAR 随包）
```

版本 / 兼容规则 / 限制见 [audio-integration.md](../audio/audio-integration.md)。

### Android 模组目录（共享存储）

`mods/` 不进 APK（几 GB，且 `.gdignore`），真机上由玩家自己放进共享存储。
Android 11+ 分区存储下应用无法直读 `/storage/emulated/0`，而本项目又必须用
**真实路径**（Rust 的 `std::fs` 读 KN5/ACD/INI，喂 `content://` 直接失败），
所以 `export_presets.cfg` 声明了「所有文件访问」：

```ini
permissions/custom_permissions=PackedStringArray("android.permission.MANAGE_EXTERNAL_STORAGE", "android.permission.READ_EXTERNAL_STORAGE", "android.permission.WRITE_EXTERNAL_STORAGE")
```

首次运行进入大厅会自动弹出「模组目录」选择器（`game/mod_root_picker.tscn`）：

1. 点「去授权」跳到系统的「所有文件访问」开关（部分机型落到应用详情页，
   手动进「权限」打开即可），授权后返回游戏会自动复查；
2. 点「选择文件夹…」——这会调 `DisplayServer.file_dialog_show(OPEN_DIR)`，
   Android 上就是 SAF 的「选择文件夹」界面（不是游戏内自绘的列表）；
3. 在「内部存储」里新建一个**空文件夹**（例如 `vettura`）并选中它，游戏会在
   这个文件夹里创建 `mods/`；
4. 把车包/赛道拷进 `mods/`，回大厅「重新扫描」。路径存在
   `user://settings.cfg` 的 `[mods] root`。

SAF 返回的是 `content://com.android.externalstorage.documents/tree/primary%3Avettura`
这种 URI，`ModRoots.resolve_selected_path()` 会把它映射成真实路径：

| URI 里的 document id | 映射结果 |
| --- | --- |
| `primary:vettura` | `<Environment.getExternalStorageDirectory()>/vettura`（通常 `/storage/emulated/0/vettura`） |
| `1A2B-3C4D:cars/gt3` | `/storage/1A2B-3C4D/cars/gt3`（SD 卡卷标） |
| `downloads:foo`（「下载」provider） | `<内部存储>/Download/foo` |
| `home:foo`（「文档」根） | `<内部存储>/Documents/foo` |
| 其它第三方 provider（网盘等） | 映射失败 → 状态里显示系统返回的原值，提示重选「内部存储」/「下载」 |

验证导出包确实带上了权限（`aapt2` 来自 build-tools）：

```bash
AAPT=$(ls ~/Library/Android/sdk/build-tools/*/aapt2 | tail -1)
$AAPT dump permissions build/android/Vettura.apk
# 期望看到 MANAGE_EXTERNAL_STORAGE / READ_ / WRITE_EXTERNAL_STORAGE
```

注意：FMOD 默认开启，`.cache` 里的 Android `.so` 若链接了 FMOD，普通导出会自动
注入运行期库；只有显式加 `--no-fmod`（关闭 FMOD）时才不带 `libfmod.so`。

### 日常开发（最快反馈）

```bash
for d in kn5 acdata physics track controls race-control race-weekend world assets audio render \
         godot/common godot/kn5 ext/kn5 ext/sim ext/render ext/controls; do
  cargo fmt --manifest-path "$d/Cargo.toml"
done
python3 scripts/build.py check
python3 scripts/build.py test
```

### 改完 Rust 核心，准备进 Godot 验证

```bash
python3 scripts/build.py host
godot --headless --path .. --editor --quit
```

### 出发布版扩展

```bash
cargo build --manifest-path ext/sim/Cargo.toml --release
```

### 只导出 AC 资源做离线分析

```bash
cargo build --release --manifest-path tools/kn5-inspect/Cargo.toml
cargo build --release --manifest-path tools/acd-inspect/Cargo.toml
./target/release/kn5-inspect <car.kn5> --textures --materials --nodes
./target/release/acd-inspect <data.acd> --extract ./data-unpacked
```

### 完整验证（CI 风格）

```bash
python3 scripts/build.py check      # check + clippy，逐 crate
python3 scripts/build.py test       # test，逐 crate（注意 render 的 inipp_oracle 为已知历史红项）
python3 scripts/build.py host       # 构建 4 个 Rust 扩展
godot --headless --path . res://probes/fmod_probe.tscn   # 插件 + bank + 两秒录音冒烟
```

### 发行打包

生成的 `addons/fmod/libs` 自带 GDExtension 与官方 FMOD 2.03.16 运行期依赖，
`.gdextension` 的 `[dependencies]` 由 Godot 导出自动搬运；Distance Filter 插件由
`addons/fmod/vettura_plugins.tres`（`FmodPluginsSettings`）在初始化时加载并由插件导出逻辑
随包拷贝。macOS/Windows/Linux 的导出预设已不再排除 `addons/*`（只排除
`addons/godot_mcp/*` 与 `addons/vettura_bundle/*`），所以 `addons/fmod` 会进 PCK 并由导出
插件搬运原生库。Android 的 `gradle_build/use_gradle_build=true` 让 Gradle 从
`fmod-debug.aar`/`fmod-release.aar` 取 `libGodotFmod`、`fmod.jar`、`libfmod*.so`，不再
导出后注入/重签。

若导出后没有声音：先确认 `project.godot` 的 `[Fmod]` 有 `Mixer/output/routing=1` 等五项、
`addons/fmod/vettura_plugins.tres` 在包内、原生库在 `.app/Contents/Frameworks`（macOS）或
可执行文件旁（Windows/Linux）、Android 包内 `lib/<abi>/` 含 `libGodotFmod` 与 `libfmod*`；
再跑 `fmod_probe` 看 Godot Master 峰值。

## 10. 常见问题

| 现象 | 原因与处理 |
| --- | --- |
| `cargo build` 后 `target/debug` 里没有 dylib | 正常：没有 workspace，`cargo build` 只编当前 crate；构建扩展用 `python3 scripts/build.py host` |
| Godot 报找不到 GDExtension | 检查 dylib 是否存在、`.gdextension` 路径、Godot 是否为 4.8 |
| 链接错误或 `cc` 找不到 | macOS 安装 Xcode CLT：`xcode-select --install` |
| `rust-version` 不满足 | 升级 Rust：`rustup update stable` |
| 调试构建太慢 / 运行卡顿 | 每个 crate 自己的 `[profile.dev]` 已设 `opt-level = 1`（`[profile.dev.package."*"]` 为 3），不要改成 0；仓库没有 workspace，不存在根 `Cargo.toml` |
| 修改了 `CARGO_TARGET_DIR` 后扩展失效 | `.gdextension` 使用固定 `target/` 路径，需同步修改（或改 `probes/ext/*/vettura_*.gdextension`）|
| 测试试图编译 Godot 扩展 | 用 `python3 scripts/build.py test`（逐 crate，不含扩展的 cdylib 链接） |
| Android 上点「选择文件夹…」没反应 | 先「去授权」打开「所有文件访问」；未授权时这个按钮是禁用的（面板会说明） |
| Android 上选完文件夹提示「没法对应到真实文件夹」 | 选到了网盘 / 第三方文件管理器的目录；改选「内部存储」或「下载」里的文件夹 |
| Android 上选完文件夹提示「文件夹不存在」 | 状态区会显示「解析为：…」；若路径看起来不对，把这两行发我加映射 |
| 选完目录但根目录里没有 `mods/` | 先看面板「自检」行：`可写：否` → 去授权；`mods/：缺失` + `可写：是` → 报 `ERR_MODS_DIR`，换内部存储根下的 `vettura` 再试 |
| 面板一直显示授权卡片但系统里已经开了 | 那是写入探测没过；点「仍然选择」照常选目录，失败时自检行会写明卡在哪 |
| Android 上选文件夹后仍然没有车 | 文件夹必须**空**（游戏要建 `mods/`）；建议用 `/storage/emulated/0/vettura`，别直接选 `Download` |
| 小米 / HyperOS `adb install` 报 `INSTALL_FAILED_USER_RESTRICTED` | 设备开发者选项「USB 安装」已开仍被拦时，进「USB 安装管理」解除被禁止的安装请求（实测该页显示「已禁止 Vettura 等 … 个应用的安装请求」，点提示条右侧关闭后重装即可）；跨签名安装仍需先卸载旧包（会清掉 `user://` 的模组根目录/设置） |
| Android 17 调试包首启弹「16 KB 对齐要求」 | 见上方 APK 打包说明：已把打包脚本改为 `zipalign -P 16 4`，但 FMOD 2.02.22 预编译库仍 4 KB ELF 对齐；4 KB 页设备点「不再显示」即可，真 16 KB 页设备需升级 FMOD SDK |
| Android 真机进 drive 没声音、日志 `Studio::create ... (28)` | FMOD 2.02.22 在 Android 17 实测 `FMOD_ERR_INTERNAL`（不是 bank/插件问题），当前降级为无音频；待升级 FMOD SDK 后复测，详见 [`audio-integration.md`](../audio/audio-integration.md)「已知边界」 |
