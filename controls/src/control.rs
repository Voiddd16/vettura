//! 控制帧：驾驶输入的规范语义。
//!
//! 这里定义的符号与单位就是全项目唯一事实来源。历史上同一件事有四种写法
//! （`physics::Controls`、`world::DriveInput`、遥测的 `ControlsFrame`、
//! `VehicleBody::set_controls` 的七个标量），差异最典型的一处是
//! `DriveInput.throttle` 文档写着 `-1..=1` 表示倒车，而 `From<Controls>` 只搬
//! `0..=1`。本模块把这类分歧收敛掉：
//!
//! - 油门/刹车/离合恒为 `0..=1`；
//! - 倒车是 [`ShiftIntent::Gear`] 与油门方向的组合，不是负油门；
//! - 转向 `-1..=1`，**正值 = 左**。

use glam::Vec2;
use serde::{Deserialize, Serialize};

/// 非有限值（NaN / ±Inf）一律压成 `fallback`，调用方随后再夹范围。
///
/// 手柄断线、驱动抽风、profile 写错都会产生 NaN；一个 NaN 进物理就是整车数值炸掉，
/// 所以所有入口都过这一道，而不是指望下游。
pub(crate) fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() { value } else { fallback }
}

/// 这一帧的输入由谁产生。
///
/// 回放、AI、远端都必须能标记自己：赛会判定（谁在开）、遥测、回放对齐都依赖它，
/// 也避免"AI 的输入被当成玩家输入记进成绩"。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlSource {
    /// 本地玩家。
    #[default]
    Player,
    /// AI 驾驶员（`world::ai`）。
    Ai,
    /// 回放产生的帧。
    Replay,
    /// 远端/网络输入。
    Remote,
    /// 脚本或冒烟测试注入的虚拟设备。
    Virtual,
}

impl ControlSource {
    /// 日志/调试用的短名。
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Ai => "ai",
            Self::Replay => "replay",
            Self::Remote => "remote",
            Self::Virtual => "virtual",
        }
    }

    /// 是否属于"玩家自己开"（只有它该进成绩与力反馈）。
    pub fn is_player(self) -> bool {
        matches!(self, Self::Player | Self::Virtual)
    }
}

/// 换挡意图。
///
/// 序列挡只能用 [`ShiftIntent::Up`] / [`ShiftIntent::Down`]；H 挡直接给目标挡位。
/// 两者共用同一字段，是为了让"换挡"这件事只有一种表达，而不是像现在这样
/// `shift_up` / `shift_down` 两个布尔 + `set_controls` 里根本没有换挡参数。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShiftIntent {
    /// 本帧没有换挡请求。
    #[default]
    None,
    /// 升一挡。
    Up,
    /// 降一挡。
    Down,
    /// 目标挡位：`-1` 倒挡、`0` 空挡、`1..` 前进挡。
    Gear(i8),
}

impl ShiftIntent {
    pub fn is_none(self) -> bool {
        matches!(self, Self::None)
    }
}

/// 混合动力（ERS）请求。
///
/// 与 `physics::spec::ErsMode` 同构。本 crate 不依赖 `physics`（避免反向依赖后
/// 无法给 `physics` 用），下一阶段会把 `physics` 改成 `pub use` 这里的定义，
/// 届时全项目只剩这一个枚举。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErsMode {
    /// 不介入。
    #[default]
    Off,
    /// 按需释放。
    Deploy,
    /// 全力释放（攻击模式）。
    Attack,
    /// 按需回收。
    Harvest,
}

impl ErsMode {
    /// 是否请求电机输出（`Attack` 更强）。
    pub fn deploys(self) -> bool {
        matches!(self, Self::Deploy | Self::Attack)
    }

    /// 是否请求回收。
    pub fn harvests(self) -> bool {
        matches!(self, Self::Harvest)
    }
}

/// 一帧驾驶输入。所有轴都在调用方归一化完毕，含义见模块文档。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ControlFrame {
    /// 油门，`0..=1`。
    pub throttle: f32,
    /// 刹车，`0..=1`。
    pub brake: f32,
    /// 离合，`0..=1`。手柄/键盘可用"自动"，见 `Profile::shift`。
    pub clutch: f32,
    /// 转向，`-1..=1`，**正值 = 左**。
    pub steering: f32,
    /// 手刹（按下即真）。
    pub handbrake: bool,
    /// 换挡意图（本帧边沿）。
    pub shift: ShiftIntent,
    /// 减阻系统请求。
    pub drs: bool,
    /// ABS 请求（驾驶员意愿，不是系统状态）。
    pub abs: bool,
    /// 牵引力控制请求。
    pub tc: bool,
    /// 混合动力模式请求。
    pub ers: ErsMode,
    /// 自由视角（转头的增量目标），`-1..=1`。与转向完全无关。
    pub look: Vec2,
    /// 谁在开。
    pub source: ControlSource,
    /// 物理帧号。回放对齐、远端插值、边沿去重都靠它。
    pub tick: u64,
}

impl Default for ControlFrame {
    fn default() -> Self {
        Self {
            throttle: 0.0,
            brake: 0.0,
            clutch: 0.0,
            steering: 0.0,
            handbrake: false,
            shift: ShiftIntent::None,
            drs: false,
            abs: false,
            tc: false,
            ers: ErsMode::Off,
            look: Vec2::ZERO,
            source: ControlSource::Player,
            tick: 0,
        }
    }
}

impl ControlFrame {
    /// 全零帧（车辆静止、无任何请求）。不会产生 NaN。
    pub fn neutral(tick: u64) -> Self {
        Self {
            tick,
            ..Self::default()
        }
    }

