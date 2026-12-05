//! 多设备聚合：原始采样 → 一帧 [`ControlFrame`]。
//!
//! 规则只有四条，写死在这里，不留"看情况"：
//!
//! 1. **轴走主控制器独占（last-active-wins）**：只有最近有动作的那台设备贡献轴值。
//!    不做逐轴求和——求和会把两个设备各自的零点漂移叠加起来，表现为"车自己往
//!    一边跑"，这正是 `drive.gd` 里 `touch + tilt` 相加的隐患。
//! 2. **主控制器空闲超时释放**（默认 3 s）：手机倾斜不会永远压着方向盘。
//! 3. **离散意图取并集**：任何设备按下的手刹/DRS/ABS/TC 都算数。
//! 4. **换挡是边沿且同 tick 只算一次**：两个设备同时按换挡不会连升两挡。
//!
//! 设备发现不在这里：平台层把 [`DeviceInfo`] 和 [`RawSample`] 塞进来即可，
//! 所以同一套聚合逻辑能被 GDScript、原生后端、冒烟测试（虚拟设备）复用。

use crate::control::{ControlFrame, ControlSource, ShiftIntent, finite_or};
use crate::profile::{Action, CHANNEL_COUNT, Channel, Profile, ProfileOrigin, ProfileSet};
use glam::Vec2;

/// 单台设备最多多少根轴。固定数组，避免每帧分配。
pub const MAX_AXES: usize = 32;

/// 多久没有动作就交出主控制器（秒）。
pub const DEFAULT_IDLE_TIMEOUT_S: f32 = 3.0;

/// 判定"还有输入"的最小归一幅度（决定会不会超时释放）。
const ACTIVITY_EPS: f32 = 1.0e-3;

/// 判定"有明显变化"的最小幅度（决定能不能抢走控制权）。
///
/// 比 [`ACTIVITY_EPS`] 大：传感器噪声、摇杆回中的零点抖动不该让控制权来回跳。
const CHANGE_EPS: f32 = 2.0e-3;

/// 平台层报告的设备身份。`guid` 应尽量用 SDL/Godot 给的稳定 GUID。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// 平台层的设备索引（Godot 的 joystick id）。只在本次运行内稳定。
    pub id: u32,
    /// 稳定标识，用于按设备记忆 profile。
    pub guid: String,
    /// 面向玩家的名字。
    pub name: String,
    /// USB 厂商号（有则填）。
    pub vid: Option<u16>,
    /// USB 产品号（有则填）。
    pub pid: Option<u16>,
}

impl DeviceInfo {
    /// 最简构造：只有索引与名字（触摸屏、传感器这类"虚拟设备"常用）。
    pub fn new(id: u32, name: impl Into<String>) -> Self {
        Self {
            id,
            guid: String::new(),
            name: name.into(),
            vid: None,
            pid: None,
        }
    }

    /// 带 GUID 的构造。
    pub fn with_guid(mut self, guid: impl Into<String>) -> Self {
        self.guid = guid.into();
        self
    }

    /// 带 VID/PID 的构造。
    pub fn with_ids(mut self, vid: u16, pid: u16) -> Self {
        self.vid = Some(vid);
        self.pid = Some(pid);
        self
    }

    /// 是否连 GUID 都没有（触摸/传感器/虚拟设备）。
    pub fn is_anonymous(&self) -> bool {
        self.guid.is_empty()
    }
}

/// 一帧原始采样。
///
/// `axes` 里的值保持设备原样（`-1..=1`、`0..=1`、甚至 0..255 都行），归一与整形
/// 由 profile 里的 [`crate::AxisShape`] 负责——这样同一套聚合代码能同时吃手柄、
/// 方向盘与键盘。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RawSample {
    axis_values: [f32; MAX_AXES],
    axis_count: u8,
    /// 按钮位图。超过 64 个按钮的设备需要扩展，目前真实设备没到这个量级。
    pub buttons: u64,
    /// 采样时间戳（可以用平台层的 tick 或毫秒）。
    pub tick: u64,
}

impl Default for RawSample {
    fn default() -> Self {
        Self {
            axis_values: [0.0; MAX_AXES],
            axis_count: 0,
            buttons: 0,
            tick: 0,
        }
    }
}

