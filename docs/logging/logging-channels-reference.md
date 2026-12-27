# 日志分通道与配置清单

日志不再是「一个文件 + 一套保留策略」，而是**按来源切五个通道**，各自有独立
级别、保留份数与文件。本文是这套东西的规范：通道怎么分、清单怎么写、flavor
怎么覆盖、时序到底保证了什么。

配套阅读：[`logging-module-overview.md`](logging-module-overview.md)（模块架构与 API）、
[`plans/build-flavor.md`](../plans/build-flavor.md)（dev/release 的决策记录）。

---

## 1. 为什么分

物理一秒写几百条，资产加载一次启动写三五条——**说话量差两个数量级**。用一个
`level` 和一套 `max_files` 管它们，结果只能是取折中：要么物理把磁盘写爆，要么
资产那几条被挤掉。

分区的目的**不是**「给每个页面一个文件」：页面会一直加（现在就有大厅/车库/选车/
选赛道/设置/展厅/驾驶），一个页面一个文件会碎成十几份，而 `audio`、`physics`
这种横跨所有页面的东西还会被重复写。所以按**来源**切五份就够，再多是过度设计。

---

## 2. 五个通道

| 通道 | 谁在用 | 说话量 | 保留策略建议 |
| --- | --- | --- | --- |
| `core` | 日志自身、扩展加载、`godot` 胶水 | 低 | 7 份，**永不丢** |
| `load` | `kn5` / `acdata` / `assets` | 一次启动一批 | 3 份 |
| `race` | `world` / `physics` / `race_control` / `race_weekend` / `track` | 每秒数百 | 2 份 + 降噪 |
| `ui` | GDScript 页面、`ext/*` 的类 | 中 | 1 份 |
| `audio` | `audio` | 只在异常时 | 2 份，级别 warn |

落盘文件名：`vettura-core.2026-12-04.log`、`vettura-race.2026-12-04.log` …

### 映射怎么来

`tracing` 的 `target` 默认就是 `module_path!()`，也就是 crate 名。所以这张表
写在 `godot/common/src/logging/route.rs` 里，**纯库一行都不用改**，也不必依赖
`godot/common`——项目一直守的「纯库不依赖 Godot」那条边界完好。

```
vettura_world / vettura_physics / vettura_race_control / vettura_race_weekend / vettura_track  → race
vettura_kn5 / vettura_acdata / vettura_assets / vettura_godot_kn5                              → load
vettura_audio                                                                                  → audio
其它（含 vettura_godot_common / vettura_ext_* / godot）                                         → core
vettura_gd::<channel>（GDScript 显式指定）                                                       → 对应通道
```

**认不出来的一律 `core`**。这是安全默认：新加 crate 忘了登记，日志只是落进
"大杂烩"文件，而不是凭空消失——漏配可发现，丢日志不可发现。前缀匹配走 `::`
边界，`vettura_kn5x` 不会被当成 `vettura_kn5`。

### 为什么不会重复落盘

`route()` 是**全函数**：任何 target 恰好属于一个通道。各通道层只接受
`route(target) == 自己的通道`，天然互斥。

不要改成"core 层排除其它通道的前缀"——那种写法改一次前缀顺序就会静默重复，
而且你看不出来：同一条日志出现两次，像是刷屏。

---

## 3. 配置清单 `user://log.cfg`

三层 section，老的无 section 文件继续可读（全部当全局段）：

```ini
[log]                      ; 全局
enabled=true
level="info"
file=true
dir="user://logs"          ; 日志根目录。不写时按"软件根目录/logs → user://logs"解析（见 §5）
rotate="daily"             ; daily|never
max_files=7                ; 按通道各自计算；同时是"保留几份会话目录"
console=true
console_level="info"
ring_capacity=4096          ; 64..=65536

[channel.race]             ; 通道级，可用键：enabled / level / rotate / max_files
level="info"
max_files=2

[target.vettura_world]     ; 模块级，可用键：enabled / level；压过通道
level="debug"
```

