//! 比赛周末的胶水层：把 `vettura-race-weekend::Runner` 接到 `WorldBody`。
//!
//! 状态机、发车格、快照都在 crate 里（服务端能直接用），这里只负责两件事：
//! 把 `RunnerStatus` 翻成 HUD 认的 `Dictionary`，以及让 `WorldBody` 少写几行。
//!
//! 一旦这里开始出现「谁该晋级」「下一格给谁」这类判断，就是放错层了。

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use godot::prelude::*;
use vettura_godot_common::paths::native_path;
use vettura_godot_common::userdata;
use vettura_race_control::{CarId, RaceView};
use vettura_race_weekend::{Progress, Runner, SessionSetup, WeekendPlan};

/// 自定义清单目录（相对软件根目录）：`<根>/config/weekends`，与 `mods/` 同级。
///
/// 不写 `user://` 的原因见 [`vettura_godot_common::userdata`]：移动端
/// `user://` 在应用私有目录里，玩家用文件管理器进不去，也就没法放自定义清单。
const WEEKEND_SUBDIR: &str = "config/weekends";

/// 老位置 `user://weekends`。**只读不写**：以前玩家放进来的清单还要能用，
/// 但新建/导入一律落到新位置，免得两处各有一份。
const LEGACY_WEEKEND_DIR: &str = "user://weekends";

/// 新位置的清单目录（原生路径）。
fn weekend_dir() -> String {
    userdata::native_dir(WEEKEND_SUBDIR)
}

/// 老位置的原生路径。
fn legacy_dir() -> String {
    native_path(&GString::from(LEGACY_WEEKEND_DIR))
}

/// 扫一个目录里的 `*.toml`，返回文件名（去扩展名）即清单 id。
fn scan(dir: &str) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                return None;
            }
            path.file_stem().and_then(|stem| stem.to_str()).map(str::to_owned)
        })
        .collect()
}

/// 全部可用清单 id：内置的排前面，自定义的按文件名排在后面。
///
/// 设置页直接拿它做下拉；重复 id 以内置为准（内置的摘要和客户端版本绑定），
/// 其次以新位置为准（老位置只作兼容）。
pub(crate) fn plan_ids() -> Vec<String> {
    let mut ids: Vec<String> = vettura_race_weekend::preset_ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut seen: std::collections::BTreeSet<String> = ids.iter().cloned().collect();
    let mut custom: Vec<String> = Vec::new();
    for dir in [weekend_dir(), legacy_dir()] {
        for id in scan(&dir) {
            if seen.insert(id.clone()) {
                custom.push(id);
            }
        }
    }
    custom.sort();
    ids.extend(custom);
    ids
}

/// 清单 id 的字符集：只用字母/数字/`-`/`_`，免得 `../` 跑出用户目录。
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// 自定义清单的落盘路径（只写新位置）。
pub(super) fn plan_path(id: &str) -> String {
    Path::new(&weekend_dir())
        .join(format!("{id}.toml"))
        .to_string_lossy()
        .into_owned()
}

/// 安装一份外来清单（玩家导入 / 服务端下发）。
///
/// `digest_hex` 是服务端给的摘要（16 位十六进制）；空字符串 = 本地导入不比对。
/// 三条硬规则：
///
/// 1. 内容必须过 `WeekendPlan` 的完整校验；
/// 2. 给了摘要就必须一致——内容被改过/版本不同直接拒绝；
/// 3. **内置 id 不能覆盖**：`f1-standard` 这类名字和客户端版本绑定，被用户文件
///    顶掉会让双端摘要静默漂移。
pub(super) fn install(text: &str, digest_hex: &str) -> Result<String, String> {
    let expected = if digest_hex.trim().is_empty() {
        None
    } else {
        Some(
            u64::from_str_radix(digest_hex.trim().trim_start_matches('#'), 16)
                .map_err(|_| format!("摘要 `{digest_hex}` 不是十六进制"))?,
        )
    };
    let plan = WeekendPlan::from_shared(text, expected).map_err(|error| error.to_string())?;
    if !valid_id(&plan.id) {
        return Err(format!("清单 id `{}` 只能用字母、数字、`-`、`_`", plan.id));
    }
    if vettura_race_weekend::preset_ids().contains(&plan.id.as_str()) {
        return Err(format!(
            "`{}` 是内置清单 id，不能覆盖；请改成别的 id 再导入",
            plan.id
        ));
    }
    userdata::ensure_dir(WEEKEND_SUBDIR);
    plan.save(plan_path(&plan.id))
        .map_err(|error| error.to_string())?;
    Ok(plan.id)
}

