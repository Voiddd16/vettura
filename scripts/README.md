# Vettura 脚本目录

本项目所有工程脚本都用 Python 标准库编写，**零第三方包依赖**，
直接用 `python3`（≥ 3.10）运行，不需要 uv / venv / pip。

## 当前脚本

| 脚本 | 职责 |
| --- | --- |
| `build.py` | 一键编译链：默认进 **TUI**（交互选「平台 + 架构」「动作」「flavor」），也支持参数化 `--platform macos+arm64,windows+x86_64`；老用法 `host` / `android` / `apk` / `all` / `check` / `test` 保留。`--flavor dev\|release`（`--release` 为其别名）、`--profile`、`--export-mode`、`--hud`、`--fmod`、`--export`、`--strict`、`--dry-run`、`--list`。Android 细节内部转发 `android.py`，桌面跨架构自动 `rustup target add`，macOS 多架构自动 `lipo` 成 universal |
| `build_info.py` | 构建信息戳：`stamp()` 写 `game/build_info.json`；`flavor_features()` 在导出窗口内临时改写 `export_presets.cfg` 的 `custom_features` 再逐字节还原（该文件被 gitignore，不能提交） |
| `extensions.py` | 扩展清单（唯一事实来源）：4 个扩展的包名 / 目录 / 库名、纯库与工具列表、产物文件名规则；`build.py` / `android.py` / `pack_fmod.py` 共用。仓库没有 cargo workspace，所有构建按这份清单逐个 `--manifest-path` 跑 |
| `tui.py` | 极简终端 UI（纯标准库，ANSI + `termios`）：方向键/空格多选、单选、确认。没有 `termios`（Windows）或非 TTY 时自动降级成「输序号」问答 |
| `hud_build.py` | HUD 构建选项：校验风格素材、写 `game/hud/build_manifest.cfg`、导出期临时把未选风格加进 `export_presets.cfg` 的 `exclude_filter` |
| `clean.py` | 清理构建产物与缓存：`quick`（增量缓存等）/ `rust`（整个 target/）/ `godot`（导入缓存+模板下载缓存）/ `artifacts`（build/）/ `all`，默认预览，`--run` 才真删 |
| `android.py` | 移动端初始化与导出全流程：配置诊断、下载模板、写入 SDK 设置、装 NDK、编译 Android .so、导出 APK，每步幂等可单独执行；`--fmod` 额外链接 FMOD 并在导出后注入 APK |
| `fetch_fmod.py` | 从 fmod.com 下载 FMOD Engine SDK 2.02.22，解压到本地 `.cache/`，并编译 AC/mod bank 可能依赖的 `FMOD Distance Filter` DSP 插件（`--android` 拉 Android 包，按 ABI 收集、用 NDK 交叉编译插件） |
| `pack_fmod.py` | 把 FMOD 运行期动态库放进发行物：桌面拷到导出目录，Android 注入 APK 的 `lib/<abi>/` 并 `zipalign`/`apksigner` 重签；缓存缺失时自动下载 |
| `load_probe.py` | 生成合成车模（`.kn5` + 合法 DXT1 DDS）并跑 Godot 无头加载探针，输出解析 / 冷实例化 / 缓存命中 / 分帧加载四段耗时 |
| `run_ai_lap_test.py` | AI 整圈测试全流程：全量重编译 → test/fmt → 车后/驾驶位两段**直录**（引擎 MovieWriter 边跑边写 AVI + FMOD WAV 音轨）→ atempo 对齐混流 → 两段合并 → 抽帧/音量 QA → `REPORT.md` |
| `record_ai_lap.py` | 单视角快速录制：`--write-movie` 直出整段 AVI，ffmpeg 转 mp4 并混入 FMOD 音轨；`run_ai_lap_test.py` 的轻量版 |
| `capture_telemetry.py` | 抓取 UDP 遥测 JSON 帧并按行写文件（调试 `telemetry.cfg` 用） |
| `engine_patch.py` | 按 `engine/patches/<version>/series` 检查/应用 Godot 补丁；只包 `git apply`，不构建 |

## 使用方式

```bash
cd /path/to/vettura/scripts

# 首次/更新 SDK（需要 fmod.com 账号）
python3 fetch_fmod.py

# CI/多平台
python3 fetch_fmod.py --all

# Android（arm64-v8a + x86_64，插件用 NDK clang++ 编）
python3 fetch_fmod.py --android

# 已下载过，只重新解压 + 重建 runtime 与插件
python3 fetch_fmod.py --extract-only
```

## Android + FMOD

