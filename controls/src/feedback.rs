//! 反馈：齿条扭矩、七轨触觉、扭矩预算，以及"往哪发"的插槽。
//!
//! 这一层的职责边界很明确：**只算，不发**。发给谁由 [`TactileSink`] 决定，所以
//! 同一份 `FeedbackFrame` 可以：
//!
//! - 内联进扭矩（任何一台有 FFB 的轮，零厂商依赖）；
//! - 投成手柄双马达 / 手机震动（[`RumbleCommand`]）；
//! - 走厂商私有通道（TrueForce / FullForce / iRacing Wheel LFE / 360 Hz）——
//!   实现一个 [`TactileSink`]，能力位带上 [`CAP_TACTILE_VENDOR`]，注册进
//!   [`SinkRegistry`] 即可，上层代码一行不改。
//!
//! 七轨触觉的语义抄的是 iRacing Wheel LFE 的那一套（轮滑移、换挡、车身冲击、
//! 转速限制、路肩、发动机、路面纹理），因为玩家对这套分项的直觉已经形成；
//! 但**内容从我们的物理合成**，不抓音频——抓音频要 17–33 ms，还会被采样率吃掉高频。
//!
//! # 共享执行器的硬约束
//!
//! FFB 与 LFE 抢同一个电机，所以 [`TorqueBudget`] 先算"还剩多少扭矩"，触觉只能
//! 在剩余空间里发声，且 `|FFB + LFE| <= 上限`。不做这件事的后果不是"手感差"，
//! 是**直驱轮会超出玩家设定**——属于安全问题，不只是调校问题。

use serde::{Deserialize, Serialize};

use crate::control::finite_or;

/// 触觉通道数量。
pub const LANE_COUNT: usize = 7;

/// 七轨触觉。全部 `0..=1`。
///
/// 顺序与设置页滑杆顺序一致，`lane(index)` 用的就是这个顺序。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct TactileChannels {
    /// 轮胎打滑（最有信息量的一轨，iRacing 也给最高权重）。
    pub slip: f32,
    /// 换挡冲击（离散、短促）。
    pub gear: f32,
    /// 车身冲击：路肩硬碰、碰撞、落地。
    pub impact: f32,
    /// 撞转速限制器。
    pub limiter: f32,
    /// 路肩/锯齿带的连续颗粒。
    pub kerb: f32,
    /// 发动机振动（转速相关，连续）。
    pub engine: f32,
    /// 路面纹理（灰最细，iRacing 降得最多）。
    pub texture: f32,
}

impl TactileChannels {
    /// 通道名，顺序与字段一致。设置页与日志用。
    pub const NAMES: [&'static str; LANE_COUNT] =
        ["slip", "gear", "impact", "limiter", "kerb", "engine", "texture"];

    /// 按序号读。
    pub fn lane(&self, index: usize) -> f32 {
        match index {
            0 => self.slip,
            1 => self.gear,
            2 => self.impact,
            3 => self.limiter,
            4 => self.kerb,
            5 => self.engine,
            6 => self.texture,
            _ => 0.0,
        }
    }

    /// 按序号写。
    pub fn set_lane(&mut self, index: usize, value: f32) {
        let value = finite_or(value, 0.0).clamp(0.0, 1.0);
        match index {
            0 => self.slip = value,
            1 => self.gear = value,
            2 => self.impact = value,
            3 => self.limiter = value,
            4 => self.kerb = value,
            5 => self.engine = value,
            6 => self.texture = value,
            _ => {}
        }
    }

    /// 全部夹进 `0..=1`，NaN 归零。
    pub fn clamped(self) -> Self {
        let mut out = Self::default();
        for index in 0..LANE_COUNT {
            out.set_lane(index, self.lane(index));
        }
        out
    }

    /// 按玩家滑杆加权后的总强度（饱和式混音，结果 `0..=1`）。
    ///
    /// 用"求和后饱和"而不是平均：七轨同时响时应该更强烈，但不能超过上限。
    pub fn weighted(&self, gains: &TactileGains) -> f32 {
        let gains = gains.clamped();
        let mut sum = 0.0;
        for (index, gain) in gains.lanes.iter().enumerate() {
            sum += self.lane(index).clamp(0.0, 1.0) * gain;
        }
        (sum * gains.master).clamp(0.0, 1.0)
    }

    /// 是否完全没有振动（可以跳过下发，省一次 USB 报文）。
    pub fn is_silent(&self) -> bool {
        (0..LANE_COUNT).all(|index| self.lane(index) <= 0.0)
    }
}

/// 玩家对七轨的偏好。设置页每轨一根滑杆 + 一个总强度。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TactileGains {
    /// 总强度，`0..=1`。
    pub master: f32,
    /// 每轨权重，`0..=1`。
    pub lanes: [f32; LANE_COUNT],
}

