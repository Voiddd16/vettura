//! Lua 逃生舱：**只替换「判定是否触发」这一步**。
//!
//! # 为什么只有这一步
//!
//! 声明式规则能表达「阈值 + 阶梯」，表达不了「同一车 5 圈内 3 次警告 → 通过维修区」
//! 这种带状态、任意组合条件的判定（见 `docs/plans/race-control-scripting.md`）。
//! 但如果让脚本连**罚则**一起决定，审计与回放就没了：判罚要能解释成
//! 「判定 = 得利 ✓ → 结果 = 警告」，而脚本只能给一句 `return true`。
//!
//! 所以边界钉死：
//!
//! - 脚本只回答 `function name(ctx) -> boolean`——**这一 tick 成不成立**；
//! - 成立之后罚什么，仍然由 TOML 里的 `[[event.stage]]` 决定；
//! - 脚本读不到判罚结果，也改不了别的车（`ctx` 里全是只读事实）。
//!
//! # 不做出这些事的代价（全部已落地）
//!
//! | 风险 | 做法 |
//! | --- | --- |
//! | `while true do end` 卡死服务端 | 全局指令预算 + `set_global_hook`，超了直接抛错 |
//! | `os.time` / `io` / `require` 破坏确定性 | 不打开 `os`/`io`/`package`/`debug`，并抹掉 `load`/`dofile` |
//! | `pairs` 顺序跨进程不一致 | **不给 `pairs`/`next`**，改给 `keys_sorted()` |
//! | `math.random` 两端掷出不同值 | 换成按 `(tick, car)` 播种的自研 PRNG，每次调用重置 |
//! | 脚本改过但摘要不变 | 摘要把脚本源码也折进去（见 `RuleSet::digest`） |
//! | 脚本报错后判罚静默消失 | 出错记一次 error 并把该脚本**整场**标记失效，HUD 可见 |
//!
//! 注意 `pairs` 那条不是洁癖：Lua 5.4 的表哈希种子按进程随机
//! （`luai_makeseed`），同一个表在客户端和服务端的遍历顺序**天然不同**。
//! 给个 `pairs` 出去，就等于埋了一个只在联机时复现的判罚差异。

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mlua::{HookTriggers, Lua, LuaOptions, RegistryKey, StdLib, Table, Value, VmState};

use crate::frame::{CarFrame, CarId};
use crate::ruleset::{DetectKind, RuleSet};

/// 单次调用允许执行的 VM 指令数。
///
/// 取值依据：真实判定函数是几个比较 + 少量算术，通常几十条指令；
/// 20 万条足够写几十行循环，又能在 600Hz 下把"卡一帧"限制在毫秒级。
pub const INSTRUCTION_BUDGET: u64 = 200_000;

/// 每执行这么多条指令检查一次预算。太小会拖慢，太大会超支。
const HOOK_STRIDE: u32 = 1_000;

/// 一次判定的输入（只读事实）。
pub struct ScriptCtx<'a> {
    pub tick: u64,
    pub hz: u32,
    pub car: &'a CarFrame,
    /// 其它车，**按 `CarId` 升序**（Lua 侧是数组，`ipairs` 顺序稳定）。
    pub others: &'a [&'a CarFrame],
    /// 当前旗语（`green` / `yellow` / …），已转成小写字符串。
    pub flag: &'a str,
    pub standing_start: bool,
}

/// 脚本实例：一个赛规一份，随 `RaceControl` 存活。
///
/// `Lua` 自己不实现 `Sync`，这里靠 mlua 的 `send` 特性 + 内部锁；方法都拿 `&self`。
pub struct ScriptHost {
    lua: Lua,
    /// 脚本函数名 → 注册表键（避免每次调用都去 globals 里查）。
    functions: BTreeMap<String, RegistryKey>,
    /// 本次调用已用掉的指令数（每次调用清零）。
    budget: Arc<AtomicU64>,
    /// 确定性 PRNG 状态（每次调用按种子重置）。
    rng: Arc<Mutex<u64>>,
    /// 运行期出错后被判失效的脚本 → 原因（整场有效，避免每 tick 刷屏）。
    failed: Mutex<BTreeMap<String, String>>,
}

