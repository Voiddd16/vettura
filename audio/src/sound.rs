//! 车模的 `data/sounds.ini`：AC 自己的音量 / 音高 / 触发阈值。
//!
//! 以前这些值都是我们在代码里拍的常数（回火 `0.35 → 0.10 / rpm>5000`、风噪只看
//! 速度、打滑固定 0.55……）。官方 `sounds.ini` 给了权威默认值，而且车模可以覆盖，
//! 所以改成读文件、按字段生效。
//!
//! 官方开发车（Tatuus FA01，`sdk/dev/content/cars/formula_k/data/sounds.ini`）：
//!
//! ```ini
//! [SKIDS]        ENTRY_POINT=0.45 MIX_VOLUME=0.7 PITCH_BASE=0.43 PITCH_GAIN=0.12
//! [WIND]         SPEED_GAIN_0=0.0005 SPEED_GAIN_1=0.0002 VOLUME_GAIN=0.95
//!                PITCH_REFERENCE=30 PITCH_GAIN=0.3
//! [TYRE_ROLLING] SPEED_GAIN_0=0.0 SPEED_GAIN_1=0.0002 VOLUME_GAIN=0.6
//!                PITCH_REFERENCE=45 PITCH_GAIN=0.2
//! [BACKFIRE]     MAXGAS=0.4 MINRPM=3500 MAXRPM=15000 TRIGGERGAS=0.8
//!                VOLUME_IN=1.0 VOLUME_OUT=0.5 VOLUME_SCALE_OUT=6
//! [BODY_WORK]    MIN=0.2 GAIN=1
//! [GEAR_EXT]     DISTANCE_SCALE=7
//! [ENGINE]       POSITION=rear
//! ```
//!
//! 注意 `SPEED_GAIN_*` 用的是 **m/s**：200 km/h（55.6 m/s）时
//! `0.0005×55.6 + 0.0002×55.6² ≈ 0.65`，正好落在 `VOLUME_GAIN=0.95` 以内。

/// `data/sounds.ini` 至少要有这么多键被认出，才认为文件是可读的。
///
/// 不能定高：有的车模整份文件只有一个 `[ENGINE] POSITION`（M4 GT3 就是这样，
/// 其余全用默认值）。真正的乱码判断交给 [`looks_like_text`] 的坏字符比例。
const MIN_RECOGNISED_KEYS: usize = 1;

/// `[ENGINE] POSITION`：排气在车尾还是车头（决定用哪一组层）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnginePosition {
    Rear,
    Front,
}

/// `sfx/engine.ini` 与 `sfx/engineINT.ini` 是两份，键名相同、值不同。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineView {
    /// `sfx/engine.ini`：车外。
    Exterior,
    /// `sfx/engineINT.ini`：车内。
    Cockpit,
}

/// `sfx/engine.ini` / `engineINT.ini` 的 `[HEADER]` 与 `[PEDAL_MIX]`。
///
/// 这几个值是 AC 引擎混音真正在用的参数，以前我们在代码里拍的
/// （淡出 120–300 rpm、油门窗口线性、车内车外同一电平）。
///
/// 官方开发车实测：
///
/// ```ini
/// ; engine.ini               ; engineINT.ini
/// MIX_VOLUME=1               MIX_VOLUME=0.75
/// COCKPIT_OCCLUSION=0.65     CROSSFADE_RANGE=400
/// CROSSFADE_RANGE=500        [PEDAL_MIX] GAMMA=0.5 COAST_GAMMA=1.1
/// DISTANCE_SCALE=6
/// [PEDAL_MIX] GAMMA=0.5 COAST_GAMMA=1.1
/// ```
///
/// 注意 `CROSSFADE_RANGE` 车内是 **400**、车外 **500**，不是同一个数。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EngineMixConfig {
    /// `[HEADER] MIX_VOLUME`：车外 1.0 / 车内 0.75（车内轻 2.5 dB）。
    pub mix_volume_exterior: f32,
    pub mix_volume_cockpit: f32,
    /// `[HEADER] CROSSFADE_RANGE`：相邻层的交叉宽度（rpm）。0 表示按官方注释
    /// 退回 500。
    pub crossfade_exterior: f32,
    pub crossfade_cockpit: f32,
    /// `[HEADER] COCKPIT_OCCLUSION`：座舱对**车外**声源的遮挡系数。
    /// 我们靠 `engine_int` 整表切换来实现，不叠加这个系数（字段仅记录）。
    pub cockpit_occlusion: f32,
    /// `[HEADER] DISTANCE_SCALE`：FMOD 3D 的距离缩放，落到
    /// `System::set3DSettings` 的 rolloff scale（官方 track 相机用 7）。
    pub distance_scale: f32,
    /// `[TURBO_n] MAX_BOOST`（bar）。`0` = 车模没写，涡轮参数退回经验值。
    pub max_boost_bar: f32,
    /// `[PEDAL_MIX] GAMMA`：给油侧混合曲线的指数（0.5 = 开方，上升更快）。
    pub pedal_gamma: f32,
    /// `[PEDAL_MIX] COAST_GAMMA`：收油侧。我们的 `decel` 常驻、没有 coast 门控，
    /// 所以目前不参与计算，仅记录。
    pub coast_gamma: f32,
}