impl Default for TactileGains {
    fn default() -> Self {
        Self {
            master: 1.0,
            lanes: [1.0; LANE_COUNT],
        }
    }
}

impl TactileGains {
    /// 全部夹紧；NaN 归 0。
    pub fn clamped(self) -> Self {
        let mut lanes = [0.0; LANE_COUNT];
        for (index, value) in self.lanes.iter().enumerate() {
            lanes[index] = finite_or(*value, 0.0).clamp(0.0, 1.0);
        }
        Self {
            master: finite_or(self.master, 0.0).clamp(0.0, 1.0),
            lanes,
        }
    }

    /// 只留一轨（"只想感受滑移"这类预设）。
    pub fn only(index: usize) -> Self {
        let mut gains = Self::default();
        for (lane, gain) in gains.lanes.iter_mut().enumerate() {
            *gain = if lane == index { 1.0 } else { 0.0 };
        }
        gains
    }
}

/// 扭矩预算：FFB 与 LFE 共享一个执行器，这个结构就是"分配规则"。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TorqueBudget {
    /// 归一化上限（后端再乘设备量程，如 25 Nm）。`0..=1`。
    pub max: f32,
    /// 触觉最多能占用剩余空间的比例，`0..=1`。
    pub tactile_share: f32,
}

impl Default for TorqueBudget {
    fn default() -> Self {
        Self {
            max: 1.0,
            tactile_share: 0.25,
        }
    }
}

impl TorqueBudget {
    pub fn new(max: f32, tactile_share: f32) -> Self {
        Self {
            max,
            tactile_share,
        }
        .sanitized()
    }

    /// 夹进合法范围。
    pub fn sanitized(self) -> Self {
        Self {
            max: finite_or(self.max, 1.0).clamp(0.0, 1.0),
            tactile_share: finite_or(self.tactile_share, 0.0).clamp(0.0, 1.0),
        }
    }
}

/// 下发到设备的扭矩指令。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TorqueCommand {
    /// 最终扭矩，`-max..=max`。方向与 FFB 一致（正 = 向左拽）。
    pub torque: f32,
    /// 其中有多少是内联进来的触觉（诊断/调试用，不参与下发）。
    pub inline_tactile: f32,
}

impl TorqueCommand {
    /// 是否等于"松手"。
    pub fn is_neutral(&self) -> bool {
        self.torque.abs() < 1.0e-6 && self.inline_tactile.abs() < 1.0e-6
    }
}

/// 手柄/手机的强度包络：双马达，`0..=1`。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct RumbleCommand {
    /// 低频马达（重）。
    pub low: f32,
    /// 高频马达（轻）。
    pub high: f32,
}

impl RumbleCommand {
    pub fn clamped(self) -> Self {
        Self {
            low: finite_or(self.low, 0.0).clamp(0.0, 1.0),
            high: finite_or(self.high, 0.0).clamp(0.0, 1.0),
        }
    }
}