```bash
python3 fetch_fmod.py --android          # 首次：拉 Android SDK 到 .cache/fmod/
python3 scripts/build.py android --fmod  # 两个 ABI 的 libvettura_ext_*.so（链接 fmod）
python3 scripts/build.py apk --fmod      # 导出 APK → 注入 lib/<abi>/libfmod*.so → 重签
```

- `.cache/fmod/runtime/android/<abi>/` 是运行期库的来源，导出后由
  `pack_fmod.py` 注入 APK（模板 `extractNativeLibs=false`，必须 Stored + 页对齐）；
- 注入会改包、原签名失效，脚本用 Godot 导出时的同一把 debug keystore 重签，
  `adb install -r` 可覆盖安装；
- 不启用 `--fmod` 时导出链路与以前一致，缺 Android SDK 也不会让 APK 导出失败；
- 细节与限制见 [`../docs/audio.md`](../docs/audio.md) 的「Android（移动端）」。

## HUD 风格构建选项

```bash
python3 scripts/build.py host --hud auto      # 默认：有 GT7 素材就带 GT7 + 经典
python3 scripts/build.py apk  --hud classic   # 不带 GT7：代码与素材一起排除
python3 scripts/build.py apk  --hud all       # 两套都带，游戏内切换
```

- 选择结果写进 `game/hud/build_manifest.cfg`（gitignore），运行期 `HudManager`
  只枚举声明的风格；没有该文件时按素材是否存在自动判断；
- 导出时未选中的 `game/hud/styles/<id>/` 会临时追加到每个 preset 的
  `exclude_filter`，导出结束原样恢复；
- `--hud gt7` 缺素材会直接报错并打印拷回命令，不会静默出一个没有 HUD 的包。

## AI 整圈测试与录像

`run_ai_lap_test.py` 把日常整圈验证固化下来（默认 Daytona roadcourse /
Porsche 992 GT3 R / skill 110 / 1080p）：

```bash
python3 scripts/run_ai_lap_test.py                 # clean + 全量编译 + test + 两段录制 + 混流 + 合并
python3 scripts/run_ai_lap_test.py --no-clean      # 增量编译
python3 scripts/run_ai_lap_test.py --skip-build --skip-tests   # 直接用现有 dylib 重录
python3 scripts/run_ai_lap_test.py --views chase   # 只录车后
python3 scripts/run_ai_lap_test.py --view drone    # 无人机追踪（其它：hood/bumper/wheel/tcam/orbit）
python3 scripts/run_ai_lap_test.py --no-audio      # 只录视频
```

> 两段默认**串行**录制。并行跑两个 Godot 会互相抢 GPU，实时窗口容易卡顿；
> `--parallel` 仅作显式选项（不推荐）。
> 视频由引擎 MovieWriter（`--write-movie`）直接写成一个连续 AVI，不存在逐帧
> 截图/拼接，也不会有丢帧或时间轴错位；脚本随后用 ffmpeg 转 H.264。
> 声音是 FMOD 独立输出，MovieWriter 录不到，所以音轨仍单独写 WAV 再混流。
> 每次录完脚本用逐帧 `framemd5` 统计最长连续相同帧，报告里会列出（正常应为 1–2 帧）。

赛道、车辆、视角、相机、天气都是参数：

```bash
python3 scripts/run_ai_lap_test.py \
    --track daytona_2017 --layout roadcourse \
    --car res://mods/trr_porsche_992_gt3r \
    --skill 110 --ai-pace 1.0 --resolution 1920x1080 --spawn-grid 1 \
    --view chase --view cockpit \
    --weather clear \
    --chase-distance 4.5 --chase-height 2.0 --chase-lookahead 14 --chase-fov 72 \
    --eye-x -0.367 --eye-y 1.0 --eye-z 0.157 --cockpit-fov 70
```

`--ai-pace` 是外部配速倍率，乘在难度档位自带的配速上：110 档自带约 1.65，
100 档为 1.0。提高它会同时加快直道授权速度和规划横向抓地（弯速约按 `√pace`
提升），用于逼近人类圈速；过高会突破车辆实际抓地，需看报告的圈速有效性。

产物在 `build/ai_lap_test/<时间戳>/`：`videos/`（两段 + 合并）、`audio_*.wav`
（FMOD 原始音轨）、`<view>_run.log`、`REPORT.md`。中间 AVI 默认在转码后删除，
`--keep-avi` 可保留。分辨率/帧率/CRF/preset 都能覆盖，见 `--help`。

`load_probe.py` 不依赖任何第三方库（纯标准库）：

```bash
python3 scripts/load_probe.py                 # 默认 66 MiB 合成车模
python3 scripts/load_probe.py --meshes 64     # 小模型快速迭代
python3 scripts/load_probe.py --godot /path/to/Godot
```

