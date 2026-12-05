//! 单轴整形：原始值 → 归一值。
//!
//! 这里的每一个参数都来自"手感"而不是"物理"：死区防抖、曲线给低速段更多行程、
//! 饱和让某些车转向更柔和。以前它们散在 `game_input.gd` 的常量里，手柄摇杆和
//! 900° 方向盘共用同一组，方向盘打一点就满舵。现在它们属于 **profile**，
//! 每个设备一份。

use serde::{Deserialize, Serialize};

use crate::control::finite_or;

/// 单轴整形参数。
///
/// 读取顺序（就是 [`Self::shaped`] 的计算顺序，测试逐条钉住）：
/// 归一 → 反转 → 死区 → 曲线 → 饱和。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AxisShape {
    /// 原始最小值（`normalized` 用）。
    pub min: f32,
    /// 原始中位。不等于 `(min + max) / 2` 时按两侧分别归一。
    pub center: f32,
    /// 原始最大值。
    pub max: f32,
    /// 中位附近的死区，按**半行程**算，`0..=0.8`。
    pub deadzone: f32,
    /// 曲线指数。`1.0` 线性；`>1` 中位附近更细腻（方向盘/摇杆的常用设置）。
    pub curve: f32,
    /// 满舵输出的上限，`0.3..=1.0`（AC 的"饱和度"）。
    pub saturation: f32,
    /// 左右/上下反转。
    pub invert: bool,
}

impl Default for AxisShape {
    fn default() -> Self {
        Self {
            min: -1.0,
            center: 0.0,
            max: 1.0,
            deadzone: 0.0,
            curve: 1.0,
            saturation: 1.0,
            invert: false,
        }
    }
}

impl AxisShape {
    /// 线性、无死区、`-1..=1` 原始量程的默认轴（手柄摇杆的典型情况）。
    pub fn linear() -> Self {
        Self::default()
    }

    /// 按原始量程构造（键盘是 `0..=1`，踏板常是 `0..=1` 或 `-1..=1`）。
    pub fn ranged(min: f32, center: f32, max: f32) -> Self {
        Self {
            min,
            center,
            max,
            ..Self::default()
        }
    }

    /// 带死区的构造，`deadzone` 会夹进合法范围。
    pub fn with_deadzone(mut self, deadzone: f32) -> Self {
        self.deadzone = clamp01(finite_or(deadzone, 0.0)).min(0.8);
        self
    }

    /// 带曲线的构造。
    pub fn with_curve(mut self, curve: f32) -> Self {
        self.curve = finite_or(curve, 1.0).clamp(0.3, 3.0);
        self
    }

    /// 带饱和的构造。
    pub fn with_saturation(mut self, saturation: f32) -> Self {
        self.saturation = finite_or(saturation, 1.0).clamp(0.0, 1.0);
        self
    }

    /// 反转。
    pub fn inverted(mut self) -> Self {
        self.invert = !self.invert;
        self
    }

    /// 原始值 → 归一值（`-1..=1`），**不做**死区/曲线/饱和。
    ///
    /// 中位两侧分别归一：方向盘与踏板的中位很少正好在量程中点，按整段归一会出现
    /// "往左打一点就满舵、往右要打很多"。
    pub fn normalized(&self, raw: f32) -> f32 {
        let raw = finite_or(raw, self.center);
        let (center, min, max) = (
            finite_or(self.center, 0.0),
            finite_or(self.min, -1.0),
            finite_or(self.max, 1.0),
        );
        let span = if raw >= center {
            max - center
        } else {
            center - min
        };
        if !span.is_finite() || span.abs() < 1.0e-6 {
            return 0.0;
        }
        ((raw - center) / span).clamp(-1.0, 1.0)
    }

    /// 原始值 → 最终归一值：归一 → 反转 → 死区 → 曲线 → 饱和。
    pub fn shaped(&self, raw: f32) -> f32 {
        let mut value = self.normalized(raw);
        if self.invert {
            value = -value;
        }

        let dead = clamp01(finite_or(self.deadzone, 0.0)).min(0.8);
        let magnitude = value.abs();
        if magnitude <= dead {
            return 0.0;
        }
        // 死区之外重新铺满行程，避免"过了死区突然跳一大截"。
        let rescaled = (magnitude - dead) / (1.0 - dead).max(1.0e-3);

        let curve = finite_or(self.curve, 1.0).clamp(0.3, 3.0);
        let curved = if (curve - 1.0).abs() < 1.0e-6 {
            rescaled
        } else {
            rescaled.powf(curve)
        };

        let saturation = clamp01(finite_or(self.saturation, 1.0));
        value.signum() * curved.min(1.0) * saturation
    }

