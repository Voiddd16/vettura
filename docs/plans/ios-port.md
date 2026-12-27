# iOS 移动端适配方案

日期：2026-12-06
分支：`dev/void1666`
状态：**已搁置（保留方案与实测记录，暂不实施）**

> **决策（2026-12-26）**：当前不具备 iOS 适配能力（缺完整 Xcode、Jolt 的 iOS 交叉构建与真机验证均无法完成），
> 本方案**保留为档案，不进入执行序列**。下文的阶段路线与「立即可做的下一步」仅是历史记录，
> 不构成开工建议，也不作为任何后续任务的前置或验收项。当前移动端增强以 Android 与移动端通用功能为主线，
> 见 [`../mobile/mobile-enhancement-overview.md`](../mobile/mobile-enhancement-overview.md)。

---

## 0. 一句话结论

iOS 适配**可以做**，且比安卓简单得多（沙盒天然隔离，不需要 SAF /「所有文件访问」）；
但有**一个硬门槛**（物理内核 Jolt 不认 iOS 目标）和**一个环境前提**（必须有完整 Xcode），
必须先解决这两件，其余都是常规移植工作。

本方案按「已实测验证的事实」写，不含推测。凡是未在真机/真 SDK 上验证过的，
在 §9「待验证清单」里单列。

---

## 1. 目标形态：文件 App 里的同名文件夹

用户诉求：**mods 之类的东西，像安卓那样在 iOS 的「文件」App 里放一个与 App 同名的
本地文件夹**。

### 1.1 机制

iOS 上 App 只能访问自己的沙盒：

```
<App 沙盒>/
  Documents/          ← 可见：加 Info.plist 开关后，在「文件」App 里暴露
  Library/
    Application Support/
    Caches/
  tmp/
```

让 `Documents` 出现在「文件」App →「我的 iPhone」→ **App 显示名** 下，需要在
Info.plist 里加两个键：

| 键 | 值 | 作用 |
| --- | --- | --- |
| `UIFileSharingEnabled` | `YES` | 在「文件」App 里暴露 `Documents` |
| `LSSupportsOpeningDocumentsInPlace` | `YES` | 直接原地操作，而不是"复制到本地"再导入 |

这两个键是 Apple 官方的文件共享机制，不是变通做法。App 显示名取自
`CFBundleDisplayName`（本项目 Android preset 里是 `Vettura`），所以玩家在
「文件」App 里看到的就是 **Vettura** 文件夹。

### 1.2 关键发现：Godot iOS 的 `user://` 就落在 `Documents`

这一条决定了整个方案的形状。Godot 的 iOS 平台层源码
（`platform/ios/os_ios.mm`，`OS_IOS::get_user_data_dir()`）：

```objc
NSArray *paths = NSSearchPathForDirectoriesInDomains(NSDocumentDirectory, NSUserDomainMask, YES);
```

即 `user://` → 沙盒 `Documents` 根目录（**不是** `Library/Application Support`，
也不是安卓那种 `/data/data/<包名>/files`）。

这带来一个和安卓**方向相反**的结论：

| | Android | iOS |
| --- | --- | --- |
| `user://` 落点 | `/data/data/<包名>/files` | 沙盒 `Documents` |
| 玩家能看见吗 | **不能**（文件管理器进不去） | **能**（在「文件」App 的 Vettura 文件夹里） |
| 需要 SAF / 全盘权限吗 | 需要 | **不需要** |
| 需要"选根目录"引导吗 | 需要 | **不需要** |

安卓那套"选一个共享存储目录"的复杂度，在 iOS 上**整体不需要**：
`Documents` 就是那个唯一且可见的位置。

### 1.3 落到本项目的目录形态

```
「文件」App → 我的 iPhone → Vettura/
  mods/                    ← 车模 / 赛道 / 涂装（ModLibrary 扫这里）
    imported_cars/         ← 「导入车模」的落点
  logs/                    ← 日志会话语录
  config/
    weekends/  <id>.toml
    rulesets/  <id>/…
  settings.cfg             ← 程序侧配置
  log.cfg
```

这与 `docs/user-data/user-data-directory.md` 里安卓的布局**形状完全一致**（同样是 `mods/` `logs/`
`config/` 三个同级子目录），所以布局规则不用改，只需要让 iOS 的根目录指向
`Documents`。

> ⚠️ 一个取舍：`settings.cfg` / `log.cfg` 也住在 `Documents` 里，玩家在「文件」
> App 里能看到并可能删掉它们（Apple 官方 QA 也提醒过这一点）。若要避免，需要把
> 程序私有配置挪到 `Library/Application Support`，代价是 `userdata.rs` 要多一套
> 路径分支。**首版建议接受**——`settings.cfg` 删了会重置设置，不会崩。

---

## 2. 与安卓的差异清单（决定代码怎么分叉）

| 维度 | Android | iOS | 需要的改动 |
| --- | --- | --- | --- |
| 玩家可见目录 | 需 SAF 选共享存储 | `Documents` 自动可见 | `ModRoots` 加 iOS 分支 |
| 根目录来源 | 玩家选，存 `settings.cfg` | **固定** = `Documents` | 不写 `settings.cfg` 也行 |
| 选目录交互 | `DisplayServer.file_dialog_show` | **iOS 无原生文件对话框** | 交互要重新设计 |
| 权限 | `MANAGE_EXTERNAL_STORAGE` | 不需要 | 权限面板在 iOS 隐藏 |
| `user://` 可见 | 否 | **是** | Rust 侧路径解析天然可用 |
| 导入车模 | SAF 选目录/zip | 只能靠"文件 App 拷进来" | 交互要重新设计 |

### 2.1 "iOS 没有系统文件夹选择器"是最大的交互缺口

`DisplayServer.FEATURE_NATIVE_DIALOG_FILE` 在 iOS 上**不成立**——Godot 的
`file_dialog_show` 在 iOS 上不可用（这是平台限制，不是配置问题）。

这直接冲击两处交互：

1. **`ModRoots.pick_root()`**（选模组根目录）—— iOS 上**整个功能取消**。
   根目录固定为 `Documents`，玩家没有可选项，也不需要选项。
2. **`garage_mod_picker._browse_android()` / `garage._import_via_system_dialog()`**
   （选车库模组目录 / 导入车模 zip）—— iOS 上系统对话框不可用。

对第 2 点，可行的替代是 **Godot 内置的 `FileDialog` 控件**（`FileDialog` +
`ACCESS_FILESYSTEM`）。它在 iOS 上是可用的，但受沙盒限制，只能浏览沙盒内的目录
（即 `Documents` 及其子目录）。这恰好够用：玩家把车模 zip 拷进
`Vettura/mods/imported_cars/`，游戏内就能选到。

**结论：iOS 上"导入车模"从"选一个外部路径"退化为"从 `Documents` 里选"。**
UI 措辞要跟着改（"导入"→"从我的 iPhone 选择"），不能照抄安卓。

---

## 3. 硬门槛：物理内核 Jolt 不认 iOS

### 3.1 实测结论

`world` crate 依赖 `oxijolt`（Jolt 5.6 的 Rust 绑定）。本机实测：

```
$ cargo build --target aarch64-apple-ios   # 依赖 oxijolt
error: failed to run custom build command for `oxijolt-sys v1.6.0+jolt-5.6.0`
Caused by:
  Error: aarch64-apple-ios is not supported yet:
  a target is added by verifying its bindings in the registry in build/targets.rs
```