impl RawSample {
    /// 空采样。
    pub fn new(tick: u64) -> Self {
        Self {
            tick,
            ..Self::default()
        }
    }

    /// 从一串轴值构造（溢出 [`MAX_AXES`] 的部分丢弃）。
    pub fn with_axes(axes: &[f32]) -> Self {
        let mut sample = Self::default();
        for (index, value) in axes.iter().take(MAX_AXES).enumerate() {
            sample.set_axis(index, *value);
        }
        sample
    }

    /// 读一根轴；越界或未设置返回 0。
    pub fn axis(&self, index: usize) -> f32 {
        if index < self.axis_count as usize {
            finite_or(self.axis_values[index], 0.0)
        } else {
            0.0
        }
    }

    /// 写一根轴并更新轴数量。
    pub fn set_axis(&mut self, index: usize, value: f32) {
        if index < MAX_AXES {
            self.axis_values[index] = finite_or(value, 0.0);
            self.axis_count = self.axis_count.max(index as u8 + 1);
        }
    }

    /// 已设置的轴数量。
    pub fn axis_count(&self) -> usize {
        self.axis_count as usize
    }

    /// 某个按钮是否按下。
    pub fn button(&self, index: u8) -> bool {
        index < 64 && (self.buttons >> index) & 1 == 1
    }

    /// 设置某个按钮。
    pub fn set_button(&mut self, index: u8, pressed: bool) {
        if index >= 64 {
            return;
        }
        if pressed {
            self.buttons |= 1 << index;
        } else {
            self.buttons &= !(1 << index);
        }
    }
}

/// 一台已接入的设备。
#[derive(Debug, Clone)]
struct DeviceSlot {
    info: DeviceInfo,
    profile: Profile,
    sample: RawSample,
    /// 上一帧的采样。换挡边沿与"有没有变化"都靠它。
    prev_sample: RawSample,
    /// 距离上一次**有明显变化**多久（秒）：用来抢控制权。
    ///
    /// 与 `idle_s` 分开是必须的：按住油门不放是"有输入但没变化"，若用它来判断
    /// 谁在开，第二个设备就永远抢不走控制权（这正是这个结构被拆开的原因）。
    change_s: f32,
    /// 距离上一次**有输入**多久（秒）：用来超时释放。
    idle_s: f32,
}

/// 多设备聚合器。
#[derive(Debug, Clone)]
pub struct Aggregator {
    devices: Vec<DeviceSlot>,
    primary: Option<u32>,
    idle_timeout_s: f32,
    last_shift_tick: Option<u64>,
}

impl Default for Aggregator {
    fn default() -> Self {
        Self::new()
    }
}

impl Aggregator {
    pub fn new() -> Self {
        Self {
            devices: Vec::new(),
            primary: None,
            idle_timeout_s: DEFAULT_IDLE_TIMEOUT_S,
            last_shift_tick: None,
        }
    }

    /// 调整"主控制器空闲释放"的时间窗口。
    pub fn with_idle_timeout(mut self, seconds: f32) -> Self {
        let seconds = finite_or(seconds, DEFAULT_IDLE_TIMEOUT_S);
        self.idle_timeout_s = seconds.max(0.0);
        self
    }

    /// 接入一台设备（重复接入会覆盖 profile，保留采样）。
    pub fn attach(&mut self, info: DeviceInfo, profile: Profile) {
        if let Some(slot) = self.slot_mut(info.id) {
            slot.profile = profile;
            slot.info = info;
            return;
        }
        self.devices.push(DeviceSlot {
            info,
            profile,
            sample: RawSample::default(),
            prev_sample: RawSample::default(),
            change_s: f32::MAX / 4.0,
            idle_s: f32::MAX / 4.0,
        });
    }

    /// 按 [`ProfileSet`] 自动选一份 profile 接入，返回命中的来源。
    ///
    /// 认不出的设备会拿到空 profile（origin = Fallback）：不崩、不动，等玩家在
    /// "设备医生"页里映射。
    pub fn attach_auto(&mut self, info: DeviceInfo, profiles: &ProfileSet) -> ProfileOrigin {
        let (profile, origin) = profiles.effective(&info);
        self.attach(info, profile);
        origin
    }

