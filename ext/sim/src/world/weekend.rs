//! 比赛周末的胶水层：把 `vettura-race-weekend::Runner` 接到 `WorldBody`。
//!
//! 状态机、发车格、快照都在 crate 里（服务端能直接用），这里只负责两件事：
//! 把 `RunnerStatus` 翻成 HUD 认的 `Dictionary`，以及让 `WorldBody` 少写几行。
//!
//! 一旦这里开始出现「谁该晋级」「下一格给谁」这类判断，就是放错层了。

use std::path::Path;

use godot::prelude::*;
use vettura_godot_common::paths::native_path;
use vettura_race_control::{CarId, RaceView};
use vettura_race_weekend::{Progress, Runner, SessionSetup, WeekendPlan};

/// 自定义清单目录。文件名（去扩展名）就是清单 id。
const WEEKEND_DIR: &str = "user://weekends";

/// 全部可用清单 id：内置的排前面，自定义的按文件名排在后面。
///
/// 设置页直接拿它做下拉；重复 id 以内置为准（内置的摘要和客户端版本绑定）。
pub(super) fn plan_ids() -> Vec<String> {
    let mut ids: Vec<String> = vettura_race_weekend::preset_ids()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let dir = native_path(&GString::from(WEEKEND_DIR));
    if let Ok(entries) = std::fs::read_dir(&dir) {
        let mut custom: Vec<String> = entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if path.extension().and_then(|ext| ext.to_str()) != Some("toml") {
                    return None;
                }
                path.file_stem()
                    .and_then(|stem| stem.to_str())
                    .map(str::to_owned)
            })
            .filter(|id| !ids.iter().any(|known| known == id))
            .collect();
        custom.sort();
        ids.extend(custom);
    }
    ids
}

/// 按 id 加载清单：先查内置，再查 `user://weekends/<id>.toml`。
pub(super) fn load_plan(id: &str) -> Result<WeekendPlan, String> {
    if let Ok(plan) = vettura_race_weekend::preset(id) {
        return Ok(plan);
    }
    // 只允许清单 id 的字符集：别让 `../` 之类的东西跑进用户目录外面。
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(format!("清单 id `{id}` 只能用字母、数字、`-`、`_`"));
    }
    let path = native_path(&GString::from(format!("{WEEKEND_DIR}/{id}.toml").as_str()));
    let text = std::fs::read_to_string(&path).map_err(|error| {
        format!(
            "未知周末清单 `{id}`：内置清单没有，{} 也读不到（{error}）",
            Path::new(&path).display()
        )
    })?;
    WeekendPlan::from_toml(&text).map_err(|error| error.to_string())
}

/// 一次周末运行。`WorldBody` 持有它，直到周末跑完或被 `stop_race` 丢掉。
pub(super) struct WeekendRun {
    runner: Runner,
}

impl WeekendRun {
    /// 按清单 id 开工（内置或 `user://weekends`）。`entries` 是报名顺序。
    pub(super) fn new(plan_id: &str, entries: Vec<CarId>) -> Result<Self, String> {
        let plan = load_plan(plan_id)?;
        Runner::new(plan, entries)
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
    pub(super) fn finish(&mut self, view: &RaceView) -> Result<Progress, String> {
        self.runner
            .finish_view(view)
            .map_err(|error| error.to_string())
    }

    /// 跳过本节：还没发车时按发车格顺序记一份结果。
    pub(super) fn skip(&mut self) -> Result<Progress, String> {
        self.runner.skip().map_err(|error| error.to_string())
    }

    /// 进入下一节/下一段。`Ok(None)` = 整个周末跑完了。
    pub(super) fn advance(&mut self) -> Result<Option<SessionSetup>, String> {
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
        info
    }
}