`oxijolt-sys` 的 `build/targets.rs` 里 `FAMILIES` 只登记了 3 个族：

| 族 | 目标 |
| --- | --- |
| `msvc` | `x86_64-pc-windows-msvc`、`aarch64-pc-windows-msvc` |
| `gnu` | `x86_64/aarch64-unknown-linux-gnu`、`x86_64/aarch64-apple-darwin`、`x86_64/aarch64-linux-android`、`x86_64-pc-windows-gnu` |
| `wasm32` | `wasm32-unknown-unknown` 等 |

`aarch64-apple-ios` 不在其中，`check_target()` 直接返回 `TargetError::Unregistered`
——**这是硬拦截，不带"降级但能跑"的余地**。而 `world` 是 `ext/sim` 的依赖，
所以**没有 Jolt 就没有 `ext/sim`，整个游戏跑不起来**。

### 3.2 绕过路径已实测可行

关键观察：`gnu` 族里已经有 `aarch64-apple-darwin`，而 **iOS 目标用的也是 Clang，
枚举底层类型与 darwin 相同**（`build/targets.rs` 的注释明确说明：Clang/GCC 把
全非负枚举定为 `unsigned int`，同属 `gnu` 族）。因此 iOS 复用 `gnu` 族的
bindings 在 ABI 上是合理的。

实测：把 `aarch64-apple-ios` 加进 `gnu` 族列表，然后

```toml
[patch.crates-io]
oxijolt-sys = { path = "third_party/oxijolt-sys" }
```

**结果**：`check_target` 拦截被绕过，构建继续走到 CMake 阶段，
`cargo:rerun-if-changed=vendor/JoltPhysics/Jolt` 正常打印，
CMake 被正确调起。最终停在：

```
error occurred in cc-rs: command did not execute successfully:
  "xcrun" "--show-sdk-path" "--sdk" "iphoneos"
```

——**这是纯环境缺口**（本机只有 CommandLineTools，没有 iPhoneOS SDK），
不是代码问题。装上完整 Xcode 后这一步应当通过。

### 3.3 「支持」的确切定义：oxijolt 到底支不支持 iOS

这个问题值得单独说清楚，因为答案不是简单的"支持/不支持"。

**结论：oxijolt 的底层完全具备 iOS 支持能力，但它自己没把 iOS 登记为目标。
缺的是一行目标登记，不是能力。**

拆成三层看：

| 层 | 状态 | 证据 |
| --- | --- | --- |
| **Rust 侧目标登记** | ❌ **没有 iOS** | `build/targets.rs` 的 `FAMILIES` 只有 msvc / gnu / wasm32；`check_target()` 对 `aarch64-apple-ios` 返回 `TargetError::Unregistered`，**无条件拦截**（`NativeConfig::from_env()` 第 111 行，bindgen feature 也绕不过——实测） |
| **构建链的 iOS 处理** | ✅ **已经写好了** | `build.rs` 第 537 行 `if !matches!(cfg.target_os.as_str(), "macos" \| "ios")` 专门为 Apple 架构做处理；第 779 行 `"macos" \| "ios" => println!("cargo:rustc-link-lib=dylib=c++")` 正确链 `libc++` 而非 `libstdc++` |
| **C++ 库本身的 iOS 支持** | ✅ **Jolt 官方支持** | 官方 README 写 "iOS (tested on iOS 15) x64/ARM64"；`Build/cmake_xcode_ios.sh` 用 `-DCMAKE_SYSTEM_NAME=iOS -GXcode`；joltc 的 `CMakeLists.txt` 第 323 行 `if (IOS OR EMSCRIPTEN)` 专门关掉共享库（iOS 不允许） |

也就是说：**oxijolt 作者写 iOS 支持代码的时候，唯一没做的就是把目标加进表里。**
实测 Catalyst 目标时可以看到，CMake 收到了完整的 iOS 交叉编译配置：

```
-DCMAKE_SYSTEM_NAME=iOS
-DCMAKE_SYSTEM_PROCESSOR=arm64
-DCMAKE_C_FLAGS= -fPIC --target=arm64-apple-ios15.5-macabi -isysroot .../MacOSX.sdk
  -isystem .../MacOSX.sdk/System/iOSSupport/usr/include
```

这套 `--target` + `-isysroot` + iOSSupport 头路径，是标准得不能再标准的
iOS 交叉编译三件套。**它是被 `check_target` 挡住才没机会跑到这里。**

### 3.4 落地时要注意的两个额外细节（实测发现）

#### 3.4.1 补丁要改**两处**，不是一处

`build/targets.rs` 在 `POLICY_SOURCES` 里（`["build/bindgen_options.rs",
"build/targets.rs"]`），而 `src/bindings/inputs.txt` 记录着这两个文件的
**指纹校验值**：

```
build/targets.rs=9d2dc622d86c0da9
```

改了 `targets.rs`，这个指纹就失配，`select_bindings()` 会直接失败：

```
the committed bindings were generated from other inputs (build/targets.rs);
regenerate them with `cargo xtask bindings` or enable the `bindgen` feature
```

**但这个错误在实测中没出现**——因为构建先在 CMake 阶段就失败了
（`select_bindings` 在 `main()` 第 235 行，而 CMake 在第 231 行的
`native_prefix()` 里）。**装完 Xcode 后这个错误才会浮现。**

解决：把 `inputs.txt` 里 `build/targets.rs=` 的值同步改成新指纹。
实测算法（FNV-1a 变体，归一化 CRLF）：

```python
def fingerprint(data: bytes) -> str:
    h = 0xcbf29ce484222325
    for byte in data.replace(b"\r\n", b"\n"):
        h = ((h ^ byte) * 0x100000001b3) & 0xFFFFFFFFFFFFFFFF
    return format(h, "016x")
```

**或**更省事：给 vendored 副本开 `bindgen` feature（用 libclang 现场生成
bindings，绕过指纹校验）——但那要额外依赖 libclang，不划算。**推荐同步改
`inputs.txt`。**

####### 3.4.2 Catalyst 模拟器目标另有一个语法坑（真机目标不受影响）

用 `aarch64-apple-ios-macabi`（Mac Catalyst）做实验时，发现 CMake 生成的
`--target` 语法无效：

```
clang++: error: invalid version number in '--target=arm64-apple-ios11-macabi'
```

根因：joltc 的 `CMakeLists.txt` 把 `CMAKE_OSX_DEPLOYMENT_TARGET` 设成 `"11"`
（整数），CMake 据此生成 `arm64-apple-ios11-macabi`；而 **clang 对 `-macabi`
后缀要求版本号带小数**。实测各语法：

| `--target` | 结果 |
| --- | --- |
| `arm64-apple-ios11` | ✅ |
| `arm64-apple-ios15.5` | ✅ |
| `arm64-apple-ios15.5-macabi` | ✅ |
| `arm64-apple-ios11-macabi` | ❌ invalid version number |

**真机目标 `aarch64-apple-ios` 没有 `-macabi` 后缀，不受此影响**（生成的
`--target=arm64-apple-ios11` 语法有效）。所以：

- **首版只做真机，不做模拟器** → 不需要处理这个坑；
- 若将来要 Catalyst 模拟器 → 把 joltc 的 `CMAKE_OSX_DEPLOYMENT_TARGET`
  改成 `"15.5"` 即可（实测改完后 `invalid version` 消失，进入下一阶段）。

#### 3.4.3 下一个必然遇到的错误：C++ 标准库头

改完 deployment target 后，Catalyst 构建继续推进，撞上：

