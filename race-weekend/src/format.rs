//! 赛制默认参数：按 `SessionKind` 给一套基线，清单只写覆盖项。
//!
//! 默认值取**现实赛事的 25%**（[`TIME_SCALE`]）：练习 60 min → 15 min，
//! 排位 Q1/Q2/Q3 18/15/12 min → 4.5/3.75/3 min。这是单机游玩的节奏，
//! 内置清单写的是全尺寸值，不受这里影响——只有清单没写时才用这些基线。
//!
//! 圈数不按 25% 硬除：赛道单圈长度差异巨大，固定圈数会让短赛道比赛过长、
//! 长赛道过短。改用 [`laps_for`] 按目标时长反推，并留上下限。
//!
//! 联机时两端必须用同一份清单的显式 `laps`——各算各的会握手对不上。

use serde::{Deserialize, Serialize};
use vettura_race_control::{SessionClass, SessionKind};

/// 现实时长缩短到游玩节奏的比例。改这一个常量就能整体调整。
pub const TIME_SCALE: f64 = 0.25;

/// 一个赛制默认档：时长、圈数、编队圈与起步方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionFormat {
    /// 计时类会话的默认时长，秒；比赛类为 `None`（用 `laps_for`）。
    pub duration_s: Option<u32>,
    /// 默认圈数；计时类为 0。
    pub laps: u32,
    /// 分段会话各段的默认时长，秒（Q1/Q2/Q3）。
    pub segments: &'static [u32],
    /// 默认编队圈数。
    pub formation_laps: u32,
    /// 默认起步方式。
    pub start_mode: StartMode,
}

/// 起步方式。与编队圈正交——"跑不跑编队圈"和"怎么起跑"是两个旋钮。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartMode {
    /// 静止发车，判抢跑。
    Standing,
    /// 动态发车，不判抢跑。
    #[default]
    Rolling,
    /// 从维修区依次放出，不判抢跑。
    PitLane,
}

impl StartMode {
    pub const ALL: &'static [Self] = &[Self::Standing, Self::Rolling, Self::PitLane];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standing => "standing",
            Self::Rolling => "rolling",
            Self::PitLane => "pit_lane",
        }
    }

    /// 是否判抢跑——映射到 `SessionConfig.standing_start`。
    pub fn is_standing(self) -> bool {
        matches!(self, Self::Standing)
    }
}

impl std::str::FromStr for StartMode {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let normalized = text.trim().to_ascii_lowercase().replace('-', "_");
        Self::ALL
            .iter()
            .copied()
            .find(|mode| mode.as_str() == normalized)
            .ok_or_else(|| {
                format!(
                    "未知起步方式 `{text}`；可用：{}",
                    Self::ALL
                        .iter()
                        .map(|mode| mode.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                )
            })
    }
}

/// 练习 15 min；排位 4.5/3.75/3 min；冲刺排位 3/2.5/2 min。
const PRACTICE_S: u32 = 900;
const QUALIFYING_SEGMENTS: &[u32] = &[270, 225, 180];
const SPRINT_QUALIFYING_SEGMENTS: &[u32] = &[180, 150, 120];

/// 按赛制取默认档。
///
/// 19 种赛制先归到四个口径的默认档；同一档里再按具体赛制微调
/// （冲刺排位与常规排位段数相同但时长不同）。
pub fn format_for(kind: SessionKind) -> SessionFormat {
    match kind {
        // ------------------------------------------------------------- 练习
        SessionKind::Practice
        | SessionKind::WarmUp
        | SessionKind::Shakedown
        | SessionKind::PreQualifying => SessionFormat {
            duration_s: Some(PRACTICE_S),
            laps: 0,
            segments: &[],
            formation_laps: 0,
            start_mode: StartMode::Rolling,
        },

        // ------------------------------------------------------------- 排位
        SessionKind::SprintQualifying => SessionFormat {
            duration_s: None,
            laps: 0,
            segments: SPRINT_QUALIFYING_SEGMENTS,
            formation_laps: 0,
            start_mode: StartMode::Rolling,
        },
        SessionKind::Qualifying
        | SessionKind::Hyperpole
        | SessionKind::Superpole
        | SessionKind::Shootout
        | SessionKind::Duel => SessionFormat {
            duration_s: None,
            laps: 0,
            segments: QUALIFYING_SEGMENTS,
            formation_laps: 0,
            start_mode: StartMode::Rolling,
        },

        // ------------------------------------------------------------- 冲刺
        SessionKind::Sprint => SessionFormat {
            duration_s: None,
            laps: 6,
            segments: &[],
            formation_laps: 0,
            start_mode: StartMode::Standing,
        },

        // ------------------------------------------------------------- 比赛
        _ => SessionFormat {
            duration_s: None,
            laps: 0, // 比赛类必须显式写 laps 或由 laps_for 反推
            segments: &[],
            formation_laps: 1,
            start_mode: StartMode::Standing,
        },
    }
}