### 生效顺序（越往后越硬）

```
1. 环境变量 VETTURA_LOG / RUST_LOG      ← 临时调试用
2. [target.*]  单个模块
3. [channel.*] 通道
4. [log]       全局
5. flavor 默认值（dev: info · release: error）
6. 【最后】flavor 硬闸：dev 下 enabled 必为 true、级别不得高于 warn
```

第 5、6 层是代码算出来的，不是文件；见 §4。

### 改错了会怎样

**不会打死日志系统**。解析器只记 issue 不中断：

| 情况 | 行为 |
| --- | --- |
| 未知键（`rate=10`） | issue：`[channel.race] 不支持键 "rate"`，该键忽略 |
| 未知通道（`[channel.video]`） | issue：`未知通道 "video"（可选：core/load/race/ui/audio）`，整段忽略 |
| 未知 section | issue，整段忽略 |
| 非法值（`level="loud"`） | issue，该项用默认值 |
| 非法 filter 串（环境变量） | 降级到配置级别并 `eprintln` |

issue 会在安装后逐条 `warn!`，所以「配置写错了」这件事本身也进日志。

### 热重载边界

| 立刻生效 | 需重启 |
| --- | --- |
| `[channel.*].level`、`[target.*].level`、`[target.*].enabled`、`[log]` 级别类 | `enabled` / `file` / `dir` / `rotate` / `max_files` / `console` / 通道启用集合 |

原因很实际：级别只换 filter，重建很便宜；其余绑在已建好的 appender 上。

---

## 4. dev / release 的差异，以及为什么只有一份配置

两份配置**会把一个可推导的东西变成两份需要人工同步的东西**。实际差异只有 6 个：

| 键 | dev | release |
| --- | --- | --- |
| `enabled` | 硬锁 true | 默认 true，**可关** |
| `level` | 默认 info，**地板 warn** | 默认 error |
| `console` | 默认 true | 默认 false |
| 建哪些通道 | 5 个 | 只有 `core` |
| `ring_capacity` | 抬到 16384 | 4096 |
| 首启写 `user://log.cfg` 模板 | 是 | 否 |

6 个值不值得两个文件。差异写在 `apply_flavor()` 里，一张 `match` 能看完；写成
两份文件就得靠人保证第 37 行和第 41 行永远一致——那一定会漂移。

**两层语义要分清**：

- **默认值**只对「配置文件里没写」的键生效（靠 `LogConfig::explicit` 集合区分
  「没写」和「写了但恰好等于默认值」）；
- **硬闸**无条件生效，dev 下改不动。

dev 是**诊断构建**，不是"轻量 release"：它存在的唯一目的是"出问题时留下可分析
的证据"。所以 `enabled` / `file` 硬锁、级别地板 `warn`（志愿者调成 error 也不
会静默失效）、`ring_capacity` 抬到 16384（4096 条在 600Hz 下只覆盖几秒）。

被硬闸改写的每一项都会**逐条 `warn!` 并写进 banner** 的 `flavor_overrides`
字段——志愿者明明写了 `enabled=false` 却在涨日志，答案就在那一行里。

### 如果将来某条目只属于一个 flavor

那也是**条目级归属**，不是拆文件：

```ini
[channel.trace]
flavor="dev"     ; 只有 dev 建；release 整节忽略
```

原则：**分裂越往上越贵，往下越便宜**。两套文件（两份内容、必须人工同步）> 两个
section > 条目级标注（一行，机械可判）。现在只有 6 个差异，连条目级都不用。

---

## 5. 时序到底保证了什么

### 每行的样子

```
[lobby   ] seq=sim:41    +  2.331905s 2026-12-04T13:21:38.492972Z  INFO ThreadId(01) vettura_gd::core: game/log.gd:33: 阶段切换 boot -> lobby
```

