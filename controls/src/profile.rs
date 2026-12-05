//! 设备 profile：把"某个手柄的第 3 根轴"变成"刹车"，并记住手感参数。
//!
//! profile 是**数据**，不是代码：新增一种设备（哪怕是 900° 直驱轮 + 独立踏板 +
//! H 挡 + 按钮盒五个 USB 设备）只加一份 TOML，不动 physics、不动场景。
//!
//! 三级覆盖，冲突时高优先级**整份**胜出（可预测优先于灵活）：
//!
//! | 顺序 | 来源 | 典型用途 |
//! | --- | --- | --- |
//! | 1 | [`ProfileOrigin::Vehicle`] | 某辆车的特调（540° vs 900°） |
//! | 2 | [`ProfileOrigin::User`] | `user://input/profiles/*.toml` |
//! | 3 | [`ProfileOrigin::Builtin`] | 随包分发的已知设备表 |
//! | 4 | [`ProfileOrigin::Fallback`] | 认不出的设备：只保证不崩 |
//!
//! 注意这里的 serde 只出现在私有的 DTO 上：运行时类型（[`Profile`]）不带
//! 序列化派生，避免"文件格式"绑死"内存布局"。

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::aggregate::DeviceInfo;
use crate::shaping::AxisShape;

/// 逻辑通道。profile 把"第几根轴"映射到这些语义。
///
/// 判别值连续（`0..CHANNEL_COUNT`），聚合层直接拿它当下标，不查表。
#[repr(usize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Channel {
    /// 转向，`-1..=1`，正值 = 左。
    Steering = 0,
    /// 油门，`0..=1`。
    Throttle = 1,
    /// 刹车，`0..=1`。
    Brake = 2,
    /// 离合，`0..=1`。
    Clutch = 3,
    /// 自由视角 X（左右转头）。
    LookX = 4,
    /// 自由视角 Y（上下看）。
    LookY = 5,
}

/// 通道数量。聚合层用固定数组，避免每帧分配。
pub const CHANNEL_COUNT: usize = 6;

impl Channel {
    /// 按声明顺序排列，供聚合层遍历。
    pub const ALL: [Self; CHANNEL_COUNT] = [
        Self::Steering,
        Self::Throttle,
        Self::Brake,
        Self::Clutch,
        Self::LookX,
        Self::LookY,
    ];

    /// TOML 里的键名。
    pub fn key(self) -> &'static str {
        match self {
            Self::Steering => "steering",
            Self::Throttle => "throttle",
            Self::Brake => "brake",
            Self::Clutch => "clutch",
            Self::LookX => "look_x",
            Self::LookY => "look_y",
        }
    }

    /// 从 TOML 键名反查。
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|channel| channel.key() == key)
    }

    /// 是否为 `0..=1` 的单向轴（踏板/离合）。
    pub fn is_unipolar(self) -> bool {
        matches!(self, Self::Throttle | Self::Brake | Self::Clutch)
    }
}

/// 按键语义。profile 把"第几个按钮"映射到这些动作。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Action {
    ShiftUp,
    ShiftDown,
    Handbrake,
    Drs,
    Abs,
    Tc,
}

impl Action {
    pub const ALL: [Self; 6] = [
        Self::ShiftUp,
        Self::ShiftDown,
        Self::Handbrake,
        Self::Drs,
        Self::Abs,
        Self::Tc,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Self::ShiftUp => "shift_up",
            Self::ShiftDown => "shift_down",
            Self::Handbrake => "handbrake",
            Self::Drs => "drs",
            Self::Abs => "abs",
            Self::Tc => "tc",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|action| action.key() == key)
    }
}

/// 换挡机构。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ShiftMode {
    /// 自动挡（无离合操作）。
    Auto,
    /// 序列挡：只用 Up/Down。
    #[default]
    Sequential,
    /// H 挡：直接给目标挡位，`gears` 是前进挡数量。
    HPattern { gears: u8 },
}

/// 一根轴 → 一个通道。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Binding {
    /// 原始轴下标（Godot 的 `Input.get_joy_axis` 编号）。
    pub axis: u8,
    /// 整形参数。
    pub shape: AxisShape,
}

impl Binding {
    pub fn new(axis: u8, shape: AxisShape) -> Self {
        Self { axis, shape }
    }

