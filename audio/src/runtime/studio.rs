//! Studio 后端：按 AC 自己的方式播 bank。
//!
//! 一次加载三样东西，然后**只做参数转发**：
//!
//! 1. `FMOD Distance Filter` 插件（车 bank 里写着这个 DSP，不先加载就会
//!    在加载车 bank 时报 `ERR_PLUGIN_MISSING`）；
//! 2. `common.bank`（master bank，混音树 `bus:/` 在这里；单独加载车 bank 时
//!    `getBusCount() == 0`，事件没有总线可挂）；
//! 3. 车 bank（事件本体）。
//!
//! 事件用 `GUIDs.txt` 的 GUID 查（mod 车没有路径表，路径查不到）。每个事件
//! **真实暴露哪些参数**由 `getParameterDescription*` 读出来，后端只设表里有的
//! 参数——不做名字启发式，也不维护"哪条采样在哪个转速"的目录。
//!
//! 混音语义（打滑 / 风 / 胎 / 回火 / 车身）来自车模自己的 `data/sounds.ini`
//! 与 `sfx/engine.ini`，见 [`crate::sound::SoundConfig`]。

use std::collections::BTreeMap;
use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::time::Instant;

use libfmod::{
    ffi, Attributes3d, Bank, EventDescription, EventInstance, Guid, OutputType, PlaybackState,
    StopMode, Studio, Vector,
};

use crate::error::{AudioError, Result};
use crate::manifest::SoundManifest;
use crate::runtime::{SpatialState, VehicleParams};
use crate::sound::{EnginePosition, SoundConfig};

/// master bank 文件名。AC 安装里在 `content/sfx/`，我们随包放在 `bundled/audio/`。
pub const MASTER_BANK: &str = "common.bank";
/// 路径表（只登记官方车）。mod 车用 GUID 查事件，不需要它。
pub const STRINGS_BANK: &str = "common.strings.bank";

/// 总线总增益。
///
/// AC 的 `system/audio.ini [LEVELS]` 不随车模分发，本机也没有；而 992 的
/// `engine_ext` 在 8000 rpm 会到 **+1.9 dBFS**（实测，见 `docs/audio-references.md`）。
/// 固定留 3 dB 余量先把削波消掉，需要更贴原版时用 `VETTURA_AUDIO_GAIN_DB` 覆盖，
/// 或等拿到 `audio.ini` 换成逐总线读数。
pub const DEFAULT_MASTER_GAIN_DB: f32 = -3.0;

/// 标准大气密度（`air_pressure` 参数用；物理侧有真值时应由调用方传入）。
const AIR_DENSITY: f32 = 1.2102;

/// 车外时引擎 / 排气挂点相对车心的前后偏移（米）。AC 的 `computeTransforms` 把
/// 排气挂在后轴再往后 0.5 m，约等于保险杠外侧。
const ENGINE_ANCHOR_M: f32 = 2.4;
/// 座舱里引擎声挂到听者前 / 后 0.5 m（AC 同样用 0.5）。
const COCKPIT_ANCHOR_M: f32 = 0.5;
/// 车体近似盒（半长 / 半宽 / 半高，米）与盒心离地高度。
const BODY_HALF_LENGTH: f32 = 2.2;
const BODY_HALF_WIDTH: f32 = 0.95;
const BODY_HALF_HEIGHT: f32 = 0.55;
const BODY_CENTER_HEIGHT: f32 = 0.55;
/// 车体挡住直达声的比例。
const BODY_OCCLUSION: f32 = 0.55;
/// 涡轮满量程兜底（bar）：车模没写 `[TURBO_n] MAX_BOOST` 时用。
const DEFAULT_MAX_BOOST_BAR: f32 = 1.5;
/// 一次性实例上限：正常只有回火/换挡几条，超了说明有事件没停，先丢最老的。
const MAX_ONESHOTS: usize = 48;

/// 设置后把混音写成 WAV（录视频用）：`scripts/record_ai_lap.py` 靠它拿音轨。
const WRITE_WAV_ENV: &str = "VETTURA_AUDIO_WAV";
/// WAV 录制时每个 DSP buffer 对应的仿真帧率。`--write-movie --fixed-fps 60` 下
/// 一次 `step_audio()` 正好推进一帧，音轨长度与视频长度天然一致。
const WAV_RECORD_FPS: i32 = 60;

/// 设置页的三档音量各自覆盖哪些总线。总线名来自 `common.bank`（23 条）。
const ENGINE_BUSES: &[&str] = &[
    "bus:/grp_engine_ext",
    "bus:/grp_engine_int",
    "bus:/grp_gear_ext",
    "bus:/grp_gear_int",
    "bus:/grp_transmission",
    "bus:/grp_turbo",
    "bus:/grp_limiter",
];
const TYRE_BUSES: &[&str] = &[
    "bus:/grp_skid_ext",
    "bus:/grp_skid_int",
    "bus:/grp_wheel_open",
    "bus:/grp_wheel_closed",
    "bus:/grp_surfaces",
];
const EFFECT_BUSES: &[&str] = &[
    "bus:/grp_backfire_ext",
    "bus:/grp_backfire_int",
    "bus:/grp_bodywork",
    "bus:/grp_collisions",
    "bus:/grp_door",
    "bus:/grp_horn",
    "bus:/grp_tractioncontrol_ext",
    "bus:/grp_tractioncontrol_int",
];

fn db_to_linear(db: f32) -> f32 {
    10.0_f32.powf(db / 20.0)
}

fn fmod_err(context: &str, err: libfmod::Error) -> AudioError {
    AudioError::Fmod(format!("{context}: {err}"))
}

