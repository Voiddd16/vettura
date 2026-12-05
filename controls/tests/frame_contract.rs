//! 跨模块契约：只用公开 API 验证"这一层承诺的东西"。
//!
//! 单元测试测各自细节，这里测的是**接口之间的约定**——一旦谁改了符号、范围或
//! 去重规则，这里先红。

use vettura_controls::{
    Aggregator, AxisShape, Binding, Channel, ControlFrame, ControlSource, DeviceInfo, Profile,
    ProfileOrigin, ProfileSet, RawSample, ShiftIntent, TactileChannels, TactileGains, TorqueBudget,
};

/// 确定性伪随机（不引 rand，测试要可复现）。
struct Lcg(u64);

impl Lcg {
    fn next_f32(&mut self) -> f32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        // 取高 24 位，映射到 -1.2..=1.2（故意越界一点，看限幅是否兜住）。
        let unit = ((self.0 >> 40) as f32) / (1u32 << 24) as f32;
        unit * 2.4 - 1.2
    }
}

const WHEEL_PROFILE: &str = r#"
[[profile]]
id = "contract-wheel"
steering_lock_deg = 900.0
shift = "sequential"

[profile.device]
name_contains = "Contract Wheel"
vid = 0x0abc
pid = 0x0001

[profile.axes.steering]
axis = 0
deadzone = 0.01
curve = 1.2

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.axes.brake]
axis = 2
min = 0.0
center = 0.0
max = 1.0

[profile.buttons]
shift_up = 0
shift_down = 1
handbrake = 2
"#;

fn wheel_device() -> DeviceInfo {
    DeviceInfo::new(3, "Contract Wheel")
        .with_guid("0abc0001deadbeef")
        .with_ids(0x0abc, 0x0001)
}

#[test]
fn toml_profile_drives_a_full_frame() {
    let mut profiles = ProfileSet::new();
    profiles
        .from_toml(ProfileOrigin::Builtin, WHEEL_PROFILE)
        .expect("profile 必须能解析");

    let mut aggregator = Aggregator::new();
    let origin = aggregator.attach_auto(wheel_device(), &profiles);
    assert_eq!(origin, ProfileOrigin::Builtin);

    let mut sample = RawSample::with_axes(&[0.25, 0.8, 0.0]);
    sample.set_button(2, true);
    sample.tick = 7;
    assert!(aggregator.push(3, sample));

    let frame = aggregator.build(7, 1.0 / 600.0);
    assert_eq!(frame.tick, 7);
    assert_eq!(frame.source, ControlSource::Player);
    assert!((frame.throttle - 0.8).abs() < 1.0e-5);
    assert_eq!(frame.brake, 0.0);
    assert!(frame.steering > 0.0, "正原始值 = 左 = 正转向");
    assert!(frame.handbrake);
    // 锁角来自 profile，而不是写死 900。
    let lock = aggregator
        .info(3)
        .map(|_| profiles.effective(&wheel_device()).0.lock_deg(900.0))
        .unwrap();
    assert_eq!(lock, 900.0);
}

#[test]
fn frames_survive_serialization_without_losing_semantics() {
    let frame = ControlFrame {
        throttle: 0.25,
        brake: 0.75,
        clutch: 0.5,
        steering: -0.125,
        handbrake: true,
        shift: ShiftIntent::Gear(-1),
        drs: true,
        abs: false,
        tc: true,
        look: glam::Vec2::new(0.5, -0.5),
        source: ControlSource::Replay,
        tick: 1234,
        ..ControlFrame::default()
    };

    let json = serde_json::to_string(&frame).expect("序列化");
    let restored: ControlFrame = serde_json::from_str(&json).expect("反序列化");
    assert_eq!(restored, frame, "回放/遥测依赖这里逐字段相等");
    assert_eq!(restored.shift, ShiftIntent::Gear(-1), "倒挡必须能原样往返");
    assert_eq!(restored.source, ControlSource::Replay);
}

