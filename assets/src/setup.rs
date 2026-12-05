//! 车模调校项声明：从 `setup.ini` 解析出「这台车哪些项可调、范围多少」。
//!
//! AC 把这件事交给模组作者：`data.acd` 里的 `setup.ini` 每节声明一个可调项，
//! 带 `NAME/TAB/MIN/MAX/STEP/SHOW_CLICKS/POS_X/POS_Y/HELP`。调校页据此动态生成，
//! 代码里不写死 camber/toe 那几个字段——不同车的可调项差别很大。
//!
//! 没有 `setup.ini` 的车返回空表：作者没声明可调项，就当作"这台车不该调"。
//! 这比从 `VehicleSpec` 反推一组范围要好——反推的范围是我猜的，可能与作者意图冲突。

use vettura_acdata::Ini;

use crate::car::CarData;

/// 模组声明的一个调校项。`key` 是 `setup.ini` 的节名，如 `CAMBER_LF`。
#[derive(Clone, Debug, PartialEq)]
pub struct SetupItem {
    pub key: String,
    /// `TAB`：ALIGNMENT / DAMPERS / SUSPENSIONS / TYRES / AERO …
    pub tab: String,
    /// `NAME`：模组里的显示名。
    pub label: String,
    pub min: f64,
    pub max: f64,
    /// `STEP`：0 表示连续调节。
    pub step: f64,
    /// `SHOW_CLICKS`：步进显示方式。
    pub show_clicks: u8,
    /// 调校页布局位置。
    pub pos_x: f32,
    pub pos_y: f32,
    /// `HELP`：i18n 键；没有时用 `label`。
    pub help: Option<String>,
}

impl SetupItem {
    /// 把值 clamp 到模组声明的范围，并按 `step` 取整。模组是权威。
    pub fn clamp_value(&self, value: f64) -> f64 {
        let value = if value.is_finite() {
            value.clamp(self.min, self.max)
        } else {
            self.min
        };
        if self.step > 0.0 {
            let steps = ((value - self.min) / self.step).round();
            (self.min + steps * self.step).clamp(self.min, self.max)
        } else {
            value
        }
    }
}

/// 解析车模的调校项声明。没有 `setup.ini` 或解析不出任何有效项时返回空表。
pub fn setup_items(data: &CarData) -> Vec<SetupItem> {
    let Ok(text) = data.text("setup.ini") else {
        return Vec::new();
    };
    setup_items_from_text(text)
}

/// 从 TOML/INI 文本解析。单独暴露是为了能拿一份真实 `setup.ini` 做单元测试。
pub fn setup_items_from_text(text: &str) -> Vec<SetupItem> {
    let ini = Ini::parse(text);
    let mut items = Vec::new();
    for section in &ini.sections {
        let name = section.name.trim();
        // [DISPLAY_METHOD] / [GEARS] 这类全局节没有 MIN/MAX，不是可调项。
        let (Some(min), Some(max)) = (section.get_f32("MIN"), section.get_f32("MAX")) else {
            continue;
        };
        // NaN 比较永远为 false，只挡 `min > max` 会让 `MIN=nan` 混进来，
        // 之后 `f64::clamp(nan, ..)` 会 panic。
        if !min.is_finite() || !max.is_finite() || min > max {
            continue;
        }
        let step = section.get_f32("STEP").unwrap_or(0.0);
        let step = if step.is_finite() {
            f64::from(step.max(0.0))
        } else {
            0.0
        };
        let label = section
            .get("NAME")
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .unwrap_or(name)
            .to_owned();
        items.push(SetupItem {
            key: name.to_owned(),
            tab: section
                .get("TAB")
                .map(str::trim)
                .unwrap_or("OTHER")
                .to_owned(),
            label,
            min: f64::from(min),
            max: f64::from(max),
            step,
            show_clicks: section
                .get_f32("SHOW_CLICKS")
                .unwrap_or(0.0)
                .clamp(0.0, 255.0) as u8,
            pos_x: section.get_f32("POS_X").unwrap_or(0.0),
            pos_y: section.get_f32("POS_Y").unwrap_or(0.0),
            help: section
                .get("HELP")
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .map(str::to_owned),
        });
    }
    items
}