    /// 默认线性绑定。
    pub fn linear(axis: u8) -> Self {
        Self {
            axis,
            shape: AxisShape::linear(),
        }
    }
}

/// 组合踏板：一根轴同时表达油门与刹车（低半段油门、高半段刹车，或反之）。
///
/// 这是真实存在且很常见的设备形态（便宜的踏板套件、部分 H 挡套装），如果只按
/// 单轴映射处理，玩家会发现自己永远只能踩一半。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SplitAxis {
    /// 原始轴下标。
    pub axis: u8,
    /// 量程与死区；`center` 就是两段的分界点。
    pub shape: AxisShape,
    /// 低半段是否为油门（否则低半段是刹车）。
    pub low_is_throttle: bool,
}

impl SplitAxis {
    /// 读一根组合踏板轴，返回 `(throttle, brake)`，各自 `0..=1`。
    pub fn read(&self, raw: f32) -> (f32, f32) {
        let value = self.shape.shaped(raw).abs();
        let on_low_half = self.shape.normalized(raw) <= 0.0;
        if on_low_half == self.low_is_throttle {
            (value, 0.0)
        } else {
            (0.0, value)
        }
    }
}

/// 设备匹配条件。全部为空的匹配器永远不命中（避免"一个 profile 吃掉所有设备"）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DeviceMatch {
    /// GUID 前缀（大小写不敏感）。SDL 的 GUID 每台设备唯一，最可靠。
    pub guid_prefix: Option<String>,
    /// 名称包含（大小写不敏感）。GUID 会随固件变化时用它兜底。
    pub name_contains: Option<String>,
    /// USB 厂商号。
    pub vid: Option<u16>,
    /// USB 产品号。
    pub pid: Option<u16>,
}

impl DeviceMatch {
    /// 匹配得分；`None` 表示不匹配。分越高越具体。
    pub fn score(&self, info: &DeviceInfo) -> Option<u32> {
        let mut score = 0u32;
        let mut constrained = false;

        if let (Some(vid), Some(pid)) = (self.vid, self.pid) {
            constrained = true;
            match (info.vid, info.pid) {
                (Some(device_vid), Some(device_pid))
                    if device_vid == vid && device_pid == pid =>
                {
                    score += 1000;
                }
                _ => return None,
            }
        }

        if let Some(prefix) = self.guid_prefix.as_deref().filter(|p| !p.is_empty()) {
            constrained = true;
            if info.guid.to_ascii_lowercase().starts_with(&prefix.to_ascii_lowercase()) {
                score += 500;
            } else {
                return None;
            }
        }

        if let Some(needle) = self.name_contains.as_deref().filter(|n| !n.is_empty()) {
            constrained = true;
            if info.name.to_lowercase().contains(&needle.to_lowercase()) {
                score += 100;
            } else {
                return None;
            }
        }

        if constrained { Some(score) } else { None }
    }
}

/// 一份设备配置。
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// 稳定标识（日志、用户覆盖、按设备记忆都靠它）。
    pub id: String,
    /// 匹配条件。
    pub device: DeviceMatch,
    /// 方向盘总锁角（度）。`None` 表示用车型默认值。900°/540° 就在这里区分。
    pub steering_lock_deg: Option<f32>,
    /// 换挡机构。
    pub shift: ShiftMode,
    /// 轴绑定。
    pub axes: BTreeMap<Channel, Binding>,
    /// 组合踏板。
    pub splits: Vec<SplitAxis>,
    /// 按键绑定。
    pub buttons: BTreeMap<Action, u8>,
    /// 自由视角灵敏度（乘以整形后的值）。
    pub look_sensitivity: f32,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            id: "empty".to_string(),
            device: DeviceMatch::default(),
            steering_lock_deg: None,
            shift: ShiftMode::default(),
            axes: BTreeMap::new(),
            splits: Vec::new(),
            buttons: BTreeMap::new(),
            look_sensitivity: 1.0,
        }
    }
}

impl Profile {
    /// 什么都不绑的 profile。认不出的设备用它：不崩、不动，等玩家自己映射。
    pub fn empty() -> Self {
        Self::default()
    }

