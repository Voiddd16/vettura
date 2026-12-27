# 做一个赛规包（ruleset bundle）

从零写一份能跑的自定义赛规。照着抄一遍大约 10 分钟。

规范细节在 [`race-control/RULESET.md`](../../race-control/RULESET.md)（字段全表 + 求值语义），
本文只讲"怎么从空文件夹做到进游戏能跑"。

---

## 1. 它是什么

一份赛规 = **一个文件夹**：声明式部分（`ruleset.toml`）+ 可选脚本（`*.lua`）。

```
<软件根目录>/config/rulesets/my-rules/     ← 文件夹名就是赛规 id
    ruleset.toml                            ← 必需
    scripts/blocking.lua                    ← 可选，放根目录也认
```

放进去就出现在 `WorldBody.race_rulesets()` 里；内置的三份（`arcade` / `gt3` /
`f1-2026`）永远优先，同名文件顶不掉它们。

> 为什么是文件夹而不是单个 toml：完整赛规的判定可能要写 Lua（见 §4）。
> 周末清单是单文件，因为它只是一张时间表，见 [`weekend-planning.md`](weekend-planning.md)。

## 2. 最小可用包

先只做声明式部分——**能跑起来再加脚本**。

```bash
mkdir -p "<软件根目录>/config/rulesets/my-rules"
```

`ruleset.toml`：

```toml
schema = 1
id = "my-rules"          # 必须与文件夹名一致
revision = 1
name = "我的赛规"

[clock]
tick_hz = 120            # 双端必须一致

[event.slow-corner]
name = "慢弯超速"
[event.slow-corner.detect]
kind = "stopped"
speed_mps = 3.0
min_s = 3.0
[[event.slow-corner.stage]]
[event.slow-corner.stage.then]
flag = "yellow"
```

`id` 和文件夹名不一致会被直接拒掉——不一致时设置页显示 A、实际跑的是 B，
这种错最难查。

## 3. TOML 里写什么

四个层，按需取用：

| 层 | 作用 | 例子 |
| --- | --- | --- |
| 顶层 | 身份与开关 | `schema` / `id` / `revision` / `name` |
| `[clock]` `[pit]` `[penalty]` `[result]` | 会话级参数 | `tick_hz`、限速、服刑窗口 |
| `[event.<id>]` | 一个"事件"：**怎么检出** → **分几级** → **每级做什么** | 见下 |
| `[[event.<id>.stage]]` | 后果阶梯 | `flag` / `phase` / `ladder` |

一个事件的最小形状：

```toml
[event.<事件id>]
name = "给人看的名字"
[event.<事件id>.detect]
kind = "off_track"        # 固定词表，见 RULESET.md §4
min_s = 0.5
[[event.<事件id>.stage]]
[event.<事件id>.stage.then]
ladder = ["warning", "time:5"]
```

- `detect.kind` 是**固定词表**（12 种）：想判一个词表里没有的行为，才需要写脚本（§4）。
- 多级后果写多个 `[[stage]]`，每级用 `when` 收窄条件（`all` / `any` / `not`）。
- 改任何阈值都要 `revision + 1`，否则摘要不变，联机时两端会以为跑的是同一份规则。

字段全表、`when` 的判定名、`ladder` 语法、求值顺序：`RULESET.md` §4–§6、§13。

## 4. 加脚本：只在固定词表不够时

### 4.1 什么时候该用

`detect.kind` 的 12 种是"我们想到的行为"。词表表达不了的，两类：

- **任意组合条件**：「同一横向带 + 相对速度为正 + 距离在缩小 + 不在维修区出口」
- **带状态**：「同一辆车 5 圈内 3 次警告 → 通过维修区」

### 4.2 边界：脚本只回答"成不成立"

```lua
function <名字>(ctx) -> boolean
```

**罚什么仍然写在 TOML 里。** 这样判罚还能回放成"判定 ✓ → 结果 = 警告"，
审计和联机对账都还在。

`ruleset.toml` 里：

```toml
[event.blocking-exit]
name = "维修区出口挡人"
[event.blocking-exit.detect]
kind = "lua"
script = "blocking_exit"           # 脚本里的全局函数名
[[event.blocking-exit.stage]]
[event.blocking-exit.stage.then]
ladder = ["warning", "time:5"]
```

`scripts/exit.lua`：

```lua
-- ctx 字段全表见 RULESET.md §3.1。常用的几个：
--   ctx.car / ctx.others（按 id 升序的数组）/ ctx.flag / ctx.tick / ctx.hz / ctx.t
--   progress_m 是自起跑累计里程，两车相减就是真实间距
function blocking_exit(ctx)
  if ctx.car.in_pit then return false end
  if ctx.car.speed_mps < 15 then return false end
  for _, other in ipairs(ctx.others) do
    if other.speed_mps > ctx.car.speed_mps + 5
       and other.progress_m - ctx.car.progress_m < 80 then
      return true
    end
  end
  return false
end
```

### 4.3 沙箱里有什么

开着的库：`string` / `table` / `math` / `utf8`。基础函数（`ipairs` / `tostring` /
`error` / `pcall` / `select` …）都在。

**没有**：`os`、`io`、`package`、`debug`、`require`、`load`、`loadfile`、`dofile`、
`collectgarbage`。

**也没有 `pairs` / `next`** —— 这是最容易踩的一条。Lua 5.4 的表哈希种子按进程随机，
`pairs` 的遍历顺序在客户端和服务端**天然不同**，用它写判定会出现"只在联机时
复现的判罚差异"。替代：

```lua
for _, k in ipairs(keys_sorted(t)) do
  local v = t[k]
  ...
end
```

`keys_sorted` 的排序：数值键按大小 → 字符串键按字典序 → 其它类型排在最后。