/// 按 id 读清单文本：新位置优先，其次老位置。返回 `(文本, 实际路径)`。
fn read_text(id: &str) -> Result<(String, String), String> {
    let candidates = [
        plan_path(id),
        Path::new(&legacy_dir())
            .join(format!("{id}.toml"))
            .to_string_lossy()
            .into_owned(),
    ];
    let mut last_error = String::new();
    for path in candidates {
        match std::fs::read_to_string(&path) {
            Ok(text) => return Ok((text, path)),
            Err(error) => last_error = format!("{}（{error}）", path),
        }
    }
    Err(last_error)
}

/// 清单的原始 TOML（内置保留注释）。上传给服务端 / 发给朋友用这个。
pub(super) fn source(id: &str) -> Result<String, String> {
    if let Some(toml) = vettura_race_weekend::preset_toml(id) {
        return Ok(toml.to_owned());
    }
    if !valid_id(id) {
        return Err(format!("清单 id `{id}` 只能用字母、数字、`-`、`_`"));
    }
    read_text(id)
        .map(|(text, _)| text)
        .map_err(|error| format!("读不到清单 `{id}`：{error}"))
}

/// 删掉一份自定义清单。内置清单删不掉（返回错误）。
///
/// 老位置的文件也删得掉——`plan_ids()` 会把它们列出来，列了却删不掉是更坏的体验。
pub(super) fn remove(id: &str) -> Result<bool, String> {
    if vettura_race_weekend::preset_ids().contains(&id) {
        return Err(format!("`{id}` 是内置清单，不能删除"));
    }
    if !valid_id(id) {
        return Err(format!("清单 id `{id}` 只能用字母、数字、`-`、`_`"));
    }
    let candidates = [
        plan_path(id),
        Path::new(&legacy_dir())
            .join(format!("{id}.toml"))
            .to_string_lossy()
            .into_owned(),
    ];
    let mut removed = false;
    for path in candidates {
        match std::fs::remove_file(&path) {
            Ok(()) => removed = true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(format!("删除 `{id}` 失败：{error}")),
        }
    }
    Ok(removed)
}

/// 清单摘要，联机握手用。
pub(super) fn stamp(id: &str) -> Result<Dictionary<Variant, Variant>, String> {
    let plan = load_plan(id)?;
    let mut info = Dictionary::new();
    info.set("schema", i64::from(plan.schema));
    info.set("id", plan.id.as_str());
    info.set("revision", i64::from(plan.revision));
    info.set("digest", plan.digest_hex());
    info.set("name", plan.name.as_str());
    Ok(info)
}

/// 按 id 加载清单：先查内置，再查 `<根>/config/weekends/<id>.toml`，
/// 最后兼容老位置 `user://weekends/<id>.toml`。
pub(crate) fn load_plan(id: &str) -> Result<WeekendPlan, String> {
    if let Ok(plan) = vettura_race_weekend::preset(id) {
        return Ok(plan);
    }
    // 只允许清单 id 的字符集：别让 `../` 之类的东西跑进用户目录外面。
    if !valid_id(id) {
        return Err(format!("清单 id `{id}` 只能用字母、数字、`-`、`_`"));
    }
    let (text, path) = read_text(id).map_err(|error| {
        format!("未知周末清单 `{id}`：内置清单没有，{} 也读不到（{error}）", weekend_dir())
    })?;
    WeekendPlan::from_toml(&text)
        .map_err(|error| format!("{error}（{path}）"))
}

/// 系统时钟（Unix 秒）。
///
/// 只用来推「现在几点」——固定间隔和预约开赛都靠它。联机时开赛时刻由服务端
/// 经 [`WeekendRun::set_opens_at`] 覆盖，本地时钟偏几秒也只影响倒计时显示。
fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

/// 一次周末运行。`WorldBody` 持有它，直到周末跑完或被 `stop_race` 丢掉。
pub(super) struct WeekendRun {
    runner: Runner,
}