/// 一帧反馈。语义完整、传输无关。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FeedbackFrame {
    /// 齿条扭矩（= 方向盘扭矩），`-1..=1` 归一，后端按设备量程缩放。
    pub rack_torque: f32,
    /// 七轨触觉。
    pub tactile: TactileChannels,
    /// 手柄/手机的强度包络。
    pub rumble: RumbleCommand,
    /// 扭矩预算。
    pub budget: TorqueBudget,
    /// 失联/暂停/退出：为真时设备必须回中，不做任何振动。
    pub deadman: bool,
}

impl Default for FeedbackFrame {
    fn default() -> Self {
        Self {
            rack_torque: 0.0,
            tactile: TactileChannels::default(),
            rumble: RumbleCommand::default(),
            budget: TorqueBudget::default(),
            deadman: false,
        }
    }
}

impl FeedbackFrame {
    /// 静止帧（车停着、没打火）。不是 deadman。
    pub fn silent() -> Self {
        Self::default()
    }

    /// 失联帧：调用方应立刻 `release()`。
    pub fn dead() -> Self {
        Self {
            deadman: true,
            ..Self::default()
        }
    }

    /// 这一帧真正该下发的 rumble。
    ///
    /// `deadman` 时必须是 0：失联、暂停、崩溃的情况下让手柄/手机继续震，是把
    /// "设备还在被控制"这条信息说反了。
    pub fn rumble_command(&self) -> RumbleCommand {
        if self.deadman {
            RumbleCommand::default()
        } else {
            self.rumble.clamped()
        }
    }

    /// 合成最终扭矩指令：FFB 夹进上限，触觉只吃剩余空间。
    ///
    /// 方向取 FFB 的符号：触觉是叠加在"手上正在感受的力"上的抖动，反向叠加会
    /// 让轮子突然松一下，那是"打手"而不是"路感"。
    pub fn compose(&self, gains: &TactileGains) -> TorqueCommand {
        if self.deadman {
            return TorqueCommand::default();
        }

        let budget = self.budget.sanitized();
        let ffb = finite_or(self.rack_torque, 0.0).clamp(-budget.max, budget.max);
        let tactile = self.tactile.clamped().weighted(gains);

        let headroom = (budget.max - ffb.abs()).max(0.0);
        let inline = (tactile * budget.tactile_share * budget.max).min(headroom);
        let direction = if ffb < 0.0 { -1.0 } else { 1.0 };
        let torque = (ffb + direction * inline).clamp(-budget.max, budget.max);

        TorqueCommand {
            torque,
            inline_tactile: inline,
        }
    }
}

// ------------------------------------------------------------ 能力位与插槽

/// 能输出标准力反馈（恒力/阻尼/弹簧）。
pub const CAP_FFB: u32 = 1 << 0;
/// 支持高更新率直推（厂商 360 Hz 模式一类）。
pub const CAP_FFB_HIGH_RATE: u32 = 1 << 1;
/// 支持厂商私有触觉通道（TrueForce / FullForce / Wheel LFE）。
pub const CAP_TACTILE_VENDOR: u32 = 1 << 2;
/// 支持 rumble（手柄双马达 / 手机振动器）。
pub const CAP_RUMBLE: u32 = 1 << 3;

/// 反馈出口。
///
/// 实现者只负责"把这一帧交出去"，不做合成、不做限幅——那些已经在
/// [`FeedbackFrame::compose`] 里做完了。这样厂商后端不可能各自发明一套限幅规则。
///
/// # 接 Wheel LFE 要做什么
///
/// 1. 实现本 trait，`capabilities()` 返回 [`CAP_TACTILE_VENDOR`]（有 FFB 再加
///    [`CAP_FFB`]）；
/// 2. `submit` 里把 [`FeedbackFrame::tactile`] 的七轨编成厂商报文（私有 HID 输出）；
/// 3. `release` 里发"扭矩归零"报文（直驱轮不回中会伤人）；
/// 4. 注册进 [`SinkRegistry`]，把设备设成主设备。
pub trait TactileSink {
    /// 这个后端具备的能力位。
    fn capabilities(&self) -> u32;