    /// 断开一台设备。
    pub fn detach(&mut self, id: u32) {
        self.devices.retain(|slot| slot.info.id != id);
        if self.primary == Some(id) {
            self.primary = None;
        }
    }

    /// 推入一帧原始采样。设备未接入时返回 `false`（调用方应打日志而不是静默丢）。
    pub fn push(&mut self, id: u32, sample: RawSample) -> bool {
        match self.slot_mut(id) {
            Some(slot) => {
                slot.sample = sample;
                true
            }
            None => false,
        }
    }

    /// 当前主控制器（最近有动作、且未超时的那台）。
    pub fn primary(&self) -> Option<u32> {
        self.primary
    }

    /// 已接入设备数。
    pub fn device_count(&self) -> usize {
        self.devices.len()
    }

    /// 某台设备的身份（设置页/日志用）。
    pub fn info(&self, id: u32) -> Option<&DeviceInfo> {
        self.slot(id).map(|slot| &slot.info)
    }

    /// 某台设备整形后的通道值（"设备医生"页的 `shaped` 那一列）。
    pub fn shaped(&self, id: u32) -> Option<[f32; CHANNEL_COUNT]> {
        self.slot(id)
            .map(|slot| read_channels(&slot.profile, &slot.sample))
    }

    /// 某台设备的原始采样（"设备医生"页的 `raw` 那一列）。
    pub fn raw(&self, id: u32) -> Option<RawSample> {
        self.slot(id).map(|slot| slot.sample)
    }

    /// 暂停/切场景：丢掉边沿状态，避免恢复瞬间把按住不放的键当成本帧按下。
    pub fn reset(&mut self) {
        for slot in &mut self.devices {
            slot.prev_sample = slot.sample;
            slot.change_s = f32::MAX / 4.0;
            slot.idle_s = f32::MAX / 4.0;
        }
        self.primary = None;
        self.last_shift_tick = None;
    }

    /// 产出这一帧。
    ///
    /// `dt` 用于推进两个计时器；`tick` 写进帧里（回放/去重靠它）。
    pub fn build(&mut self, tick: u64, dt: f32) -> ControlFrame {
        let dt = finite_or(dt, 0.0).max(0.0);

        // 1) 推进两个计时器。
        for slot in &mut self.devices {
            let current = read_channels(&slot.profile, &slot.sample);
            let previous = read_channels(&slot.profile, &slot.prev_sample);
            let moved = current
                .iter()
                .zip(previous.iter())
                .any(|(now, before)| (now - before).abs() > CHANGE_EPS);
            let buttons_changed = slot.sample.buttons != slot.prev_sample.buttons;

            slot.change_s = if moved || buttons_changed {
                0.0
            } else {
                slot.change_s + dt
            };

            let holding = slot.sample.buttons != 0
                || current.iter().any(|value| value.abs() > ACTIVITY_EPS);
            slot.idle_s = if holding { 0.0 } else { slot.idle_s + dt };
        }

        // 2) 选主控制器：在"还有输入"的设备里，变化最新的那台赢；完全并列时保持原主控。
        let mut primary_index: Option<usize> = None;
        for (index, slot) in self.devices.iter().enumerate() {
            if slot.idle_s > self.idle_timeout_s {
                continue;
            }
            primary_index = match primary_index {
                None => Some(index),
                Some(best) => {
                    let incumbent = &self.devices[best];
                    let is_current_primary = Some(slot.info.id) == self.primary;
                    let better = slot.change_s < incumbent.change_s - 1.0e-6
                        || ((slot.change_s - incumbent.change_s).abs() <= 1.0e-6
                            && is_current_primary);
                    if better { Some(index) } else { Some(best) }
                }
            };
        }

        let mut frame = ControlFrame::neutral(tick);
        frame.source = ControlSource::Player;

        if let Some(index) = primary_index {
            let slot = &self.devices[index];
            let channels = read_channels(&slot.profile, &slot.sample);
            frame.throttle = channels[Channel::Throttle as usize].clamp(0.0, 1.0);
            frame.brake = channels[Channel::Brake as usize].clamp(0.0, 1.0);
            frame.clutch = channels[Channel::Clutch as usize].clamp(0.0, 1.0);
            frame.steering = channels[Channel::Steering as usize].clamp(-1.0, 1.0);
            frame.look = Vec2::new(
                channels[Channel::LookX as usize].clamp(-1.0, 1.0),
                channels[Channel::LookY as usize].clamp(-1.0, 1.0),
            );
            self.primary = Some(slot.info.id);
        } else {
            self.primary = None;
        }

        // 3) 离散意图：任何设备都算（并集），换挡取边沿且同 tick 去重。
        let mut shift = ShiftIntent::None;
        for slot in &self.devices {
            frame.handbrake |= level_of(slot, Action::Handbrake);
            frame.drs |= level_of(slot, Action::Drs);
            frame.abs |= level_of(slot, Action::Abs);
            frame.tc |= level_of(slot, Action::Tc);

            if shift.is_none() {
                shift = shift_edge(slot);
            }
        }

        if !shift.is_none() && self.last_shift_tick != Some(tick) {
            self.last_shift_tick = Some(tick);
            frame.shift = shift;
        }

        // 4) 边沿基准推进到本帧：下一帧的"按下"才是新的边沿。
        for slot in &mut self.devices {
            slot.prev_sample = slot.sample;
        }

        frame
    }