```
/Jolt/Core/Core.h:501:10: fatal error: 'new' file not found
```

根因：本机 CommandLineTools 的 libc++ 只有 `c++/v1`（旧版），**没有 `c++/v4`**
（现代 libc++），也没有模拟器 SDK：

```
$ ls /Library/Developer/CommandLineTools/SDKs/MacOSX.sdk/usr/include/c++/
v1                      ← 只有这个
```

**这正是完整 Xcode 才有的东西。** 项目里已有针对同一症状的探针
（`scripts/build/build.py` 的 `macos_cpp_probe()`，注释里写着"典型症状是
CommandLineTools 只装了宿主架构那套头文件……直接报 `'new' file not found`"），
说明这个坑在 macOS 交叉编译时已经踩过。**iOS 版本同理，装 Xcode 即可解决。**

### 3.5 落地方式：fork 上游（推荐）

**结论：fork `pockerhead/oxijolt`，改 2 个文件，然后项目用 `[patch.crates-io]`
指向这个 fork。** 已实测走通完整链路。

| 选项 | 做法 | 评价 |
| --- | --- | --- |
| **A. fork + `[patch.crates-io]`**（推荐） | 在自己的 GitHub 上 fork `oxijolt`，改 `build/targets.rs` 加一行 + 同步 `inputs.txt` 指纹，项目里 patch 指向它 | **2 文件 3 行**；上游升级时 rebase 即可；可同时向上游提 PR |
| B. vendored 副本 | 把 `oxijolt-sys` 拉到 `third_party/`，改同样的两处 | 与 A 等价，但要手工同步，`third_party/` 已被 gitignore |
| C. 上游 PR | 给 oxijolt 提 PR 加 iOS 目标 | 最干净，但要等上游，且要过他们自己的 CI |
| D. 自建 Jolt 绑定 | 用 bindgen feature 现场生成 | 需要 libclang，且 crate 文档说 bindgen "adds no supported target"，**不解决问题** |

**选 A**，同时向上游提 PR（C）。A 相对 B 的优势：改动留在 Git 历史里、
`git log` 能追溯、不占本地磁盘（`third_party/` 已被 gitignore 且体积大）。

#### 3.5.1 fork 的改动：恰好 2 个文件、3 行

实测（对 `v1.6.0` tag / `main` 的 `894c6a7`）：

```diff
--- a/crates/oxijolt-sys/build/targets.rs
+++ b/crates/oxijolt-sys/build/targets.rs
@@ -38,6 +38,7 @@
             "x86_64-unknown-linux-gnu",
             "aarch64-unknown-linux-gnu",
             "aarch64-apple-darwin",
+            "aarch64-apple-ios",
             "x86_64-linux-android",
```

```diff
--- a/crates/oxijolt-sys/src/bindings/inputs.txt
+++ b/crates/oxijolt-sys/src/bindings/inputs.txt
-build/targets.rs=9d2dc622d86c0da9
+build/targets.rs=e5e2f8c31570184d
```

**为什么 `inputs.txt` 必须同步改**：`build/targets.rs` 在 `POLICY_SOURCES` 里，
`inputs.txt` 记录它的指纹。不同步的话 `select_bindings()` 会失败：

```
the committed bindings were generated from other inputs (build/targets.rs);
regenerate them with `cargo xtask bindings` or enable the `bindgen` feature
```

指纹算法是 FNV-1a 变体 + CRLF 归一化（见 §3.4.1 的 Python 实现），
改完跑一次就能算出新值。

> ⚠️ **这个错误在实测中没出现**，因为构建先在 CMake 阶段就失败了
> （`select_bindings` 在 `main()` 第 235 行，CMake 在第 231 行）。
> **装完 Xcode 后它才会浮现**——别以为打一行就完事了。

#### 3.5.2 submodule 会被 Cargo 自动初始化（实测）

`oxijolt-sys` 的 `vendor/joltc` 和 `vendor/JoltPhysics` 都是 git submodule。
用 `[patch.crates-io]` 指向 git 仓库时，**Cargo 会自动 init submodule**：

```
$ cargo fetch
    Updating git repository `https://github.com/pockerhead/oxijolt.git`
    Updating git submodule `https://github.com/rrouwe/JoltPhysics.git`
    Updating git submodule `https://github.com/amerkoleci/joltc.git`