impl Default for EngineMixConfig {
    fn default() -> Self {
        Self {
            mix_volume_exterior: 1.0,
            mix_volume_cockpit: 0.75,
            crossfade_exterior: 500.0,
            crossfade_cockpit: 400.0,
            cockpit_occlusion: 0.65,
            distance_scale: 6.0,
            max_boost_bar: 0.0,
            pedal_gamma: 0.5,
            coast_gamma: 1.1,
        }
    }
}

impl EngineMixConfig {
    /// 某视角的交叉宽度；非正值按官方注释退回 500。
    pub fn crossfade(&self, cockpit: bool) -> f32 {
        let value = if cockpit {
            self.crossfade_cockpit
        } else {
            self.crossfade_exterior
        };
        if value > 0.0 { value } else { 500.0 }
    }

    /// 某视角的引擎总电平。
    pub fn mix_volume(&self, cockpit: bool) -> f32 {
        if cockpit {
            self.mix_volume_cockpit
        } else {
            self.mix_volume_exterior
        }
    }
}

/// `data/sounds.ini` 解析结果。缺字段时用官方默认值。
#[derive(Debug, Clone, PartialEq)]
pub struct SoundConfig {
    pub skid_entry_point: f32,
    pub skid_mix_volume: f32,
    pub skid_pitch_base: f32,
    pub skid_pitch_gain: f32,

    pub wind_speed_gain_0: f32,
    pub wind_speed_gain_1: f32,
    pub wind_volume_gain: f32,
    pub wind_pitch_reference: f32,
    pub wind_pitch_gain: f32,

    pub tyre_speed_gain_0: f32,
    pub tyre_speed_gain_1: f32,
    pub tyre_volume_gain: f32,
    pub tyre_pitch_reference: f32,
    pub tyre_pitch_gain: f32,

    pub backfire_max_gas: f32,
    pub backfire_min_rpm: f32,
    pub backfire_max_rpm: f32,
    pub backfire_trigger_gas: f32,
    pub backfire_volume_in: f32,
    pub backfire_volume_out: f32,

    pub bodywork_min: f32,
    pub bodywork_gain: f32,

    pub gear_distance_scale: f32,
    pub engine_position: EnginePosition,

    /// `sfx/engine.ini` / `engineINT.ini`（不在 `sounds.ini` 里，单独解析）。
    pub engine: EngineMixConfig,
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            skid_entry_point: 0.45,
            skid_mix_volume: 0.7,
            skid_pitch_base: 0.43,
            skid_pitch_gain: 0.12,

            wind_speed_gain_0: 0.0005,
            wind_speed_gain_1: 0.0002,
            wind_volume_gain: 0.95,
            wind_pitch_reference: 30.0,
            wind_pitch_gain: 0.3,

