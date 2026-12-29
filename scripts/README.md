# Vettura 脚本目录

本项目所有工程脚本都用 Python 标准库编写，**零第三方包依赖**，
直接用 `python3`（≥ 3.10）运行，不需要 uv / venv / pip。

## 分簇结构

主目录只放**命令行入口脚本**（薄转发）和这份说明；真正的实现按功能分在三个子目录：

```
scripts/
├── build.py  android.py  clean.py  bundle_resources.py      ← 入口（转发 build/）
├── android_device_test.py                                  ← 入口（转发 tools/）
├── fetch.py  fetch_fmod.py  prepare_fmod_addon.py          ← 入口（转发 tools/、audio/）
├── fetch_godot.py                                          ← 下载 Godot 给 CI / 无 Godot 的机器
├── check_platform_excludes.py  check_platform_refs.py      ← 平台目录裁剪的两条检查
├── load_probe.py  capture_telemetry.py  record_ai_lap.py
├── run_ai_lap_test.py  gen_hud_assets.py  engine_patch.py   ← 入口（转发 tools/）
├── README.md
├── build/     编译 · 打包 · 导出主链
│   ├── build.py             一键编译链（TUI / 参数化 / 老用法）
│   ├── android.py           Android SDK/NDK、.so 编译、APK 导出
│   ├── build_info.py        构建信息戳 + flavor 特征注入
│   ├── bundle_resources.py  bundled/ 内置资源与 APK 不压缩处理
│   ├── clean.py             清理构建产物与缓存
│   ├── extensions.py        扩展清单（唯一事实来源，跨簇共用）
│   ├── hud_build.py         HUD 风格构建选项
│   └── tui.py               纯标准库终端 UI
├── audio/     FMOD 官方 SDK 与生成插件
│   ├── fetch_fmod.py        官方 2.03.16 下载/校验/解压
│   ├── fmod.lock.json       官方归档 SHA-256 锁
│   ├── prepare_fmod_addon.py 编译插件并安装到生成的 addons/fmod
│   └── fmod_overlay/        fmod.gdextension 与项目特化配置
└── tools/     验证 · 探针 · 录制 · 杂项
    ├── load_probe.py        合成车模加载性能探针
    ├── capture_telemetry.py UDP 遥测抓取
    ├── record_ai_lap.py     单视角快速录制
    ├── run_ai_lap_test.py   AI 整圈测试全流程
    ├── gen_hud_assets.py    生成 HUD 素材
    ├── engine_patch.py      Godot 补丁检查/应用
    ├── device_adb.py        Android 实机 ADB 控制层
    ├── device_image.py      纯标准库 PNG 解码 / 像素统计 / 基准对比
    ├── device_checks.py     实机测试用例与交互流程
    └── android_device_test.py  实机测试 CLI 与报告
```

根目录的入口脚本只是 `runpy.run_path` 一层转发，所有命令路径与分簇前完全一致；
改实现时改子目录里的文件，不要改入口。跨簇导入由实现脚本自己补 `sys.path`，
不需要 `__init__.py`。

## 使用方式

命令仍从仓库根执行，**不需要带簇名**：

> **FMOD 构建**：`addons/fmod` 是生成目录，不入库；先运行
> `python3 scripts/prepare_fmod_addon.py`（官方 2.03.16 SDK + 固定插件提交）。
> 通用下载/进度/校验在 `scripts/tools/fetch.py`；官方账号拉取在 `audio/fetch_fmod.py`。
> 桌面构建前会自动 `--check`，缺失时给出准备命令；`VETTURA_AUTO_PREPARE=1` 才自动调用准备。
> 旧 `pack_fmod.py` 已删除；Android 用 `--platform android` 在 Linux/macOS 宿主交叉编译
> GDExtension 并打 `fmod-{debug,release}.aar`（需要 Android SDK + NDK + JDK 17）。

## Android（Gradle 构建 + 插件 AAR）

```bash
python3 scripts/build/android.py templates --godot /Applications/Godot.app/Contents/MacOS/Godot
python3 scripts/build.py apk              # 导出 build/android/Vettura.apk（Gradle 构建）
```

- `export_presets*.cfg` 的 `gradle_build/use_gradle_build=true`；
  `addons/fmod/libs/android/fmod-{debug,release}.aar` 由 `FmodAndroidExportPlugin.gd` 随包带来，
  内含 `libGodotFmod`、`fmod.jar`、`libfmod*.so`，无需导出后注入/重签；
- `--fmod` 仅为旧脚本兼容参数保留、无实际作用；
- 细节与限制见 [`../docs/audio/audio-integration.md`](../docs/audio/audio-integration.md) 的「版本、插件来源与平台」。

## Android 实机自动化测试