```

所以**不需要**把 Jolt 源码 vendored 进本仓库，也不需要手工 `git submodule
update --init --recursive`。这是 git 依赖相对 vendored 副本的最大便利。

#### 3.5.3 项目侧的改动

在**依赖 `oxijolt` 的那个 crate**（本项目是 `world/`）的 `Cargo.toml` 加：

```toml
[patch.crates-io]
oxijolt-sys = { git = "https://github.com/<你的账号>/oxijolt.git", branch = "ios-target" }
```

> **只 patch `oxijolt-sys`，不 patch `oxijolt`**：安全层（`oxijolt`）从 crates.io
> 照常用，安全层依赖的 sys 层版本要求是 `1.6.0`，与 fork 的版本号一致，
> `[patch]` 会全局替换同版本依赖。实测两者共存正常。

##### ⚠️ 本仓库没有 workspace，`[patch]` 不会跨 crate 传播（实测）

仓库**没有根 `Cargo.toml`**（各 crate 独立，见 `AGENTS.md` 的 crate 边界约定），
而 `[patch.crates-io]` **只对当前 crate 的依赖解析生效**。实测：

| crate | 加了 `[patch]` 后 `Cargo.lock` 里的 `oxijolt-sys` |
| --- | --- |
| `world/`（直接依赖 oxijolt） | `source = "git+…/oxijolt.git#c549346…"` ✅ patch 生效 |
| `ext/sim/`（间接依赖） | `source = "registry+…crates.io-index"` ❌ **patch 未传播** |

**后果**：`ext/sim` 会链到未打补丁的 `oxijolt-sys`，在 iOS 上照样报
"not supported yet"，而且**编译错误会出现在 `ext/sim` 而不是 `world`**，
很容易误判。

**解决**：`ext/sim/Cargo.toml`（以及其它依赖树里带 `oxijolt` 的 crate）
**也要加同样的 `[patch]`**。本项目涉及的是：

| crate | 与 oxijolt 的关系 | 需要加 `[patch]` |
| --- | --- | --- |
| `world/` | 直接依赖 | ✅ |
| `ext/sim/` | 依赖 `vettura-world` | ✅ |
| `ext/kn5`、`ext/audio`、`ext/render`、`ext/controls` | 不依赖 | ❌ |

**验收方式**（必须实测，不能想当然）：

```bash
cargo tree --manifest-path ext/sim/Cargo.toml -i oxijolt-sys
# 输出里应看到 git 来源，而不是 crates.io registry
```

或者直接查 `ext/sim/Cargo.lock` 里 `oxijolt-sys` 的 `source` 字段是不是
`git+...`。

#### 3.5.4 升级 oxijolt 时怎么办

fork 的 commit 落后上游时：

```bash
# 在 fork 仓库里
git remote add upstream https://github.com/pockerhead/oxijolt.git
git fetch upstream
git rebase upstream/main
# 冲突通常只在 build/targets.rs 那一行，重新加回去并重算 inputs.txt 指纹
git push --force-with-lease
```

因为改动只有一行 + 一个指纹值，rebase 冲突很好解。

**长期更好的做法**：把这条改动做成上游 PR（选项 C）。上游接受后，
本项目的 `[patch]` 可以直接去掉，或保留作为兜底。

> 补充：iOS 无预编译归档可用（`prebuilt.txt` 里没有 iOS 条目），所以
> **必须走 CMake 从源码构建 Jolt**，构建时间会明显长于其它平台，且需要
> CMake ≥ 3.20 + 完整 Xcode。

---

## 3.6 备选路线评估：直接用 cxx 链接 Jolt 官方库？

有人问：与其 patch oxijolt，不如**绕过 oxijolt，直接用 `cxx` 链接 Jolt 官方 C++
库**。本章逐项评估，结论是 **不推荐**——但不是因为它不可行，而是因为
**代价与收益严重失衡**。

### 3.6.1 先说结论

| 路线 | 一次性成本 | 长期维护成本 | iOS 可行性 | 建议 |
| --- | --- | --- | --- | --- |
| **A. fork + patch oxijolt** | **2 文件 3 行** | 每次升 oxijolt 要 rebase 一次 | **已完整验证可行** | ✅ **推荐** |
| B. cxx + Jolt 官方 C++ | 数千行桥接 | 每次 Jolt 升级都要跟 | 理论可行，未验证 | ❌ 不推荐 |
| C. cxx + 官方 JoltC.h | 数千行 + 自己写安全层 | 同上 | 未验证 | ❌ 不推荐 |
| D. 换别的 Rust 绑定 | 换整个物理层 | 依赖上游 | 未验证 | ❌ 不推荐 |

### 3.6.2 支持"官方库"路线的客观事实

先承认几条对 B/C 有利的证据：

1. **Jolt 官方明确支持 iOS**。官方 README 的 Supported platforms 写着
   "iOS (tested on iOS 15) x64/ARM64"，且 `Build/` 下有
   `cmake_xcode_ios.sh`（内容就是 `-DCMAKE_SYSTEM_NAME=iOS -GXcode`）——
   官方有一等公民的 iOS 构建支持。
2. **cxx 本身没有 iOS 障碍**。实测 `cargo build --target aarch64-apple-ios`
   走通了 cxx 的代码生成与 C++ 编译流程，只停在 `xcrun --sdk iphoneos`
   （与其它路线同一个环境缺口）。
3. **仓库已有手写 C++ 桥接的先例**：`physics/cpp/` 下有 2091 行
   （`bridge.cpp` 562 + `chrono_bridge.h` 262 + `vettura_vehicle_spec.cpp` 888…），
   `physics/build.rs`（636 行）直接调 CMake 编 Chrono。所以"引入 C++ 构建"
   这件事本身不是从零开始。

### 3.6.3 反对理由（按分量排序）

**① oxijolt 的安全层有 4 万行，换掉等于重写物理层**

本项目用到的 oxijolt 类型共 **27 个**，分布：

| 模块 | oxijolt 行数 | 本项目用到 |
| --- | --- | --- |
| `vehicle/` | 5653 | 12 个类型（引擎、变速箱、差速器、避震、轮胎曲线…） |
| `body/` | 4031 | 主体、事件、材质 |
| `shape/` | 2784 | 网格、凸包、复合体 |
| `world/` | 734 | 世界、设置、事件 |
| **全 crate** | **40391** | 27 个类型 |

走 cxx 路线意味着这 4 万行安全封装（生命周期管理、错误校验、
`Send`/`Sync` 保证、id 有效性检查）全部由我们自己承担。**这不是"多写一层
胶水"，是重写一个物理引擎绑定。**

**② 本项目的调用风格是构建器链，cxx 表达不了**

`world/src/vehicle/constraint.rs` 里的典型写法：

```rust
VehicleTransmissionSettings::new()
    .gear_ratios(gear_ratios)
    .reverse_gear_ratios(vec![-reverse_ratio])
    .switch_time(...)
    .clutch_release_time(...)
    .switch_latency(0.1)
    .shift_up_rpm(shift_up_rpm)
    .clutch_strength(...);
```

cxx 的 bridge 只支持按值/引用传参，**没有所有权转移、没有 builder 模式**。
每个这样的链式调用都要改成"C++ 侧持有一份 settings 对象，Rust 侧逐个字段
调 setter"，而 joltc 的 C API 是**每个字段一个 `JPH_*_Set*` 函数**（实测
`joltc.h` 里 `VehicleTransmissionSettings` 有 20+ 个 setter）。这意味着
C++ 侧要写一层"批量设置"的包装，Rust 侧要手写几十个 setter 的 extern 声明。

**③ 回调是 cxx 的弱项，而本项目正要用回调**

`world/src/vehicle/mod.rs:555`：

```rust
physics.vehicle_mut(vehicle)?
    .set_tire_max_impulse_callback(move |input| callback_state.friction(input));