            tyre_speed_gain_0: 0.0,
            tyre_speed_gain_1: 0.0002,
            tyre_volume_gain: 0.6,
            tyre_pitch_reference: 45.0,
            tyre_pitch_gain: 0.2,

            backfire_max_gas: 0.4,
            backfire_min_rpm: 3500.0,
            backfire_max_rpm: 15_000.0,
            backfire_trigger_gas: 0.8,
            backfire_volume_in: 1.0,
            backfire_volume_out: 0.5,

            bodywork_min: 0.2,
            bodywork_gain: 1.0,

            gear_distance_scale: 7.0,
            engine_position: EnginePosition::Rear,
            engine: EngineMixConfig::default(),
        }
    }
}

impl SoundConfig {
    /// 从车目录读 `data/sounds.ini`：先看未打包的 `data/`，再从 `data.acd` 里取。
    ///
    /// ACD 的密钥由**车目录名**推导（`AcdArchive::from_path` 就是这条规则），
    /// 所以必须传车目录、不能传 `data.acd` 的路径。
    pub fn for_car_dir(car_root: impl AsRef<std::path::Path>) -> Self {
        let root = car_root.as_ref();
        let mut config = Self::default();
        if let Ok(text) = std::fs::read_to_string(root.join("data/sounds.ini")) {
            config = Self::from_ini(&text);
        } else if let Ok(archive) = vettura_acdata::AcdArchive::from_path(root.join("data.acd"))
            && let Some(bytes) = archive.get("sounds.ini")
        {
            // 用 lossy 解码：不少车模的 `sounds.ini` 带 GBK 中文注释，严格 UTF-8 会
            // 整份失败（M4 GT3 就是这样，结果所有参数都退回默认值）。
            // 乱码的风险由 `matched` 兜住 —— 错误 key 解出来的字节里没有合法 `key=value`。
            let text = String::from_utf8_lossy(bytes);
            let (parsed, matched) = Self::from_ini_scored(&text);
            if matched >= MIN_RECOGNISED_KEYS && looks_like_text(&text) {
                config = parsed;
            }
        }

        // `sfx/engine.ini`（车外）与 `sfx/engineINT.ini`（车内）。这两个文件不在
        // `data.acd` 里，只在 `sfx/` 目录；992 这类 mod 干脆没有（参数已被编译进
        // bank 的 `PMLB`），这时用官方默认值 500 / 400。
        for (file, view) in [
            ("sfx/engine.ini", EngineView::Exterior),
            ("sfx/engineINT.ini", EngineView::Cockpit),
        ] {
            if let Ok(text) = std::fs::read_to_string(root.join(file)) {
                config.apply_engine_ini(&text, view);
            }
        }
        config
    }

    /// 解析一份 `sfx/engine.ini` / `engineINT.ini`（`[HEADER]` + `[PEDAL_MIX]`）。
    ///
    /// 返回认得的键数，便于诊断（0 = 文件不存在或格式不对）。
    pub fn apply_engine_ini(&mut self, text: &str, view: EngineView) -> usize {
        let mut section = String::new();
        let mut applied = 0usize;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with("//")
                || line.starts_with(';')
                || line.starts_with('#')
            {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
                section = name.trim().to_ascii_uppercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            // 这个文件两种行尾注释都有：`6 // VOLUME SCALING`、`0.5 ; gas mix`。
            let value = value
                .split("//")
                .next()
                .unwrap_or("")
                .split(';')
                .next()
                .unwrap_or("")
                .trim();
            let Ok(number) = value.parse::<f32>() else {
                continue;
            };
            if !number.is_finite() {
                continue;
            }
            let key = key.trim().to_ascii_uppercase();

            let recognised = match (section.as_str(), key.as_str()) {
                ("HEADER", "MIX_VOLUME") => {
                    match view {
                        EngineView::Exterior => self.engine.mix_volume_exterior = number,
                        EngineView::Cockpit => self.engine.mix_volume_cockpit = number,
                    }
                    true
                }
                ("HEADER", "CROSSFADE_RANGE") => {
                    match view {
                        EngineView::Exterior => self.engine.crossfade_exterior = number,
                        EngineView::Cockpit => self.engine.crossfade_cockpit = number,
                    }
                    true
                }
                ("HEADER", "COCKPIT_OCCLUSION") => {
                    self.engine.cockpit_occlusion = number;
                    true
                }
                ("HEADER", "DISTANCE_SCALE") => {
                    self.engine.distance_scale = number;
                    true
                }
                (name, "MAX_BOOST") if name.starts_with("TURBO") => {
                    self.engine.max_boost_bar = self.engine.max_boost_bar.max(number);
                    true
                }
                ("PEDAL_MIX", "GAMMA") => {
                    self.engine.pedal_gamma = number;
                    true
                }
                ("PEDAL_MIX", "COAST_GAMMA") => {
                    self.engine.coast_gamma = number;
                    true
                }
                _ => false,
            };
            if recognised {
                applied += 1;
            }
        }

        applied
    }