impl WeekendRun {
    /// 按清单 id 开工（内置或 `user://weekends`）。`entries` 是报名顺序。
    pub(super) fn new(plan_id: &str, entries: Vec<CarId>) -> Result<Self, String> {
        let plan = load_plan(plan_id)?;
        // 记下开始时刻：第一节的 `after_s` 以它为基准。
        Runner::new_at(plan, entries, now_unix())
            .map(|runner| Self { runner })
            .map_err(|error| error.to_string())
    }

    pub(super) fn setup(&self) -> &SessionSetup {
        self.runner.setup()
    }

    pub(super) fn plan_id(&self) -> &str {
        &self.runner.plan().id
    }

    pub(super) fn is_ready(&self) -> bool {
        self.runner.is_ready()
    }

    /// 本节结果登记；重复调用会报错，不会推进两次。
    ///
    /// 顺带记下结算时刻——下一节的固定间隔从这里起算。
    pub(super) fn finish(&mut self, view: &RaceView) -> Result<Progress, String> {
        self.runner
            .finish_view_at(view, now_unix())
            .map_err(|error| error.to_string())
    }

    /// 跳过本节：还没发车时按发车格顺序记一份结果。
    pub(super) fn skip(&mut self) -> Result<Progress, String> {
        self.runner
            .skip_at(Some(now_unix()))
            .map_err(|error| error.to_string())
    }

    /// 本节距离可以开赛还有多少秒；`None` = 没有时间约束。
    pub(super) fn opens_in(&self) -> Option<i64> {
        self.runner.opens_in(now_unix())
    }

    /// 服务端权威地指定本节开赛时刻；`None` = 回到清单里的规则。
    pub(super) fn set_opens_at(&mut self, at: Option<i64>) {
        self.runner.set_opens_at(at);
    }

    /// 本节（或下一节）的窗口是否已经关闭：到点该挥格旗。
    pub(super) fn window_closed(&self) -> bool {
        self.runner.window_closed(now_unix())
    }

    /// 距窗口关闭还有多少秒；`None` = 没有上界。
    pub(super) fn window_left(&self) -> Option<i64> {
        self.runner.window_left(now_unix())
    }

    /// 进入下一节/下一段。`Ok(None)` = 整个周末跑完了。
    ///
    /// 没到开赛时刻就拒绝——调用方忘了看表也不会提前发车。
    pub(super) fn advance(&mut self) -> Result<Option<SessionSetup>, String> {
        if let Some(left) = self.opens_in().filter(|left| *left > 0) {
            return Err(format!("还没到开赛时刻，还要等 {left} 秒"));
        }
        self.runner.advance().map_err(|error| error.to_string())
    }

    /// 给 HUD 的周末进度。字段是**契约**：改名字要同步 `game/hud/shared/race_state.gd`。
    pub(super) fn info(&self) -> Dictionary<Variant, Variant> {
        let status = self.runner.status();
        let mut info = Dictionary::new();
        info.set("plan", status.plan.as_str());
        info.set("name", status.name.as_str());
        info.set("session", status.session.as_str());
        info.set("kind", status.kind.as_str());
        info.set("ruleset", status.ruleset.as_str());
        info.set("index", status.index as i64);
        info.set("total", status.total as i64);
        info.set("segment", i64::from(status.segment));
        info.set("segments", i64::from(status.segments));
        if let Some(name) = status.session_name.as_deref() {
            info.set("session_name", name);
        }
        info.set("ready", status.ready);
        info.set("complete", status.complete);
        if let Some(next) = status.next.as_deref() {
            info.set("next", next);
        }
        if let Some(segment) = status.next_segment {
            info.set("next_segment", i64::from(segment));
        }
        // 开赛时机：`opens_at` 是绝对时刻（0 = 无约束），`opens_in` 是相对现在
        // 的秒数（-1 = 无约束）。HUD 只读 `opens_in`，不用自己算时区。
        info.set("opens_at", status.opens_at.unwrap_or(0));
        info.set("opens_in", self.opens_in().map_or(-1.0, |left| left as f64));
        // 窗口上界：到点赛会会挥格旗。`-1` = 没有上界。
        info.set("closes_at", status.closes_at.unwrap_or(0));
        info.set(
            "window_left",
            self.window_left().map_or(-1.0, |left| left as f64),
        );
        info
    }
}

/// 这个清单 id 现在能不能真的用起来。`Ok(())` = 可用，`Err(原因)` = 不可用。
pub(crate) fn availability(id: &str) -> Result<(), String> {
    load_plan(id).map(|_| ())
}
