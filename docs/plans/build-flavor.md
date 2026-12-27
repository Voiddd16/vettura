# 构建风味（dev / release）方案

日期：2026-12-04
分支：`dev/void1666`
状态：已实现

---

## 1. 为什么要做

原来的 `--release` 一个布尔同时驱动三件事：cargo profile、Godot 导出模板、
（隐含的）日志与信息展示策略。三件事被压成一个开关，导致：

- **无法表达「dev 语义 + release 模板」**（想测性能但不想关日志）；
- **`scripts/android.py` 里 cargo 用 `--release`、导出用 `--export-debug`**，
  跑 `build.py apk --release` 得到的是「release 库 + debug 模板」的混合包，
  而 `build.py` 还在打印"正式发版请选 release"；
- **dev 包发出去没人知道是哪一版**：志愿者截图里没有版本号。

根因是把**功能语义**（日志开不开、信息给多少）和**编译方式**混成了一个开关。

## 2. 决策

### 2.1 一个轴：flavor

`--flavor dev|release` 是唯一入口，它派生：

| 派生项 | dev | release |
| --- | --- | --- |
| cargo profile | debug | release |
| Godot 导出模板 | `--export-debug` | `--export-release` |
| `custom_features` | `dev` | 不注入 |
| 日志默认 | 强制开启 + info（地板 warn） | error，可完全关 |
| 大厅构建戳 | 显示 | 不显示 |
| 设置·关于 | 有 | 有（信息更全） |

`--release` 保留为 `--flavor release` 的别名；另外给两个逃生参数
`--profile` / `--export-mode` 单独覆盖（默认跟随 flavor）。

### 2.2 dev 是"诊断构建"，不是"轻量 release"

dev 包发给志愿者收集 bug 数据，**静默失效等于白收**。所以日志是硬闸：

- `enabled` / `file` 强制 true（配置里写 false 无效）；
- 级别地板 `warn`（写 error 会被抬回 warn）；
- `ring_capacity` 抬到 16384（4096 条在 600Hz 下只覆盖几秒）。

被改写的每一项都逐条 `warn!` 并写进 banner 的 `flavor_overrides`，否则用户会
以为自己关掉了。逃生阀是环境变量 `VETTURA_LOG`（优先级更高，但只能调级别，
不能关开关）。

release 相反：默认只落 error、只建 `core` 通道、`console=false`，但**允许
完全关闭**——那是玩家机器上的取舍，和志愿者场景是两套逻辑。

### 2.3 元数据必须走 `.json`

**`.cfg` 不进导出包**（实测：导出的 PCK 里 `game/hud/build_manifest.cfg` 直接
消失，`FileAccess.open` 返回 false；`.txt` 同样被丢）。`.json` 会保留，而且内容
变了会重新导入。

所以构建信息写 `game/build_info.json`（`.gitignore` 掉，构建时生成，缺了则
GDScript 降级成"未标记的 dev 构建"，不报错）。

### 2.4 flavor 标记必须由构建脚本注入

`export_presets.cfg` 被 `.gitignore` 排除（每台机器 SDK 路径不同），不能提交。
所以 `custom_features` 只能在导出那一步临时改写、导完逐字节还原——和
`hud_build.export_filter()` 是同一个套路。

运行时判定：Rust 侧 `OS.has_feature("dev")`（零 IO，四个扩展共用），GDScript
侧读 `build_info.json`（要显示字符串，feature tag 给不了）。两者不一致说明
"改了 flavor 没重新导出"。

## 3. 否掉的方案

| 方案 | 为什么否 |
| --- | --- |
| 两套 `log.cfg`（一个 dev 一个 release） | 差异只有 6 个值，却要两份内容人工同步，必然漂移。一个信息存两遍 = 两个真相 |
| 把 flavor 编译进 Rust（cargo feature） | 要贯穿 4 个 ext + 胶水库；共享 `target/` 下 feature 不同会反复重编，缓存抖 |
| dev 用 release 模板 | 默认 debug 模板：带断言、编得快。断言恰恰是志愿者最该帮你触发的 |
| 用 `.cfg` 存构建信息 | 不进导出包（已实测） |

**关于"拆分"的一条原则**（记下来防复发）：分裂越往上越贵，往下越便宜。

```
两套文件        ← 两份内容、两套心智、必须人工同步（最贵）
两个 section    ← 一处文件内两段，仍要保证不重复
条目级 flavor=  ← 一行标注，机械可判（最便宜）
```

现在差异只有 6 个，连条目级都不用。等哪天超过十几个键、或者结构真的分叉了，
再升到条目级——到时候是加一行，不是重构。

## 4. 落地清单

| 文件 | 改动 |
| --- | --- |
| `scripts/build/build_info.py`（新） | `collect` / `stamp` / `flavor_features()` 上下文管理器 |
| `scripts/build.py` | `Plan.release` → `Plan.flavor`；`--flavor/--profile/--export-mode`；TUI 从两个 checkbox 改成 flavor 单选 |
| `scripts/android.py` | `step_lib` 的 `--release`、`step_export` 的 `--export-debug` 参数化 |
| `.gitignore` | 忽略 `game/build_info.json` |
| `godot/common/src/logging/*` | `Flavor` / `apply_flavor()` / 分区清单 / 会话时钟（见 `../logging/logging-channels-reference.md`） |
| `game/build_info.gd`（新） | 读 JSON（`const preload`，不用 `class_name`） |
| `game/lobby.tscn` / `.gd` | `Hint` 包进 `HintRow`，右侧 `BuildStamp`，按 flavor 显隐 |
| `game/settings_popup.tscn` / `.gd` | 第 7 个页签「关于」+ 一键导出诊断包 |
| `game/i18n/i18n.gd` | 新文案的英文 |

## 5. 验证

```bash
python3 scripts/build.py --platform macos+arm64 --flavor dev --export --dry-run
python3 scripts/build.py --platform macos+arm64 --flavor release --export --dry-run
python3 scripts/build.py --platform macos+arm64 --release --dry-run   # 旧写法仍有效
```

真机：

- dev 导出 → 大厅右下角有 `dev · 时间 · commit`，`user://logs/<日期>_<pid>/` 五个文件；
- release 导出 → 右下角无戳，只有 `core` 一个文件，关于页信息完整；
- 反例：`log.cfg` 写 `enabled=false`，dev 仍开且有 warn，release 正常关闭并提示
  "崩溃转储也会一并关闭"。