```

这是**闭包回调**（`Arc<GripState>` 捕获），跑在 Jolt 的求解器内部。
oxijolt 的做法是：把闭包装箱成 `TireCallback`，取其堆地址当 `user_data`，
注册一个 `extern "C"` 函数指针：

```rust
JPH_WheeledVehicleController_SetTireMaxImpulseCallback(controller, Some(tire_max_impulse), user_data)
```

cxx 支持 `extern "C++"` 的函数指针，但**不支持 Rust 闭包跨越 FFI 边界**
（闭包是 Rust 的栈上环境，C++ 无法持有）。要用 cxx，得在 C++ 侧再包一层
"trampoline + void* user_data"，再自己写 panic 保护与生命周期管理——
**把 oxijolt 已经做对的事重做一遍**。

**④ 确定性是硬需求，官方库的构建纪律要自己保证**

本项目开了 `cross-platform-deterministic`（`world/Cargo.toml`），这是
`docs/plans/race-control-multiplayer.md` 里联机同步方案的前提。oxijolt 的
`build.rs` 里已经把 Jolt 的浮点开关（`FLOATING_POINT_EXCEPTIONS_ENABLED=OFF`、
`PROFILER_IN_DEBUG_AND_RELEASE=OFF` 等）、`INTERPROCEDURAL_OPTIMIZATION=OFF`、
以及预编译归档的 sha256 校验全都固定好了。

走 cxx 路线，这些**全部要我们自己在 CMake 里重做一遍并长期维护**——
一旦某个开关漂了，跨平台回放的不一致会在几百万行遥测数据里以"某辆车的圈速
差 0.01 秒"的形式出现，排查成本极高。

**⑤ 还有一个更省的选择被忽略了**

社区有 `orrin-jolt` / `jolt-rust`（基于 joltc 的 Rust 绑定）等替代品。
但换绑定意味着 `world` crate 整个物理层重写（同 ①），且它们**同样没有
iOS 目标登记**（底层是同一个 joltc + 同样的目标表问题）。换掉 oxijolt
解决不了 iOS 问题，只是换了个要 patch 的对象。

### 3.6.4 那到底什么是"必要"的？

必要的是 **iOS 能编**，不是 **不用 oxijolt**。

| | patch oxijolt | cxx + 官方库 |
| --- | --- | --- |
| 改动量 | **2 文件 3 行**（`targets.rs` 加目标 + `inputs.txt` 同步指纹） | 数千行桥接 + 数千行安全层 |
| 引入新失败模式 | 无（不改 C++ 行为） | 生命周期、panic 传播、ABI 错配、构建开关漂移 |
| 回归风险 | **零**（其它平台行为逐字节不变） | 高（整个物理层重写） |
| 性能 | 与现在完全一致 | 需重新调优（cxx 边界的拷贝开销） |
| 升级 oxijolt | 重打一次补丁 | 不受影响，但也用不上新特性 |
| 可逆性 | 随时回退 | 回退成本高 |

**判断标准**：patch 路线把风险限制在"目标是否支持"这一个维度，且这个维度
**已被实测验证**（§10）；cxx 路线把风险扩散到"整个物理层"和"未来每次
Jolt 升级"两个维度，且**无法在本机验证**（缺 Xcode，连 C++ 侧能否编译通过
都还不知道）。

### 3.6.5 什么情况下应该重新考虑 cxx？

这三个条件**同时**满足时，cxx 才值得重新评估：

1. **上游 oxijolt 明确拒绝 iOS 且不接受补丁**（比如他们加了"只支持官方
   发布目标"的策略性限制）；
2. **本项目将来要用到 joltc 没有的 Jolt 特性**（比如 `JoltC.h` 才有的
   软体、GPU 布料、`StateRecorder` 扩展——注意 oxijolt 的 `joltc_ext.h`
   已经自己扩展了一部分）；
3. **愿意长期维护一个自有的物理绑定层**（≥ 1 人全职，或项目进入维护期）。

目前**一条都不满足**。

### 3.6.6 建议的折中：留一扇门

patch 方案不妨碍未来走 cxx，因为两者**共用同一份 Jolt 源码**：
`third_party/oxijolt-sys/vendor/JoltPhysics` 就是上游 Jolt 5.6.0。

所以：

- 现在 patch oxijolt（2 个文件），立刻解锁 iOS；
- 如果将来真的要换绑定，`third_party/` 里的 Jolt 源码可以直接被
  `cxx-build` 复用，只需换掉 Rust 侧的封装层；
- **不要**现在就为了"未来可能"而预付这笔成本。

> 一句话：**先 patch 跑通，再看要不要换引擎。** 现在讨论的是"能不能上 iOS"，
> 不是"iOS 上用什么物理引擎"。

---

## 4. 构建链：需要新增什么

### 4.1 现状

| 文件 | 现状 | iOS 要加什么 |
| --- | --- | --- |
| `scripts/build/extensions.py` | `lib_filename(lib, platform)` 分 windows/macos/其它 | iOS 产物是 `.framework`（目录），不是单个文件，**需要新函数** `framework_name(lib)` / `framework_path(lib)` |
| `scripts/build/build.py` | `VARIANTS` 有 macos/windows/linux/android | 加 `Variant("ios", "arm64", "aarch64-apple-ios", "iOS")` |
| `scripts/build/android.py` | 安卓全链路 | 新增 `scripts/build/ios.py`，结构照抄（`Step` / `doctor` / `templates` / `lib` / `export`） |
| `ext/*/vettura_*.gdextension` | 有 macos/linux/windows/android 条目，**无 ios** | 加 `ios.debug.arm64` / `ios.release.arm64` |

### 4.2 `.gdextension` 的 iOS 条目

godot-rust 官方 book 的 iOS 流程要求把 `.dylib` 包成 `.framework` 目录
（含 `Info.plist`），然后在 `.gdextension` 里指向 framework：

```ini
[libraries]
ios.debug.arm64   = "res://target/ios/libvettura_ext_kn5.framework"
ios.release.arm64 = "res://target/ios/libvettura_ext_kn5.framework"
```

framework 的 `Info.plist` 最少要有：

```xml
CFBundleExecutable        libvettura_ext_kn5.dylib
CFBundleIdentifier        com.vettura.ext-kn5
CFBundlePackageType       FMWK
CFBundleVersion           0.0.1
CFBundleShortVersionString 0.0.1
DTPlatformName            iphoneos
MinimumOSVersion         15.0
```

> **为什么必须打包成 framework 而不是裸 `.dylib`**：App Store 校验对
> `Frameworks/` 目录只接受合法的 framework bundle，裸 `.a` / `.dylib` 会导致
> 上传被拒（godot-cpp 有同类实例）。这条只影响上架，不影响本地真机调试。

### 4.3 导出预设

`export_presets.cfg` 需新增 iOS preset（现有示例预设占 `preset.0`–`preset.3`，
iOS 顺延为 `preset.4`）。关键项：

```ini
[preset.4]
name="iOS"
platform="iOS"
export_path="build/ios/Vettura"
exclude_filter="addons/*, skills-lock.json, .agents/*, .claude/*, *.tmp, mods/*, build/*, android/*, .cache/*, third_party/*"

[preset.4.options]
application/app_store_team_id="XXXXXXXXXX"       ; 10 位，必填
application/bundle_identifier="com.vettura.game"
application/min_ios_version="15.0"
architectures/arm64=true
application/targeted_device_family=2             ; 1=iPhone, 2=iPad
application/additional_plist_content="<key>UIFileSharingEnabled</key><true/><key>LSSupportsOpeningDocumentsInPlace</key><true/>"
```

注意：

- **Team ID 与 Bundle ID 都是必填**，留空导出器直接报错。Team ID 是 10 位大写
  字母数字（`ABCDE12XYZ`），不是 Xcode 里显示的姓名。
- **`exclude_filter` 必须排除 `mods/*`**：本仓库 `mods/` 实测 **8.4 GB**
  （`imitate` 3.6 G、`trr_porsche_992_gt3r` 1.9 G、`fn_nurburgring` 1.8 G、
  `daytona_2017` 494 M …）。macOS preset 已经这么做了，iOS 照抄。
- `additional_plist_content` 就是 §1.1 那两个键的落点。

### 4.4 导出产物的性质

**Godot 的 iOS 导出产出 Xcode 工程，不是 IPA**。流程是：

```
Godot 导出 → build/ios/Vettura/Vettura.xcodeproj
  → 在 Xcode 里 build / 签名 / 跑模拟器 / 连真机 / Archive
  → Archive 出 .ipa
```

所以 `scripts/build/ios.py` 的 `export` 步骤**到"生成 Xcode 工程"为止**，
后面的签名打包是 Xcode 的活。CI 上要出包，得再调 `xcodebuild`。

---

## 5. 数据层：三处如何分工（不写第二套解析）

`docs/user-data/user-data-directory.md` §2.1 定了铁律：**根目录解析只有一处**
（`godot/common/src/userdata.rs`），日志/赛规/周末清单都调它，不各写一份。

iOS 上这个铁律**不需要破**——因为 iOS 的根目录是**确定的**：

| 场景 | `[mods] root` | 解析结果 |
| --- | --- | --- |
| Android | 玩家选的共享存储路径 | `<root>/mods` 等 |
| **iOS** | **不写**（保持空） | `user://mods` = `Documents/mods` ✅ |
| 桌面 | 多数为空 | `user://mods` |

也就是说 **iOS 走的是"没设根目录"这条已有的回退分支**，语义完全正确。
`userdata.rs` **一行都不用改**。

需要改的是 GDScript 侧 `game/mod_roots.gd`：

1. 新增 `is_ios()`（`OS.has_feature("ios")`）。
2. iOS 下 `root()` 恒返回空字符串（不读 `settings.cfg` 的 `[mods] root`），
   或者返回一个代表 `Documents` 的标记值。**建议返回空**——这样
   `resolve_into(None, "mods")` 自然落到 `user://mods`，与 Rust 侧一致。
3. `needs_setup()`：Android 专用，iOS 恒为 `false`（不需要引导）。
4. `pick_root()` / `browsable_roots()` / `start_dir()`：iOS 下不提供。
5. `permission_state()` / `request_permission()` / `open_storage_settings()`：
   iOS 下返回"无需权限"，UI 上隐藏对应入口（`mod_root_picker.gd` 已有
   `ModRoots.is_android()` 的可见性分支，加一个 iOS 判断即可）。

`game/mod_library.gd` 的 `_refresh_roots()` 顺序是
`ModRoots.ensure_mods_dir()` → `res://mods` → `user://mods` → 可执行文件旁 `mods/`。
iOS 上：
- `ModRoots.ensure_mods_dir()` 返回空（无外部根）→ 跳过；
- `res://mods` 在导出包里不存在（已被 `exclude_filter` 排除）→ 跳过；
- **`user://mods` 存在且有效** → ✅ 这就是 iOS 的唯一扫描根；
- "可执行文件旁"的概念在 iOS 上不存在 → 跳过。

**结论：`mod_library.gd` 大概率不用改**，只需验证 `user://mods` 这一条能扫到东西。

> 关于 `bundled/`：`game/bundled_resources.gd` 的 `DEST := "user://mods/bundled"`，
> 内置资源会解压到 `Documents/mods/bundled` —— 落在玩家可见目录里。这在 iOS 上
> 是**可接受甚至是有意的**（玩家能看到内置车库在哪），但要在文档里写清楚，
> 别让玩家误以为那是自己放的车模。

---

## 6. 音频（FMOD）：iOS 是静态库

FMOD iOS 只有**静态库**（`libfmod_iphoneos.a` / `libfmodstudio_iphoneos.a`），
不是动态库。当前项目的模型是"编译期链接 + 运行期动态库注入"
（`ext/audio/build.rs` 写 rpath、`scripts/pack_fmod.py` 拷 `.so`/`.dylib` 进包）。

**这套模型在 iOS 上不适用**，需要：
- `ext/audio/build.rs` 增加 iOS 分支：不写 rpath，直接静态链接；
- `scripts/audio/fetch_fmod.py` 增加 iOS 的库布局（`api/{core,studio}/lib/iphoneos/`）；
- `scripts/audio/pack_fmod.py` 增加 iOS 分支：静态库不注入，而是**链接进扩展
  dylib**（最终产物是自包含的 `.framework`）；
- DSP 插件在 iOS 需静态注册。

**首版建议：iOS 先不开 FMOD**（`fmod` feature 关闭），用引擎自带的
`AudioStreamPlayer` 兜底，把 FMOD 静态链接放到 P2。等物理与文件模型稳了再上。

---

## 7. 其它已识别的差异（不阻塞，但要有预案）

| 项 | 现状 | iOS 的差异 | 处置 |
| --- | --- | --- | --- |
| 渲染 | `project.godot` 已对 `mobile` 特性做大量覆盖（Forward+ → Mobile、阴影 2048、聚簇 128） | iOS 走 `mobile` 分支 | **基本免费继承**，无需改动 |
| 陀螺仪 | `sensors/enable_gravity=true`、`enable_gyroscope=true` | iOS 的传感器 API 与 Android 不同，Godot 侧有适配 | 真机验证 `Input.get_gyroscope()` 有值；否则 iOS 关掉体感 |
| 内存上限 | — | iOS 内存限制更严（老设备 ~1.5 GB jetsam） | `mods/` 大赛道的加载要控制峰值 |
| 后台 | — | iOS 会挂起进程 | 日志要在挂起前 flush；`application/additional_plist_content` 可加后台声明 |
| 磁盘 | — | 「文件」App 里的文件可能被用户删除 | 启动时校验 `mods/` 存在，缺失则重建（`ensure_mods_dir()` 幂等） |
| 链接 | — | 不支持动态库注入（`DYLD_INSERT_LIBRARIES` 被禁） | 与 §6 的 FMOD 静态化一致 |

---

## 8. 分阶段路线

每阶段的**验收标准**都是可执行的，不写"感觉对了"这种话。

### P0 — 环境与可行性（阻塞一切）

| 任务 | 验收 |
| --- | --- |
| 装完整 Xcode（App Store 版或付费开发者账号） | `xcodebuild -version` 可用；`xcodebuild -showsdks` 能看到 `iphoneos` |
| 装 iOS 导出模板 | `python3 scripts/build.py --list` 显示 iOS 可编 |
| `rustup target add aarch64-apple-ios` | 已装（本机已完成） |
| fork `oxijolt` + 改 2 文件 + `[patch.crates-io]` 指向 fork | `cargo build --target aarch64-apple-ios -p vettura-world` 通过（**需完整 Xcode**）；`cargo tree` 确认 patch 生效 |
| 确认 `godot` crate 0.5.6 在 iOS 上可用 | 已实测通过（见下方"已验证"） |

### P1 — 空壳跑通（无 Rust 扩展）

| 任务 | 验收 |
| --- | --- |
| 新增 iOS 导出预设 | Godot 导出产出 `Vettura.xcodeproj` |
| Xcode 跑模拟器 | 大厅场景能显示，`OS.get_user_data_dir()` 打印出 `Documents` 路径 |
| 加 `UIFileSharingEnabled` / `LSSupportsOpeningDocumentsInPlace` | 「文件」App →「我的 iPhone」下出现 **Vettura** 文件夹 |

**P1 是整个方案的验证核心**：它一次性验证了 Xcode 链路、`user://` 落点、
文件共享三件事，且**完全不需要 Rust 扩展**，风险最低。

### P2 — 扩展上真机

| 任务 | 验收 |
| --- | --- |
| `.gdextension` 加 `ios.*` 条目 + 打包 framework | 5 个扩展在真机上加载成功（无 `Can't open dynamic library`） |
| `scripts/build/ios.py` | `python3 scripts/build.py ios --lib --export` 一条命令走完 |
| `extensions.lib_filename` 增 iOS 分支 | 5 个扩展产物路径正确 |
| `ext/audio` 暂不开 FMOD | 音频无崩溃（引擎内置音频兜底） |

### P3 — 文件模型落地

| 任务 | 验收 |
| --- | --- |
| `mod_roots.gd` 加 iOS 分支 | iOS 下 `needs_setup()` 恒 false，权限面板隐藏 |
| 确认 `mod_library.gd` 扫 `user://mods` | 玩家拷进去的车模在游戏里被列出 |
| `userdata.rs` 回归 | 日志 / 赛规 / 周末清单都落在 `Documents` 下（**预期零改动**） |
| 导入车模交互改 iOS 措辞 | 用 `FileDialog` 能选中 `Documents/mods/imported_cars` 里的文件 |

### P4 — 打磨

| 任务 | 验收 |
| --- | --- |
| FMOD 静态链接 | 引擎声/引擎声能同时播，无重复 |
| 陀螺仪体感转向 | iPhone 真机上倾斜能转向（`gyro_smoke` 场景） |
| 性能与内存 | 目标机型（iPhone 11 / 13）跑 `drive` 场景，帧率与内存达标 |
| 文档 | `docs/user-data/user-data-directory.md` 补 iOS 章节；`docs/build/build-guide.md` 补 iOS 构建段 |

---

## 9. 待验证清单（本方案未覆盖的未知）

这些必须真机/真 SDK 验证，本轮**没有**条件验证：

> 版本说明：以下「Godot 4.7」指方案编写时（2026-12-06）的工程版本；项目现为
> Godot 4.8，若将来重启该方案需按 4.8 重新核实导出模板行为。

1. Godot 4.7 iOS 导出模板对 `res://` 下 `.framework` 的**实际打包行为**
   （是否自动拷进 `Frameworks/`、是否需要手工加 Embed & Sign）。官方 book 描述的是
   手工打包流程，Godot 4.7 可能有自动化处理。
2. `user://` 在 **Godot 4.7.2 导出模板**上的确切落点。源码层面是
   `NSDocumentDirectory`，但导出模板可能有 `use_custom_user_dir` 之类的覆盖。
   → **P1 第一件事就是打印 `OS.get_user_data_dir()`**。
3. `godot` crate 0.5.6 在 iOS 真机（而非交叉编译）上的加载稳定性。
4. iOS 上 `FileDialog` 能否正常列出 `Documents` 内容（理论上可以，引擎内嵌实现）。
5. Jolt 从源码交叉构建到 iOS 的**完整**可行性。当前进展：CMake 能收到完整
   iOS 交叉编译配置（`-DCMAKE_SYSTEM_NAME=iOS` + `--target` + `-isysroot`），
   但实际 C++ 编译未跑通（缺 iPhoneOS SDK 与 `v4` libc++）。
   → 装 Xcode 后按 §14 的三步顺序验证。
6. `chrono` feature：iOS 首版建议关闭（`third_party/chrono` 是 CMake 构建的 C++，
   又一个交叉编译负担）。若要开，风险等级与 Jolt 同级。
7. iOS 模拟器（Catalyst / `aarch64-apple-ios-sim`）是否要支持。若要，需处理
   §3.4.2 的 deployment target 版本号坑；**首版只做真机即可绕开**。

---

## 10. 已验证事实（本轮实测，可复现）

| 结论 | 证据 |
| --- | --- |
| Rust 能为 iOS 产出 `.dylib`，**不需要拆 crate-type** | `crate-type=["cdylib","staticlib"]`、`["cdylib"]`、`["cdylib","rlib"]`、`["staticlib","cdylib","rlib"]` **四种组合全部产出 `.dylib`**。产物 `otool -l` 显示 `LC_VERSION_MIN_IPHONEOS`（version 10.0 / sdk 15.5）。<br>⚠️ 修正了早先"cdylib 会被静默丢弃"的错误结论 |
| `godot`(gdext) 0.5.6 能为 iOS 编译 | `cargo build --target aarch64-apple-ios -p vettura-ext-controls` **成功**，产出 5.4 MB 的 `libvettura_ext_controls.dylib`，`otool` 确认 iOS 平台标记 |
| oxijolt 硬性拒绝 iOS | `Error: aarch64-apple-ios is not supported yet` |
| 给 oxijolt 打补丁即可绕过 | 加进 `gnu` 族后构建**继续推进**到 CMake 阶段，停在 `xcrun --sdk iphoneos`（纯环境缺口） |
| **oxijolt 的 build.rs 已内置 iOS 处理** | `build.rs:537` 有 `matches!(target_os, "macos" \| "ios")` 的 Apple 架构分支；`build.rs:779` 对 iOS 链 `libc++`（而非 `libstdc++`） |
| **CMake 能收到完整的 iOS 交叉编译配置** | 实测 Catalyst 构建时 CMake 收到 `-DCMAKE_SYSTEM_NAME=iOS` + `--target=arm64-apple-ios15.5-macabi` + `-isysroot` + `iOSSupport/usr/include` |
| **改 `targets.rs` 会触发指纹失配** | `inputs.txt` 记录 `build/targets.rs=9d2dc622d86c0da9`；改后应为 `e5e2f8c31570184d`（FNV-1a 变体）。失配错误在 CMake 阶段之后才浮现，实测中被环境缺口掩盖了 |
| **bindgen feature 绕不过目标拦截** | 实测带 `bindgen` 仍报 `aarch64-apple-ios is not supported yet`（`check_target` 在 `from_env()` 第 111 行无条件调用） |
| **Cargo 的 git 依赖会自动 init submodule** | 实测 `[patch.crates-io] oxijolt-sys = { git = ... }` 时 cargo 输出 `Updating git submodule 'https://github.com/jrouwe/JoltPhysics.git'` 与 joltc 两条，**无需手工 vendored Jolt 源码** |
| **fork 的完整改动 = 2 文件 3 行** | 实测对 `894c6a7` 打补丁：`git diff --stat` = `targets.rs +1` / `inputs.txt ±1`，共 2 文件 |
| **fork + patch 走通完整链路** | 实测：fork → 改 2 处 → push 到本地 bare 仓库 → `[patch.crates-io]` 指向它 → `cargo build --target aarch64-apple-ios` **拦截解除、CMake 调起**，只停在 `xcrun --sdk iphoneos` |
| **同步 `inputs.txt` 指纹后校验通过** | 用打补丁的 fork 在宿主 macOS 上 `cargo build` **成功**；`select_bindings`（第 235 行）无条件执行，故 iOS 路径同样通过 |
| **只 patch `oxijolt-sys` 即可，安全层不动** | 实测 `oxijolt` 仍来自 crates.io、`oxijolt-sys` 被替换，两者版本号同为 `1.6.0`，共存正常 |
| **本仓库无 workspace，`[patch]` 不跨 crate 传播** | 实测：`world/Cargo.lock` 里 `oxijolt-sys` 是 git 来源，`ext/sim/Cargo.lock` 里仍是 crates.io registry —— **`world/` 与 `ext/sim/` 都要加 `[patch]`** |
| **Catalyst 的 `--target` 版本号语法坑** | `arm64-apple-ios11-macabi` ❌ invalid version；`arm64-apple-ios15.5-macabi` ✅。根因是 joltc 的 `CMAKE_OSX_DEPLOYMENT_TARGET="11"`（整数）。**真机目标无 `-macabi` 后缀，不受影响** |
| **本机 libc++ 不完整** | `SDKs/MacOSX.sdk/usr/include/c++/` 只有 `v1`，没有 `v4` → `'new' file not found`。与项目已有 `macos_cpp_probe()` 描述的症状一致，只有完整 Xcode 才修得好 |
| **Jolt 官方支持 iOS** | 官方 README 明写 "iOS (tested on iOS 15) x64/ARM64"；`Build/cmake_xcode_ios.sh` 用 `-DCMAKE_SYSTEM_NAME=iOS -GXcode` |
| **cxx 本身无 iOS 障碍** | 实测 `cargo build --target aarch64-apple-ios` 走通 cxx 代码生成 + C++ 编译，只停在同一个 `xcrun` 环境缺口 |
| oxijolt 安全层规模 | 全 crate **40391 行**；本项目用到 27 个类型（vehicle 5653 / body 4031 / shape 2784 / world 734） |
| joltc 的 C API 是逐字段 setter | `joltc.h` 里 `VehicleTransmissionSettings` 有 20+ 个 `JPH_*_Set*`，无批量设置接口 |
| oxijolt 闭包回调的机制 | `Box` 装箱闭包 → 取堆地址作 `user_data` → 注册 `extern "C"` 函数指针 |
| 仓库已有手写 C++ 桥接先例 | `physics/cpp/` 共 2091 行桥接 + `physics/build.rs`（636 行）直接调 CMake 编 Chrono |
| Godot iOS 的 `user://` = 沙盒 `Documents` | `os_ios.mm` 的 `OS_IOS::get_user_data_dir()` 用 `NSDocumentDirectory` |
| iOS 无原生文件对话框 | `DisplayServer.FEATURE_NATIVE_DIALOG_FILE` 不含 iOS |
| 本机缺完整 Xcode | `xcode-select -p` → `/Library/Developer/CommandLineTools`；`xcodebuild -version` 报 "requires Xcode" |
| `mods/` 体积 8.4 GB | `du -sh mods/` → `imitate` 3.6 G、`trr_porsche_992_gt3r` 1.9 G、`fn_nurburgring` 1.8 G 等 |

---

## 11. 风险表

| # | 风险 | 等级 | 缓解 |
| --- | --- | --- | --- |
| 1 | **oxijolt 不支持 iOS** | 🔴 高 | §3.5 的 fork + `[patch.crates-io]`（已完整验证可行）+ 向上游提 PR |
| 2 | **无完整 Xcode**（本机现状） | 🔴 高 | 装 Xcode；这是所有后续工作的前置 |
| 3 | FMOD iOS 静态库，与现有动态注入模型冲突 | 🟡 中 | P4 再做；P2-P3 先不开 FMOD |
| 4 | iOS 无文件对话框，导入交互要重做 | 🟡 中 | 改用内置 `FileDialog`，文案随平台变 |
| 5 | 玩家删掉 `Documents` 里的文件导致失联 | 🟢 低 | 启动时幂等重建；`settings.cfg` 缺失降级为默认值 |
| 6 | Jolt 从源码交叉编译耗时/失败 | 🟡 中 | 尽早验证（P0 就验）；失败则考虑退回简单物理后端 |
| 7 | iOS 内存限制导致大赛道 OOM | 🟡 中 | 控制加载峰值；`mods/` 分包加载 |
| 8 | 上架时 framework 打包不合规被拒 | 🟢 低 | P4 阶段处理，本地调试不受影响 |
| 9 | `bundled/` 落在玩家可见目录引起困惑 | 🟢 低 | 文档说明；或改落 `Library/Application Support` |
| 10 | oxijolt fork 在上游升级后失效 | 🟢 低 | 改动只有 3 行，rebase 即可；**向上游提 PR 是根治办法**（见 §3.5.4 / §3.6.5） |

---

## 12. 否掉的方案

| 方案 | 为什么否 |
| --- | --- |
| 在 iOS 上照搬安卓的"SAF 选根目录" | iOS 沙盒没有 SAF 这回事，且 `Documents` 本身就可见。多做的那套引导是纯负担 |
| 让玩家手动在「设置」里填 `Documents` 的绝对路径 | 路径每次安装/升级都可能变（沙盒 UUID 化），且玩家看不到真实路径 |
| 把 `mods/` 放进 `res://` 打进包里 | `mods/` 8.4 GB，超 App Store 体积上限；且玩家无法添加自己的车模 |
| 用 `Library/Application Support` 存 mods | 它**不在**「文件」App 里可见，直接违背用户诉求 |
| iOS 上把 `user://` 改指到 `Application Support` | 同样违背诉求（不可见）；且要改 Godot 引擎行为，代价远大于收益 |
| 换掉 Jolt 用简单物理后端 | 违背项目的"拟真"定位；仅作为 Jolt 彻底走不通时的兜底 |
| **改用 cxx 直接链接 Jolt 官方库** | 要重写 4 万行的安全封装层 + 数千行桥接，且回调/构建开关/确定性纪律都要重做；换来的是"绕开 oxijolt"，而 oxijolt 不是 iOS 的真正障碍（真正的障碍是"目标没登记"，几行可解）。详见 §3.6 |
| 现在就上 FMOD | 静态化改造是独立工作量，与主线验证无关，串行做会拖慢 P1-P3 |

---

## 13. 落地清单（按文件）

| 文件 | 改动 | 阶段 |
| --- | --- | --- |
| `world/Cargo.toml` + `ext/sim/Cargo.toml` | 各加 `[patch.crates-io]` 指向 fork 的 `oxijolt-sys`（**两个 crate 都要**，无 workspace 时 patch 不跨 crate 传播，见 §3.5.3） | P0 |
| `export_presets.cfg` | 新增 iOS preset（含 plist 两个键 + `exclude_filter` 排除 `mods/*`） | P1 |
| `scripts/build/extensions.py` | 新增 `framework_name()` / framework 产物路径 | P2 |
| `scripts/build/build.py` | `VARIANTS` 加 `ios+arm64`；`PLATFORM_TITLES` 加 `iOS` | P2 |
| `scripts/build/ios.py` | 新建：doctor / templates / lib / export（照 `android.py` 结构） | P2 |
| `ext/*/vettura_*.gdextension` | 加 `ios.debug.arm64` / `ios.release.arm64` 条目 | P2 |
| `game/mod_roots.gd` | 加 `is_ios()`；iOS 下 `root()` 恒空、`needs_setup()` 恒 false、权限入口隐藏、选目录不可用 | P3 |
| `game/mod_root_picker.gd` | iOS 下隐藏 Android 专属 UI 分支 | P3 |
| `game/garage_mod_picker.gd` / `game/garage.gd` | iOS 导入路径改用内置 `FileDialog`，文案调整 | P3 |
| `game/i18n/i18n.gd` | 新增 iOS 相关英文 | P3 |
| `game/mod_library.gd` | 预期**零改动**（`user://mods` 已覆盖），只需验证 | P3 |
| `godot/common/src/userdata.rs` | 预期**零改动**（iOS 走 `user://` 回退分支） | P3 |
| `ext/audio/build.rs` | iOS 分支：静态链接，不写 rpath | P4 |
| `scripts/audio/fetch_fmod.py` / `pack_fmod.py` | iOS 库布局与静态链接 | P4 |
| `docs/user-data/user-data-directory.md` | 补 iOS 章节（`Documents` 可见性、目录布局） | P4 |
| `docs/build/build-guide.md` | 补 iOS 构建段 | P4 |
| `AGENTS.md` | 仓库地图补 iOS 说明 | P4 |