/// `{8-4-4-4-12}` 文本 → FMOD GUID。
pub(crate) fn guid_from_text(text: &str) -> Option<Guid> {
    let trimmed = text.trim().trim_matches(|ch| ch == '{' || ch == '}');
    let mut fields = trimmed.split('-');
    let (data_1, data_2, data_3) = (fields.next()?, fields.next()?, fields.next()?);
    let tail = format!("{}{}", fields.next()?, fields.next()?);
    if tail.len() != 16 {
        return None;
    }
    let mut data_4 = [0_u8; 8];
    for (index, byte) in data_4.iter_mut().enumerate() {
        *byte = u8::from_str_radix(tail.get(index * 2..index * 2 + 2)?, 16).ok()?;
    }
    Some(Guid {
        data_1: u32::from_str_radix(data_1, 16).ok()?,
        data_2: u16::from_str_radix(data_2, 16).ok()?,
        data_3: u16::from_str_radix(data_3, 16).ok()?,
        data_4,
    })
}

/// 事件角色。
///
/// 名字来自 AC 自己的事件表（`GUIDs.txt` 的 `event:/cars/<car>/<name>`），不是
/// 采样名猜测；认不出的名字只当"可触发的一次性事件"处理。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Role {
    EngineExt,
    EngineInt,
    SkidExt,
    SkidInt,
    Wind,
    Wheel,
    Transmission,
    Turbo,
    GearExt,
    GearInt,
    GearGrind,
    BackfireExt,
    BackfireInt,
    Limiter,
    Horn,
    Door,
    Bodywork,
    TractionExt,
    TractionInt,
    Other,
}

impl Role {
    pub(crate) fn from_name(name: &str) -> Self {
        match name {
            "engine_ext" => Self::EngineExt,
            "engine_int" => Self::EngineInt,
            "skid_ext" => Self::SkidExt,
            "skid_int" => Self::SkidInt,
            "wind" => Self::Wind,
            "wheel" => Self::Wheel,
            "transmission" => Self::Transmission,
            "turbo" => Self::Turbo,
            "gear_ext" => Self::GearExt,
            "gear_int" => Self::GearInt,
            "gear_grind" => Self::GearGrind,
            "backfire_ext" => Self::BackfireExt,
            "backfire_int" => Self::BackfireInt,
            "limiter" => Self::Limiter,
            "horn" => Self::Horn,
            "door" => Self::Door,
            "bodywork" => Self::Bodywork,
            "tractioncontrol_ext" => Self::TractionExt,
            "tractioncontrol_int" => Self::TractionInt,
            _ => Self::Other,
        }
    }

    /// 常驻事件：加载时就建实例并起播，之后靠参数/音量驱动，不反复 start。
    fn continuous(self) -> bool {
        matches!(
            self,
            Self::EngineExt
                | Self::EngineInt
                | Self::SkidExt
                | Self::SkidInt
                | Self::Wind
                | Self::Wheel
                | Self::Transmission
                | Self::Turbo
        )
    }
}

/// 一个事件的事件描述 + 它真实暴露的参数名。
struct Voice {
    role: Role,
    description: EventDescription,
    params: Vec<String>,
}

impl Voice {
    /// 只设事件真的有的参数；没有就静默跳过（不同车的参数表不一样）。
    fn set(&self, instance: &EventInstance, name: &str, value: f32) {
        if self.params.iter().any(|param| param == name) && value.is_finite() {
            let _ = instance.set_parameter_by_name(name, value, true);
        }
    }
}

/// 四档音量（线性）。设置页写这里，`apply_mix` 再铺到总线。
#[derive(Debug, Clone, Copy)]
struct MixLevels {
    master: f32,
    engine: f32,
    tyres: f32,
    effects: f32,
}

impl Default for MixLevels {
    fn default() -> Self {
        Self {
            master: 1.0,
            engine: 1.0,
            tyres: 1.0,
            effects: 1.0,
        }
    }
}

/// 一次性实例 + 触发时的基准音量（每帧再乘遮挡）。
struct OneShot {
    instance: EventInstance,
    base_volume: f32,
}

/// Studio 后端。生命周期与 [`crate::runtime::AudioEngine`] 一致。
pub(crate) struct StudioBackend {
    studio: Studio,
    /// master + strings bank：句柄必须活到 `release`，且换车时不卸载。
    banks: Vec<Bank>,
    /// 当前车的 bank。
    car_bank: Option<Bank>,
    voices: BTreeMap<String, Voice>,
    /// 常驻实例（键是事件名）。
    loops: BTreeMap<String, EventInstance>,
    /// 一次性实例：放完自己停，`update` 里回收。
    oneshots: Vec<OneShot>,
    /// 按住播放的事件（喇叭）：按下建实例，松开停。
    held: BTreeMap<String, EventInstance>,
    /// 设置页的四档音量。
    mix: MixLevels,
    car_id: String,
    cockpit: bool,
    params: VehicleParams,
    /// 上一帧油门/挡位，用来判回火与换挡。
    last_throttle: f32,
    last_gear: i32,
    spatial: SpatialState,
    /// 上一帧的车 / 听者位置 + 时间戳，用来估速度（多普勒）。
    prev_car: Option<([f32; 3], Instant)>,
    prev_listener: Option<([f32; 3], Instant)>,
    car_velocity: [f32; 3],
    listener_velocity: [f32; 3],
    /// 上一次设进 FMOD 的 rolloff scale。
    last_rolloff: f32,
    /// 车体遮挡强度（0 = 关；`VETTURA_AUDIO_BODY_OCCLUSION` 可覆盖）。
    body_occlusion: f32,
    /// `[ENGINE] POSITION`：排气在车头还是车尾，决定挂点方向。
    engine_position: EnginePosition,
    /// 断油转速（车模 spec）。`0` = 没设过，不做限转触发。
    redline_rpm: f32,
    /// 上一次放 `limiter` 的时间：限转是"连续弹"，按 8 Hz 重触发而不是每帧。
    last_limiter: Option<Instant>,
    master_bank: Option<PathBuf>,
    /// master 电平表：验收用（峰值 dBFS）。
    meter: Option<libfmod::Dsp>,
    master_gain_db: f32,
    plugin: Option<String>,
    summary: String,
}