    /// 下发一帧。`command` 是已经合成/限幅过的扭矩，`frame` 供厂商通道取七轨与 rumble。
    fn submit(&mut self, command: &TorqueCommand, frame: &FeedbackFrame);

    /// 释放：扭矩归零、停止振动。失联、暂停、退出、切场景都必须调。
    fn release(&mut self) {}
}

/// 什么都不做的出口。桌面无设备、或测试环境用它，保证调用方不必到处判空。
#[derive(Debug, Clone, Copy, Default)]
pub struct NullSink;

impl TactileSink for NullSink {
    fn capabilities(&self) -> u32 {
        0
    }

    fn submit(&mut self, _command: &TorqueCommand, _frame: &FeedbackFrame) {}
}

/// 按设备挂载的出口表。
///
/// 分派规则：优先"主控制器"那台；没有就选能力位最多的那台。只有一个出口会收到
/// 这一帧——两个设备一起抖是明确的坏体验（手机 + 手柄同时震）。
#[derive(Default)]
pub struct SinkRegistry {
    slots: Vec<(u32, Box<dyn TactileSink>)>,
    primary: Option<u32>,
}

impl std::fmt::Debug for SinkRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SinkRegistry")
            .field("devices", &self.slots.len())
            .field("primary", &self.primary)
            .finish()
    }
}

impl SinkRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// 挂载/替换一台设备的出口。
    pub fn register(&mut self, device: u32, sink: Box<dyn TactileSink>) {
        if let Some(slot) = self.slots.iter_mut().find(|(id, _)| *id == device) {
            let mut old = std::mem::replace(&mut slot.1, sink);
            old.release();
            return;
        }
        self.slots.push((device, sink));
    }

    /// 卸载并释放（拔线、关设备、切场景）。
    pub fn unregister(&mut self, device: u32) {
        if let Some(index) = self.slots.iter().position(|(id, _)| *id == device) {
            let (_, mut sink) = self.slots.remove(index);
            sink.release();
        }
        if self.primary == Some(device) {
            self.primary = None;
        }
    }

    /// 指定主设备（通常跟 [`crate::Aggregator::primary`] 同步）。
    pub fn set_primary(&mut self, device: Option<u32>) {
        self.primary = device;
    }

    /// 已挂载的出口数量。
    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// 某台设备的能力位。
    pub fn capabilities(&self, device: u32) -> Option<u32> {
        self.slots
            .iter()
            .find(|(id, _)| *id == device)
            .map(|(_, sink)| sink.capabilities())
    }

    /// 当前会收到反馈的那台设备。
    pub fn active(&self) -> Option<u32> {
        self.pick().map(|(device, _)| *device)
    }

    /// 分发这一帧。`deadman` 时只发 `release`，绝不发扭矩。
    pub fn route(&mut self, frame: &FeedbackFrame, gains: &TactileGains) {
        let Some(index) = self.pick_index() else {
            return;
        };
        let sink = &mut self.slots[index].1;
        if frame.deadman {
            sink.release();
            return;
        }
        let command = frame.compose(gains);
        sink.submit(&command, frame);
    }

    /// 全部释放（退出/崩溃保护的最后一道）。
    pub fn release_all(&mut self) {
        for (_, sink) in &mut self.slots {
            sink.release();
        }
    }

    fn pick(&self) -> Option<&(u32, Box<dyn TactileSink>)> {
        self.pick_index().map(|index| &self.slots[index])
    }

    fn pick_index(&self) -> Option<usize> {
        if let Some(primary) = self.primary
            && let Some(index) = self.slots.iter().position(|(id, _)| *id == primary)
        {
            return Some(index);
        }
        // 没有主设备（或主设备没有出口）时，选能力位最多的那个：有 FFB 的轮
        // 优先于只能震的手柄。
        self.slots
            .iter()
            .enumerate()
            .max_by_key(|(_, (_, sink))| sink.capabilities().count_ones())
            .map(|(index, _)| index)
    }
}