`scripts/android_device_test.py` 驱动已连接的 Android 真机做全流程验证，纯标准库、
不需要 pytest / uiautomator2 / OpenCV：

```bash
python3 scripts/android_device_test.py --list-cases            # 查看用例清单
python3 scripts/android_device_test.py --apk build/android/Vettura.apk
python3 scripts/android_device_test.py                        # 测设备上已安装的版本
python3 scripts/android_device_test.py --record-baseline build/android_baseline
python3 scripts/android_device_test.py --baseline build/android_baseline
python3 scripts/android_device_test.py --grid                 # 输出网格图校准点击坐标
```

覆盖五组用例：

| 分组 | 用例 | 判定依据 |
| --- | --- | --- |
| 预检 PF01–PF06 | ADB 授权、解锁与输入注入、ABI/屏幕、包与权限、传感器 | `dumpsys` / `getprop` / `input keyevent 0` |
| 生命周期 LC01–LC04 | 安装、冷启动耗时、Godot 引擎启动、GDExtension 加载、前台归属 | `am start -W` + logcat 规则 |
| 界面 VS01–VS07 | 黑屏/纯色/花屏、顶中底分区内容密度、安全区、首屏稳定、基准截图差异、横竖屏 | 纯标准库 PNG 解码 + 像素统计 + 基准对比 |
| 功能交互 FN01–FN10 | 设置/车辆库/赛道/车库模组/全屏/展厅/前后台/模组目录 SAF、旋转恢复 | 归一化坐标点击 + 点击前后画面差异 + `uiautomator`（系统对话框） |
| 稳定性 ST01–ST04 | 全程 logcat 错误分类（含已知噪音白名单）、冒烟 PASS 标记、内存/CPU | 后台 `logcat -v threadtime` + `dumpsys meminfo/cpuinfo` |

要点：

- Godot 画面走 Vulkan `SurfaceView`，`uiautomator` 看不到游戏内控件，所以「界面是否符合预期」
  由**像素分析 + 基准截图对比**判定；失败时输出 `diff_lobby.png` 差异热图；
- 点击坐标是 0..1 归一化值，默认写在 `device_checks.py` 的 `DEFAULT_PROFILE`，
  可用 `--profile <json>` 覆盖；先用 `--grid` 看 10% 网格标注图校准；
- 锁屏状态下 Android 会拒绝 shell 注入输入（`INJECT_EVENTS`），并会复现
  `Couldn't create Android Surface`；**关掉锁屏密码**后脚本会自动唤醒解锁，
  或手动解锁一次并保持亮屏；脚本结束会还原 `screen_off_timeout`；
- 大厅冷启动先出现「正在加载车辆…」遮罩，它亮度变化足够会被 `wait_ui` 误当首屏；
  套件会先等 logcat 出现 `[lobby] car loaded` 与 `[lobby] preheated track in`
  再截图（`wait_lobby_loaded`，最多 30 s）；无模组的首次启动/模组目录选择器仍
  走原超时流程；
- `PF05` 的「所有文件访问」按 `appops get <pkg> MANAGE_EXTERNAL_STORAGE` 判定：
  `dumpsys package` 不会为这种 AppOps 型权限打印 `granted=true`，只看 dumpsys
  会把已授权误报成 WARN（可用 `adb shell appops set <pkg> MANAGE_EXTERNAL_STORAGE allow`
  修复，或让 App 内「去授权」流程完成）；
- 小米 / HyperOS 装机注意：`adb install` 报 `INSTALL_FAILED_USER_RESTRICTED` 时删
  掉「USB 安装管理」里的禁止记录；Android 17 上未 16 KB 对齐的调试包首启会弹
  「16 KB 对齐要求」系统提示，先点「不再显示」再跑套件；旧签名包需先卸载，会清掉
  `user://` 里的模组根目录和设置（共享存储 `/storage/emulated/0/vettura` 不受影响）；
- 报告落在 `build/android_test/<时间戳>/`：`report.md`、`report.json`、`logcat.txt`、
  `screenshots/*.png`；退出码 `0` 全过、`1` 有用例 FAIL、`2` 环境/预检失败。

## HUD 风格构建选项

```bash
python3 scripts/build.py host --hud auto      # 默认：全部已安装素材的风格（有 GT7 素材就含 GT7），否则回退经典
python3 scripts/build.py apk  --hud classic   # 只带经典（零外部素材）
python3 scripts/build.py apk  --hud telemetry # 只带遥测（零外部素材）
python3 scripts/build.py apk  --hud all       # 全部已安装风格，游戏内可切换
python3 scripts/build.py apk  --hud gt7       # 只带 GT7（缺素材直接报错）
python3 scripts/build.py apk  --hud preset_g  # 只带 Preset G（零外部素材、自包含）
```

- 选择结果写进 `game/hud/build_manifest.cfg`（gitignore），运行期 `HudManager`
  只枚举声明的风格；没有该文件时按素材是否存在自动判断；