/// 比赛类的默认圈数下限：少于这个数就没有"比赛"可言。
pub fn min_laps(kind: SessionKind) -> u32 {
    match kind.class() {
        SessionClass::Race => 6,
        SessionClass::Sprint => 4,
        SessionClass::Practice | SessionClass::Qualifying => 0,
    }
}

/// 按目标时长反推圈数。
///
/// `lap_time_s` 是单圈时间：来自 probe 统计或上次练习；没有时用赛道 AI 线
/// 长度除以经验速度估算（调用方负责）。`target_s` 是目标比赛时长。
///
/// 结果 clamp 在 `min_laps(kind)..=max_laps`：`max_laps` 传现实赛事的圈数，
/// 防止估算出的圈数超过原赛制。
pub fn laps_for(kind: SessionKind, lap_time_s: f32, target_s: u32, max_laps: u32) -> u32 {
    let lap = if lap_time_s.is_finite() && lap_time_s > 0.0 {
        lap_time_s
    } else {
        // 没有可信单圈时间时用下限，至少能跑起来。
        return min_laps(kind).max(1);
    };
    let estimate = (f64::from(target_s) / f64::from(lap)).round().max(0.0) as u32;
    estimate.clamp(min_laps(kind).max(1), max_laps.max(min_laps(kind).max(1)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn practice_defaults_to_fifteen_minutes() {
        let format = format_for(SessionKind::Practice);
        assert_eq!(format.duration_s, Some(900));
        assert_eq!(format.formation_laps, 0);
        assert_eq!(format.start_mode, StartMode::Rolling);
    }

    #[test]
    fn qualifying_segments_are_a_quarter_of_the_real_thing() {
        assert_eq!(
            format_for(SessionKind::Qualifying).segments,
            &[270, 225, 180]
        );
        assert_eq!(
            format_for(SessionKind::SprintQualifying).segments,
            &[180, 150, 120]
        );
    }

    #[test]
    fn race_has_one_formation_lap_and_standing_start() {
        let format = format_for(SessionKind::Race);
        assert_eq!(format.formation_laps, 1);
        assert_eq!(format.start_mode, StartMode::Standing);
        assert_eq!(format.laps, 0, "比赛圈数由 laps_for 反推");
    }

    #[test]
    fn start_mode_parses_and_rejects_unknown() {
        assert_eq!(
            "standing".parse::<StartMode>().unwrap(),
            StartMode::Standing
        );
        assert_eq!("pit-lane".parse::<StartMode>().unwrap(), StartMode::PitLane);
        assert!("jet".parse::<StartMode>().is_err());
        assert!(StartMode::Standing.is_standing());
        assert!(!StartMode::Rolling.is_standing());
    }

    #[test]
    fn laps_for_respects_target_and_floor() {
        // 90 s/圈、目标 1350 s → 15 圈。
        assert_eq!(laps_for(SessionKind::Race, 90.0, 1350, 57), 15);
        // 长赛道：180 s/圈 → 7~8 圈，仍不低于下限。
        assert!(laps_for(SessionKind::Race, 180.0, 1350, 57) >= 6);
        // 没有可信单圈时间时用下限。
        assert_eq!(laps_for(SessionKind::Race, f32::NAN, 1350, 57), 6);
        // 上限不能超过现实圈数。
        assert_eq!(laps_for(SessionKind::Race, 10.0, 1350, 20), 20);
        // 冲刺下限是 4。
        assert_eq!(laps_for(SessionKind::Sprint, f32::NAN, 600, 19), 4);
    }

    #[test]
    fn time_scale_is_a_quarter() {
        assert_eq!(TIME_SCALE, 0.25);
        assert_eq!((3600.0 * TIME_SCALE) as u32, PRACTICE_S);
    }
}