#[test]
fn six_hundred_frames_of_hostile_input_never_escape_the_contract() {
    let mut profiles = ProfileSet::new();
    profiles
        .from_toml(ProfileOrigin::Builtin, WHEEL_PROFILE)
        .expect("profile 必须能解析");

    let mut aggregator = Aggregator::new();
    aggregator.attach_auto(wheel_device(), &profiles);
    aggregator.attach(
        DeviceInfo::new(4, "Touch"),
        {
            let mut profile = Profile::empty();
            profile.id = "touch".to_string();
            profile
                .axes
                .insert(Channel::Steering, Binding::new(0, AxisShape::linear().with_deadzone(0.1)));
            profile.axes.insert(Channel::Throttle, Binding::linear(1));
            profile
        },
    );

    let mut rng = Lcg(0x5eed);
    let mut last_shift_tick = 0u64;

    for tick in 0..600u64 {
        // 两台设备交替抢控制权，值故意越界。
        let sample = RawSample::with_axes(&[
            rng.next_f32(),
            rng.next_f32(),
            rng.next_f32(),
            rng.next_f32(),
        ]);
        aggregator.push(3, sample);

        let mut touch_sample = RawSample::with_axes(&[rng.next_f32(), rng.next_f32()]);
        touch_sample.tick = tick;
        aggregator.push(4, touch_sample);

        let frame = aggregator.build(tick, 1.0 / 600.0);

        assert!(frame.throttle.is_finite() && (0.0..=1.0).contains(&frame.throttle));
        assert!(frame.brake.is_finite() && (0.0..=1.0).contains(&frame.brake));
        assert!(frame.steering.is_finite() && (-1.0..=1.0).contains(&frame.steering));
        assert!(frame.look.x.is_finite() && (-1.0..=1.0).contains(&frame.look.x));
        assert!(frame.look.y.is_finite() && (-1.0..=1.0).contains(&frame.look.y));

        // 换挡边沿：没有新按下时不能凭空出现。
        if !frame.shift.is_none() {
            assert!(tick > last_shift_tick, "同一 tick 不能换挡两次");
            last_shift_tick = tick;
        }
    }

    // 随机输入跑 600 帧后，主控制器必须还是这两台之一（没泄漏出第三台）。
    assert!(matches!(aggregator.primary(), Some(3) | Some(4)));
}

#[test]
fn feedback_stays_inside_the_budget_for_every_combination() {
    let gains = TactileGains::default();
    let budget = TorqueBudget::new(0.85, 0.35);

    let mut rng = Lcg(0xc0ffee);
    for _ in 0..1000 {
        let mut tactile = TactileChannels::default();
        for lane in 0..vettura_controls::feedback::LANE_COUNT {
            tactile.set_lane(lane, rng.next_f32().abs());
        }
        let frame = vettura_controls::FeedbackFrame {
            budget,
            tactile,
            rack_torque: rng.next_f32(),
            ..vettura_controls::FeedbackFrame::default()
        };

        let command = frame.compose(&gains);
        assert!(
            command.torque.abs() <= budget.max + 1.0e-6,
            "超出设备上限：{} > {}",
            command.torque,
            budget.max
        );
        assert!(command.inline_tactile >= 0.0);
        assert!(command.inline_tactile <= budget.max);
    }
}

#[test]
fn a_dead_device_never_leaves_torque_on_the_wheel() {
    let frame = vettura_controls::FeedbackFrame {
        rack_torque: 0.9,
        tactile: TactileChannels {
            slip: 1.0,
            ..TactileChannels::default()
        },
        deadman: true,
        ..vettura_controls::FeedbackFrame::default()
    };
    assert!(frame.compose(&TactileGains::default()).is_neutral());
}

#[test]
fn same_device_reconnect_keeps_a_single_slot() {
    let mut profiles = ProfileSet::new();
    profiles
        .from_toml(ProfileOrigin::Builtin, WHEEL_PROFILE)
        .expect("profile 必须能解析");

    let mut aggregator = Aggregator::new();
    aggregator.attach_auto(wheel_device(), &profiles);
    aggregator.attach_auto(wheel_device(), &profiles);
    assert_eq!(aggregator.device_count(), 1, "热插拔不能累积幽灵设备");

    aggregator.detach(3);
    assert_eq!(aggregator.device_count(), 0);
}