- 可选风格共 17 种：`gt7`、`preset_g`、`classic`，以及 14 个遥测家族风格（`telemetry` / `broadcast` /
  `retro` / `endurance` / `irdashies` / `h2h` / `blocks` / `grandprix` / `trackside` /
  `racevision` / `pitwall` / `blade` / `f1like` / `racingline`）；清单与手机布局见
  [`../game/hud/README.md`](../game/hud/README.md)；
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
> 声音经 fmod-gdextension 的 Godot Audio Bus（On Demand）进入 Godot 混音，MovieWriter 把
> PCM 音轨直接写进同一个 AVI，转码 mp4 时原样带入，不再单独写 WAV / atempo 对齐。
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

产物在 `build/ai_lap_test/<时间戳>/`：`videos/`（两段 + 合并）、`<view>_run.log`、
`REPORT.md`。音频在 AVI 里（转码进 mp4），不再有单独 `audio_*.wav`。中间 AVI 默认在
转码后删除，`--keep-avi` 可保留。分辨率/帧率/CRF/preset 都能覆盖，见 `--help`。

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

`--flavor dev|release` 是唯一入口，派生导出模板 / `custom_features` / 日志策略
/ 大厅构建戳；**两种 flavor 都用 cargo release profile（`STRIP=symbols`，
与正式版同一套编译参数，不带符号表）**。`--release` 保留为 `--flavor release`
的别名，`--profile` / `--export-mode` 可单独覆盖某一项。
取舍见 `docs/plans/build-flavor.md`。

Android 相关开关：`--bundle` / `--bundle-compress auto|none`（内置资源压缩模式），
`--split-arch`（每个 ABI 单独出 `Vettura-<abi>.apk`，默认一个包带全部 ABI）。

**内置车库缺省就带**：不写 `--garage` 时按 `bundled/default_garage.txt` →
`bundled/garage/` 第一个目录 → `mods/` 里第一个**车库**目录（跳过车模与赛道）的顺序
自动挑（`bundle_resources.auto_garage()`）。所以本地 `python3 scripts/build.py -p macos+arm64 --export`
不用带一堆参数就已经有默认展厅；CI 上既没 `bundled/` 也没 `mods/`（或只有车/赛道），
自动挑不到，自然不会打包——运行时大厅让车辆浮空展示，不会拿赛道模组当车库。
显式 `--garage` 永远优先，`--no-bundle` 仍然能整段关掉。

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

FMOD 版本与插件对应关系见 [`../docs/audio/audio-integration.md`](../docs/audio/audio-integration.md)。
首次在干净环境构建桌面版前运行 `python3 scripts/prepare_fmod_addon.py`；凭证从 `.fmod.env` 或
`FMOD_USER`/`FMOD_PASS` 读取，官方归档哈希锁定在 `scripts/audio/fmod.lock.json`。
生成的 `addons/fmod` 与 `.cache/fmod` 都不入库。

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

## 准备 FMOD 插件（生成目录，不入库）

- 准备：`python3 scripts/prepare_fmod_addon.py [--platform macos|linux|windows|android]`；桌面当前宿主原生构建，Android 需在 Linux/macOS 上交叉编译（AAR 由插件仓库 `android-plugin` 的 Gradle 工程产出），CI 矩阵见 `.github/workflows/prepare-fmod.yml`。
- 检查：`python3 scripts/prepare_fmod_addon.py --check --platform <平台>`，只读 `addons/fmod/.ready.json`。
- 下载/进度/校验/解压由 `scripts/tools/fetch.py` 提供；官方账号认证在 `scripts/audio/fetch_fmod.py`。
- 生成的插件与官方运行库供 Godot `.gdextension` 导出自动携带；旧 `pack_fmod` 注入/重签已删除。
- Android：`--platform android` 需 `ANDROID_HOME`（含 `platforms;android-33`、`build-tools;30.0.3`、`ndk;28.1.13356709`）与 JDK 17；产出 `addons/fmod/libs/android/fmod-{debug,release}.aar` 及按 ABI 的 `.so`。
### GitHub Secrets 与本地产物

GitHub Secrets 只能写入、不能通过 API 读回；本地不应依赖仓库 Secret 落盘。推荐两种方式：

1. 本机已有官方凭证：设置 `FMOD_USER` / `FMOD_PASS` 或本地 `.fmod.env`，直接运行准备脚本；
2. 本机不保存 FMOD 密码：把凭证存为仓库 Secrets，等待 `Prepare FMOD addon (desktop)` 成功（也可 `gh workflow run prepare-fmod.yml`），然后只凭 `gh auth login` 下载 Actions 制品：

```bash
python3 scripts/prepare_fmod_addon.py --from-github --platform macos
python3 scripts/prepare_fmod_addon.py --check --platform macos
```