impl ScriptHost {
    /// 编译规则集里所有脚本，并绑定 `detect.kind = "lua"` 引用到的函数。
    ///
    /// 任何一步失败都返回 `Err`——**开局前**暴露，不要留到比赛中。
    pub fn new(rules: &RuleSet) -> Result<Self, String> {
        if rules.scripts.is_empty() {
            let required = required_functions(rules);
            if required.is_empty() {
                return Err("该赛规没有脚本".to_owned());
            }
            return Err(format!(
                "事件引用了脚本函数 `{}`，但赛规包里没有任何 .lua 文件",
                required.join("`, `")
            ));
        }

        // 只开安全且定长的标准库。`os`/`io`/`package`/`debug` 一律不开。
        let lua = Lua::new_with(
            StdLib::STRING | StdLib::TABLE | StdLib::MATH | StdLib::UTF8,
            LuaOptions::default(),
        )
        .map_err(|error| format!("创建 Lua 状态失败：{error}"))?;

        harden(&lua)?;

        let budget = Arc::new(AtomicU64::new(0));
        let rng = Arc::new(Mutex::new(0));
        install_budget_hook(&lua, budget.clone())?;
        install_random(&lua, rng.clone())?;
        install_keys_sorted(&lua)?;

        // 按名字排序编译：出错时的报告顺序稳定，也顺手保证"谁先定义谁赢"可解释。
        for (name, source) in &rules.scripts {
            lua.load(source.as_str())
                .set_name(name.clone())
                .exec()
                .map_err(|error| format!("脚本 `{name}` 编译失败：{error}"))?;
        }

        // 收集事件引用到的函数。缺一个就在开局前报出来，并列出脚本里定义了什么。
        let definitions = defined_functions(&lua);
        let mut functions = BTreeMap::new();
        for function in required_functions(rules) {
            let value: Value = lua
                .globals()
                .get(function.as_str())
                .map_err(|error| format!("读不到全局函数 `{function}`：{error}"))?;
            if !matches!(value, Value::Function(_)) {
                return Err(format!(
                    "事件引用了脚本函数 `{function}`，但脚本里没有定义它（已定义：{}）",
                    if definitions.is_empty() {
                        "无".to_owned()
                    } else {
                        definitions.join(", ")
                    }
                ));
            }
            let key = lua
                .create_registry_value(value)
                .map_err(|error| format!("注册函数 `{function}` 失败：{error}"))?;
            functions.insert(function, key);
        }

        Ok(Self {
            lua,
            functions,
            budget,
            rng,
            failed: Mutex::new(BTreeMap::new()),
        })
    }

    /// 这个脚本是否已经失效（运行期出过错）。
    pub fn is_failed(&self, function: &str) -> Option<String> {
        self.failed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .get(function)
            .cloned()
    }

    /// 全部失效脚本：`(函数名, 原因)`，按名字排序。
    ///
    /// 只给事实、不打印——引擎无关的 crate 不该决定"记到哪"。调用方按需去重上报。
    pub fn failures(&self) -> Vec<(String, String)> {
        self.failed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .iter()
            .map(|(name, reason)| (name.clone(), reason.clone()))
            .collect()
    }

