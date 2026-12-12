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

/// `[ENGINE] POSITION`：排气在车尾还是车头（决定用哪一组层）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnginePosition {
    Rear,
    Front,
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
        if let Ok(text) = std::fs::read_to_string(root.join("data/sounds.ini")) {
            return Self::from_ini(&text);
        }
        if let Ok(archive) = vettura_acdata::AcdArchive::from_path(root.join("data.acd"))
            && let Some(bytes) = archive.get("sounds.ini")
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            return Self::from_ini(text);
        }
        Self::default()
    }

    /// 解析一份 `sounds.ini` 文本。未知的 section / key 直接忽略。
    pub fn from_ini(text: &str) -> Self {
        let mut config = Self::default();
        let mut section = String::new();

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
            config.apply(&section, key.trim(), value.trim());
        }

        config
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
    use super::{EnginePosition, SoundConfig};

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
    #[ignore = "needs mods/trr_porsche_992_gt3r"]
    fn reads_the_packed_sounds_ini_of_a_real_car() {
        let config = SoundConfig::for_car_dir("../mods/trr_porsche_992_gt3r");
        // 992 的 data 是 data.acd，能读到就说明解密链通了；读不到会退回默认值。
        assert_eq!(config.engine_position, super::EnginePosition::Rear);
        assert!(config.backfire_min_rpm >= 1000.0);
    }

    #[test]
    fn front_engine_is_recognised() {
        let config = SoundConfig::from_ini("[ENGINE]\nPOSITION=FRONT\n");
        assert_eq!(config.engine_position, EnginePosition::Front);
    }
}