| 字段 | 含义 | 作用 |
| --- | --- | --- |
| `[phase]` | boot / lobby / loading / drive / showroom | 回答"这条是在大厅还是比赛里发生的" |
| `seq=<ext>:<n>` | 每扩展独立的原子序号 | 同一扩展内**全序**；跨扩展靠墙钟 |
| `+秒.微秒` | 相对本扩展日志系统启用的单调时间 | 间隔分析；`Instant` 永不倒退 |
| `墙钟` | RFC3339 UTC | 给人看；会话起点采一次后由单调时间推算 |

### 为什么这么设计

- **墙钟不可靠**：NTP 校时、手动改系统时间、DST 都会让它倒退，日志里出现
  "后面的事件时间更早"就是这么来的。所以墙钟只在会话起点采一次。
- **`seq` 不是因果序**：它给的是一个**线性化**全序——保证所有线程对顺序的认知
  一致，不保证和物理世界的纳秒级先后一致。两条并发事件谁先谁后是任意的但稳定。
  对调试够用；对复现物理时序要看 `tick`。
- **`seq` 每扩展独立**：装了 subscriber 的三个扩展（kn5 / sim / render，
  4 个 Rust 扩展中的 3 个；`ext/controls` 不装）各自静态链接了一份 `godot/common`，`static`
  不共享，所以 `core.log` 里会出现三个都从 1 开始的序列。必须带扩展前缀，
  否则分不清 `sim:41` 和 `kn5:41` 是两回事。

### 顺序在哪一层可能丢

| 环节 | 保证 | 说明 |
| --- | --- | --- |
| 线程内调用 `info!` | 保序 | 天然 |
| 采样 `(seq, mono)` | 一致 | `ClockLayer` 排在所有 sink 之前采一次，后面的层读 thread-local |
| 入队 | 单发送者 FIFO | `crossbeam` bounded channel |
| 写盘 | 队列顺序 | 但**队列顺序 ≠ seq 顺序** |
| 分通道写文件 | 只保证各自文件内有序 | 跨文件的交错要靠 `seq` 合并 |

两处实现细节值得记住：

1. **`ClockLayer` 必须第一个 `.with()`**。`Layered` 的 `on_event` 是 inner 先
   执行；顺序反了不会报错，只会让同一条日志在文件/控制台/ring 里带三个不同的
   `seq`，按 `seq` 合并时错位成三条事件。
2. **`ClockGate` 不能省**。不带 filter 的采样层永远 enabled，`tracing` 的
   callsite 缓存会被钉成"总是构造事件"，600Hz 循环里每帧一次的 `trace!` 都要
   白跑一遍。

### 乱序与丢行都要能问出来

- **乱序**：采样（分配 seq）与真正写出之间有窗口，线程 A 拿到 5 后被抢占、
  线程 B 拿 6 先写，文件里就会出现 5 在 6 后面。写出时用 `fetch_max` 比对见过
  的最大 seq，小的计入 `out_of_order`。
- **丢行**：`non_blocking` 队列满会丢。比赛中不能改阻塞（600Hz 会掉帧），所以
  选择丢 + 记账，计数取自 `tracing-appender` 的 `error_counter()`。
- 两者在退出时由 `Log._exit_tree` 报一条「日志统计：目录=… 丢弃=… 乱序=…」
  ——**不记账就等于假装没发生**。

### 一会话一目录

```
<日志根目录>/2026-12-04_41234/
    vettura-core.2026-12-04.log
    vettura-load.…
    vettura-race.…
    vettura-ui.…
    vettura-audio.…
    last-crash.log          ← panic 转储
```

#### 日志根目录在哪（移动端适配）

| 优先级 | 条件 | 根目录 |
| --- | --- | --- |
| 1 | `[log] dir` 显式配置 | 原样使用 |
| 2 | 软件根目录已配置且仍然存在 | `<软件根目录>/logs`（**与 `mods/` 同级**） |
| 3 | 以上都没有 | `user://logs` |