## 编译与清理

`build.py` 有三种用法，最终都落到同一份「平台 + 架构」执行计划上。

### 1. TUI（不带参数，TTY 下默认）

```bash
python3 scripts/build.py
```

四页问答：**平台 + 架构**（多选，标了原生/交叉、能不能导出）→ **动作**
（编译库 / 导出包 / 静态检查 / 单元测试）→ **flavor**（dev / release 单选）
+ FMOD → **确认**。
方向键移动、空格选择、`a` 全选、`n` 全不选、回车确认、`q`/`Esc` 取消。
没有 `termios`（Windows）或输出重定向时自动变成「输序号」问答，
所以 CI 里 `printf '1\n1\n\ny\n' | python3 scripts/build.py` 也能跑。

### 2. 参数化（CI / 脚本可用）

```bash
python3 scripts/build.py --list                              # 看矩阵（含可用性）
python3 scripts/build.py --platform macos+arm64               # 单组合
python3 scripts/build.py --platform macos --arch arm64        # 平台 + 架构分开写
python3 scripts/build.py --platform macos+arm64,android+arm64 --flavor dev --export
python3 scripts/build.py --platform macos+arm64 --flavor release --export
python3 scripts/build.py -p macos+arm64 --flavor dev --export-mode release   # 混搭：dev 语义 + release 模板
python3 scripts/build.py --platform all --dry-run             # 看计划不执行
python3 scripts/build.py -p win+x86 --strict                  # 不可用就直接失败
```

`--flavor dev|release` 是唯一入口，派生 cargo profile / 导出模板 /
`custom_features` / 日志策略 / 大厅构建戳；`--release` 保留为
`--flavor release` 的别名，`--profile` / `--export-mode` 可单独覆盖某一项。
取舍见 `docs/plans/build-flavor.md`。

平台别名：`mac`/`osx`/`darwin`、`win`、`linux`、`android`；
架构别名：`arm64`/`aarch64`/`armv8a`/`arm64-v8a`、`x86_64`/`x64`/`x86`/`amd64`、
`armv7`/`arm32`。组合写成 `平台+架构`，多个用逗号分隔或重复 `--platform`。

**默认策略**：某个组合在当前主机不可用（例如 macOS 上选 Windows）会**跳过并继续**
编其它的，`--strict` 才会直接失败。Android `armv7` 天然不可用（`oxijolt` 只支持
64 位），矩阵里保留它只为把这句话说清楚。

### 3. 固定动作（老用法）

```bash
python3 scripts/build.py                     # 等价于 host（debug 库，编辑器/无头用）
python3 scripts/build.py host --release      # 宿主 release 库（例如 macOS 导出包）
python3 scripts/build.py android             # arm64-v8a + x86_64 .so（转发 android.py lib）
python3 scripts/build.py apk                 # 导出 build/android/Vettura.apk（转发 export）
python3 scripts/build.py all --check         # check+clippy 过了再 host+android+apk 全链
python3 scripts/clean.py                     # 预览各项缓存大小（默认 dry-run）
python3 scripts/clean.py quick --run         # 只清增量缓存/探针产物（日常最常用）
python3 scripts/clean.py all --run           # 全清（下次编译全量重编，记得重编 android 库）
```

凭证从仓库根目录的 `.fmod.env` 读取（已加入 `.gitignore`，禁止提交）：

```bash
FMOD_USER=<fmod.com 邮箱>
FMOD_PASS=<密码>
```

也可以用环境变量 `FMOD_USER` / `FMOD_PASS` 覆盖。SDK 二进制不入库；
项目用 `libfmod ~2.222` 对应 FMOD Engine 2.02.22，bank 兼容规则见
[`../docs/audio.md`](../docs/audio.md)。

## 平台 × 架构：产物落在哪

| 平台 | 架构 | 命令 | 库产物 | 导出预设 |
| --- | --- | --- | --- | --- |
| macOS | arm64 | `--platform macos+arm64` | `target/{debug,release}/libvettura_ext_*.dylib` | `macOS` |
| macOS | x86_64 | `--platform macos+x86_64` | `target/x86_64-apple-darwin/<profile>/…` | `macOS` |
| macOS | 两者一起 | `--platform macos` | 上面两份 `lipo` 成 universal 再写回 `target/<profile>/` | `macOS` |
| Windows | x86_64 | `--platform windows+x86_64` | `target/<profile>/vettura_ext_*.dll` | 暂无（仅编库） |
| Linux | x86_64 | `--platform linux` | `target/<profile>/libvettura_ext_*.so` | `Linux/X11` |
| Android | arm64 / x86_64 | `--platform android` | `target/android/<abi>/libvettura_ext_*.so` | `Android` |