    /// 查按键位。
    pub fn button(&self, action: Action) -> Option<u8> {
        self.buttons.get(&action).copied()
    }

    /// 查轴绑定。
    pub fn binding(&self, channel: Channel) -> Option<&Binding> {
        self.axes.get(&channel)
    }

    /// 方向盘锁角，非法值退回 `fallback_deg`。
    pub fn lock_deg(&self, fallback_deg: f32) -> f32 {
        match self.steering_lock_deg {
            Some(deg) if deg.is_finite() && deg > 0.0 => deg,
            _ => fallback_deg,
        }
    }
}

/// profile 的来源，决定覆盖优先级。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum ProfileOrigin {
    /// 认不出的设备的兜底。
    Fallback = 0,
    /// 随包内置。
    Builtin = 1,
    /// 用户自己写的（`user://`）。
    User = 2,
    /// 车型特调。
    Vehicle = 3,
}

impl ProfileOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fallback => "fallback",
            Self::Builtin => "builtin",
            Self::User => "user",
            Self::Vehicle => "vehicle",
        }
    }
}

/// profile 解析/校验错误。面向用户的文案由调用方决定，这里只给结构化原因。
#[derive(Debug, thiserror::Error)]
pub enum ProfileError {
    #[error("profile 文件解析失败：{0}")]
    Parse(#[from] toml::de::Error),
    #[error("未知通道名 `{0}`（可用：steering/throttle/brake/clutch/look_x/look_y）")]
    UnknownChannel(String),
    #[error("未知动作名 `{0}`（可用：shift_up/shift_down/handbrake/drs/abs/tc）")]
    UnknownAction(String),
    #[error("profile 缺少 id")]
    MissingId,
    #[error("profile `{id}` 的轴下标越界：{axis}（上限 {}）", crate::aggregate::MAX_AXES)]
    AxisOutOfRange { id: String, axis: u8 },
}

/// 一组 profile，按来源分层，负责"这台设备用哪份"。
#[derive(Debug, Clone, Default)]
pub struct ProfileSet {
    builtin: Vec<Profile>,
    user: Vec<Profile>,
    vehicle: Vec<Profile>,
}

impl ProfileSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// 直接塞一份已构造好的 profile。
    pub fn push(&mut self, origin: ProfileOrigin, profile: Profile) {
        match origin {
            ProfileOrigin::Vehicle => self.vehicle.push(profile),
            ProfileOrigin::User => self.user.push(profile),
            ProfileOrigin::Builtin | ProfileOrigin::Fallback => self.builtin.push(profile),
        }
    }

    /// 从 TOML 文本加载一组 profile（格式见 `input/README.md`）。
    pub fn from_toml(&mut self, origin: ProfileOrigin, text: &str) -> Result<usize, ProfileError> {
        let profiles = parse_profiles(text)?;
        let count = profiles.len();
        for profile in profiles {
            self.push(origin, profile);
        }
        Ok(count)
    }

    /// 某个来源下的 profile 数量（设置页要显示"已加载 N 份"）。
    pub fn len_of(&self, origin: ProfileOrigin) -> usize {
        match origin {
            ProfileOrigin::Vehicle => self.vehicle.len(),
            ProfileOrigin::User => self.user.len(),
            ProfileOrigin::Builtin | ProfileOrigin::Fallback => self.builtin.len(),
        }
    }

    /// 找最匹配的一份。同分时高优先级来源胜出。
    pub fn resolve(&self, info: &DeviceInfo) -> Option<(Profile, ProfileOrigin)> {
        let mut best: Option<(u32, ProfileOrigin, &Profile)> = None;
        for (origin, profiles) in [
            (ProfileOrigin::Vehicle, &self.vehicle),
            (ProfileOrigin::User, &self.user),
            (ProfileOrigin::Builtin, &self.builtin),
        ] {
            for profile in profiles {
                let Some(score) = profile.device.score(info) else {
                    continue;
                };
                let better = match &best {
                    None => true,
                    Some((best_score, best_origin, _)) => {
                        score > *best_score
                            || (score == *best_score && origin > *best_origin)
                    }
                };
                if better {
                    best = Some((score, origin, profile));
                }
            }
        }
        best.map(|(_, origin, profile)| (profile.clone(), origin))
    }