impl StudioBackend {
    pub fn start(max_channels: u32) -> Result<Self> {
        let studio = Studio::create().map_err(|err| fmod_err("Studio::create", err))?;
        let channels = i32::try_from(max_channels).unwrap_or(96).max(32);

        // 录视频：输出改成 WAV 写盘（NRT），文件名经 `extradriverdata` 传。
        // 每次 `update()` 只写一个 DSP buffer，所以把 buffer 设成恰好一帧——
        // GDScript 每物理帧调一次 `step_audio()`，音轨就与仿真时间对齐。
        let mut wav_path: Option<CString> = None;
        if let Ok(path) = std::env::var(WRITE_WAV_ENV)
            && !path.is_empty()
        {
            match CString::new(path) {
                Ok(cstring) => {
                    let core = studio
                        .get_core_system()
                        .map_err(|err| fmod_err("Studio::get_core_system", err))?;
                    core.set_output(OutputType::WavWriterNrt)
                        .map_err(|err| fmod_err("set_output(WavWriterNrt)", err))?;
                    let rate = core
                        .get_software_format()
                        .map(|(rate, _, _)| rate)
                        .unwrap_or(48_000)
                        .max(1);
                    let per_frame = u32::try_from(rate / WAV_RECORD_FPS)
                        .unwrap_or(800)
                        .max(64);
                    let _ = core.set_dsp_buffer_size(per_frame, 2);
                    wav_path = Some(cstring);
                }
                Err(_) => {
                    return Err(AudioError::Fmod(format!(
                        "{WRITE_WAV_ENV} 路径含 NUL：无法写成 WAV"
                    )));
                }
            }
        }
        let driver_data = wav_path
            .as_ref()
            .map(|path| path.as_ptr().cast_mut().cast::<std::ffi::c_void>());

        studio
            .initialize(
                channels,
                ffi::FMOD_STUDIO_INIT_NORMAL,
                ffi::FMOD_INIT_NORMAL,
                driver_data,
            )
            .map_err(|err| fmod_err("Studio::initialize", err))?;

        let master_gain_db = std::env::var("VETTURA_AUDIO_GAIN_DB")
            .ok()
            .and_then(|value| value.parse::<f32>().ok())
            .unwrap_or(DEFAULT_MASTER_GAIN_DB);
        let master_bank = std::env::var("VETTURA_MASTER_BANK")
            .ok()
            .map(PathBuf::from);

        let meter = studio
            .get_core_system()
            .ok()
            .and_then(|core| core.get_master_channel_group().ok())
            .and_then(|group| group.get_dsp(0).ok())
            .filter(|dsp| dsp.set_metering_enabled(true, true).is_ok());

        let mut backend = Self {
            studio,
            banks: Vec::new(),
            car_bank: None,
            voices: BTreeMap::new(),
            loops: BTreeMap::new(),
            oneshots: Vec::new(),
            held: BTreeMap::new(),
            mix: MixLevels::default(),
            car_id: String::new(),
            cockpit: false,
            params: VehicleParams::default(),
            last_throttle: 0.0,
            last_gear: 0,
            spatial: SpatialState::default(),
            prev_car: None,
            prev_listener: None,
            car_velocity: [0.0; 3],
            listener_velocity: [0.0; 3],
            last_rolloff: 0.0,
            body_occlusion: std::env::var("VETTURA_AUDIO_BODY_OCCLUSION")
                .ok()
                .and_then(|value| value.parse::<f32>().ok())
                .map_or(BODY_OCCLUSION, |value| value.clamp(0.0, 1.0)),
            engine_position: EnginePosition::Rear,
            redline_rpm: 0.0,
            last_limiter: None,
            master_bank,
            meter,
            master_gain_db,
            plugin: None,
            summary: String::new(),
        };
        backend.plugin = backend.load_distance_filter();
        Ok(backend)
    }

    /// 车 bank 里引用了 `FMOD Distance Filter`；顺序必须是 initialize → plugin → bank。
    fn load_distance_filter(&self) -> Option<String> {
        let core = self.studio.get_core_system().ok()?;
        for candidate in plugin_candidates() {
            if !candidate.is_file() {
                continue;
            }
            let path = candidate.to_string_lossy().into_owned();
            if core.load_plugin(&path, Some(0)).is_ok() {
                return Some(path);
            }
        }
        None
    }

    /// `[ENGINE] POSITION`：引擎 / 排气挂点朝车头还是车尾。
    pub fn set_engine_position(&mut self, position: EnginePosition) {
        self.engine_position = position;
    }

    /// 断油转速；`0` 关闭限转触发。
    pub fn set_redline_rpm(&mut self, rpm: f32) {
        self.redline_rpm = if rpm.is_finite() && rpm > 0.0 { rpm } else { 0.0 };
    }

    /// 设置一档音量（线性 0..1）。`master` 是总音量，其余按总线分组。
    pub fn set_mix_volume(&mut self, group: &str, volume: f32) -> Result<()> {
        let volume = if volume.is_finite() {
            volume.clamp(0.0, 1.0)
        } else {
            1.0
        };
        match group {
            "master" => self.mix.master = volume,
            "engine" => self.mix.engine = volume,
            "tyres" => self.mix.tyres = volume,
            "effects" => self.mix.effects = volume,
            other => return Err(AudioError::UnknownMixGroup(other.to_owned())),
        }
        self.apply_mix();
        Ok(())
    }

    /// 把当前音量铺到总线和分组总线。
    ///
    /// `bus:/` 同时承担固定余量（`master_gain_db`）与玩家总音量；分组总线只乘玩家值。
    fn apply_mix(&self) {
        if let Ok(bus) = self.studio.get_bus("bus:/") {
            let _ = bus.set_volume(db_to_linear(self.master_gain_db) * self.mix.master);
        }
        for (paths, level) in [
            (ENGINE_BUSES, self.mix.engine),
            (TYRE_BUSES, self.mix.tyres),
            (EFFECT_BUSES, self.mix.effects),
        ] {
            for path in paths {
                if let Ok(bus) = self.studio.get_bus(path) {
                    let _ = bus.set_volume(level);
                }
            }
        }
    }

