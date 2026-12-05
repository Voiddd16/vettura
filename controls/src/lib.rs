//! 驾驶员接口的规范语义层（**双向**）：控制帧、轴整形、设备 profile 与力/触觉反馈路由。
//!
//! 纯 Rust，不依赖 Godot、不依赖任何平台 API，所以全部手感逻辑都能在 headless 下
//! `cargo test`。它只回答三件事：
//!
//! 1. **一帧控制长什么样**（[`ControlFrame`]）——GDScript、physics、world、AI、
//!    回放、遥测都吃这一份，符号与单位写在类型上，而不是散在注释里；
//! 2. **原始轴怎么变成语义**（[`shaping`] + [`profile`] + [`aggregate`]）——
//!    死区/曲线/饱和/反转/分裂轴、设备匹配、多设备合并规则；
//! 3. **反馈怎么算、往哪发**（[`feedback`]）——齿条扭矩 + 七轨触觉 + 扭矩预算，
//!    下发目标由 [`feedback::TactileSink`] 插槽决定。
//!
//! 三件事都不回答"设备是谁"：设备发现属于平台层（GDScript 侧或原生后端），
//! 这里只吃 [`aggregate::RawSample`]。
//!
//! # 写死的约定（改之前先看测试）
//!
//! - `steering` 正值 = **左**（与 `physics::Controls`、AC 数据一致）；
//! - `throttle`/`brake`/`clutch` 都在 `0..=1`，**倒车靠 [`ShiftIntent`] 与油门方向
//!   表达，不用负油门**；
//! - 离散意图（换挡）是**边沿**：同一 tick 多个设备按了也只生效一次；
//! - 反馈里 `|FFB + LFE| <= 设备上限`，由 [`TorqueBudget`] 保证；失联/暂停必须
//!   `release()` 回中。
//!
//! # 后续接 Wheel LFE 的空间在哪
//!
//! 七轨触觉（[`TactileChannels`]）是**语义**，不是传输方式。同一个 `tactile`
//! 可以内联进扭矩（任何一台有 FFB 的轮）、投成手柄双马达、或走厂商私有通道
//! （TrueForce / FullForce / WLFE）。厂商实现只需要实现一个 [`feedback::TactileSink`]
//! 并注册进 [`feedback::SinkRegistry`]，其余代码不动。

pub mod aggregate;
pub mod control;
pub mod feedback;
pub mod profile;
pub mod shaping;

pub use aggregate::{Aggregator, DeviceInfo, RawSample};
pub use control::{ControlFrame, ControlSource, ErsMode, ShiftIntent};
pub use feedback::{
    CAP_FFB, CAP_FFB_HIGH_RATE, CAP_RUMBLE, CAP_TACTILE_VENDOR, FeedbackFrame, NullSink,
    RumbleCommand, SinkRegistry, TactileChannels, TactileGains, TactileSink, TorqueBudget,
    TorqueCommand,
};
pub use profile::{
    Action, Binding, Channel, DeviceMatch, Profile, ProfileError, ProfileOrigin, ProfileSet,
    ShiftMode, SplitAxis,
};
pub use shaping::AxisShape;