    fn slot(&self, id: u32) -> Option<&DeviceSlot> {
        self.devices.iter().find(|slot| slot.info.id == id)
    }

    fn slot_mut(&mut self, id: u32) -> Option<&mut DeviceSlot> {
        self.devices.iter_mut().find(|slot| slot.info.id == id)
    }
}

/// 把一手原始采样按 profile 映射成六个通道。
fn read_channels(profile: &Profile, sample: &RawSample) -> [f32; CHANNEL_COUNT] {
    let mut out = [0.0; CHANNEL_COUNT];
    for channel in Channel::ALL {
        if let Some(binding) = profile.axes.get(&channel) {
            out[channel as usize] = binding.shape.shaped(sample.axis(binding.axis as usize));
        }
    }
    for split in &profile.splits {
        let (throttle, brake) = split.read(sample.axis(split.axis as usize));
        let throttle_index = Channel::Throttle as usize;
        out[throttle_index] = out[throttle_index].max(throttle);
        let brake_index = Channel::Brake as usize;
        out[brake_index] = out[brake_index].max(brake);
    }
    let sensitivity = profile.look_sensitivity.clamp(0.1, 4.0);
    out[Channel::LookX as usize] *= sensitivity;
    out[Channel::LookY as usize] *= sensitivity;
    out
}

/// 某个动作此刻是否按住。
fn level_of(slot: &DeviceSlot, action: Action) -> bool {
    slot.profile
        .button(action)
        .is_some_and(|index| slot.sample.button(index))
}

