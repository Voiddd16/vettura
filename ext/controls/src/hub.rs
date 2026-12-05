//! `ControlHub`：GDScript 侧唯一需要认识的输入/反馈入口。
//!
//! GDScript 的职责被压到两句话：
//!
//! ```text
//! 每帧：把各设备的原始轴/按钮塞进来 → step(dt) 拿回一帧语义
//! 反馈：把扭矩请求与七轨触觉塞进来 → compose_feedback() 拿回转矩与双马达强度
//! ```
//!
//! 轴整形、多设备合并规则、换挡边沿去重、扭矩预算全在 `vettura-controls` 里，
//! 所以 GDScript 侧不可能各自发明一套手感逻辑。

use godot::prelude::*;

use vettura_controls::{
    Aggregator, ControlFrame, DeviceInfo, ProfileOrigin, ProfileSet, RawSample, ShiftIntent,
    TactileChannels, TactileGains, TorqueBudget,
};

/// 换挡意图在 `Dictionary` 里的编码。
const SHIFT_NONE: i64 = 0;
const SHIFT_UP: i64 = 1;
const SHIFT_DOWN: i64 = 2;
const SHIFT_GEAR: i64 = 3;

/// 多设备聚合 + feedback 合成的宿主。
#[derive(GodotClass)]
#[class(base = RefCounted, init)]
pub struct ControlHub {
    base: Base<RefCounted>,
    aggregator: Aggregator,
    profiles: ProfileSet,
    gains: TactileGains,
    budget: TorqueBudget,
    tick: u64,
    error: GString,
}

#[godot_api]
impl ControlHub {
    /// profile 来源：随包内置。
    #[constant]
    const ORIGIN_BUILTIN: i64 = ProfileOrigin::Builtin as i64;
    /// profile 来源：用户自己写的（`user://`）。
    #[constant]
    const ORIGIN_USER: i64 = ProfileOrigin::User as i64;
    /// profile 来源：车型特调。
    #[constant]
    const ORIGIN_VEHICLE: i64 = ProfileOrigin::Vehicle as i64;

    /// 载入一份 profile TOML。返回成功条数；失败返回 0 并用 [`last_error`](Self::last_error) 给出原因。
    ///
    /// 解析期就校验（未知通道/动作、轴下标越界、缺 id），不会等到某根轴永远为 0 才发现。
    #[func]
    pub fn load_profiles(&mut self, text: GString, origin: i64) -> i64 {
        let origin = origin_from(origin);
        match self.profiles.from_toml(origin, &text.to_string()) {
            Ok(count) => {
                self.error = GString::new();
                count as i64
            }
            Err(error) => {
                let message = format!("{error}");
                self.error = GString::from(message.as_str());
                0
            }
        }
    }

    /// 某个来源下已载入多少份 profile（设置页/日志用）。
    #[func]
    pub fn profile_count(&self, origin: i64) -> i64 {
        self.profiles.len_of(origin_from(origin)) as i64
    }

    /// 最近一次 profile 载入的错误；空字符串 = 没错误。
    #[func]
    pub fn last_error(&self) -> GString {
        self.error.clone()
    }

    /// 接入一台设备，返回命中的 profile 来源（0 兜底 / 1 内置 / 2 用户 / 3 车型）。
    ///
    /// `vid`/`pid` 传负数表示"平台层拿不到"（Godot 的 `Input` 不暴露厂商号）。
    /// 认不出的设备会拿到空 profile：不崩、不动，等玩家在"设备医生"页里映射。
    #[func]
    pub fn attach_device(
        &mut self,
        id: i64,
        guid: GString,
        name: GString,
        vid: i64,
        pid: i64,
    ) -> i64 {
        let mut info = DeviceInfo::new(id.max(0) as u32, name.to_string()).with_guid(guid.to_string());
        if vid >= 0 && pid >= 0 {
            info = info.with_ids(vid as u16, pid as u16);
        }
        let origin = self.aggregator.attach_auto(info, &self.profiles);
        origin as i64
    }