    /// 暂停 / 恢复整条 `bus:/`（设置弹窗打开、切到后台时用）。
    ///
    /// 暂停的是混音总线，实例和参数都还在，恢复后从当前状态继续。
    pub fn set_paused(&mut self, paused: bool) {
        if let Ok(bus) = self.studio.get_bus("bus:/") {
            let _ = bus.set_paused(paused);
        }
    }

    /// 按住播放（喇叭）：按下建实例，松开用 [`Self::stop_held`]。
    pub fn start_held(&mut self, name: &str) {
        if self.held.contains_key(name) {
            return;
        }
        let Some(voice) = self.voices.get(name) else {
            return;
        };
        if voice.role.continuous() {
            return;
        }
        let Ok(instance) = voice.description.create_instance() else {
            return;
        };
        let anchor = self.engine_anchor();
        let _ = instance.set_3d_attributes(self.object_attributes(anchor));
        let _ = instance.set_volume(1.0 - self.instance_occlusion(anchor));
        if instance.start().is_ok() {
            self.held.insert(name.to_owned(), instance);
        } else {
            let _ = instance.release();
        }
    }

    /// 停掉按住播放的事件。
    pub fn stop_held(&mut self, name: &str) {
        if let Some(instance) = self.held.remove(name) {
            let _ = instance.stop(StopMode::Immediate);
            let _ = instance.release();
        }
    }

    pub fn set_master_bank(&mut self, path: impl AsRef<Path>) {
        self.master_bank = Some(path.as_ref().to_path_buf());
    }

    pub fn car_id(&self) -> Option<&str> {
        if self.car_id.is_empty() {
            None
        } else {
            Some(&self.car_id)
        }
    }

    pub fn event_names(&self) -> Vec<&str> {
        self.voices.keys().map(String::as_str).collect()
    }

    /// master 总线峰值（dBFS）。`-inf` 表示静音。
    pub fn peak_db(&self) -> f32 {
        let Some(dsp) = &self.meter else {
            return f32::NEG_INFINITY;
        };
        let Ok((info, _)) = dsp.get_metering_info() else {
            return f32::NEG_INFINITY;
        };
        let channels = usize::try_from(info.numchannels).unwrap_or(0).clamp(1, 32);
        if info.numsamples <= 0 {
            return f32::NEG_INFINITY;
        }
        let peak = info
            .peaklevel
            .iter()
            .take(channels)
            .fold(0.0_f32, |peak, level| peak.max(*level));
        if peak > 1e-9 {
            20.0 * peak.log10()
        } else {
            f32::NEG_INFINITY
        }
    }

    pub fn summary(&self) -> String {
        self.summary.clone()
    }

    pub fn set_view(&mut self, cockpit: bool) {
        self.cockpit = cockpit;
    }

    pub fn set_spatial(&mut self, spatial: SpatialState) {
        self.spatial = spatial;
    }

    pub fn set_vehicle_state(&mut self, params: VehicleParams) {
        self.params = params;
    }

    /// 加载车 bank 并建好所有实例。
    pub fn load_manifest(&mut self, manifest: &SoundManifest) -> Result<()> {
        self.stop_car();
        self.ensure_master()?;

        let car_bank = self
            .studio
            .load_bank_file(
                manifest.bank_path().to_string_lossy().as_ref(),
                ffi::FMOD_STUDIO_LOAD_BANK_NORMAL,
            )
            .map_err(|err| {
                fmod_err(
                    &format!("加载车 bank {}", manifest.bank_path().display()),
                    err,
                )
            })?;

        let mut missing = Vec::new();
        for event in manifest.events() {
            // 官方车能按路径查（strings bank 里有表），mod 车只能按 GUID。
            let description = guid_from_text(&event.guid).and_then(|guid| {
                self.studio
                    .get_event_by_id(guid)
                    .ok()
                    .or_else(|| self.studio.get_event(&format!("event:/{}", event.path)).ok())
            });
            let Some(description) = description else {
                missing.push(event.name.clone());
                continue;
            };
            let params = parameter_names(&description);
            self.voices.insert(
                event.name.clone(),
                Voice {
                    role: Role::from_name(&event.name),
                    description,
                    params,
                },
            );
        }
        self.car_bank = Some(car_bank);
        self.car_id = manifest.car_id().to_owned();
        self.spawn_loops();

        let console = self
            .voices
            .values()
            .filter(|voice| voice.role.continuous())
            .count();
        self.summary = format!(
            "studio: {} 事件（{} 常驻）{}",
            self.voices.len(),
            console,
            if missing.is_empty() {
                String::new()
            } else {
                format!("，{} 条查不到：{}", missing.len(), missing.join(","))
            }
        );
        Ok(())
    }

    /// 卸载车 bank 与所有实例（换车前调用）。
    pub fn stop_car(&mut self) {
        for (_, instance) in std::mem::take(&mut self.loops) {
            let _ = instance.stop(StopMode::Immediate);
            let _ = instance.release();
        }
        for shot in std::mem::take(&mut self.oneshots) {
            let _ = shot.instance.stop(StopMode::Immediate);
            let _ = shot.instance.release();
        }
        for (_, instance) in std::mem::take(&mut self.held) {
            let _ = instance.stop(StopMode::Immediate);
            let _ = instance.release();
        }
        if let Some(bank) = self.car_bank.take() {
            let _ = bank.unload();
        }
        self.voices.clear();
        self.car_id.clear();
        self.summary.clear();
    }

    /// 每帧：推参数 → 电平/音高 → `studio.update()`。
    pub fn update(&mut self, sound: &SoundConfig) -> Result<()> {
        self.reap_oneshots();
        self.trigger_state_events(sound);
        self.update_space();
        self.update_loops(sound);
        self.update_oneshots();
        self.studio
            .update()
            .map_err(|err| fmod_err("Studio::update", err))
    }

    /// 手动触发一个一次性事件（喇叭/车门等由游戏侧决定时机）。
    pub fn trigger(&mut self, name: &str) {
        let Some(voice) = self.voices.get(name) else {
            return;
        };
        if voice.role.continuous() {
            return;
        }
        if let Ok(instance) = voice.description.create_instance() {
            voice.set(&instance, "state", 1.0);
            let anchor = self.engine_anchor();
            let _ = instance.set_3d_attributes(self.object_attributes(anchor));
            if instance.start().is_ok() {
                self.push_oneshot(OneShot {
                    instance,
                    base_volume: 1.0,
                });
            } else {
                let _ = instance.release();
            }
        }
    }