    /// 夹进合法范围，顺便把 NaN 压成 0。所有外部来源进物理前都必须过它。
    pub fn clamped(self) -> Self {
        Self {
            throttle: finite_or(self.throttle, 0.0).clamp(0.0, 1.0),
            brake: finite_or(self.brake, 0.0).clamp(0.0, 1.0),
            clutch: finite_or(self.clutch, 0.0).clamp(0.0, 1.0),
            steering: finite_or(self.steering, 0.0).clamp(-1.0, 1.0),
            look: Vec2::new(
                finite_or(self.look.x, 0.0).clamp(-1.0, 1.0),
                finite_or(self.look.y, 0.0).clamp(-1.0, 1.0),
            ),
            ..self
        }
    }

    /// 是否完全没在动（用于"主控制器"判定和暂停时清零）。
    pub fn is_idle(&self) -> bool {
        self.throttle == 0.0
            && self.brake == 0.0
            && self.clutch == 0.0
            && self.steering == 0.0
            && self.look == Vec2::ZERO
            && !self.handbrake
            && !self.drs
            && self.shift.is_none()
    }

    /// 合并**离散**意图：`other` 里按下的键也算按下（并集）。
    ///
    /// 轴不合并——轴走"主控制器独占"（见 [`crate::Aggregator`]）。逐轴求和会让
    /// 两个设备各自的零点漂移叠加，表现为"车自己往一边跑"。
    pub fn merge_discrete(&mut self, other: &Self) {
        self.handbrake |= other.handbrake;
        self.drs |= other.drs;
        self.abs |= other.abs;
        self.tc |= other.tc;
        if self.shift.is_none() {
            self.shift = other.shift;
        }
        if self.ers == ErsMode::Off {
            self.ers = other.ers;
        }
    }

    /// 把"转向"换算成方向盘转角（弧度），供渲染/HUD 与 FFB 共用。
    ///
    /// `lock_deg` 是方向盘总锁角（AC 车数据常是 900° 或 540°），所以单侧行程是
    /// `lock_deg / 2`。正转向 = 左 = 正角度，与 `WheelSnapshot::steer_angle` 一致。
    pub fn steering_angle_rad(&self, lock_deg: f32) -> f32 {
        let lock = if lock_deg.is_finite() && lock_deg > 0.0 {
            lock_deg
        } else {
            900.0
        };
        self.steering * (lock * 0.5).to_radians()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamps_axes_and_kills_nan() {
        let frame = ControlFrame {
            throttle: 3.0,
            brake: f32::NAN,
            clutch: -1.0,
            steering: -7.0,
            look: Vec2::new(f32::INFINITY, 4.0),
            ..ControlFrame::default()
        }
        .clamped();

        assert_eq!(frame.throttle, 1.0);
        assert_eq!(frame.brake, 0.0, "NaN 必须压成 0，不能留进物理");
        assert_eq!(frame.clutch, 0.0);
        assert_eq!(frame.steering, -1.0);
        assert_eq!(frame.look, Vec2::new(0.0, 1.0));
    }

    #[test]
    fn clamping_is_idempotent_and_keeps_discrete_flags() {
        let frame = ControlFrame {
            throttle: 0.4,
            shift: ShiftIntent::Up,
            handbrake: true,
            ..ControlFrame::default()
        };
        let once = frame.clamped();
        assert_eq!(once.clamped(), once);
        assert_eq!(once.shift, ShiftIntent::Up);
        assert!(once.handbrake);
    }

    #[test]
    fn neutral_frame_is_idle() {
        let frame = ControlFrame::neutral(42);
        assert!(frame.is_idle());
        assert_eq!(frame.tick, 42);
        assert_eq!(frame.source, ControlSource::Player);
    }

    #[test]
    fn discrete_merge_is_a_union() {
        let mut base = ControlFrame {
            handbrake: true,
            ..ControlFrame::default()
        };
        let other = ControlFrame {
            drs: true,
            tc: true,
            shift: ShiftIntent::Down,
            ..ControlFrame::default()
        };
        base.merge_discrete(&other);

        assert!(base.handbrake, "已有的按下不能被合并清掉");
        assert!(base.drs);
        assert!(base.tc);
        assert_eq!(base.shift, ShiftIntent::Down, "空的换挡意图要接受对方的");
    }

    #[test]
    fn discrete_merge_keeps_the_first_shift_intent() {
        let mut base = ControlFrame {
            shift: ShiftIntent::Up,
            ..ControlFrame::default()
        };
        base.merge_discrete(&ControlFrame {
            shift: ShiftIntent::Down,
            ..ControlFrame::default()
        });
        assert_eq!(base.shift, ShiftIntent::Up, "同一 tick 不该被覆盖成第二次换挡");
    }

    #[test]
    fn steering_sign_is_left_positive() {
        let left = ControlFrame {
            steering: 1.0,
            ..ControlFrame::default()
        };
        let right = ControlFrame {
            steering: -1.0,
            ..ControlFrame::default()
        };
        assert!(left.steering_angle_rad(900.0) > 0.0, "正转向 = 左");
        assert!(right.steering_angle_rad(900.0) < 0.0);
        // 单侧行程是锁角的一半：900° 锁角 → 450° = 7.85 rad。
        assert!((left.steering_angle_rad(900.0) - 450.0_f32.to_radians()).abs() < 1.0e-5);
        // 非法锁角退回默认值，不产生 NaN。
        assert!(left.steering_angle_rad(f32::NAN).is_finite());
    }

    #[test]
    fn ers_mode_helpers_match_physics_semantics() {
        assert!(!ErsMode::Off.deploys() && !ErsMode::Off.harvests());
        assert!(ErsMode::Deploy.deploys() && !ErsMode::Deploy.harvests());
        assert!(ErsMode::Attack.deploys());
        assert!(ErsMode::Harvest.harvests() && !ErsMode::Harvest.deploys());
    }
}