    /// 调一次判定。返回 `Ok(false)` = 这一 tick 不成立；`Ok(true)` = 成立。
    ///
    /// 注意：`Err` 表示**脚本自己坏了**（抛错、超预算），调用方应当把该事件在本场
    /// 禁用，而不是当成"不成立"——后者会让判罚静默消失。
    pub fn check(&self, function: &str, ctx: &ScriptCtx<'_>) -> Result<bool, String> {
        if let Some(reason) = self.is_failed(function) {
            return Err(reason);
        }
        let Some(key) = self.functions.get(function) else {
            return Err(format!("脚本函数 `{function}` 没有绑定"));
        };

        // 每次调用重置预算与随机种子：同一个 (tick, car) 必然得到同一串随机数。
        self.budget.store(0, Ordering::Relaxed);
        *self.rng.lock().unwrap_or_else(|p| p.into_inner()) = seed_of(ctx.tick, ctx.car.car);

        let table = self.build_ctx(ctx)?;
        let callable: mlua::Function = self
            .lua
            .registry_value(key)
            .map_err(|error| format!("取函数 `{function}` 失败：{error}"))?;
        let value: Value = callable.call(table).map_err(|error| {
            let message = format!("脚本 `{function}` 运行出错：{error}");
            // 记一次就够，之后整场都走 `is_failed` 短路。
            self.failed
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(function.to_owned())
                .or_insert_with(|| message.clone());
            message
        })?;
        Ok(is_truthy(&value))
    }

    fn build_ctx(&self, ctx: &ScriptCtx<'_>) -> Result<Table, String> {
        let table = self
            .lua
            .create_table()
            .map_err(|error| format!("建 ctx 失败：{error}"))?;
        let set = |key: &str, value: Value| {
            table
                .set(key, value)
                .map_err(|error| format!("写 ctx.{key} 失败：{error}"))
        };
        set("tick", Value::Integer(ctx.tick as i64))?;
        set("hz", Value::Integer(i64::from(ctx.hz)))?;
        set(
            "t",
            Value::Number(ctx.tick as f64 / f64::from(ctx.hz.max(1))),
        )?;
        set("flag", Value::String(self.car_string(ctx.flag)?))?;
        set(
            "standing_start",
            Value::Boolean(ctx.standing_start),
        )?;
        set("car", Value::Table(car_table(&self.lua, ctx.car)?))?;
        let others = self
            .lua
            .create_table()
            .map_err(|error| format!("建 ctx.others 失败：{error}"))?;
        for (index, other) in ctx.others.iter().enumerate() {
            others
                .set(index + 1, car_table(&self.lua, other)?)
                .map_err(|error| format!("写 ctx.others 失败：{error}"))?;
        }
        set("others", Value::Table(others))?;
        Ok(table)
    }

    fn car_string(&self, text: &str) -> Result<mlua::LuaString, String> {
        self.lua
            .create_string(text)
            .map_err(|error| format!("建字符串失败：{error}"))
    }
}

/// 一辆车的事实表。**字段是契约**：改名字要同步 `docs/` 与现有赛规包。
fn car_table(lua: &Lua, car: &CarFrame) -> Result<Table, String> {
    let table = lua
        .create_table()
        .map_err(|error| format!("建车表失败：{error}"))?;
    let fields: [(&str, Value); 12] = [
        ("id", Value::Integer(i64::from(car.car))),
        ("lap", Value::Integer(i64::from(car.lap))),
        ("progress_m", Value::Number(car.progress_m)),
        ("x", Value::Number(car.position_m[0])),
        ("z", Value::Number(car.position_m[2])),
        ("forward_x", Value::Number(car.forward[0])),
        ("forward_z", Value::Number(car.forward[1])),
        ("speed_mps", Value::Number(car.speed_mps)),
        ("lateral_m", Value::Number(car.lateral_m)),
        ("half_width_m", Value::Number(car.half_width_m)),
        ("wheels_off", Value::Integer(i64::from(car.wheels_off))),
        ("sector", Value::Integer(i64::from(car.sector))),
    ];
    for (key, value) in fields {
        table
            .set(key, value)
            .map_err(|error| format!("写车表 {key} 失败：{error}"))?;
    }
    table
        .set("in_pit", Value::Boolean(car.in_pit))
        .and_then(|()| table.set("retired", Value::Boolean(car.retired)))
        .map_err(|error| format!("写车表失败：{error}"))?;
    Ok(table)
}

fn is_truthy(value: &Value) -> bool {
    !matches!(value, Value::Nil | Value::Boolean(false))
}