/// 列出车模支持的轮胎配方 id。
///
/// AC 把配方放在 `tyres.ini` 的多套索引和 `slicksGT3s/m/h_*.lut` 里。
/// 没有多套时返回空表——用原厂配方，不给玩家假选项。
pub fn tyre_compounds(data: &CarData) -> Vec<String> {
    let mut ids = Vec::new();
    for name in data.names() {
        let lower = name.to_ascii_lowercase();
        if !lower.ends_with(".lut") || !lower.starts_with("slicks") {
            continue;
        }
        let stem = name.trim_end_matches(".lut");
        // slicksGT3s_front → slicksGT3s
        let compound = stem
            .rsplit_once('_')
            .map_or(stem, |(compound, _)| compound)
            .to_owned();
        if !ids.contains(&compound) {
            ids.push(compound);
        }
    }
    ids.sort();
    ids
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::car::CarFolder;

    const SAMPLE: &str = r#"
[DISPLAY_METHOD]
SHOW_CLICKS=1

[CAMBER_LF]
SHOW_CLICKS=0
TAB=ALIGNMENT
NAME=CAMBER_LF
MIN=-4			;radiants
MAX=0
STEP=1
POS_X=0
POS_Y=0
HELP=HELP_CAMBER

[PRESSURE_LF]
SHOW_CLICKS=0
TAB=TYRES
NAME=Pressure LF
MIN=15
MAX=45
STEP=1
POS_X=0
POS_Y=2

[TOE_OUT_LF]
SHOW_CLICKS=0
TAB=ALIGNMENT
NAME=Toe LF
MIN=-110
MAX=90
STEP=10

[DAMP_REBOUND_LF]
TAB=DAMPERS
NAME=Rebound
MIN=1700
MAX=20000
STEP=1525
"#;

    #[test]
    fn parses_declared_items_and_skips_global_sections() {
        let items = setup_items_from_text(SAMPLE);
        assert_eq!(items.len(), 4, "DISPLAY_METHOD 不是可调项：{items:?}");
        let camber = items.iter().find(|item| item.key == "CAMBER_LF").unwrap();
        assert_eq!(camber.tab, "ALIGNMENT");
        assert_eq!(camber.min, -4.0, "行尾注释要被剥掉");
        assert_eq!(camber.max, 0.0);
        assert_eq!(camber.step, 1.0);
        assert_eq!(camber.help.as_deref(), Some("HELP_CAMBER"));

        let toe = items.iter().find(|item| item.key == "TOE_OUT_LF").unwrap();
        assert_eq!(toe.min, -110.0);
        assert_eq!(toe.max, 90.0);
    }

    #[test]
    fn clamp_respects_mod_authored_range_and_step() {
        let pressure = setup_items_from_text(SAMPLE)
            .into_iter()
            .find(|item| item.key == "PRESSURE_LF")
            .unwrap();
        assert_eq!(pressure.clamp_value(10.0), 15.0, "低于下界取模组下界");
        assert_eq!(pressure.clamp_value(99.0), 45.0, "高于上界取模组上界");
        assert_eq!(pressure.clamp_value(23.7), 24.0, "按 STEP 取整");
        assert_eq!(pressure.clamp_value(f64::NAN), pressure.min);
    }

    #[test]
    fn empty_text_yields_no_items() {
        assert!(setup_items_from_text("").is_empty());
        assert!(setup_items_from_text("[DISPLAY_METHOD]\nSHOW_CLICKS=1\n").is_empty());
    }

    /// 拿真实车模验收：需要本地 `mods/` 在位。
    #[test]
    #[ignore = "需要 mods/trr_porsche_992_gt3r"]
    fn real_car_declares_chassis_setup_items() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .expect("crate 在仓库根下")
            .join("mods/trr_porsche_992_gt3r");
        let car = CarFolder::open(&root).expect("车模可以打开");
        let items = setup_items(car.data());
        assert!(items.len() >= 40, "只解析到 {} 项", items.len());
        for key in ["CAMBER_LF", "TOE_OUT_LF", "DAMP_BUMP_LF", "PRESSURE_LF"] {
            assert!(items.iter().any(|item| item.key == key), "缺 {key}");
        }
        let compounds = tyre_compounds(car.data());
        assert!(!compounds.is_empty(), "应该列出多套配方");
    }
}