### 4.4 随机数

`math.random()` 可用，但种子是 `(tick, 车号)`——**同一次调用必然得到同一串数**，
两端一致。`math.randomseed` 不存在，别想着改种子。

### 4.5 预算与出错

| 情况 | 什么时候报 | 后果 |
| --- | --- | --- |
| 语法错 | 装载脚本时 | 装载失败，列出是哪个脚本 |
| 引用了不存在的函数 | 装载时 | 失败，并列出脚本里**已定义**的函数名 |
| 单次调用超 20 万条 VM 指令 | 比赛中 | 该脚本**整场停用** + 一条 error |
| 脚本抛错（`error` / nil 调用） | 比赛中 | 同上 |

停用是"整场"，不是"这一次"——避免每 tick 刷屏。停用后那条判定的罚则不再出现，
日志里有一条 error 说明原因。所以**上线前务必让它跑过一遍真实比赛**。

### 4.6 带状态的判定（目前要自己管）

`ctx` 里没有判罚历史。要写"5 圈内 3 次警告"，得用脚本全局变量自己记：

```lua
local hits = {}                      -- 注意：整场存活，重开一局会重新装载

function repeat_offender(ctx)
  local id = ctx.car.id
  local lap = ctx.car.lap
  local entry = hits[id]
  if entry == nil or lap - entry.lap > 5 then
    entry = { lap = lap, count = 0 }
    hits[id] = entry
  end
  ...
end
```

这也是目前脚本唯一的"状态泄漏"通道：**只在同一场比赛内有效**，不要拿它跨场存东西。

## 5. 怎么试

1. 把文件夹放进 `<软件根目录>/config/rulesets/`（桌面端没设根目录时是
   `user://config/rulesets/`，见 [`user-data-directory.md`](../user-data/user-data-directory.md)）。
2. 让游戏选它：设置项是 `[race] ruleset`（`user://settings.cfg`）。
   **目前还没有赛规下拉框**，桌面端直接改 `settings.cfg`：

   ```ini
   [race]
   ruleset="my-rules"
   ```

3. 开局后看两处：
   - 控制台 / `vettura-race.*.log`：`WorldBody.set_race_ruleset` 失败时有一行
     warn，写清是哪一步不对（§6 有对照表）。**失败不会中断开局**——`drive.gd`
     不检查返回值，会继续用上一个生效的（初始是 `gt3`），所以"我的规则没生效"
     十有八九是这行 warn；
   - `WorldBody.race_ruleset()` 返回**实际生效**的 id，可以用来确认到底选了谁。

脚本的编译发生在**选择时**（`set_race_ruleset` 里），不是开赛时——坏包在这时就
报，不用等到赛道上才发现。

`race_rulesets()` 列的是"装了哪些"，不是"哪些能用"——缺函数、id 不一致的包也会
出现在里面，选中时才报原因。这是故意的：藏起来只会让人以为文件没放进去。

## 6. 报错对照表

| 你看到的 | 意思是 | 怎么改 |
| --- | --- | --- |
| `未知赛规 `x`：内置的有 …；这些位置都没有 …` | 没找到文件夹或 toml | 检查路径与文件名 |
| `赛规目录 … 里没有清单：需要 ruleset.toml` | 文件夹是空的 / 只有 `.lua` | 补 `ruleset.toml` |
| `赛规目录 … 里有多个 .toml（a, b），不知道该用哪个` | 没有 `ruleset.toml` 且不止一个 toml | 改名成 `ruleset.toml`，或只留一个 |
| `赛规清单 … 里声明的 id 是 `y`，与目录/文件名 `x` 不一致` | 两处 id 不一样 | 统一（推荐改文件夹名） |
| `事件引用了脚本函数 `f`，但脚本里没有定义它（已定义：…）` | 函数名拼错 / 脚本没加载 | 对照列出的名字改 |
| `脚本 `x` 编译失败：…` | Lua 语法错 | 看报的行号 |
| `规则文件错误：… missing field` | TOML 少必填字段 | 对着 `RULESET.md` §4 补 |
| `kind `Stopped` 不使用这个字段` | 该 kind 不认这个参数 | 删掉或换 kind |
| `赛规脚本 `f` 失效，相关判定本场停用：指令预算用尽（上限 200000 条）` | 死循环 / 太重 | 缩小循环，把常量提到调用外 |

## 7. 分享给别人

把**整个文件夹**打包发出去就行。对端放到自己的 `config/rulesets/` 下，或者用
`WorldBody.import_ruleset(<路径>)` 导入——参数可以是文件夹（脚本一起复制）也可以
是单个 `.toml`。

两条会咬人的规矩：

- **内置 id 不能覆盖**：`gt3`、`f1-2026` 这类名字和客户端版本绑定，导入会被拒。
- **脚本进摘要**：对方拿到的是不同版本的脚本 → 摘要不同 → 联机握手拒绝。这是
  期望行为，不是 bug。改脚本记得 `revision + 1`，方便人看日志时区分。

## 8. 交付前检查清单

- [ ] 文件夹名 == `ruleset.toml` 的 `id`
- [ ] `schema = 1`，`revision` 比上一版大
- [ ] 每个 `[[stage]]` 都写了 `then`（至少一种结果）
- [ ] 用了 `kind = "lua"` 的事件，函数名在包里定义了，且是全局函数
- [ ] 脚本里没有 `pairs` / `os` / `io` / `require`
- [ ] 所有循环都有上界（预算 20 万条，跑不到就别指望它一直在）
- [ ] 真打过一场比赛：没有出现"脚本失效"的 error
- [ ] 联机前确认两端 `stamp()` 的 `digest` 一致