- 桌面**原生**架构直接用 `cargo build`（产物就在 `.gdextension` 指的 `target/<profile>/`）；
- **macOS x86_64 交叉**要从源码编 Jolt（C++），需要本机 SDK 带该架构的 libc++ 头；
  只装 CommandLineTools 的机器会报 `'new' file not found` —— 脚本在 `--list` /
  执行前的预检里就会标成「不可用：本机 C++ 工具链缺 x86_64 的 libc++ 头」，
  装完整 Xcode 或只出 arm64 包；
- 桌面**交叉**架构会先 `rustup target add <triple>`，产物留在
  `target/<triple>/<profile>/`，避免覆盖宿主库；macOS 两个架构都编时会
  `lipo -create` 合成 universal（`export_presets.cfg` 里 macOS 就是 universal）；
- Android 走 `android.py lib --abi <abi>`，NDK/Jolt 的环境变量由它接管；
- 导出路径不写死：`--export` 时从 `export_presets.cfg` 读 `export_path`，
  同一个预设只导出一次（macOS 不会按架构各导一遍）。

## 打包 runtime（发行游戏时需要）

游戏只动态链接 FMOD，所以导出后必须把对应平台的 `fmod` / `fmodstudio`
（以及老 bank 需要的 Distance Filter 插件）拷到可执行文件旁边：

```bash
cd /path/to/vettura/scripts

python3 pack_fmod.py --platform macos --dest "../dist/Vettura.app"   # .app 自动落到 Contents/MacOS
python3 pack_fmod.py --platform windows --dest "../dist/windows"
python3 pack_fmod.py --platform linux   --dest "../dist/linux"
python3 pack_fmod.py --platform android --dest ../build/android/Vettura.apk   # 注入 APK 并重签
python3 pack_fmod.py --all --dest-root ../dist --arch x86_64          # 桌面三平台一次打完
python3 pack_fmod.py --platform macos --dest ../dist/Vettura.app --offline   # CI：只用缓存
```

要点：

- 缓存里没有该平台 SDK 时会**自动下载**（在 Mac 上也能拉 Windows/Linux 包）；
- `--arch`：Windows/Linux SDK 每架构一套库，跨平台打包必须显式指定；
- `--profile release|debug|both`：默认只发 release 变体；
- 跨平台打包时 DSP 插件编不了（只能在目标平台本机编），会给出 warning；
  Android 反而可以在宿主机编（NDK 本身就是交叉编译器）；
- `--all` 只覆盖桌面三平台；Android 要显式 `--platform android`（目标是一个 APK），
  `--abi` 可只处理某个 ABI；
- Windows 安装包解压需要 `7z`（`brew install p7zip`）。

## 依赖策略

脚本本体只用 Python 标准库，不引入 pip 包；缺少的外部程序按需安装即可，
不跑对应功能就不会被要求：

| 外部程序 | 用到的脚本 | 说明 |
| --- | --- | --- |
| Python ≥ 3.10 | 全部 | 唯一必需项，无需 venv / uv / pip |
| Godot 4.7 | `android.py` / `load_probe.py` / `run_ai_lap_test.py` / `record_ai_lap.py` | 可用 `--godot` 或 `$GODOT` 指定路径 |
| cargo / rustup | `build.py` / `android.py` / `run_ai_lap_test.py` | 编译扩展与跑测试 |
| ffmpeg + ffprobe | `run_ai_lap_test.py` / `record_ai_lap.py` | 仅录像流程；自动探测 PATH，`run_ai_lap_test.py` 可用 `--ffmpeg` / `--ffprobe` 指定 |
| 7z（p7zip） | `fetch_fmod.py` | 仅在解 Windows 安装包时需要 |
| Android NDK | `fetch_fmod.py` / `android.py` | 仅在编 Android 扩展与 FMOD Distance Filter 插件时需要 |
| Android build-tools | `pack_fmod.py` | 仅在把 FMOD 注入 APK 时需要（`zipalign` / `apksigner`） |
| fmod.com 账号 | `fetch_fmod.py` / `pack_fmod.py` | 写在仓库根 `.fmod.env` 或环境变量 |

不需要录音/APK 时，只要 Python 标准库 + Godot 即可跑大部分脚本。
未来若确实需要第三方包，**先评估能否用标准库替代**；无法替代时再在
`scripts/` 下新建 `pyproject.toml` 并注明原因，避免无谓的依赖膨胀。