    /// 一定给出一份：认不出时返回空 profile，调用方不必处理 `None`。
    pub fn effective(&self, info: &DeviceInfo) -> (Profile, ProfileOrigin) {
        self.resolve(info)
            .unwrap_or_else(|| (Profile::empty(), ProfileOrigin::Fallback))
    }
}

// ------------------------------------------------------------------ TOML

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileFile {
    #[serde(default)]
    profile: Vec<ProfileDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileDto {
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    device: DeviceMatchDto,
    #[serde(default)]
    steering_lock_deg: Option<f32>,
    #[serde(default)]
    shift: Option<String>,
    #[serde(default)]
    gears: Option<u8>,
    #[serde(default)]
    look_sensitivity: Option<f32>,
    #[serde(default)]
    axes: BTreeMap<String, BindingDto>,
    #[serde(default)]
    splits: Vec<SplitAxisDto>,
    #[serde(default)]
    buttons: BTreeMap<String, u8>,
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct DeviceMatchDto {
    #[serde(default)]
    guid_prefix: Option<String>,
    #[serde(default)]
    name_contains: Option<String>,
    #[serde(default)]
    vid: Option<u16>,
    #[serde(default)]
    pid: Option<u16>,
}

/// 扁平写法（`axis` 与整形参数平铺在同一张表里），所以这里不能直接复用
/// [`Binding`] 的派生——每一项都要能缺省。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingDto {
    axis: u8,
    #[serde(default)]
    min: Option<f32>,
    #[serde(default)]
    center: Option<f32>,
    #[serde(default)]
    max: Option<f32>,
    #[serde(default)]
    deadzone: Option<f32>,
    #[serde(default)]
    curve: Option<f32>,
    #[serde(default)]
    saturation: Option<f32>,
    #[serde(default)]
    invert: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SplitAxisDto {
    axis: u8,
    #[serde(default)]
    low_is_throttle: Option<bool>,
    #[serde(default)]
    min: Option<f32>,
    #[serde(default)]
    center: Option<f32>,
    #[serde(default)]
    max: Option<f32>,
    #[serde(default)]
    deadzone: Option<f32>,
    #[serde(default)]
    curve: Option<f32>,
    #[serde(default)]
    saturation: Option<f32>,
    #[serde(default)]
    invert: Option<bool>,
}

fn shape_from(
    min: Option<f32>,
    center: Option<f32>,
    max: Option<f32>,
    deadzone: Option<f32>,
    curve: Option<f32>,
    saturation: Option<f32>,
    invert: Option<bool>,
) -> AxisShape {
    let mut shape = AxisShape::default();
    if let Some(value) = min {
        shape.min = value;
    }
    if let Some(value) = center {
        shape.center = value;
    }
    if let Some(value) = max {
        shape.max = value;
    }
    if let Some(value) = deadzone {
        shape = shape.with_deadzone(value);
    }
    if let Some(value) = curve {
        shape = shape.with_curve(value);
    }
    if let Some(value) = saturation {
        shape = shape.with_saturation(value);
    }
    if invert.unwrap_or(false) {
        shape = shape.inverted();
    }
    shape
}

impl TryFrom<BindingDto> for Binding {
    type Error = ProfileError;

    fn try_from(dto: BindingDto) -> Result<Self, Self::Error> {
        Ok(Self {
            axis: dto.axis,
            shape: shape_from(
                dto.min,
                dto.center,
                dto.max,
                dto.deadzone,
                dto.curve,
                dto.saturation,
                dto.invert,
            ),
        })
    }
}

impl TryFrom<SplitAxisDto> for SplitAxis {
    type Error = ProfileError;

    fn try_from(dto: SplitAxisDto) -> Result<Self, Self::Error> {
        Ok(Self {
            axis: dto.axis,
            low_is_throttle: dto.low_is_throttle.unwrap_or(true),
            shape: shape_from(
                dto.min,
                dto.center,
                dto.max,
                dto.deadzone,
                dto.curve,
                dto.saturation,
                dto.invert,
            ),
        })
    }
}

/// 解析 TOML，并做**结构校验**（未知通道/动作、轴下标越界、缺 id）。
///
/// 校验放在这里而不是使用现场，是为了让"用户写错一份 profile"变成一条可读的
/// 错误 + 回落默认，而不是运行时才发现某个轴永远为 0。
pub fn parse_profiles(text: &str) -> Result<Vec<Profile>, ProfileError> {
    let file: ProfileFile = toml::from_str(text)?;
    let mut out = Vec::with_capacity(file.profile.len());

    for dto in file.profile {
        let id = dto.id.ok_or(ProfileError::MissingId)?;

        let mut axes = BTreeMap::new();
        for (key, binding_dto) in dto.axes {
            let channel =
                Channel::from_key(&key).ok_or_else(|| ProfileError::UnknownChannel(key.clone()))?;
            if usize::from(binding_dto.axis) >= crate::aggregate::MAX_AXES {
                return Err(ProfileError::AxisOutOfRange {
                    id: id.clone(),
                    axis: binding_dto.axis,
                });
            }
            axes.insert(channel, Binding::try_from(binding_dto)?);
        }

        let mut splits = Vec::with_capacity(dto.splits.len());
        for split_dto in dto.splits {
            if usize::from(split_dto.axis) >= crate::aggregate::MAX_AXES {
                return Err(ProfileError::AxisOutOfRange {
                    id: id.clone(),
                    axis: split_dto.axis,
                });
            }
            splits.push(SplitAxis::try_from(split_dto)?);
        }

        let mut buttons = BTreeMap::new();
        for (key, index) in dto.buttons {
            let action =
                Action::from_key(&key).ok_or_else(|| ProfileError::UnknownAction(key.clone()))?;
            buttons.insert(action, index);
        }

        let shift = match dto.shift.as_deref() {
            Some("auto") => ShiftMode::Auto,
            Some("h_pattern") | Some("hpattern") => ShiftMode::HPattern {
                gears: dto.gears.unwrap_or(6),
            },
            _ => ShiftMode::Sequential,
        };

        out.push(Profile {
            id,
            device: DeviceMatch {
                guid_prefix: dto.device.guid_prefix,
                name_contains: dto.device.name_contains,
                vid: dto.device.vid,
                pid: dto.device.pid,
            },
            steering_lock_deg: dto.steering_lock_deg,
            shift,
            axes,
            splits,
            buttons,
            look_sensitivity: dto
                .look_sensitivity
                .filter(|value| value.is_finite() && *value > 0.0)
                .unwrap_or(1.0),
        });
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn device(name: &str, guid: &str) -> DeviceInfo {
        DeviceInfo {
            id: 0,
            guid: guid.to_string(),
            name: name.to_string(),
            vid: Some(0x1234),
            pid: Some(0x5678),
        }
    }

    const SAMPLE: &str = r#"
[[profile]]
id = "test-wheel"
steering_lock_deg = 540.0
shift = "h_pattern"
gears = 6

[profile.device]
name_contains = "Test Wheel"
vid = 0x1234
pid = 0x5678

[profile.axes.steering]
axis = 0
min = -1.0
center = 0.0
max = 1.0
deadzone = 0.02
curve = 1.4

[profile.axes.throttle]
axis = 1
min = 0.0
center = 0.0
max = 1.0

[profile.buttons]
shift_up = 4
shift_down = 5
"#;

    #[test]
    fn parses_a_full_profile() {
        let profiles = parse_profiles(SAMPLE).expect("应当解析成功");
        assert_eq!(profiles.len(), 1);

        let profile = &profiles[0];
        assert_eq!(profile.id, "test-wheel");
        assert_eq!(profile.lock_deg(900.0), 540.0);
        assert_eq!(profile.shift, ShiftMode::HPattern { gears: 6 });
        assert_eq!(profile.button(Action::ShiftUp), Some(4));
        assert_eq!(profile.buttons.len(), 2, "未列出的动作不该被凭空创建");

        let steering = profile.binding(Channel::Steering).expect("转向必须被绑定");
        assert_eq!(steering.axis, 0);
        assert!((steering.shape.curve - 1.4).abs() < 1.0e-6);
        assert!((steering.shape.deadzone - 0.02).abs() < 1.0e-6);
        assert_eq!(steering.shape.min, -1.0);
    }

    #[test]
    fn missing_optional_fields_fall_back_to_defaults() {
        let text = r#"
[[profile]]
id = "minimal"
[profile.device]
name_contains = "Pad"
[profile.axes.throttle]
axis = 5
"#;
        let profile = &parse_profiles(text).expect("最小 profile 也要能解析")[0];
        let throttle = profile.binding(Channel::Throttle).expect("缺省绑上油门");
        assert_eq!(throttle.shape, AxisShape::default(), "整形参数缺省即线性");
        assert_eq!(profile.shift, ShiftMode::Sequential);
        assert_eq!(profile.lock_deg(900.0), 900.0);
    }

    #[test]
    fn rejects_unknown_keys_and_bad_axes() {
        let unknown_channel = r#"
[[profile]]
id = "bad"
[profile.device]
name_contains = "Pad"
[profile.axes.handbrake]
axis = 1
"#;
        assert!(matches!(
            parse_profiles(unknown_channel),
            Err(ProfileError::UnknownChannel(_))
        ));

        let unknown_action = r#"
[[profile]]
id = "bad"
[profile.device]
name_contains = "Pad"
[profile.buttons]
fire_missile = 1
"#;
        assert!(matches!(
            parse_profiles(unknown_action),
            Err(ProfileError::UnknownAction(_))
        ));

        let missing_id = r#"
[[profile]]
[profile.device]
name_contains = "Pad"
"#;
        assert!(matches!(parse_profiles(missing_id), Err(ProfileError::MissingId)));
    }

    #[test]
    fn empty_matcher_never_matches() {
        let matcher = DeviceMatch::default();
        assert!(matcher.score(&device("anything", "abcd")).is_none());
    }

    #[test]
    fn vid_pid_is_more_specific_than_a_name() {
        let by_name = DeviceMatch {
            name_contains: Some("wheel".to_string()),
            ..DeviceMatch::default()
        };
        let by_ids = DeviceMatch {
            vid: Some(0x1234),
            pid: Some(0x5678),
            ..DeviceMatch::default()
        };
        let info = device("Test Wheel", "0300");
        let name_score = by_name.score(&info).unwrap();
        let id_score = by_ids.score(&info).unwrap();
        assert!(id_score > name_score, "VID:PID 必须比名字更具体");
    }

    #[test]
    fn resolution_prefers_vehicle_then_user_then_builtin() {
        let info = device("Test Wheel", "0300");

        let mut profile = Profile::empty();
        profile.id = "builtin".to_string();
        profile.device.name_contains = Some("Wheel".to_string());

        let mut set = ProfileSet::new();
        set.push(ProfileOrigin::Builtin, profile.clone());

        assert_eq!(
            set.effective(&info).0.id,
            "builtin",
            "只有内置时命中最具体的"
        );

        let mut user = profile.clone();
        user.id = "user".to_string();
        set.push(ProfileOrigin::User, user);
        assert_eq!(
            set.effective(&info).0.id,
            "user",
            "同分时高优先级来源胜出"
        );

        let mut vehicle = profile;
        vehicle.id = "vehicle".to_string();
        set.push(ProfileOrigin::Vehicle, vehicle);
        assert_eq!(set.effective(&info).0.id, "vehicle");
        assert_eq!(set.effective(&info).1, ProfileOrigin::Vehicle);
        assert_eq!(set.len_of(ProfileOrigin::User), 1);
    }

    #[test]
    fn effective_never_returns_none() {
        let set = ProfileSet::new();
        let (profile, origin) = set.effective(&device("Unknown", "ffff"));
        assert_eq!(origin, ProfileOrigin::Fallback);
        assert_eq!(profile.id, "empty");
        assert!(profile.axes.is_empty());
    }

    #[test]
    fn split_axis_reads_both_halves() {
        let split = SplitAxis {
            axis: 3,
            shape: AxisShape::ranged(-1.0, 0.0, 1.0),
            low_is_throttle: true,
        };
        assert_eq!(split.read(0.0), (0.0, 0.0));
        let (throttle, brake) = split.read(-1.0);
        assert!((throttle - 1.0).abs() < 1.0e-6 && brake == 0.0);
        let (throttle, brake) = split.read(1.0);
        assert!(throttle == 0.0 && (brake - 1.0).abs() < 1.0e-6);
    }
}