`--from-github` 默认取 `main` 上最近一次成功的准备运行，也可显式指定 `RUN_ID`；下载后会校验 `.ready.json` 的 FMOD 版本、插件提交和平台再安装到 `addons/fmod`。本地不需要读取 FMOD Secrets。
## nightly 构建（GitHub Actions）

`.github/workflows/nightly.yml`，每晚 UTC 19:00（北京 03:00）跑一次，也可手动触发。

| job | runner | 做什么 |
| --- | --- | --- |
| `check` | ubuntu | `build.py check` + `build.py test`，**不需要 Godot**，最先给结论 |
| `desktop` | macos-14 / ubuntu / windows 矩阵 | macOS 与 Linux 导出包；**Windows 只编库**（没有 Windows 导出预设） |
| `android` | ubuntu | `android+arm64` 编译并导出 APK |

两条必须知道的约定：

1. **不带任何 mod 内容。** `mods/` 与 `bundled/` 都不入库，CI 上本来为空；
   仍显式传 `--no-bundle`，因为它表达的是"这份产物可以公开分发"。
2. **`export_presets.cfg` 不入库**，每个 job 先
   `cp export_presets.example.cfg export_presets.cfg`。

CI 上没有 Godot，用 `scripts/fetch_godot.py` 下载：

```bash
python3 scripts/fetch_godot.py                 # 下载到 .cache/godot 并打印可执行路径
python3 scripts/fetch_godot.py --version 4.8 --platform linux
python3 scripts/fetch_godot.py --url <zip>     # 官方改名时的逃生口
```

macOS 从 4.8 起官方包按架构拆分（`macos.arm64` / `macos.x86_64`，`macos.universal`
只在 4.7 及更早存在），脚本按本机架构挑候选，不用手动指定。

`build.py` 的 `--godot` 默认值在找不到 Godot 时**不再直接退出**（返回占位
`godot`）；只有真正要导出时才由 `require_godot()` 报清晰错误。这样
`check` / `test` / 只编库都不需要装 Godot。

### 平台目录裁剪的两条检查

`platform/<tag>/` 是平台专用文件的落点（约定见 `platform/README.md`、
`docs/build/build-guide.md` §5.7）。裁剪靠预设的 `exclude_filter` 实现——**不是**导出插件：
实测 `_export_file` 在二进制 tokens 模式下看不到 `.gd`。

```bash
python3 scripts/check_platform_excludes.py   # 每个预设是否排除了别的平台目录（读写预设）
python3 scripts/check_platform_refs.py       # 有没有被 .tscn / preload() 静态引用
```

前者失败时要改 `export_presets.example.cfg` 再 `cp`；后者失败要把引用改成
`load()` 或把文件挪出 `platform/`。

## 依赖策略

脚本本体只用 Python 标准库，不引入 pip 包；缺少的外部程序按需安装即可，
不跑对应功能就不会被要求：

| 外部程序 | 用到的脚本 | 说明 |
| --- | --- | --- |
| Python ≥ 3.10 | 全部 | 唯一必需项，无需 venv / uv / pip |
| adb（platform-tools） | `android_device_test.py` | 实机测试需设备开启「USB 调试」并解锁屏幕 |
| Godot 4.8 | `android.py` / `load_probe.py` / `run_ai_lap_test.py` / `record_ai_lap.py` | 可用 `--godot` 或 `$GODOT` 指定路径；没有时 `fetch_godot.py` 可下一份 |
| cargo / rustup | `build.py` / `android.py` / `run_ai_lap_test.py` | 编译扩展与跑测试 |
| ffmpeg + ffprobe | `run_ai_lap_test.py` / `record_ai_lap.py` | 仅录像流程；自动探测 PATH，`run_ai_lap_test.py` 可用 `--ffmpeg` / `--ffprobe` 指定 |
| 7z（p7zip）/ MSVC | `fetch_fmod.py` / `prepare_fmod_addon.py` | 仅 Windows 宿主原生准备时需要 |
| Android NDK + JDK 17 | `android.py` / `prepare_fmod_addon.py` | 编 Android 扩展与 FMOD AAR 时需要 |
| Android build-tools | `bundle_resources.py`（不压缩内置资源时） | `zipalign` / `apksigner` 由内聚逻辑调用 |
| fmod.com 账号 | `fetch_fmod.py` | 写在仓库根 `.fmod.env` 或 `FMOD_USER`/`FMOD_PASS`，不入库 |

不需要录音/APK 时，只要 Python 标准库 + Godot 即可跑大部分脚本。
未来若确实需要第三方包，**先评估能否用标准库替代**；无法替代时再在
`scripts/` 下新建 `pyproject.toml` 并注明原因，避免无谓的依赖膨胀。