/// 本帧新按下的换挡键（边沿）。
fn shift_edge(slot: &DeviceSlot) -> ShiftIntent {
    let pressed = slot.sample.buttons & !slot.prev_sample.buttons;
    if pressed == 0 {
        return ShiftIntent::None;
    }
    if slot
        .profile
        .button(Action::ShiftUp)
        .is_some_and(|index| index < 64 && (pressed >> index) & 1 == 1)
    {
        return ShiftIntent::Up;
    }
    if slot
        .profile
        .button(Action::ShiftDown)
        .is_some_and(|index| index < 64 && (pressed >> index) & 1 == 1)
    {
        return ShiftIntent::Down;
    }
    ShiftIntent::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Binding, ShiftMode};
    use crate::shaping::AxisShape;

    /// 手柄式 profile：轴 0 转向、1 油门、2 刹车，按钮 0/1 换挡。
    fn pad_profile() -> Profile {
        let mut profile = Profile::empty();
        profile.id = "pad".to_string();
        profile.shift = ShiftMode::Sequential;
        // 有了匹配条件，`attach_auto` 才不会把它判成"认不出的设备"。
        profile.device.name_contains = Some("pad".to_string());
        profile
            .axes
            .insert(Channel::Steering, Binding::linear(0));
        profile
            .axes
            .insert(Channel::Throttle, Binding::linear(1));
        profile.axes.insert(Channel::Brake, Binding::linear(2));
        profile.buttons.insert(Action::ShiftUp, 0);
        profile.buttons.insert(Action::ShiftDown, 1);
        profile.buttons.insert(Action::Handbrake, 2);
        profile
    }

    fn pad(id: u32, name: &str) -> DeviceInfo {
        DeviceInfo::new(id, name)
    }

    #[test]
    fn pushes_from_unknown_device_are_reported_not_swallowed() {
        let mut agg = Aggregator::new();
        assert!(!agg.push(7, RawSample::with_axes(&[0.0])), "未接入的设备要返回 false");
    }

    #[test]
    fn most_recently_active_device_owns_the_axes() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.attach(pad(2, "pad-b"), pad_profile());

        // pad-a 先动：油门拉满。
        agg.push(1, RawSample::with_axes(&[0.0, 1.0, 0.0]));
        let frame = agg.build(1, 1.0 / 600.0);
        assert_eq!(frame.throttle, 1.0);
        assert_eq!(agg.primary(), Some(1));
        assert_eq!(frame.tick, 1);

        // pad-b 随后动：转向打右。控制权必须整体转移，而不是"油门来自 a、转向来自 b"。
        agg.push(2, RawSample::with_axes(&[-1.0, 0.0, 0.0]));
        let frame = agg.build(2, 1.0 / 600.0);
        assert_eq!(agg.primary(), Some(2));
        assert_eq!(frame.steering, -1.0, "负转向 = 右");
        assert_eq!(frame.throttle, 0.0, "a 的油门不能漏进 b 的帧");
    }

    #[test]
    fn axes_are_never_summed_across_devices() {
        // 这条是"车自己往一边跑"的回归测试：两个设备都往同侧推，结果只能是其中一个的值。
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.attach(pad(2, "pad-b"), pad_profile());
        agg.push(1, RawSample::with_axes(&[0.6, 0.0, 0.0]));
        agg.push(2, RawSample::with_axes(&[0.6, 0.0, 0.0]));
        let frame = agg.build(1, 1.0 / 600.0);
        assert!(frame.steering <= 1.0, "不能越过满舵：{}", frame.steering);
        assert!((frame.steering - 0.6).abs() < 1.0e-6, "而不该是 1.2");
    }

    #[test]
    fn idle_device_hands_control_back_and_times_out_to_neutral() {
        let mut agg = Aggregator::new().with_idle_timeout(1.0);
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.push(1, RawSample::with_axes(&[0.5, 1.0, 0.0]));
        agg.build(1, 0.1);
        assert_eq!(agg.primary(), Some(1));

        // 松手：轴回中 → 空闲计时开始，超过窗口后不再有主控制器。
        agg.push(1, RawSample::with_axes(&[0.0, 0.0, 0.0]));
        agg.build(2, 0.5);
        assert_eq!(agg.primary(), Some(1), "窗口内仍归它");
        let frame = agg.build(3, 1.2);
        assert_eq!(agg.primary(), None, "超时后应释放");
        assert!(frame.is_idle(), "没有主控制器时必须是中性帧");
    }

    #[test]
    fn buttons_are_a_union_across_devices() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.attach(pad(2, "pad-b"), pad_profile());

        let mut a = RawSample::with_axes(&[0.0, 0.0, 0.0]);
        a.set_button(2, true); // 手刹
        let mut b = RawSample::with_axes(&[0.0, 0.0, 0.0]);
        b.set_button(3, true); // 未绑定的按钮
        agg.push(1, a);
        agg.push(2, b);

        let frame = agg.build(1, 0.0);
        assert!(frame.handbrake, "设备 a 的手刹要生效，哪怕 b 才是主控制器");
        assert!(!frame.drs, "未绑定的按钮不能凭空产生动作");
    }

    #[test]
    fn shift_is_an_edge_and_fires_once_per_tick() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());

        let mut sample = RawSample::with_axes(&[0.0, 1.0, 0.0]);
        sample.set_button(0, true);
        agg.push(1, sample);
        let frame = agg.build(10, 0.01);
        assert_eq!(frame.shift, ShiftIntent::Up);

        // 按住不放：不再产生边沿。
        let frame = agg.build(11, 0.01);
        assert_eq!(frame.shift, ShiftIntent::None, "按住不放不能连续升挡");

        // 松开再按：新的边沿。
        let mut sample = RawSample::with_axes(&[0.0, 1.0, 0.0]);
        agg.push(1, sample);
        agg.build(12, 0.01);
        sample.set_button(0, true);
        agg.push(1, sample);
        let frame = agg.build(13, 0.01);
        assert_eq!(frame.shift, ShiftIntent::Up);
    }

    #[test]
    fn two_devices_shifting_on_the_same_tick_only_shift_once() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.attach(pad(2, "pad-b"), pad_profile());

        let mut a = RawSample::with_axes(&[0.0, 1.0, 0.0]);
        a.set_button(0, true);
        let mut b = RawSample::with_axes(&[0.0, 1.0, 0.0]);
        b.set_button(0, true);
        agg.push(1, a);
        agg.push(2, b);

        let frame = agg.build(20, 0.01);
        assert_eq!(frame.shift, ShiftIntent::Up);
        // 同一 tick 再 build 一次（异常调用）不能重复换挡。
        let frame = agg.build(20, 0.01);
        assert_eq!(frame.shift, ShiftIntent::None);
    }

    #[test]
    fn reset_drops_pending_edges() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        let mut sample = RawSample::with_axes(&[0.0, 1.0, 0.0]);
        sample.set_button(0, true);
        agg.push(1, sample);
        agg.reset();
        let frame = agg.build(30, 0.01);
        assert_eq!(
            frame.shift,
            ShiftIntent::None,
            "暂停恢复时按住的换挡键不该补发"
        );
    }

    #[test]
    fn detached_device_stops_contributing() {
        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), pad_profile());
        agg.push(1, RawSample::with_axes(&[0.0, 1.0, 0.0]));
        agg.build(1, 0.01);
        agg.detach(1);
        assert_eq!(agg.device_count(), 0);
        assert_eq!(agg.primary(), None);
        let frame = agg.build(2, 0.01);
        assert!(frame.is_idle());
    }

    #[test]
    fn combined_pedals_fill_throttle_and_brake() {
        let mut profile = Profile::empty();
        profile.id = "combined".to_string();
        profile.axes.insert(Channel::Steering, Binding::linear(0));
        profile.splits.push(crate::profile::SplitAxis {
            axis: 1,
            shape: AxisShape::ranged(-1.0, 0.0, 1.0),
            low_is_throttle: true,
        });

        let mut agg = Aggregator::new();
        agg.attach(pad(1, "combined"), profile);
        agg.push(1, RawSample::with_axes(&[0.0, -1.0]));
        let frame = agg.build(1, 0.01);
        assert!((frame.throttle - 1.0).abs() < 1.0e-6);
        assert_eq!(frame.brake, 0.0);

        agg.push(1, RawSample::with_axes(&[0.0, 1.0]));
        let frame = agg.build(2, 0.01);
        assert_eq!(frame.throttle, 0.0);
        assert!((frame.brake - 1.0).abs() < 1.0e-6);
    }

    #[test]
    fn unknown_device_gets_an_empty_profile_and_stays_neutral() {
        let mut set = ProfileSet::new();
        let mut agg = Aggregator::new();
        let origin = agg.attach_auto(pad(1, "mystery"), &set);
        assert_eq!(origin, ProfileOrigin::Fallback);

        agg.push(1, RawSample::with_axes(&[1.0, 1.0, 1.0]));
        let frame = agg.build(1, 0.01);
        assert!(frame.is_idle(), "没映射的设备不能乱开车");
        // 但设备是在线的，"设备医生"页要能看到它。
        assert_eq!(agg.device_count(), 1);
        assert_eq!(agg.shaped(1), Some([0.0; CHANNEL_COUNT]));

        set.push(ProfileOrigin::Builtin, pad_profile());
        let origin = agg.attach_auto(pad(2, "pad-a"), &set);
        assert_eq!(origin, ProfileOrigin::Builtin);
    }

    #[test]
    fn look_sensitivity_scales_but_stays_in_range() {
        let mut profile = pad_profile();
        profile.axes.insert(Channel::LookX, Binding::linear(4));
        profile.look_sensitivity = 2.0;

        let mut agg = Aggregator::new();
        agg.attach(pad(1, "pad-a"), profile);
        agg.push(1, RawSample::with_axes(&[0.0, 0.0, 0.0, 0.0, 0.9]));
        let frame = agg.build(1, 0.01);
        assert!((frame.look.x - 1.0).abs() < 1.0e-6, "灵敏度放大会被夹在 1");
    }
}