第 2 条是移动端适配的关键：`user://` 在 Android 上是
`/data/data/com.vettura.game/files`，**文件管理器进不去**，报障时根本拿不到日志。
放进用户自己选的软件根目录（`mods/` 的父目录），用文件管理器就能拷出来，也正好
和 `mods/` 放一起——"这个 app 的东西都在这一层"。

配套细节：

- Rust 在 `InitStage::Scene` 读 `settings.cfg` 的 `[mods] root`（只读这一个键），
  因为那时还问不到 `ModRoots` autoload；
- 根目录**必须已经存在**才会用（`is_dir()`）——不能让"用户删掉根目录"变成
  "我们把它凭空建回来"；
- 写不进去（Android「所有文件访问」被撤销、SD 卡拔了）就**退到 `user://logs`**，
  并在 banner 里把 `dir` / `dir_source` 报成实际生效的那一个。日志宁可落在看不
  见的地方，也不能因为权限问题直接没有日志；
- banner 的 `dir_source` 取值：`config` / `app_root` / `fallback`，一眼能看出
  "日志为什么在那儿"；
- 目录在**启动时**解析一次，所以移动端首次选完根目录后要重启一次才生效。

`last-crash.log` 跟会话目录走；`log.cfg` 仍留在 `user://`（它的位置不能依赖
`dir` 的值，否则是先有鸡还是先有蛋）。

完整的用户数据布局（`mods/` `logs/` `config/` 三个同级目录、各自归谁）见
[`user-data-directory.md`](../user-data/user-data-directory.md)。

#### 为什么一次运行一个目录

一举四得：

- 多进程隔离（开发时同时开编辑器 + 导出包 + headless 冒烟是常态）；
- 跨通道对齐变成同一目录内按 `seq` 合并；
- 裁剪按目录而不是按文件；
- 「导出诊断包」= 打包这个目录（见设置 · 关于）。

目录名用「日期 + pid」而**不是**精确启动时刻：装 subscriber 的四个扩展（4/5，
`ext/controls` 不装）各自初始化一次时钟，
毫秒级差异会让它们各建一个目录，把一次运行拆成四份。

裁剪只删**形状严格匹配** `YYYY-MM-DD_<数字>` 的目录，且永远跳过当前那个——
根目录指向用户自己的目录时，宁可留垃圾也不能误删。

### 采样层与聚合的关系

`WarnGate` 的聚合行报的是**区间**：

```
WARN vettura_log: 同类日志聚合：5s 窗口 [seq 1200..1483] 内抑制了 41 条 ...
```

不要写成"抑制了 41 条"就完事——那等于把 41 个事件伪造成「汇总时刻」发生的，
读时间线的人会被骗（"为什么 12:00 突然刷了 41 条告警"）。

### 做不到的

- 跨线程的"物理同时"无法判定，`seq` 只是线性化。
- 丢行之后补不回来，只能保证你知道丢了多少。
- 跨机器不处理（各自一个会话目录，合并靠外部工具）。
- GDScript 的 `print()` 不经过这套东西——它只到 stdout。要进日志用 `Log`。

---

## 6. 验证

```bash
# 纯 Rust：通道映射 / 清单解析 / flavor 硬闸 / 模板漂移 / 环形缓冲排序
cargo test --manifest-path godot/common/Cargo.toml

# 真机：五个通道各自落盘、phase 切换、退出统计
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/log_smoke.tscn

# 反例：配置里关日志，dev 下必须仍然开着并 warn
printf '[log]\nenabled=false\nfile=false\nlevel="error"\n' \
  > "$HOME/Library/Application Support/Godot/app_userdata/Vettura/log.cfg"
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/log_smoke.tscn
# 期望：三条 "flavor=dev 覆盖配置项 ..." + 日志文件照常生成

# 想看某个通道的细节
VETTURA_LOG=debug /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/drive_smoke.tscn
```