---

## 14. 立即可做的下一步

1. **装完整 Xcode**（这是唯一真正阻塞的事，其余都能在无 Xcode 时继续准备）。
2. 先做 **P1**（空壳跑通）：这一步不依赖 Rust 扩展，能独立验证 Xcode 链路、
   `user://` 落点、文件共享三件事，是整个方案里性价比最高的一段。
3. 并行准备 **P0 的 fork**（已实测走通完整链路）：

   ```bash
   # 1) 在 GitHub 上 fork https://github.com/pockerhead/oxijolt
   git clone https://github.com/<你>/oxijolt.git && cd oxijolt
   git submodule update --init --recursive

   # 2) 改 2 个文件（targets.rs 加一行；inputs.txt 同步指纹）
   #    指纹算法见 §3.4.1

   # 3) 推到你自己的分支
   git switch -c ios-target
   git commit -am "feat(ios): register aarch64-apple-ios target"
   git push origin ios-target

   # 4) 项目侧：world/ 与 ext/sim/ 的 Cargo.toml 加
   #    [patch.crates-io]
   #    oxijolt-sys = { git = "https://github.com/<你>/oxijolt.git", branch = "ios-target" }
   #    然后用 cargo tree -p vettura-ext-sim 确认 patch 真的生效
   ```

   装完 Xcode 后会依次撞上三个坑，顺序是：
   `targets.rs` 登记 → `inputs.txt` 指纹同步 → C++ 标准库头（`v4` libc++）。
   第三个坑只有完整 Xcode 能解。

4. P1 通过后，再决定是否投入 FMOD 静态化与体感转向等打磨项。
5. **顺带向上游 oxijolt 提一个 PR**（就那 2 文件 3 行）。上游接受后本项目
   可以去掉 `[patch]`，这是根治办法（§3.5.4）。