impl Drop for SinkRegistry {
    fn drop(&mut self) {
        self.release_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Debug, Default)]
    struct Log {
        submitted: Vec<TorqueCommand>,
        released: usize,
    }

    /// 记录型出口：测试里用它断言"到底发了什么"。
    struct RecordingSink {
        caps: u32,
        log: Arc<Mutex<Log>>,
    }

    impl TactileSink for RecordingSink {
        fn capabilities(&self) -> u32 {
            self.caps
        }

        fn submit(&mut self, command: &TorqueCommand, _frame: &FeedbackFrame) {
            self.log.lock().unwrap().submitted.push(*command);
        }

        fn release(&mut self) {
            self.log.lock().unwrap().released += 1;
        }
    }

    fn sink(caps: u32) -> (Box<dyn TactileSink>, Arc<Mutex<Log>>) {
        let log = Arc::new(Mutex::new(Log::default()));
        (
            Box::new(RecordingSink {
                caps,
                log: Arc::clone(&log),
            }),
            log,
        )
    }

    #[test]
    fn lanes_are_indexable_in_documented_order() {
        let mut channels = TactileChannels::default();
        channels.set_lane(4, 0.7);
        assert_eq!(channels.kerb, 0.7);
        assert_eq!(channels.lane(4), 0.7);
        assert_eq!(TactileChannels::NAMES[4], "kerb");
        // 越界写入被忽略，而不是 panic 或写串。
        channels.set_lane(99, 1.0);
        assert!(!channels.is_silent());
        // NaN 归零。
        channels.set_lane(0, f32::NAN);
        assert_eq!(channels.slip, 0.0);
    }

    #[test]
    fn weighted_mix_saturates_and_respects_gains() {
        let mut channels = TactileChannels::default();
        for index in 0..LANE_COUNT {
            channels.set_lane(index, 1.0);
        }
        assert_eq!(channels.weighted(&TactileGains::default()), 1.0, "七轨全开要饱和在 1");

        // 总强度是乘上去的，但七轨之和会先饱和——所以半强度只在单轨时等于 0.5。
        let only_kerb_half = TactileGains {
            master: 0.5,
            ..TactileGains::only(4)
        };
        assert!((channels.weighted(&only_kerb_half) - 0.5).abs() < 1.0e-6);

        let only_kerb = TactileGains::only(4);
        assert!((channels.weighted(&only_kerb) - 1.0).abs() < 1.0e-6);
        assert_eq!(
            TactileChannels::default().weighted(&TactileGains::default()),
            0.0
        );
    }

    #[test]
    fn compose_never_exceeds_the_budget() {
        let frame = FeedbackFrame {
            rack_torque: 1.0,
            tactile: TactileChannels {
                slip: 1.0,
                ..TactileChannels::default()
            },
            budget: TorqueBudget::new(1.0, 0.5),
            ..FeedbackFrame::default()
        };
        let command = frame.compose(&TactileGains::default());
        assert!(command.torque <= 1.0 + 1.0e-6, "扭矩越界：{}", command.torque);
        assert_eq!(
            command.inline_tactile, 0.0,
            "已经满扭矩时没有剩余空间给触觉"
        );

        // 半扭矩时还有一半空间，触觉按比例进去。
        let frame = FeedbackFrame {
            rack_torque: 0.5,
            tactile: TactileChannels {
                slip: 1.0,
                ..TactileChannels::default()
            },
            budget: TorqueBudget::new(1.0, 1.0),
            ..FeedbackFrame::default()
        };
        let command = frame.compose(&TactileGains::default());
        assert!((command.torque - 1.0).abs() < 1.0e-6, "0.5 + 剩余 0.5 = 1.0");
        assert!(command.inline_tactile > 0.0);
    }

    #[test]
    fn tactile_follows_the_ffb_direction() {
        let frame = FeedbackFrame {
            rack_torque: -0.5,
            tactile: TactileChannels {
                slip: 1.0,
                ..TactileChannels::default()
            },
            ..FeedbackFrame::default()
        };
        let command = frame.compose(&TactileGains::default());
        assert!(command.torque < -0.5, "反向扭矩时触觉应加剧方向，而不是抵消");
    }

    #[test]
    fn deadman_is_silent_by_definition() {
        let command = FeedbackFrame::dead().compose(&TactileGains::default());
        assert!(command.is_neutral());
        assert!(
            FeedbackFrame {
                rumble: RumbleCommand {
                    low: 1.0,
                    high: 1.0
                },
                deadman: true,
                ..FeedbackFrame::default()
            }
            .rumble_command()
            .low
                == 0.0,
            "deadman 时震动必须归零"
        );

        let frame = FeedbackFrame {
            rack_torque: 0.8,
            tactile: TactileChannels {
                gear: 1.0,
                ..TactileChannels::default()
            },
            deadman: true,
            ..FeedbackFrame::default()
        };
        assert!(frame.compose(&TactileGains::default()).is_neutral());
    }

    #[test]
    fn budget_and_gains_reject_nonsense() {
        let budget = TorqueBudget::new(f32::NAN, 9.0).sanitized();
        assert_eq!(budget.max, 1.0);
        assert_eq!(budget.tactile_share, 1.0);
        let gains = TactileGains {
            master: f32::INFINITY,
            lanes: [-1.0; LANE_COUNT],
        }
        .clamped();
        assert_eq!(gains.master, 0.0);
        assert_eq!(gains.lanes[0], 0.0);
    }

    #[test]
    fn registry_prefers_the_primary_device() {
        let mut registry = SinkRegistry::new();
        let (wheel, wheel_log) = sink(CAP_FFB | CAP_TACTILE_VENDOR);
        let (pad, pad_log) = sink(CAP_RUMBLE);
        registry.register(1, wheel);
        registry.register(2, pad);
        registry.set_primary(Some(1));

        let frame = FeedbackFrame::default();
        registry.route(&frame, &TactileGains::default());

        assert_eq!(wheel_log.lock().unwrap().submitted.len(), 1);
        assert_eq!(pad_log.lock().unwrap().submitted.len(), 0);
        assert_eq!(registry.active(), Some(1));
    }

    #[test]
    fn registry_falls_back_to_the_most_capable_device() {
        let mut registry = SinkRegistry::new();
        let (pad, _pad_log) = sink(CAP_RUMBLE);
        let (wheel, wheel_log) = sink(CAP_FFB);
        registry.register(1, pad);
        registry.register(2, wheel);
        // 没设主设备。
        registry.route(&FeedbackFrame::default(), &TactileGains::default());
        assert_eq!(wheel_log.lock().unwrap().submitted.len(), 1, "有 FFB 的轮优先");
    }

    #[test]
    fn registry_releases_on_deadman_and_unregister() {
        let mut registry = SinkRegistry::new();
        let (wheel, wheel_log) = sink(CAP_FFB);
        registry.register(1, wheel);
        registry.set_primary(Some(1));

        registry.route(&FeedbackFrame::dead(), &TactileGains::default());
        assert_eq!(wheel_log.lock().unwrap().released, 1);
        assert!(
            wheel_log.lock().unwrap().submitted.is_empty(),
            "deadman 时绝不能下发扭矩"
        );

        registry.unregister(1);
        assert_eq!(wheel_log.lock().unwrap().released, 2, "卸载也要释放");
        assert!(registry.is_empty());
        assert_eq!(registry.active(), None);
    }

    #[test]
    fn replacing_a_sink_releases_the_old_one() {
        let mut registry = SinkRegistry::new();
        let (first, first_log) = sink(CAP_FFB);
        let (second, _) = sink(CAP_FFB);
        registry.register(1, first);
        registry.register(1, second);
        assert_eq!(first_log.lock().unwrap().released, 1);
        assert_eq!(registry.len(), 1);
    }
}