/// Lua 的真值语义：只有 `nil` 和 `false` 是假。别用 `as_boolean()`——它把 `0` 也当假。
fn seed_of(tick: u64, car: CarId) -> u64 {
    // splitmix 的一次扰动，目的是让相邻 tick 的种子差得足够开。
    let mut x = tick
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(u64::from(car) << 32);
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    x
}

// ---------------------------------------------------------------- 沙箱

/// 抹掉会破坏确定性或提供越权能力的入口。
fn harden(lua: &Lua) -> Result<(), String> {
    let globals = lua.globals();
    let forbidden = [
        // 动态编译/加载：等于绕过"脚本源码参与摘要"。
        "load",
        "loadstring",
        "loadfile",
        "dofile",
        "require",
        "package",
        // 哈希遍历顺序跨进程不一致（Lua 5.4 的种子按进程随机），见模块文档。
        "pairs",
        "next",
        // 与时间/GC 状态相关，且判定不该关心。
        "collectgarbage",
    ];
    for name in forbidden {
        globals
            .set(name, Value::Nil)
            .map_err(|error| format!("清掉 `{name}` 失败：{error}"))?;
    }
    // 这三个库本来就没打开，显式抹一遍是为了「即便将来加了 StdLib 也不会漏」。
    for name in ["os", "io", "debug"] {
        globals
            .set(name, Value::Nil)
            .map_err(|error| format!("清掉 `{name}` 失败：{error}"))?;
    }
    Ok(())
}

/// 全局指令预算：超了就让当前调用抛错。
///
/// 用 `set_global_hook` 而不是 `set_hook`：后者只挂在主线程上，一旦脚本里出现
/// 协程（当前不允许，但将来放开）就漏了。
fn install_budget_hook(lua: &Lua, budget: Arc<AtomicU64>) -> Result<(), String> {
    let triggers = HookTriggers::new().every_nth_instruction(HOOK_STRIDE);
    lua.set_global_hook(triggers, move |_lua, _debug| {
        let used = budget.fetch_add(u64::from(HOOK_STRIDE), Ordering::Relaxed) + u64::from(HOOK_STRIDE);
        if used > INSTRUCTION_BUDGET {
            return Err(mlua::Error::RuntimeError(format!(
                "指令预算用尽（上限 {INSTRUCTION_BUDGET} 条），判定被中止"
            )));
        }
        Ok(VmState::Continue)
    })
    .map_err(|error| format!("安装指令预算钩子失败：{error}"))
}

/// 确定性 `math.random`：按 `(tick, car)` 播种的 xorshift64*。
///
/// 语义对齐 Lua 5.4 的三种调用形态：
/// - `math.random()` → `[0, 1)`；
/// - `math.random(m)` → `[1, m]`；
/// - `math.random(m, n)` → `[m, n]`。
fn install_random(lua: &Lua, state: Arc<Mutex<u64>>) -> Result<(), String> {
    let math: Table = lua
        .globals()
        .get("math")
        .map_err(|error| format!("取不到 math：{error}"))?;
    let random = lua
        .create_function(move |_, args: mlua::Variadic<Value>| -> mlua::Result<Value> {
            let next = || {
                let mut guard = state.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                // 种子为 0 时 xorshift 会卡死，换一个非零常数。
                if *guard == 0 {
                    *guard = 0x2545_F491_4F6C_DD1D;
                }
                let mut x = *guard;
                x ^= x >> 12;
                x ^= x << 25;
                x ^= x >> 27;
                *guard = x;
                x.wrapping_mul(0x2545_F491_4F6C_DD1D)
            };
            match args.len() {
                // Lua 5.4 的 `math.random()` 返回浮点，`math.random(m[, n])` 返回整数。
                0 => Ok(Value::Number((next() >> 11) as f64 / (1u64 << 53) as f64)),
                _ => {
                    let low = args[0]
                        .as_i64()
                        .ok_or_else(|| mlua::Error::RuntimeError("math.random 参数必须是整数".into()))?;
                    let (from, to) = if args.len() >= 2 {
                        let high = args[1].as_i64().ok_or_else(|| {
                            mlua::Error::RuntimeError("math.random 参数必须是整数".into())
                        })?;
                        (low, high)
                    } else {
                        (1, low)
                    };
                    if to < from {
                        return Err(mlua::Error::RuntimeError(
                            "math.random 的区间是空的（m > n）".into(),
                        ));
                    }
                    let span = (to - from + 1) as u64;
                    Ok(Value::Integer(from + (next() % span) as i64))
                }
            }
        })
        .map_err(|error| format!("创建 math.random 失败：{error}"))?;
    math.set("random", random)
        .map_err(|error| format!("替换 math.random 失败：{error}"))?;
    // 不提供 randomseed：种子由 (tick, car) 决定，脚本改它只会让两端不一致。
    math.set("randomseed", Value::Nil)
        .map_err(|error| format!("清掉 math.randomseed 失败：{error}"))?;
    Ok(())
}