    /// 断开一台设备。
    #[func]
    pub fn detach_device(&mut self, id: i64) {
        self.aggregator.detach(id.max(0) as u32);
    }

    /// 已接入设备数。
    #[func]
    pub fn device_count(&self) -> i64 {
        self.aggregator.device_count() as i64
    }

    /// 当前主控制器；`-1` = 没有（全部空闲）。
    #[func]
    pub fn primary_device(&self) -> i64 {
        self.aggregator.primary().map_or(-1, |id| id as i64)
    }

    /// 设备身份（"设备医生"页显示用）。
    #[func]
    pub fn device_info(&self, id: i64) -> Dictionary<Variant, Variant> {
        let mut dict = Dictionary::new();
        let Some(info) = self.aggregator.info(id.max(0) as u32) else {
            return dict;
        };
        dict.set("id", info.id as i64);
        let guid = GString::from(info.guid.as_str());
        let name = GString::from(info.name.as_str());
        dict.set("guid", &guid);
        dict.set("name", &name);
        dict.set("vid", info.vid.map_or(-1, i64::from));
        dict.set("pid", info.pid.map_or(-1, i64::from));
        dict
    }

    /// 推入一帧原始采样。设备未接入时返回 `false`（调用方应打一次日志，别静默丢）。
    #[func]
    pub fn push_sample(
        &mut self,
        id: i64,
        axes: PackedFloat32Array,
        buttons: i64,
        sample_tick: i64,
    ) -> bool {
        let mut sample = RawSample::with_axes(axes.as_slice());
        sample.buttons = buttons.max(0) as u64;
        sample.tick = sample_tick.max(0) as u64;
        self.aggregator.push(id.max(0) as u32, sample)
    }

    /// 产出这一帧。GDScript 每物理帧调一次。
    #[func]
    pub fn step(&mut self, dt: f64) -> Dictionary<Variant, Variant> {
        let tick = self.tick;
        self.tick = self.tick.wrapping_add(1);
        let frame = self.aggregator.build(tick, dt as f32);
        frame_to_dict(&frame)
    }

    /// 整形后的通道值（顺序：steering/throttle/brake/clutch/look_x/look_y）。
    ///
    /// "设备医生"页的第二列：raw 与 shaped 并排，玩家一眼能看出是哪一步把值吃掉了。
    #[func]
    pub fn shaped(&self, id: i64) -> PackedFloat32Array {
        match self.aggregator.shaped(id.max(0) as u32) {
            Some(channels) => PackedFloat32Array::from(channels.to_vec()),
            None => PackedFloat32Array::new(),
        }
    }

    /// 暂停/切场景：丢掉边沿状态，避免恢复瞬间把按住不放的键当成本帧按下。
    #[func]
    pub fn reset(&mut self) {
        self.aggregator.reset();
    }

    /// 七轨触觉的玩家偏好（总强度 + 每轨权重）。
    #[func]
    pub fn set_tactile_gains(&mut self, master: f64, lanes: PackedFloat32Array) {
        let mut gains = TactileGains {
            master: master as f32,
            ..TactileGains::default()
        };
        for (index, value) in lanes.as_slice().iter().take(TactileChannels::NAMES.len()).enumerate()
        {
            gains.lanes[index] = *value;
        }
        self.gains = gains.clamped();
    }

    /// 扭矩预算：`max` 是归一上限，`tactile_share` 是触觉可占用的剩余比例。
    #[func]
    pub fn set_budget(&mut self, max: f64, tactile_share: f64) {
        self.budget = TorqueBudget::new(max as f32, tactile_share as f32);
    }