    /// 解析一份 `sounds.ini` 文本。未知的 section / key 直接忽略。
    pub fn from_ini(text: &str) -> Self {
        Self::from_ini_scored(text).0
    }

    /// 解析并返回「认出了几个键」。
    ///
    /// 用于识别**解密失败的 `data.acd`**：新式加密的车模（R8 LMS Evo II 就是）
    /// 会解出二进制乱码，一条合法 `key=value` 都没有。这时候如果静默用默认值，
    /// 表面上一切正常、实际所有参数都不是车模给的 —— 所以要用得分判断。
    pub fn from_ini_scored(text: &str) -> (Self, usize) {
        let mut config = Self::default();
        let mut section = String::new();
        let mut matched = 0usize;

        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty()
                || line.starts_with(';')
                || line.starts_with('#')
                || line.starts_with("//")
            {
                continue;
            }
            if let Some(name) = line.strip_prefix('[').and_then(|rest| rest.strip_suffix(']')) {
                section = name.trim().to_ascii_uppercase();
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            if config.apply(&section, key.trim(), value.trim()) {
                matched += 1;
            }
        }

        (config, matched)
    }

    /// 写入单个键；返回是否认得它（诊断用）。
    pub fn apply(&mut self, section: &str, key: &str, value: &str) -> bool {
        // 先把行尾注释切掉：`0.7 ; global volume`
        let value = value.split(';').next().unwrap_or("").trim();
        let key = key.trim().to_ascii_uppercase();
        let number = value.parse::<f32>().ok();

        match (section, key.as_str()) {
            ("SKIDS", "ENTRY_POINT") => set(&mut self.skid_entry_point, number),
            ("SKIDS", "MIX_VOLUME") => set(&mut self.skid_mix_volume, number),
            ("SKIDS", "PITCH_BASE") => set(&mut self.skid_pitch_base, number),
            ("SKIDS", "PITCH_GAIN") => set(&mut self.skid_pitch_gain, number),

            ("WIND", "SPEED_GAIN_0") => set(&mut self.wind_speed_gain_0, number),
            ("WIND", "SPEED_GAIN_1") => set(&mut self.wind_speed_gain_1, number),
            ("WIND", "VOLUME_GAIN") => set(&mut self.wind_volume_gain, number),
            ("WIND", "PITCH_REFERENCE") => set(&mut self.wind_pitch_reference, number),
            ("WIND", "PITCH_GAIN") => set(&mut self.wind_pitch_gain, number),

            ("TYRE_ROLLING", "SPEED_GAIN_0") => set(&mut self.tyre_speed_gain_0, number),
            ("TYRE_ROLLING", "SPEED_GAIN_1") => set(&mut self.tyre_speed_gain_1, number),
            ("TYRE_ROLLING", "VOLUME_GAIN") => set(&mut self.tyre_volume_gain, number),
            ("TYRE_ROLLING", "PITCH_REFERENCE") => set(&mut self.tyre_pitch_reference, number),
            ("TYRE_ROLLING", "PITCH_GAIN") => set(&mut self.tyre_pitch_gain, number),

            ("BACKFIRE", "MAXGAS") => set(&mut self.backfire_max_gas, number),
            ("BACKFIRE", "MINRPM") => set(&mut self.backfire_min_rpm, number),
            ("BACKFIRE", "MAXRPM") => set(&mut self.backfire_max_rpm, number),
            ("BACKFIRE", "TRIGGERGAS") => set(&mut self.backfire_trigger_gas, number),
            ("BACKFIRE", "VOLUME_IN") => set(&mut self.backfire_volume_in, number),
            ("BACKFIRE", "VOLUME_OUT") => set(&mut self.backfire_volume_out, number),

            ("BODY_WORK", "MIN") => set(&mut self.bodywork_min, number),
            ("BODY_WORK", "GAIN") => set(&mut self.bodywork_gain, number),

            ("GEAR_EXT", "DISTANCE_SCALE") => set(&mut self.gear_distance_scale, number),
            ("ENGINE", "POSITION") => {
                self.engine_position = if value.eq_ignore_ascii_case("front") {
                    EnginePosition::Front
                } else {
                    EnginePosition::Rear
                };
                true
            }
            _ => false,
        }
    }