/// `keys_sorted(t)`：替代 `pairs` 的确定性遍历入口。
///
/// 用法：`for _, k in ipairs(keys_sorted(t)) do ... end`。
fn install_keys_sorted(lua: &Lua) -> Result<(), String> {
    let keys_sorted = lua
        .create_function(|lua, table: Table| {
            let mut keys: Vec<Value> = Vec::new();
            for pair in table.pairs::<Value, Value>() {
                let (key, _) = pair?;
                keys.push(key);
            }
            // 数值键按大小、字符串键按字典序，其余类型排在最后。
            keys.sort_by(compare_keys);
            let out = lua.create_table_with_capacity(keys.len(), 0)?;
            for (index, key) in keys.into_iter().enumerate() {
                out.set(index + 1, key)?;
            }
            Ok(out)
        })
        .map_err(|error| format!("创建 keys_sorted 失败：{error}"))?;
    lua.globals()
        .set("keys_sorted", keys_sorted)
        .map_err(|error| format!("注册 keys_sorted 失败：{error}"))
}

fn compare_keys(a: &Value, b: &Value) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    match (a, b) {
        (Value::Integer(x), Value::Integer(y)) => x.cmp(y),
        (Value::Number(x), Value::Number(y)) => x.partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Integer(x), Value::Number(y)) => (*x as f64).partial_cmp(y).unwrap_or(Ordering::Equal),
        (Value::Number(x), Value::Integer(y)) => x.partial_cmp(&(*y as f64)).unwrap_or(Ordering::Equal),
        (Value::String(x), Value::String(y)) => x.as_bytes().cmp(&y.as_bytes()),
        _ => kind_rank(a).cmp(&kind_rank(b)),
    }
}

fn kind_rank(value: &Value) -> u8 {
    match value {
        Value::Nil => 0,
        Value::Boolean(_) => 1,
        Value::Integer(_) | Value::Number(_) => 2,
        Value::String(_) => 3,
        _ => 4,
    }
}

// ---------------------------------------------------------------- 收集

/// 脚本里定义了哪些全局函数（报错时列出来，省得人去猜拼写）。
fn defined_functions(lua: &Lua) -> Vec<String> {
    let mut names = Vec::new();
    for pair in lua.globals().pairs::<Value, Value>() {
        let Ok((key, value)) = pair else { continue };
        if let (Value::String(name), Value::Function(_)) = (&key, &value) {
            names.push(name.to_string_lossy().to_string());
        }
    }
    names.sort();
    names
}

/// 规则集里 `detect.kind = "lua"` 引用到的函数名（去重、排序）。
fn required_functions(rules: &RuleSet) -> Vec<String> {
    let mut names: Vec<String> = rules
        .events
        .values()
        .filter(|event| event.detect.kind == DetectKind::Lua)
        .filter_map(|event| event.detect.script.clone())
        .collect();
    names.sort();
    names.dedup();
    names
}