    /// master bank 只加载一次；路径来源依次是：显式设置 → 环境变量 → 默认落点。
    fn ensure_master(&mut self) -> Result<()> {
        if !self.banks.is_empty() {
            return Ok(());
        }
        let path = self
            .master_bank
            .clone()
            .or_else(|| {
                default_master_candidates()
                    .into_iter()
                    .find(|candidate| candidate.is_file())
            })
            .ok_or_else(|| {
                AudioError::MissingBank(
                    default_master_candidates()
                        .first()
                        .cloned()
                        .unwrap_or_else(|| PathBuf::from(MASTER_BANK)),
                )
            })?;

        let bank = self
            .studio
            .load_bank_file(path.to_string_lossy().as_ref(), ffi::FMOD_STUDIO_LOAD_BANK_NORMAL)
            .map_err(|err| fmod_err(&format!("加载 master bank {}", path.display()), err))?;
        let buses = bank.get_bus_count().unwrap_or(0);
        let events = bank.get_event_count().unwrap_or(0);
        self.banks.push(bank);

        // 路径表是可选的：只登记官方车，缺了不影响 GUID 查事件。
        let strings = path.parent().map(|dir| dir.join(STRINGS_BANK));
        if let Some(strings) = strings
            && strings.is_file()
            && let Ok(bank) = self.studio.load_bank_file(
                strings.to_string_lossy().as_ref(),
                ffi::FMOD_STUDIO_LOAD_BANK_NORMAL,
            )
        {
            self.banks.push(bank);
        }

        // 总线总增益 + 玩家音量：AC 的 [LEVELS] 不随车分发，这里留固定余量。
        self.apply_mix();
        self.summary = format!("master bus={buses} event={events}");
        Ok(())
    }

    /// 常驻事件：加载时建实例、起播，之后只改参数/音量。
    fn spawn_loops(&mut self) {
        let roles: Vec<String> = self
            .voices
            .iter()
            .filter(|(_, voice)| voice.role.continuous())
            .map(|(name, _)| name.clone())
            .collect();
        for name in roles {
            let Some(voice) = self.voices.get(&name) else {
                continue;
            };
            let Ok(instance) = voice.description.create_instance() else {
                continue;
            };
            // 采样先加载好，免得第一个参数到达时还在流式加载（会静音一拍）。
            let _ = voice.description.load_sample_data();
            if instance.start().is_err() {
                let _ = instance.release();
                continue;
            }
            // 常驻事件默认静音，等参数/音量把它带进来（引擎除外，下面立刻给电平）。
            let _ = instance.set_volume(0.0);
            self.loops.insert(name, instance);
        }
    }

    fn reap_oneshots(&mut self) {
        let mut alive = Vec::with_capacity(self.oneshots.len());
        for shot in std::mem::take(&mut self.oneshots) {
            match shot.instance.get_playback_state() {
                // 查不出状态说明这个实例已经失效（bank 卸载过、句柄被系统回收），
                // 与"放完了"等价，都必须 `release`：`libfmod` 的 `EventInstance`
                // 是 `Copy` 且没有 `Drop` 实现，丢进 `Err(_) => {}` 就再也释放不掉，
                // 一个实例占一个 FMOD 句柄，查询持续失败时会一路累积。
                Ok(PlaybackState::Stopped) | Err(_) => {
                    let _ = shot.instance.release();
                }
                Ok(_) => alive.push(shot),
            }
        }
        self.oneshots = alive;
    }

    /// 换挡 / 回火这两类事件由车辆状态边沿触发，阈值全部来自 `sounds.ini`。
    fn trigger_state_events(&mut self, sound: &SoundConfig) {
        let gear = self.params.gear;
        if gear != self.last_gear && gear != 0 && self.last_gear != 0 {
            // AC 的 `state`：升挡 1、降挡 0。
            let state = if gear > self.last_gear { 1.0 } else { 0.0 };
            let name = if self.cockpit { "gear_int" } else { "gear_ext" };
            self.play(name, &[("state", state)]);
        }
        self.last_gear = gear;

        let throttle = self.params.throttle;
        if self.last_throttle > sound.backfire_trigger_gas
            && throttle < sound.backfire_max_gas
            && (sound.backfire_min_rpm..=sound.backfire_max_rpm).contains(&self.params.rpm)
        {
            let name = if self.cockpit {
                "backfire_int"
            } else {
                "backfire_ext"
            };
            self.play_with_volume(name, &[("throttle", throttle)], sound.backfire_volume_out);
        }
        self.last_throttle = throttle;

        // 限转：AC 是硬断油，`limiter` 事件跟着弹。每 120 ms 重触发一次
        // （8 Hz 左右），参数用事件默认值——`decay` 的语义还没对上。
        if self.redline_rpm > 0.0 && self.params.rpm >= self.redline_rpm - 25.0 {
            let now = Instant::now();
            let due = self
                .last_limiter
                .is_none_or(|last| now.duration_since(last).as_millis() >= 120);
            if due {
                self.play("limiter", &[]);
                self.last_limiter = Some(now);
            }
        } else {
            self.last_limiter = None;
        }
    }

    fn play(&mut self, name: &str, params: &[(&str, f32)]) {
        self.play_with_volume(name, params, 1.0);
    }

    fn play_with_volume(&mut self, name: &str, params: &[(&str, f32)], volume: f32) {
        let Some(voice) = self.voices.get(name) else {
            return;
        };
        let Ok(instance) = voice.description.create_instance() else {
            return;
        };
        for (param, value) in params {
            voice.set(&instance, param, *value);
        }
        let anchor = self.engine_anchor();
        let _ = instance.set_3d_attributes(self.object_attributes(anchor));
        let _ = instance.set_volume(volume * (1.0 - self.instance_occlusion(anchor)));
        if instance.start().is_ok() {
            self.push_oneshot(OneShot {
                instance,
                base_volume: volume,
            });
        } else {
            let _ = instance.release();
        }
    }