    /// 这一帧原始值相对中位的"动作量"，`0..=1`。用于判断哪个设备是主控制器。
    ///
    /// 单独提供是因为判定不该受死区影响：玩家刚碰一下摇杆（还没出死区）也该
    /// 把控制权抢过来。
    pub fn activity(&self, raw: f32) -> f32 {
        self.normalized(raw).abs()
    }
}

fn clamp01(value: f32) -> f32 {
    value.clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn center_maps_to_zero_and_ends_to_full() {
        let shape = AxisShape::linear();
        assert_eq!(shape.shaped(0.0), 0.0);
        assert_eq!(shape.shaped(1.0), 1.0);
        assert_eq!(shape.shaped(-1.0), -1.0);
        assert_eq!(shape.shaped(9.0), 1.0, "超出量程夹住");
        assert_eq!(shape.shaped(-9.0), -1.0);
    }

    #[test]
    fn asymmetric_center_normalizes_each_side_separately() {
        // 踏板：静止 0.1、踩到底 1.0（常见于廉价踏板）。
        let shape = AxisShape::ranged(0.1, 0.1, 1.0);
        assert_eq!(shape.shaped(0.1), 0.0);
        assert_eq!(shape.shaped(1.0), 1.0);
        assert!((shape.shaped(0.55) - 0.5).abs() < 1.0e-5);
    }

    #[test]
    fn deadzone_is_continuous_and_rescales_the_rest() {
        let shape = AxisShape::linear().with_deadzone(0.1);
        assert_eq!(shape.shaped(0.05), 0.0, "死区内不响应");
        let edge = shape.shaped(0.1005);
        assert!(edge > 0.0 && edge < 0.01, "刚出死区不能跳变：{edge}");
        assert_eq!(shape.shaped(1.0), 1.0, "死区吃掉的行程要补回来");
    }

    #[test]
    fn curve_keeps_sign_and_endpoints() {
        let shape = AxisShape::linear().with_curve(2.0);
        assert_eq!(shape.shaped(0.0), 0.0);
        assert_eq!(shape.shaped(1.0), 1.0);
        assert_eq!(shape.shaped(-1.0), -1.0);
        // >1 的指数让中段更小（更细腻），符号不能变。
        let mid = shape.shaped(0.5);
        assert!(mid > 0.0 && mid < 0.5, "{mid}");
        assert!(shape.shaped(-0.5) < 0.0);
    }

    #[test]
    fn saturation_caps_output_but_never_exceeds_one() {
        let shape = AxisShape::linear().with_saturation(0.6);
        assert!((shape.shaped(1.0) - 0.6).abs() < 1.0e-6);
        assert!((shape.shaped(-1.0) + 0.6).abs() < 1.0e-6);
        let clamped = AxisShape::linear().with_saturation(9.0);
        assert_eq!(clamped.shaped(1.0), 1.0);
    }

    #[test]
    fn invert_flips_sign() {
        let shape = AxisShape::linear().inverted();
        assert_eq!(shape.shaped(1.0), -1.0);
        assert_eq!(shape.shaped(-1.0), 1.0);
    }

    #[test]
    fn nonsense_values_never_produce_nan() {
        let shape = AxisShape::ranged(f32::NAN, 0.0, f32::INFINITY).with_curve(f32::NAN);
        assert!(shape.shaped(0.5).is_finite());
        assert!(shape.shaped(f32::NAN).is_finite());
        // 量程退化（min == center == max）时输出 0 而不是除零。
        let degenerate = AxisShape::ranged(0.5, 0.5, 0.5);
        assert_eq!(degenerate.shaped(0.5), 0.0);
        assert!(degenerate.shaped(0.9).is_finite());
    }

    #[test]
    fn activity_ignores_deadzone() {
        let shape = AxisShape::linear().with_deadzone(0.3);
        assert_eq!(shape.shaped(0.1), 0.0, "死区内整形输出为 0");
        assert!(shape.activity(0.1) > 0.0, "但活动量要能看见，用于抢主控制器");
    }

    #[test]
    fn shaped_is_monotonic() {
        let shape = AxisShape::linear().with_deadzone(0.05);
        let mut last = -2.0;
        for step in 0..=100 {
            let value = shape.shaped(-1.0 + step as f32 * 0.02);
            assert!(value >= last - 1.0e-6, "不单调：{value} < {last}");
            last = value;
        }
    }
}
