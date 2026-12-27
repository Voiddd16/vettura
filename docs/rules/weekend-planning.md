# 做一个周末清单（weekend plan）

从零写一份能跑的比赛周末。和赛规不同，它是**单文件**——一张时间表，没有行为逻辑。

字段全表与时序规则在 [`race-weekend/WEEKEND.md`](../../race-weekend/WEEKEND.md)，
本文只讲"从空文件到跑起来"。

---

## 1. 它是什么

一个 `.toml`，描述"一个比赛周末按什么顺序跑哪几节、每节多长、谁晋级、发车格怎么排"。

```
<软件根目录>/config/weekends/my-weekend.toml
```

文件名（去扩展名）就是清单 id。放进去就出现在 `WorldBody.weekend_plans()` 里。

> 为什么是单文件而赛规是文件夹：周末清单只是数据（几节、多久、怎么排），
> 没有需要写代码的判断。赛规包见 [`ruleset-bundle-guide.md`](ruleset-bundle-guide.md)。

## 2. 最小可用清单

```toml
schema = 1
id = "my-weekend"
revision = 1
name = "我的周末"
ruleset = "gt3"          # 默认赛规 id，可以是自定义包

[[session]]
id = "practice"
kind = "practice"
duration_s = 1800        # 30 分钟练习

[[session]]
id = "qualifying"
kind = "qualifying"
duration_s = 600         # 10 分钟排位

[[session]]
id = "race"
kind = "race"
laps = 20
grid = "qualifying"      # 正赛发车格 = 排位结果
```

跑起来就是"练习 30 分钟 → 排位 10 分钟 → 20 圈正赛"。

## 3. 一节回答三件事

`[[session]]` 各字段归成三组，按这个顺序想就不会乱：

| 组 | 字段 | 说明 |
| --- | --- | --- |
| **是谁** | `id`、`name`、`kind` | `id` 在清单内唯一，`grid` 靠它引用；`kind` 是 19 种赛制之一 |
| **多久** | `laps`、`duration_s`、`segment` | 都不写 = 不限（练习赛常这样）；分段会话的时长写在段上 |
| **怎么起跑** | `grid`、`standing_start`、`start`、`window` | 发车格来源、静态/滚动发车、不早于何时开、何时必须结束 |

`kind` 决定判罚口径：排位类只删圈时、不罚时，名次表变成圈速榜，也不看 `laps`。
可选值见 `RULESET.md` §14.4。

## 4. 分段（Q1/Q2/Q3）

一段一个 `[[session.segment]]`，中间段必须写 `advance`（前 N 名晋级），
**最后一段不能写**：

```toml
[[session]]
id = "qualifying"
kind = "qualifying"

[[session.segment]]
duration_s = 1080        # Q1 18 分钟
advance = 15             # 前 15 进 Q2

[[session.segment]]
duration_s = 900         # Q2 15 分钟
advance = 10             # 前 10 进 Q3

[[session.segment]]
duration_s = 720         # Q3 12 分钟，最后一段不写 advance
```

## 5. 发车格

```toml
grid = "previous"        # 默认：上一节的结果；第一节退回报名顺序
grid = "entry"           # 报名顺序，不看任何结果
grid = "qualifying"      # 指定某一节的结果
grid = { from = "race-1", reverse = 10 }   # 只翻前 10 名（F2/BTCC 第二回合）
```

`reverse` 超过车数时全部倒序，不报错——短车队照样能跑。

引用必须是**已经跑完**的节；指向后面的节在加载期就报错：

```
session[r1].grid: grid 只能引用已经跑完的节，`r2` 排在当前节之后
```

## 6. 时刻表（可选）

两节之间的间隔、预约开赛：

```toml
[[session]]
id = "race"
kind = "race"
laps = 57
grid = "qualifying"

[session.start]
after_s = 900                          # 上一节结算后至少 15 分钟
# at = "2026-12-05T14:00:00+08:00"     # 或：不早于某个绝对时刻（必须带时区）
```

两个都写时**取较晚的那个**。都不写 = 上一节一结算就开——内置清单故意这样，
本地跑起来不用干等。

`at` 必须带时区（`+08:00` 或 `Z`），否则加载期报错：没时区就只能猜，猜出来的
开赛时刻在两端不一致。

窗口上界（转播时间到了 / 天黑了 / 赛道租期到了）：

```toml
[session.window]
close = "2026-12-05T16:00:00+08:00"
```

到点由赛会**挥格旗**，按当时名次结算——不是重新排名。三条约束：

- 只写在**整节**上；分段会话写 `window` 会报错（Q1/Q2/Q3 是连着跑的）；
- 与 `start.at` 同写时 `close` 必须晚于 `at`，否则窗口为空、直接拒绝；
- 不写 = 想跑多久跑多久。

## 7. 和赛规的关系

- 顶层 `ruleset` 是**默认赛规**，单节可用 `[[session]] ruleset` 覆盖；
- 值可以是内置 id（`gt3` / `arcade` / `f1-2026`），**也可以是自定义包的 id**——
  一个"F1 规则 + 自研判罚"的周末，就是把 `ruleset = "my-rules"` 指到你自己的包；
- 赛规包坏了（脚本缺函数等）会在**选择清单时**或开赛前报，不会跑到一半才炸。

## 8. 怎么试

1. 文件放进 `<软件根目录>/config/weekends/`（桌面端没设根目录时是
   `user://config/weekends/`，见 [`user-data-directory.md`](../user-data/user-data-directory.md)）。
2. 让游戏选它：设置项 `[race] weekend`（`user://settings.cfg`）：

   ```ini
   [race]
   weekend="my-weekend"
   opponents=3
   ```

   周末一旦生效，`[race] laps` / `ruleset` / `session` 三项**全部被清单覆盖**。
3. 开局后 HUD 会提示"周末：<名字> · 第 N 节"；倒计时靠 `start`/`window`。
4. 清单被删坏时游戏会退回单节比赛，并把 `race.weekend` 清空——所以"没生效"时
   先看设置是不是被清了。

## 9. 常见错误

| 现象 | 原因 | 怎么改 |
| --- | --- | --- |
| `grid 只能引用已经跑完的节` | `grid` 指向了后面的节 | 改成前面已跑完的节 id |
| `advance` 相关报错 | 最后一段写了 `advance`，或中间段漏了 | 只有中间段写 |
| 加载失败 + schema/字段名 | 字段拼错或缺必填 | 对着 `WEEKEND.md` §3 补 |
| `at` 报错 | 没带时区 | 写 `+08:00` 或 `Z` |
| 开局仍是单节比赛 | `race.weekend` 为空或被清掉 | 重新设置，并确认文件还在 |
| 幂等性困惑：改了没生效 | 文件被游戏重新写入过 / 改的是另一个目录 | 看 `weekend_plans()` 里有没有你的 id |

## 10. 交付前检查清单

- [ ] 文件名 == `id`
- [ ] `schema = 1`，`revision` 比上一版大
- [ ] 每节都有 `kind`；计时类写 `duration_s`，圈数类写 `laps`
- [ ] 分段：中间段有 `advance`，最后一段没有
- [ ] `grid` 引用的节都排在前面
- [ ] `at` 带了时区
- [ ] `ruleset` 指向的 id 真的存在（内置或自定义包）
- [ ] 跑过一遍：节与节之间能推进，没有卡在"还没到开赛时刻"