/// 规则集是否用到了 Lua（决策在 `RaceControl::new`：用到了才建解释器）。
pub fn uses_scripts(rules: &RuleSet) -> bool {
    !rules.scripts.is_empty() || !required_functions(rules).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 造一份"只用 Lua 判定"的最小赛规。
    fn ruleset_with(function: &str, script: &str) -> RuleSet {
        let toml = format!(
            r#"
schema = 1
id = "probe"
revision = 1

[event.scripted]
name = "脚本判定"
[event.scripted.detect]
kind = "lua"
script = "{function}"
[[event.scripted.stage]]
[event.scripted.stage.then]
flag = "blue"
"#
        );
        let mut rules = RuleSet::from_toml(&toml).expect("最小赛规应当合法");
        rules.scripts.insert("probe.lua".to_owned(), script.to_owned());
        rules
    }

    fn car() -> CarFrame {
        let mut frame = CarFrame::new(1);
        frame.speed_mps = 30.0;
        frame.lap = 3;
        frame
    }

    fn check(rules: &RuleSet, tick: u64) -> Result<bool, String> {
        let host = ScriptHost::new(rules)?;
        let frame = car();
        let ctx = ScriptCtx {
            tick,
            hz: 120,
            car: &frame,
            others: &[],
            flag: "green",
            standing_start: false,
        };
        host.check("probe", &ctx)
    }

    /// 沙箱：能改全局、能读时间、能动态编译的入口一个都不能留。
    ///
    /// `pairs` 也在名单里——Lua 5.4 的表哈希种子按进程随机，放它出去就等于
    /// 埋一个只在联机时复现的判罚差异。
    #[test]
    fn sandbox_removes_dangerous_globals() {
        let script = r#"
function probe(ctx)
  local banned = { "os", "io", "package", "debug", "pairs", "next",
                   "load", "loadstring", "loadfile", "dofile", "require",
                   "collectgarbage" }
  local leaked = {}
  for _, name in ipairs(banned) do
    if _G[name] ~= nil then table.insert(leaked, name) end
  end
  if math.randomseed ~= nil then table.insert(leaked, "math.randomseed") end
  if #leaked > 0 then error("未清理：" .. table.concat(leaked, ",")) end
  return true
end
"#;
        let rules = ruleset_with("probe", script);
        assert_eq!(check(&rules, 1), Ok(true));
    }

    /// 死循环必须在预算处被掐断，而不是卡死调用方。
    #[test]
    fn budget_stops_infinite_loop() {
        let rules = ruleset_with("probe", "function probe(ctx) while true do end end");
        let message = check(&rules, 1).expect_err("死循环应当报错");
        assert!(message.contains("指令预算"), "实际：{message}");
    }

    /// 随机数必须可复现：同 `(tick, car)` 同一序列，换 tick 换序列。
    ///
    /// 观察手段是让脚本把第一个随机值塞进错误消息——这是唯一能把值带出沙箱的
    /// 通道（也可以顺手验证 `tostring` 可用）。
    #[test]
    fn random_is_deterministic_per_tick() {
        let script = r#"function probe(ctx) error(tostring(math.random(1, 1000000000))) end"#;
        let first = |tick: u64| -> String {
            let rules = ruleset_with("probe", script);
            let host = ScriptHost::new(&rules).expect("装脚本");
            let frame = car();
            let ctx = ScriptCtx {
                tick,
                hz: 120,
                car: &frame,
                others: &[],
                flag: "green",
                standing_start: false,
            };
            host.check("probe", &ctx).expect_err("脚本自己抛的错")
        };
        assert_eq!(first(7), first(7), "同一 tick 必须复现同一序列");
        assert_ne!(first(7), first(8), "不同 tick 应当是不同序列");
    }

    /// `ctx` 里的车事实能被读到（字段是契约）。
    #[test]
    fn ctx_exposes_car_facts() {
        let rules = ruleset_with(
            "probe",
            r#"
function probe(ctx)
  return ctx.car.id == 1
     and ctx.car.lap == 3
     and ctx.car.speed_mps > 29.0
     and ctx.flag == "green"
     and ctx.hz == 120
     and #ctx.others == 0
     and ctx.t > 0
end
"#,
        );
        assert_eq!(check(&rules, 120), Ok(true));
    }

    /// `keys_sorted` 是 `pairs` 的确定性替代。
    #[test]
    fn keys_sorted_orders_numerically_then_lexically() {
        let rules = ruleset_with(
            "probe",
            r#"
function probe(ctx)
  local t = { [10] = "a", [2] = "b", [1] = "c", z = 1, a = 2 }
  local keys = keys_sorted(t)
  if keys[1] ~= 1 or keys[2] ~= 2 or keys[3] ~= 10 then return false end
  if keys[4] ~= "a" or keys[5] ~= "z" then return false end
  return true
end
"#,
        );
        assert_eq!(check(&rules, 1), Ok(true));
    }

    /// 运行期出错：第一次报错，之后整场短路（不重复刷），并记下原因。
    #[test]
    fn runtime_error_disables_the_script() {
        let rules = ruleset_with("probe", r#"function probe(ctx) error("boom") end"#);
        let host = ScriptHost::new(&rules).expect("装脚本");
        let frame = car();
        let ctx = ScriptCtx {
            tick: 1,
            hz: 120,
            car: &frame,
            others: &[],
            flag: "green",
            standing_start: false,
        };
        assert!(host.check("probe", &ctx).is_err());
        assert!(host.is_failed("probe").is_some(), "应当标记失效");
        assert_eq!(host.failures().len(), 1);
        // 第二次不再进解释器，直接返回同一个原因。
        let second = host.check("probe", &ctx).expect_err("应当短路");
        assert!(second.contains("boom"), "实际：{second}");
    }

    /// 事件引用了不存在的函数：开局前就要报，并列出脚本里定义了什么。
    #[test]
    fn missing_function_fails_at_load() {
        let rules = ruleset_with("nope", "function other(ctx) return false end");
        let Err(message) = ScriptHost::new(&rules) else {
            panic!("引用了不存在的函数，装载应当失败");
        };
        assert!(message.contains("nope"), "实际：{message}");
        assert!(message.contains("other"), "应当列出已定义函数：{message}");
    }

    /// 编译错误也要在开局前暴露。
    #[test]
    fn syntax_error_fails_at_load() {
        let rules = ruleset_with("probe", "function probe(ctx) return end end");
        let Err(message) = ScriptHost::new(&rules) else {
            panic!("语法错误，装载应当失败");
        };
        assert!(message.contains("编译失败"), "实际：{message}");
    }

    /// 脚本参与摘要：改一个字摘要就变；没有脚本时摘要不受影响。
    #[test]
    fn scripts_feed_the_digest() {
        let one = ruleset_with("probe", "function probe(ctx) return true end");
        let two = ruleset_with("probe", "function probe(ctx) return true  end");
        assert_ne!(one.digest(), two.digest());

        // 去掉脚本后两份应恢复一致（说明差异只来自脚本）。
        let mut bare_one = one.clone();
        let mut bare_two = two.clone();
        bare_one.scripts.clear();
        bare_two.scripts.clear();
        assert_eq!(bare_one.digest(), bare_two.digest());
    }

    /// TOML-only 赛规的摘要必须与加特性前完全一致（否则会打断已有握手）。
    ///
    /// 这个常数是**故意钉死**的：它的含义是"给规则集加脚本能力，没有脚本的赛规
    /// 摘要一个字都不能变"。改了 `Semantics` 或摘要口径，这条会先炸。
    #[test]
    fn preset_digest_is_stable() {
        let gt3 = crate::ruleset::preset("gt3").expect("内置 gt3");
        assert_eq!(gt3.digest(), 0xf07c_9e4f_1a3a_d3e1);
    }
}