    /// 本帧空间：估速度 → 设 rolloff → 设监听者。
    fn update_space(&mut self) {
        let now = Instant::now();
        self.car_velocity = estimate_velocity(&mut self.prev_car, self.spatial.car_position, now);
        self.listener_velocity =
            estimate_velocity(&mut self.prev_listener, self.spatial.listener_position, now);

        // `distance_scale` 落到 FMOD 的 rolloff scale（AC 的 `setDistanceScale` 就是
        // `set3DSettings(1, 1, scale)`）。注意方向：**越大衰减越快**，1.0 是默认。
        let scale = self.spatial.distance_scale.clamp(0.01, 64.0);
        if (scale - self.last_rolloff).abs() > 1e-4 {
            if let Ok(core) = self.studio.get_core_system() {
                let _ = core.set_3d_settings(1.0, 1.0, scale);
            }
            self.last_rolloff = scale;
        }

        let _ = self.studio.set_listener_attributes(
            0,
            Attributes3d {
                position: Vector::from(self.spatial.listener_position),
                velocity: Vector::from(self.listener_velocity),
                forward: Vector::from(normalize(self.spatial.listener_forward)),
                up: Vector::from(normalize_or(self.spatial.listener_up, [0.0, 1.0, 0.0])),
            },
            None,
        );
    }

    /// 引擎 / 排气挂点：车外挂在保险杠外，座舱里挂到听者前 / 后 0.5 m。
    ///
    /// 挂点的方向来自 `[ENGINE] POSITION`（`rear` = 朝车尾）。
    fn engine_anchor(&self) -> [f32; 3] {
        let forward = normalize(self.spatial.car_forward);
        let sign = match self.engine_position {
            EnginePosition::Front => 1.0,
            EnginePosition::Rear => -1.0,
        };
        let (base, distance) = if self.cockpit {
            (self.spatial.listener_position, COCKPIT_ANCHOR_M)
        } else {
            (self.spatial.car_position, ENGINE_ANCHOR_M)
        };
        offset(base, forward, sign * distance)
    }

    /// 实例的 3D 属性：位置 + 车速 + 车头朝向（`Event Cone Angle` 吃这个）。
    fn object_attributes(&self, position: [f32; 3]) -> Attributes3d {
        Attributes3d {
            position: Vector::from(position),
            velocity: Vector::from(self.car_velocity),
            forward: Vector::from(normalize(self.spatial.car_forward)),
            up: Vector::from([0.0, 1.0, 0.0]),
        }
    }

    /// 车体挡住这个挂点多少（0..1）。
    ///
    /// AC 用 FMOD 几何（`getGeometryOcclusion`）算；我们没有把几何上传给 FMOD，
    /// 所以把车体近似成一个盒子：听者与挂点的连线穿过盒子就算挡住。挂点本来就在
    /// 车身里（风噪 / 胎噪 / 传动）或听者本来就在车里（座舱）时不判。
    fn body_occlusion(&self, anchor: [f32; 3]) -> f32 {
        if self.body_occlusion <= 0.0 {
            return 0.0;
        }
        let forward = normalize(self.spatial.car_forward);
        let right = normalize_or(cross(forward, [0.0, 1.0, 0.0]), [1.0, 0.0, 0.0]);
        let up = cross(right, forward);
        let origin = offset(self.spatial.car_position, up, BODY_CENTER_HEIGHT);
        let to_local = |point: [f32; 3]| -> [f32; 3] {
            let delta = [
                point[0] - origin[0],
                point[1] - origin[1],
                point[2] - origin[2],
            ];
            [dot(delta, right), dot(delta, up), dot(delta, forward)]
        };
        let listener = to_local(self.spatial.listener_position);
        let anchor = to_local(anchor);
        let half = [BODY_HALF_WIDTH, BODY_HALF_HEIGHT, BODY_HALF_LENGTH];
        // 听者在车里 = 座舱麦克风；挂点在车里 = 本来就在车身上。都不算遮挡。
        if inside_box(listener, half) || inside_box(anchor, half) {
            return 0.0;
        }
        if segment_hits_box(listener, anchor, half) {
            self.body_occlusion
        } else {
            0.0
        }
    }

    /// 某个挂点的最终遮挡：游戏侧给的显式值 + 车体几何，取大的那个。
    fn instance_occlusion(&self, anchor: [f32; 3]) -> f32 {
        self.spatial
            .occlusion
            .clamp(0.0, 1.0)
            .max(self.body_occlusion(anchor))
    }