    /// 合成这一帧的反馈输出。
    ///
    /// 返回 `{torque, inline_tactile, rumble_low, rumble_high}`；`torque` 已保证
    /// `|FFB + LFE| <= 预算上限`，`deadman` 为真时一律为 0（直驱轮必须回中）。
    #[func]
    pub fn compose_feedback(
        &self,
        rack_torque: f64,
        tactile: PackedFloat32Array,
        rumble_low: f64,
        rumble_high: f64,
        deadman: bool,
    ) -> Dictionary<Variant, Variant> {
        let mut channels = TactileChannels::default();
        for (index, value) in tactile
            .as_slice()
            .iter()
            .take(TactileChannels::NAMES.len())
            .enumerate()
        {
            channels.set_lane(index, *value);
        }

        let frame = vettura_controls::FeedbackFrame {
            rack_torque: rack_torque as f32,
            tactile: channels,
            rumble: vettura_controls::RumbleCommand {
                low: rumble_low as f32,
                high: rumble_high as f32,
            },
            budget: self.budget,
            deadman,
        };
        let command = frame.compose(&self.gains);

        let mut dict = Dictionary::new();
        dict.set("torque", command.torque as f64);
        dict.set("inline_tactile", command.inline_tactile as f64);
        // `deadman` 时由 `rumble_command()` 统一归零，桥上不再各写一遍。
        let rumble = frame.rumble_command();
        dict.set("rumble_low", rumble.low as f64);
        dict.set("rumble_high", rumble.high as f64);
        dict
    }
}

fn origin_from(value: i64) -> ProfileOrigin {
    match value {
        ControlHub::ORIGIN_VEHICLE => ProfileOrigin::Vehicle,
        ControlHub::ORIGIN_USER => ProfileOrigin::User,
        _ => ProfileOrigin::Builtin,
    }
}

fn frame_to_dict(frame: &ControlFrame) -> Dictionary<Variant, Variant> {
    let mut dict = Dictionary::new();
    dict.set("throttle", frame.throttle as f64);
    dict.set("brake", frame.brake as f64);
    dict.set("clutch", frame.clutch as f64);
    dict.set("steering", frame.steering as f64);
    dict.set("handbrake", frame.handbrake);
    dict.set("drs", frame.drs);
    dict.set("abs", frame.abs);
    dict.set("tc", frame.tc);
    dict.set("look_x", frame.look.x as f64);
    dict.set("look_y", frame.look.y as f64);
    dict.set("tick", frame.tick as i64);
    let source = GString::from(frame.source.as_str());
    dict.set("source", &source);

    let (shift, gear) = match frame.shift {
        ShiftIntent::None => (SHIFT_NONE, 0i64),
        ShiftIntent::Up => (SHIFT_UP, 0),
        ShiftIntent::Down => (SHIFT_DOWN, 0),
        ShiftIntent::Gear(gear) => (SHIFT_GEAR, i64::from(gear)),
    };
    dict.set("shift", shift);
    dict.set("gear", gear);
    dict
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_mapping_matches_gdscript_constants() {
        // 这三个数字是与 GDScript 的契约（`input_hub.gd` 里的常量必须一致）。
        assert_eq!(ControlHub::ORIGIN_BUILTIN, 1);
        assert_eq!(ControlHub::ORIGIN_USER, 2);
        assert_eq!(ControlHub::ORIGIN_VEHICLE, 3);
        assert_eq!(origin_from(0), ProfileOrigin::Builtin);
        assert_eq!(origin_from(ControlHub::ORIGIN_USER), ProfileOrigin::User);
        assert_eq!(origin_from(ControlHub::ORIGIN_VEHICLE), ProfileOrigin::Vehicle);
    }

    #[test]
    fn shift_encoding_is_stable() {
        // 这三个数字是与 GDScript 的契约，改了要同步改 `input_hub.gd`。
        assert_eq!(SHIFT_NONE, 0);
        assert_eq!(SHIFT_UP, 1);
        assert_eq!(SHIFT_DOWN, 2);
        assert_eq!(SHIFT_GEAR, 3);
    }
}