    /// 风噪音量（速度 m/s）。官方：`gain0·v + gain1·v²`，上限 `VOLUME_GAIN`。
    pub fn wind_volume(&self, speed_ms: f32) -> f32 {
        let v = speed_ms.max(0.0);
        (self.wind_speed_gain_0 * v + self.wind_speed_gain_1 * v * v).min(self.wind_volume_gain)
    }

    /// 胎噪音量（速度 m/s），同上。
    pub fn tyre_volume(&self, speed_ms: f32) -> f32 {
        let v = speed_ms.max(0.0);
        (self.tyre_speed_gain_0 * v + self.tyre_speed_gain_1 * v * v).min(self.tyre_volume_gain)
    }

    /// 速度带来的变调：`1 + gain × (v/ref − 1)`，`ref` 以下按比例降。
    pub fn speed_pitch(&self, speed_ms: f32, reference: f32, gain: f32) -> f32 {
        if reference <= 0.0 {
            return 1.0;
        }
        (1.0 + gain * (speed_ms.max(0.0) / reference - 1.0)).clamp(0.5, 2.0)
    }
}

/// 解出来的字节像不像文本。
///
/// 错误 key 解出的内容里替换字符（U+FFFD）与控制字符会占很大比例；GBK 注释只会
/// 产生少量替换字符（M4 GT3 的 `sounds.ini` 就是 GBK）。阈值 5%。
fn looks_like_text(text: &str) -> bool {
    let total = text.chars().count().max(1);
    let bad = text
        .chars()
        .filter(|c| *c == '\u{FFFD}' || (c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
        .count();
    bad * 20 <= total
}

/// 只接受有限值，其它（空、`nan`、文本）一律忽略。
fn set(slot: &mut f32, value: Option<f32>) -> bool {
    match value {
        Some(value) if value.is_finite() => {
            *slot = value;
            true
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::{EnginePosition, EngineView, SoundConfig};

    #[test]
    fn engine_ini_reads_the_turbo_max_boost() {
        let mut config = SoundConfig::default();
        let applied = config.apply_engine_ini("[TURBO_0]\nMAX_BOOST=1.8\n", EngineView::Exterior);
        assert_eq!(applied, 1);
        assert!((config.engine.max_boost_bar - 1.8).abs() < 1e-6);

        // 双涡轮写两段；取最大的那一段当满量程。
        let mut config = SoundConfig::default();
        config.apply_engine_ini(
            "[TURBO_0]\nMAX_BOOST=0.8\n[TURBO_1]\nMAX_BOOST=2.2\n",
            EngineView::Exterior,
        );
        assert!((config.engine.max_boost_bar - 2.2).abs() < 1e-6);

        // 车模没写就是 0，调用方退回经验值。
        let mut config = SoundConfig::default();
        config.apply_engine_ini("[HEADER]\nMIX_VOLUME=1\n", EngineView::Exterior);
        assert_eq!(config.engine.max_boost_bar, 0.0);
    }

    /// 官方开发车 `sounds.ini` 的关键行（真实文件，去掉了注释）。
    const FA01: &str = "\
[SKIDS]
ENTRY_POINT=0.45
MIX_VOLUME=0.7
PITCH_BASE=0.43
PITCH_GAIN=0.12

[WIND]
SPEED_GAIN_0=0.0005
SPEED_GAIN_1=0.0002
VOLUME_GAIN=0.95
PITCH_REFERENCE=30
PITCH_GAIN=0.3

[TYRE_ROLLING]
SPEED_GAIN_0=0.0
SPEED_GAIN_1=0.0002
VOLUME_GAIN=0.6
PITCH_REFERENCE=45
PITCH_GAIN=0.2

[BACKFIRE]
MAXGAS=0.4
MINRPM=3500
MAXRPM=15000
TRIGGERGAS=0.8
VOLUME_IN=1.0
VOLUME_OUT=0.5
VOLUME_SCALE_OUT=6

[BODY_WORK]
MIN=0.2
GAIN=1

[GEAR_EXT]
DISTANCE_SCALE=7

[ENGINE]
POSITION=rear
";

    #[test]
    fn parses_the_official_dev_car_file() {
        let config = SoundConfig::from_ini(FA01);
        let default = SoundConfig::default();
        assert_eq!(config, default, "官方默认值应与内置默认一致");
        assert_eq!(config.engine_position, EnginePosition::Rear);
    }

    #[test]
    fn overrides_only_touch_known_keys() {
        let config = SoundConfig::from_ini(
            "[BACKFIRE]\nMINRPM=4200\t; 高转才回火\nMAXGAS = 0.25\nUNKNOWN=1\n[WHAT]\nX=1\n",
        );
        assert_eq!(config.backfire_min_rpm, 4200.0);
        assert_eq!(config.backfire_max_gas, 0.25);
        // 其余保持默认。
        assert_eq!(config.backfire_trigger_gas, 0.8);
        assert_eq!(config.wind_volume_gain, 0.95);
    }

    #[test]
    fn speed_curves_match_the_official_numbers() {
        let config = SoundConfig::default();
        // 200 km/h ≈ 55.6 m/s -> 0.0005*55.6 + 0.0002*55.6² ≈ 0.645
        let wind = config.wind_volume(55.6);
        assert!((wind - 0.645).abs() < 0.01, "wind={wind}");
        // 胎噪在 55.6 m/s 已经到上限 0.6
        assert!((config.tyre_volume(55.6) - 0.6).abs() < 1e-3);
        // 静止时都归零
        assert_eq!(config.wind_volume(0.0), 0.0);
        // 变调：参考速度处 = 1.0
        assert!((config.speed_pitch(30.0, 30.0, 0.3) - 1.0).abs() < 1e-5);
        assert!(config.speed_pitch(60.0, 30.0, 0.3) > 1.2);
    }

    #[test]
    #[ignore = "needs .cache/ac/devcar (official SDK dev car)"]
    fn reads_the_official_engine_ini() {
        let config = SoundConfig::for_car_dir("../.cache/ac/devcar");
        // 官方 `engine.ini` 车外 500 / 1.0，`engineINT.ini` 车内 400 / 0.75。
        assert_eq!(config.engine.crossfade_exterior, 500.0);
        assert_eq!(config.engine.crossfade_cockpit, 400.0);
        assert_eq!(config.engine.mix_volume_exterior, 1.0);
        assert_eq!(config.engine.mix_volume_cockpit, 0.75);
        assert_eq!(config.engine.pedal_gamma, 0.5);
        assert_eq!(config.engine.coast_gamma, 1.1);
        // `DISTANCE_SCALE=6 // VOLUME SCALING WITH DISTANCE` 的行尾注释要能处理。
        assert_eq!(config.engine.distance_scale, 6.0);
    }

    #[test]
    #[ignore = "needs mods/trr_porsche_992_gt3r"]
    fn reads_the_packed_sounds_ini_of_a_real_car() {
        let config = SoundConfig::for_car_dir("../mods/trr_porsche_992_gt3r");
        // 992 的 data 是 data.acd，能读到就说明解密链通了；读不到会退回默认值。
        assert_eq!(config.engine_position, super::EnginePosition::Rear);
        assert!(config.backfire_min_rpm >= 1000.0);
    }

    #[test]
    fn single_section_file_is_still_used() {
        // M4 GT3：整份 `sounds.ini` 只有一个 `[ENGINE] POSITION=front`。
        let (config, matched) = SoundConfig::from_ini_scored("[ENGINE]\nPOSITION=front\n");
        assert_eq!(matched, 1);
        assert!(matched >= super::MIN_RECOGNISED_KEYS);
        assert_eq!(config.engine_position, super::EnginePosition::Front);
        assert!(super::looks_like_text("[ENGINE]\nPOSITION=front\n"));
    }

    #[test]
    fn garbled_acd_is_not_used_as_config() {
        // 错误 key 解出的真实字节形态：随机字节经 lossy 解码后满是替换字符与控制字符。
        let bytes: Vec<u8> = (0u32..256).map(|i| (i.wrapping_mul(37) + 11) as u8).collect();
        let garbage = String::from_utf8_lossy(&bytes).into_owned();
        let (config, matched) = SoundConfig::from_ini_scored(&garbage);
        assert_eq!(matched, 0, "乱码不应该认出任何键");
        assert_eq!(config, SoundConfig::default(), "认不出键就保持默认值");
        assert!(!super::looks_like_text(&garbage), "乱码不应该通过文本校验");

        // 正常文件轻松过阈值。
        let (_, matched) = SoundConfig::from_ini_scored(FA01);
        assert!(matched >= super::MIN_RECOGNISED_KEYS);
    }

    #[test]
    fn engine_ini_is_split_by_view() {
        let mut config = SoundConfig::default();

        // 车外：500 / 1.0；行尾 `//` 注释要能吃掉。
        let exterior = "\
[HEADER]
MIX_VOLUME=1
CROSSFADE_RANGE=500
COCKPIT_OCCLUSION=0.65
DISTANCE_SCALE=6 // VOLUME SCALING WITH DISTANCE

[PEDAL_MIX]
GAMMA=0.5 ; gas mix
COAST_GAMMA=1.1
";
        assert_eq!(config.apply_engine_ini(exterior, super::EngineView::Exterior), 6);
        assert_eq!(config.engine.crossfade_exterior, 500.0);
        assert_eq!(config.engine.mix_volume_exterior, 1.0);

        // 车内：400 / 0.75，不能覆盖车外那一套。
        let cockpit = "\
[HEADER]
MIX_VOLUME=0.75
CROSSFADE_RANGE=400

[PEDAL_MIX]
GAMMA=0.5
";
        assert_eq!(config.apply_engine_ini(cockpit, super::EngineView::Cockpit), 3);
        assert_eq!(config.engine.crossfade_cockpit, 400.0);
        assert_eq!(config.engine.mix_volume_cockpit, 0.75);
        assert_eq!(config.engine.crossfade_exterior, 500.0);
        assert_eq!(config.engine.mix_volume_exterior, 1.0);

        // 交叉宽度与电平按视角取。
        assert_eq!(config.engine.crossfade(false), 500.0);
        assert_eq!(config.engine.crossfade(true), 400.0);
        assert_eq!(config.engine.mix_volume(false), 1.0);
        assert_eq!(config.engine.mix_volume(true), 0.75);
        // `CROSSFADE_RANGE=0` 按官方注释退回 500。
        config.engine.crossfade_exterior = 0.0;
        assert_eq!(config.engine.crossfade(false), 500.0);
    }

    #[test]
    fn front_engine_is_recognised() {
        let config = SoundConfig::from_ini("[ENGINE]\nPOSITION=FRONT\n");
        assert_eq!(config.engine_position, EnginePosition::Front);
    }
}