    fn update_loops(&mut self, sound: &SoundConfig) {
        let params = self.params;
        let speed_ms = params.speed / 3.6;
        let rpm_norm = (params.rpm / 9000.0).clamp(0.0, 1.0);
        let speed_norm = (params.speed / 300.0).clamp(0.0, 1.0);
        let engine_volume = sound.engine.mix_volume(self.cockpit);
        let explicit = self.spatial.occlusion.clamp(0.0, 1.0);
        let gain = 1.0 - explicit;
        let engine_anchor = self.engine_anchor();
        let engine_occlusion = explicit.max(self.body_occlusion(engine_anchor));
        // `[TURBO_n] MAX_BOOST` 是 bar 的满量程；车模没写就退回经验值。
        let max_boost = if sound.engine.max_boost_bar > 0.0 {
            sound.engine.max_boost_bar
        } else {
            DEFAULT_MAX_BOOST_BAR
        };

        for (name, instance) in &self.loops {
            let Some(voice) = self.voices.get(name) else {
                continue;
            };
            match voice.role {
                Role::EngineExt | Role::EngineInt => {
                    let active = (voice.role == Role::EngineExt) != self.cockpit;
                    voice.set(instance, "rpms", params.rpm);
                    voice.set(instance, "throttle", params.throttle);
                    let _ = instance.set_3d_attributes(self.object_attributes(engine_anchor));
                    // 车内录音（`engine_int`）不吃车体遮挡；车外那条会。
                    let occlusion = if voice.role == Role::EngineExt {
                        engine_occlusion
                    } else {
                        explicit
                    };
                    let _ = instance.set_volume(if active {
                        engine_volume * (1.0 - occlusion)
                    } else {
                        0.0
                    });
                }
                Role::SkidExt | Role::SkidInt => {
                    let active = (voice.role == Role::SkidExt) != self.cockpit;
                    let slip_norm = ((params.slip - 0.05) / 0.30).clamp(0.0, 1.0);
                    // `[SKIDS] ENTRY_POINT` 判的是轮胎载荷；调用方没给载荷就只用 slip。
                    let load_gate = if params.tyre_load > 0.0 {
                        ((params.tyre_load - sound.skid_entry_point)
                            / (1.0 - sound.skid_entry_point).max(0.05))
                            .clamp(0.0, 1.0)
                    } else {
                        1.0
                    };
                    let pitch = (sound.skid_pitch_base + sound.skid_pitch_gain * speed_norm)
                        .clamp(0.3, 2.0);
                    let _ = instance.set_pitch(pitch);
                    let _ =
                        instance.set_3d_attributes(self.object_attributes(self.spatial.car_position));
                    let _ = instance.set_volume(if active {
                        sound.skid_mix_volume * slip_norm * load_gate * gain
                    } else {
                        0.0
                    });
                }
                Role::Wind => {
                    voice.set(instance, "speed", params.speed);
                    voice.set(instance, "air_pressure", AIR_DENSITY);
                    let pitch = sound.speed_pitch(
                        speed_ms,
                        sound.wind_pitch_reference,
                        sound.wind_pitch_gain,
                    );
                    let _ = instance.set_pitch(pitch);
                    let _ =
                        instance.set_3d_attributes(self.object_attributes(self.spatial.car_position));
                    let _ = instance.set_volume(sound.wind_volume(speed_ms) * gain);
                }
                Role::Wheel => {
                    voice.set(instance, "speed", params.speed);
                    voice.set(instance, "brake", params.brake);
                    let _ = instance.set_pitch(sound.speed_pitch(
                        speed_ms,
                        sound.tyre_pitch_reference,
                        sound.tyre_pitch_gain,
                    ));
                    let _ =
                        instance.set_3d_attributes(self.object_attributes(self.spatial.car_position));
                    let _ = instance.set_volume(sound.tyre_volume(speed_ms) * gain);
                }
                Role::Transmission => {
                    voice.set(instance, "drivetrain_speed", params.speed);
                    voice.set(instance, "throttle", params.throttle);
                    let _ =
                        instance.set_3d_attributes(self.object_attributes(self.spatial.car_position));
                    // 之前漏了这句：spawn 时音量归零，传动声一直是静音。
                    let _ = instance.set_volume(gain);
                }
                Role::Turbo => {
                    let boost = if params.turbo_bar > 0.0 {
                        (params.turbo_bar / max_boost).clamp(0.0, 1.0)
                    } else {
                        params.throttle * rpm_norm
                    };
                    voice.set(instance, "boost", boost);
                    voice.set(instance, "bov", 0.0);
                    let _ =
                        instance.set_3d_attributes(self.object_attributes(self.spatial.car_position));
                    let _ = instance.set_volume(gain);
                }
                _ => {}
            }
        }
    }

    /// 一次性实例：位置跟着车走，音量每帧乘遮挡。
    fn update_oneshots(&mut self) {
        let anchor = self.engine_anchor();
        let gain = 1.0 - self.instance_occlusion(anchor);
        for shot in &self.oneshots {
            let _ = shot.instance.set_volume(shot.base_volume * gain);
            let _ = shot
                .instance
                .set_3d_attributes(self.object_attributes(anchor));
        }
        for instance in self.held.values() {
            let _ = instance.set_volume(gain);
            let _ = instance.set_3d_attributes(self.object_attributes(anchor));
        }
    }

    fn push_oneshot(&mut self, shot: OneShot) {
        if self.oneshots.len() >= MAX_ONESHOTS {
            let oldest = self.oneshots.remove(0);
            let _ = oldest.instance.stop(StopMode::Immediate);
            let _ = oldest.instance.release();
        }
        self.oneshots.push(shot);
    }
}

/// 一帧里的速度估计：位置差 / 时间差，异常帧（卡顿、切场景）返回 0。
fn estimate_velocity(
    previous: &mut Option<([f32; 3], Instant)>,
    position: [f32; 3],
    now: Instant,
) -> [f32; 3] {
    let velocity = match previous {
        Some((last, at)) => {
            let dt = now.duration_since(*at).as_secs_f32();
            if (1e-3..0.5).contains(&dt) {
                let inverse = 1.0 / dt;
                [
                    ((position[0] - last[0]) * inverse).clamp(-200.0, 200.0),
                    ((position[1] - last[1]) * inverse).clamp(-200.0, 200.0),
                    ((position[2] - last[2]) * inverse).clamp(-200.0, 200.0),
                ]
            } else {
                [0.0; 3]
            }
        }
        None => [0.0; 3],
    };
    *previous = Some((position, now));
    velocity
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(vector: [f32; 3]) -> [f32; 3] {
    normalize_or(vector, [0.0, 0.0, -1.0])
}

fn normalize_or(vector: [f32; 3], fallback: [f32; 3]) -> [f32; 3] {
    let length = dot(vector, vector).sqrt();
    if length > 1e-6 {
        [
            vector[0] / length,
            vector[1] / length,
            vector[2] / length,
        ]
    } else {
        fallback
    }
}

fn offset(base: [f32; 3], direction: [f32; 3], distance: f32) -> [f32; 3] {
    [
        base[0] + direction[0] * distance,
        base[1] + direction[1] * distance,
        base[2] + direction[2] * distance,
    ]
}

fn inside_box(point: [f32; 3], half: [f32; 3]) -> bool {
    (0..3).all(|axis| point[axis].abs() <= half[axis])
}

/// 线段 `a → b` 是否穿过以原点为中心、半长为 `half` 的盒子（slab 法）。
fn segment_hits_box(a: [f32; 3], b: [f32; 3], half: [f32; 3]) -> bool {
    let mut enter = 0.0_f32;
    let mut exit = 1.0_f32;
    for axis in 0..3 {
        let direction = b[axis] - a[axis];
        let extent = half[axis];
        if direction.abs() < 1e-6 {
            if a[axis].abs() > extent {
                return false;
            }
            continue;
        }
        let mut near = (-extent - a[axis]) / direction;
        let mut far = (extent - a[axis]) / direction;
        if near > far {
            std::mem::swap(&mut near, &mut far);
        }
        enter = enter.max(near);
        exit = exit.min(far);
        if enter > exit {
            return false;
        }
    }
    true
}

impl std::fmt::Debug for StudioBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StudioBackend")
            .field("car_id", &self.car_id)
            .field("events", &self.voices.len())
            .field("loops", &self.loops.len())
            .field("master_gain_db", &self.master_gain_db)
            .finish()
    }
}

impl Drop for StudioBackend {
    fn drop(&mut self) {
        self.stop_car();
        let _ = self.studio.release();
    }
}

/// 事件**可写**的参数名。
///
/// `Distance` / `Event Cone Angle` 这类是 Studio 的内置参数：带 `READONLY` 标志，
/// 由 3D 属性算出来，`setParameterValue` 会被拒。收表时就把它们剔掉，免得每帧
/// 发一批注定失败的调用。
fn parameter_names(description: &EventDescription) -> Vec<String> {
    let count = description
        .get_parameter_description_count()
        .unwrap_or(0)
        .max(0);
    (0..count)
        .filter_map(|index| description.get_parameter_description_by_index(index).ok())
        .filter(|parameter| parameter.flags & ffi::FMOD_STUDIO_PARAMETER_READONLY == 0)
        .map(|parameter| parameter.name)
        .collect()
}

/// `FMOD Distance Filter` 的候选路径（导出包放在可执行文件旁边，开发时在 `.cache`）。
fn plugin_candidates() -> Vec<PathBuf> {
    let name = if cfg!(target_os = "windows") {
        "fmod_distance_filter.dll"
    } else if cfg!(target_os = "macos") {
        "libfmod_distance_filter.dylib"
    } else {
        "libfmod_distance_filter.so"
    };
    let mut out = Vec::new();
    if let Some(path) = std::env::var_os("VETTURA_DISTANCE_FILTER") {
        out.push(PathBuf::from(path));
    }
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        out.push(dir.join(name));
    }
    out.push(PathBuf::from(name));
    out.push(PathBuf::from(".cache/fmod/runtime/macos").join(name));
    out.push(PathBuf::from(".cache/fmod/runtime/linux").join(name));
    out
}

/// master bank 的默认落点：导出包 → 工作目录 → 开发缓存。
fn default_master_candidates() -> Vec<PathBuf> {
    let mut out = Vec::new();
    if let Some(dir) = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(Path::to_path_buf))
    {
        out.push(dir.join("bundled/audio").join(MASTER_BANK));
        out.push(dir.join(MASTER_BANK));
    }
    out.push(PathBuf::from("bundled/audio").join(MASTER_BANK));
    out.push(PathBuf::from(".cache/ac/sfx").join(MASTER_BANK));
    out
}

#[cfg(test)]
mod tests {
    use super::{Role, guid_from_text};

    #[test]
    fn parses_the_guid_text_ac_writes() {
        let guid = guid_from_text("{79ABA212-4247-42AF-B172-D4388280680F}").expect("guid");
        assert_eq!(guid.data_1, 0x79AB_A212);
        assert_eq!(guid.data_2, 0x4247);
        assert_eq!(guid.data_3, 0x42AF);
        assert_eq!(guid.data_4[0], 0xB1);
        assert_eq!(guid.data_4[7], 0x0F);
        assert!(guid_from_text("not-a-guid").is_none());
        assert!(guid_from_text("{79ABA212-4247-42AF}").is_none());
    }

    #[test]
    fn the_body_box_only_blocks_crossing_segments() {
        let half = [1.0, 1.0, 2.0];
        // 相机在车尾后方 6 m、车头挂点在车前 3 m：连线穿过车体。
        assert!(super::segment_hits_box([0.0, 0.0, -6.0], [0.0, 0.0, 3.0], half));
        // 相机和挂点都在车尾后面：不穿。
        assert!(!super::segment_hits_box([0.0, 0.0, -6.0], [0.0, 0.0, -3.0], half));
        // 侧面绕过（x 超出半宽）：不穿。
        assert!(!super::segment_hits_box([3.0, 0.0, 0.0], [3.0, 0.0, 5.0], half));
        // 端点在盒内算穿过（这里是调用方会提前排除的情况，函数本身如实回答）。
        assert!(super::segment_hits_box([0.0, 0.0, 0.0], [0.0, 0.0, 5.0], half));
    }

    #[test]
    fn inside_box_is_inclusive_on_the_faces() {
        let half = [1.0, 1.0, 2.0];
        assert!(super::inside_box([0.0, 0.0, 0.0], half));
        assert!(super::inside_box([1.0, 0.0, 0.0], half));
        assert!(!super::inside_box([1.01, 0.0, 0.0], half));
    }

    #[test]
    fn roles_come_from_the_event_table_not_from_samples() {
        assert_eq!(Role::from_name("engine_ext"), Role::EngineExt);
        assert_eq!(Role::from_name("tractioncontrol_int"), Role::TractionInt);
        assert_eq!(Role::from_name("some_mod_noise"), Role::Other);
        // 常驻集合：引擎/打滑/风/胎/传动/涡轮。一次性事件不能进这个集合。
        for name in ["engine_ext", "engine_int", "skid_ext", "wind", "wheel"] {
            assert!(Role::from_name(name).continuous(), "{name}");
        }
        for name in ["backfire_ext", "gear_int", "limiter", "horn", "door"] {
            assert!(!Role::from_name(name).continuous(), "{name}");
        }
    }
}
