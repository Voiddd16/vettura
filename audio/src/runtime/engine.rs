//! 真正的 FMOD 实现：Core API 直接播放 bank 内嵌的 FSB5 采样。
//!
//! 为什么不用 Studio 事件：AC 的 `.bank` 是 FEV/Designer 容器，`BUS ` 节点是
//! FEV 自己的混音器，Studio runtime 看不到 `bus:/` 树（`Bank::getBusCount() == 0`），
//! 事件 `start()` 之后实例会被销毁，永远没有声音。唯一能出声的路径是从 bank
//! 里切出 FSB5、按角色分层、用 Core API 自己混音。
//!
//! 混音结构：
//!
//! ```text
//! 每条采样 channel ──► ChannelGroup("vettura-car") ──► Limiter(-1 dB) ──► 输出
//! ```
//!
//! 整个模块只在 build.rs 找到本地 SDK（`fmod_sdk_found`）时编译；没有 SDK 时
//! [`super::AudioEngine`] 保留完整 API，但所有运行时操作返回 `NotLinked`。

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use libfmod::{Channel, ChannelGroup, Dsp, DspType, Init, Mode, OutputType, Sound, System};

use super::VehicleParams;
use super::roles::{
    SamplePosition, SampleRole, SampleView, band_rpm, classify, reference_rpm, sample_position,
    sample_view,
};
use crate::error::{AudioError, Result};
use crate::manifest::SoundManifest;

/// 车辆总线总音量：先给 limiter 留 4 dB headroom，避免多层叠加把 limiter 顶死。
const MASTER_GAIN: f32 = 2.0;
/// 下面这些是**分层配比**，不是采样自身增益。AC 的采样已经按角色做过电平，
/// 这里只负责"引擎/风/胎/传动"之间的相对关系；绝对电平由 limiter 兜底。
const GAIN_IDLE: f32 = 0.34;
const GAIN_ON: f32 = 0.55;
const GAIN_OFF: f32 = 0.45;
const GAIN_WIND: f32 = 0.20;
const GAIN_TYRE: f32 = 0.22;
const GAIN_SKID: f32 = 0.55;
const GAIN_TURBO: f32 = 0.22;
const GAIN_TRACTION: f32 = 0.30;
const GAIN_TRANSMISSION: f32 = 0.07;
const ONE_SHOT_VOLUME: f32 = 0.50;
const BACKFIRE_VOLUME: f32 = 0.45;
/// 引擎层允许的变调范围（相对采样录制转速）。AC 的 autopitch 本来就是宽范围，
/// 之前夹到 0.75–1.20 会让高转听起来"上不去"。
const ENGINE_PITCH_MIN: f32 = 0.60;
const ENGINE_PITCH_MAX: f32 = 1.60;

/// 真正的 FMOD 实现：只在 build.rs 找到本地 SDK 时编译。
#[derive(Debug)]
pub(super) struct FmodEngine {
    system: System,
    /// 车辆总线：所有采样先挂到这里，再进 limiter。
    group: ChannelGroup,
    limiter: Dsp,
    manifest: Option<SoundManifest>,
    fallback: Option<FallbackAudio>,
    cache_dir: Option<PathBuf>,
    /// 每帧由 GDScript 推上来的车辆状态；`update()` 统一消费一次。
    params: VehicleParams,
    cockpit: bool,
    /// WAV 输出模式下保持文件名存活（FMOD 在 initialize 时读取这块内存）。
    _wav_path: Option<CString>,
}

/// 一个循环播放的采样。
#[derive(Debug)]
struct LoopSample {
    name: String,
    /// 子采样句柄：容器已经持有它，这里只是防止未来改动时误释放。
    _sound: Sound,
    channel: Channel,
    /// 采样录制时的转速：`pitch = rpm / reference_rpm`。
    reference_rpm: f32,
    /// bank 里这个采样在 rpm 参数上的区间；区间外不参与混音。
    rpm_range: Option<(f32, f32)>,
    view: SampleView,
    /// 车头 / 车尾麦克风位置：车外视角只选一侧，避免前后录音叠加产生梳状滤波。
    position: SamplePosition,
}

impl LoopSample {
    fn usable(&self, cockpit: bool, rpm: f32) -> bool {
        if !self.view.matches(cockpit) {
            return false;
        }
        self.rpm_range
            .is_none_or(|(start, end)| rpm >= start && rpm <= end)
    }
}

impl Drop for LoopSample {
    fn drop(&mut self) {
        // 建混音层半路失败时这些 channel 已经在播放（音量 0），必须显式停掉，
        // 否则会静默占着声道直到进程退出。
        let _ = self.channel.stop();
    }
}

/// 一次性音效（换挡、回火）。
#[derive(Debug, Clone, Copy)]
struct OneShot {
    sound: Sound,
    view: SampleView,
}

/// 从 FSB 里收集到的一个采样。
#[derive(Debug, Clone)]
struct FsbSample {
    name: String,
    sound: Sound,
    view: SampleView,
    reference_rpm: Option<f32>,
    rpm_range: Option<(f32, f32)>,
    /// 采样时长（毫秒），分类时用来区分循环层与一次性音效。
    duration_ms: u32,
}

/// FSB 解包写出的临时文件。Drop 即删除——即使建混音层半路失败，也不会把
/// 文件留在缓存目录里。
///
/// 声明顺序很重要：`FallbackAudio` 里它必须排在 `_containers` 之后，这样
/// 先释放 `Sound`（可能还引用文件）再删文件。
#[derive(Debug, Default)]
struct TempFiles(Vec<PathBuf>);

impl TempFiles {
    fn push(&mut self, path: PathBuf) {
        self.0.push(path);
    }
}

impl Drop for TempFiles {
    fn drop(&mut self) {
        for path in &self.0 {
            let _ = std::fs::remove_file(path);
        }
    }
}

struct CollectedSamples {
    containers: Vec<Sound>,
    samples: Vec<FsbSample>,
    temp_files: TempFiles,
}

/// 直接从 AC bank 内嵌 FSB 里取出的真实车声采样。
#[derive(Debug)]
struct FallbackAudio {
    _containers: Vec<Sound>,
    _temp_files: TempFiles,
    group: ChannelGroup,
    engine_idle: Vec<LoopSample>,
    engine_on: Vec<LoopSample>,
    engine_off: Vec<LoopSample>,
    wind: Option<LoopSample>,
    tyre: Option<LoopSample>,
    skid: Option<LoopSample>,
    turbo: Option<LoopSample>,
    traction: Option<LoopSample>,
    transmission: Vec<(i32, LoopSample)>,
    gear_up: Vec<OneShot>,
    gear_down: Vec<OneShot>,
    backfire: Vec<OneShot>,
    next_one_shot: usize,
    last_gear: Option<i32>,
    shift_cooldown: u32,
    last_throttle: f32,
    /// 平滑后的 rpm：物理起步时 rpm 会瞬跳，采样 pitch 跟着跳会发出"啾"声。
    last_rpm: Option<f32>,
}

impl Drop for FallbackAudio {
    fn drop(&mut self) {
        let channels = self
            .engine_idle
            .iter()
            .chain(&self.engine_on)
            .chain(&self.engine_off)
            .chain(self.wind.iter())
            .chain(self.tyre.iter())
            .chain(self.skid.iter())
            .chain(self.turbo.iter())
            .chain(self.traction.iter())
            .chain(self.transmission.iter().map(|(_, sample)| sample));
        for sample in channels {
            let _ = sample.channel.stop();
        }
    }
}

impl FmodEngine {
    pub(super) fn start(max_channels: u32) -> Result<Self> {
        // 调试构建默认链接 fmodL，会把每次样本加载写入终端；先压掉日志再建系统。
        unsafe {
            libfmod::ffi::FMOD_Debug_Initialize(
                libfmod::ffi::FMOD_DEBUG_LEVEL_ERROR,
                libfmod::ffi::FMOD_DEBUG_MODE_TTY,
                None,
                std::ptr::null(),
            );
        }

        let max_channels = i32::try_from(max_channels).unwrap_or(0);
        let system = System::create().map_err(fmod_error)?;

        // 可选：把混音输出直接写成 WAV（录视频时音画分开采集，最后混流）。
        // VETTURA_AUDIO_WAV 未设置时完全不影响正常播放路径。
        let wav_path = std::env::var("VETTURA_AUDIO_WAV")
            .ok()
            .filter(|path| !path.is_empty())
            .and_then(|path| CString::new(path).ok());
        let wav_ptr = wav_path
            .as_ref()
            .map(|path| path.as_ptr() as *mut std::os::raw::c_void);
        if wav_path.is_some() {
            system
                .set_output(OutputType::WavWriterNrt)
                .map_err(fmod_error)?;
            // WavWriterNrt 每次 `update()` 只写一个 DSP buffer；默认 512 帧配合
            // 60 Hz 物理帧只有 0.64 倍实时，混流时得 atempo 拉伸。把 buffer 设成
            // 恰好一个物理帧后音轨与仿真时间天然对齐。
            let rate = system
                .get_software_format()
                .map(|(rate, _, _)| rate)
                .unwrap_or(48_000);
            let per_frame = u32::try_from(rate.max(1)).unwrap_or(48_000) / 60;
            if let Err(err) = system.set_dsp_buffer_size(per_frame, 2) {
                eprintln!("[vettura-audio] WAV 录制改用每物理帧一个 DSP buffer 失败: {err:?}");
            }
        }
        system
            .init(
                max_channels,
                Init::NORMAL | Init::RIGHTHANDED_3D,
                // WAVWRITER_NRT 的文件名通过 extradriverdata 传入。
                wav_ptr,
            )
            .map_err(fmod_error)?;
        system.set_3d_num_listeners(1).map_err(fmod_error)?;

        let group = system
            .create_channel_group(Some("vettura-car".to_owned()))
            .map_err(fmod_error)?;
        group.set_volume(MASTER_GAIN).map_err(fmod_error)?;

        // limiter 放在总线尾部：多层叠加削波由它兜住，而不是靠每层压低音量。
        let limiter = system
            .create_dsp_by_type(DspType::Limiter)
            .map_err(fmod_error)?;
        limiter
            .set_parameter_float(libfmod::ffi::FMOD_DSP_LIMITER_CEILING, -1.0)
            .map_err(fmod_error)?;
        limiter
            .set_parameter_float(libfmod::ffi::FMOD_DSP_LIMITER_RELEASETIME, 80.0)
            .map_err(fmod_error)?;
        group
            .add_dsp(libfmod::ffi::FMOD_CHANNELCONTROL_DSP_TAIL, limiter)
            .map_err(fmod_error)?;

        Ok(Self {
            system,
            group,
            limiter,
            manifest: None,
            fallback: None,
            cache_dir: None,
            params: VehicleParams::default(),
            cockpit: false,
            _wav_path: wav_path,
        })
    }

    pub(super) fn car_id(&self) -> Option<&str> {
        self.manifest.as_ref().map(SoundManifest::car_id)
    }

    pub(super) fn event_names(&self) -> Vec<&str> {
        self.manifest
            .as_ref()
            .map(SoundManifest::event_names)
            .unwrap_or_default()
    }

    /// FSB 解包临时文件的落点。Android 上必须传 `OS.get_cache_dir()`：
    /// `std::env::temp_dir()` 在 APK 沙箱里通常不可写。
    pub(super) fn set_cache_dir(&mut self, dir: Option<PathBuf>) {
        self.cache_dir = dir.filter(|path| !path.as_os_str().is_empty());
    }

    /// 座舱 / 车外：只影响选哪一组 `_int` / `_ext` 采样。
    pub(super) fn set_view(&mut self, cockpit: bool) {
        self.cockpit = cockpit;
    }

    pub(super) fn set_vehicle_state(&mut self, params: VehicleParams) {
        self.params = params;
    }

    /// 把车辆状态应用到混音并推进 FMOD。每帧调用一次，参数只在这里消费：
    /// 之前由 `set_vehicle_parameters` 逐次调用会让 rpm 平滑被重复执行。
    pub(super) fn update(&mut self) -> Result<()> {
        if let Some(fallback) = self.fallback.as_mut() {
            fallback.update(&self.system, self.cockpit, self.params);
        }
        self.system.update().map_err(fmod_error)
    }

    pub(super) fn load_manifest(&mut self, manifest: &SoundManifest) -> Result<()> {
        let bank_bytes = std::fs::read(manifest.bank_path())?;
        let fallback = FallbackAudio::build(
            &self.system,
            self.group,
            &bank_bytes,
            self.cache_dir.as_deref(),
            manifest.car_id(),
        )?;
        self.fallback = Some(fallback);
        self.manifest = Some(manifest.clone());
        Ok(())
    }

    pub(super) fn stop_car(&mut self) {
        self.fallback = None;
        self.manifest = None;
    }

    pub(super) fn fallback_summary(&self) -> Option<String> {
        self.fallback.as_ref().map(FallbackAudio::summary)
    }
}

impl Drop for FmodEngine {
    fn drop(&mut self) {
        // 先停 channel（fallback 的 Drop），再释放总线和系统。
        self.fallback = None;
        let _ = self.group.remove_dsp(self.limiter);
        let _ = self.limiter.release();
        let _ = self.group.release();
        let _ = self.system.close();
        let _ = self.system.release();
    }
}

impl FallbackAudio {
    fn build(
        system: &System,
        group: ChannelGroup,
        bank_bytes: &[u8],
        cache_dir: Option<&Path>,
        car_id: &str,
    ) -> Result<Self> {
        let CollectedSamples {
            containers,
            samples,
            temp_files,
        } = collect_fsb_samples(system, bank_bytes, cache_dir, car_id)?;
        if samples.is_empty() {
            return Err(AudioError::UnknownEvent("FSB5 samples".to_owned()));
        }

        // 采样名里能解析出录制转速的（`6halfK` / `12halfK` / `14Kish`）优先；
        // 解析不出的老 mod 用最低 on/off 参考转速倒推怠速。
        let min_engine_ref = samples
            .iter()
            .filter(|sample| {
                matches!(
                    classify(&sample.name, sample.duration_ms),
                    SampleRole::EngineOn | SampleRole::EngineOff
                )
            })
            .filter_map(|sample| sample.reference_rpm)
            .reduce(f32::min);
        let idle_ref = samples
            .iter()
            .filter(|sample| classify(&sample.name, sample.duration_ms) == SampleRole::Idle)
            .find_map(|sample| sample.reference_rpm)
            .or_else(|| min_engine_ref.map(|rpm| rpm * 0.6))
            .unwrap_or(1000.0);

        // 没有转速标注的 on/off 采样按数量均分到怠速..9000 rpm，保证交叉淡化
        // 覆盖整个转速区间。
        let unlabeled = |role: SampleRole| {
            samples
                .iter()
                .filter(|sample| {
                    classify(&sample.name, sample.duration_ms) == role
                        && sample
                            .reference_rpm
                            .or_else(|| band_rpm(&sample.name.to_ascii_lowercase(), idle_ref))
                            .is_none()
                })
                .count()
        };
        let unlabeled_on_total = unlabeled(SampleRole::EngineOn);
        let unlabeled_off_total = unlabeled(SampleRole::EngineOff);
        let mut unlabeled_on_index = 0;
        let mut unlabeled_off_index = 0;

        let mut engine_idle = Vec::new();
        let mut engine_on = Vec::new();
        let mut engine_off = Vec::new();
        let mut wind_candidates = Vec::new();
        let mut tyre_candidates = Vec::new();
        let mut skid_candidates = Vec::new();
        let mut turbo_candidates = Vec::new();
        let mut gear_up = Vec::new();
        let mut gear_down = Vec::new();
        let mut backfire = Vec::new();
        let mut traction_candidates = Vec::new();
        let mut transmission_candidates = Vec::new();

        for sample in &samples {
            let name = sample.name.to_ascii_lowercase();
            match classify(&sample.name, sample.duration_ms) {
                SampleRole::Idle => {
                    engine_idle.push(loop_sample(system, group, sample, idle_ref)?);
                }
                SampleRole::EngineOn => {
                    let reference = match sample.reference_rpm.or_else(|| band_rpm(&name, idle_ref))
                    {
                        Some(reference) => reference,
                        None => {
                            let reference = synthetic_reference(
                                idle_ref,
                                unlabeled_on_index,
                                unlabeled_on_total,
                                9000.0,
                            );
                            unlabeled_on_index += 1;
                            reference
                        }
                    };
                    engine_on.push(loop_sample(system, group, sample, reference)?);
                }
                SampleRole::EngineOff => {
                    let reference = match sample.reference_rpm.or_else(|| band_rpm(&name, idle_ref))
                    {
                        Some(reference) => reference,
                        None => {
                            let reference = synthetic_reference(
                                idle_ref,
                                unlabeled_off_index,
                                unlabeled_off_total,
                                7500.0,
                            );
                            unlabeled_off_index += 1;
                            reference
                        }
                    };
                    engine_off.push(loop_sample(system, group, sample, reference)?);
                }
                SampleRole::Wind => wind_candidates.push(sample),
                SampleRole::Tyre => tyre_candidates.push(sample),
                SampleRole::Skid => skid_candidates.push(sample),
                SampleRole::Turbo => turbo_candidates.push(sample),
                SampleRole::GearUp => gear_up.push(OneShot {
                    sound: sample.sound,
                    view: sample.view,
                }),
                SampleRole::GearDown => gear_down.push(OneShot {
                    sound: sample.sound,
                    view: sample.view,
                }),
                SampleRole::Backfire => backfire.push(OneShot {
                    sound: sample.sound,
                    view: sample.view,
                }),
                SampleRole::Traction => traction_candidates.push(sample),
                SampleRole::Transmission(gear) => {
                    transmission_candidates.push((gear, sample));
                }
                SampleRole::Ignored => {}
            }
        }

        // 交叉淡化按录制转速选相邻采样，必须先排序。
        for layer in [&mut engine_idle, &mut engine_on, &mut engine_off] {
            layer.sort_by(|a, b| a.reference_rpm.total_cmp(&b.reference_rpm));
        }

        if engine_idle.is_empty() && engine_on.is_empty() && engine_off.is_empty() {
            return Err(AudioError::UnknownEvent("engine samples in FSB".to_owned()));
        }

        let wind = pick(&wind_candidates, &["wind"])
            .map(|sample| loop_sample(system, group, sample, 1.0))
            .transpose()?;
        let tyre = pick(&tyre_candidates, &["tyre_rolling", "tire_rolling"])
            .map(|sample| loop_sample(system, group, sample, 1.0))
            .transpose()?;
        let skid = pick(&skid_candidates, &["Skid", "skid"])
            .map(|sample| loop_sample(system, group, sample, 1.0))
            .transpose()?;
        let turbo = pick(&turbo_candidates, &["turbo"])
            .map(|sample| loop_sample(system, group, sample, 1.0))
            .transpose()?;
        let traction = pick(&traction_candidates, &["traction_control"])
            .map(|sample| loop_sample(system, group, sample, 1.0))
            .transpose()?;
        let mut transmission = Vec::new();
        for (gear, sample) in transmission_candidates {
            transmission.push((gear, loop_sample(system, group, sample, 1.0)?));
        }

        let fallback = Self {
            _containers: containers,
            _temp_files: temp_files,
            group,
            engine_idle,
            engine_on,
            engine_off,
            wind,
            tyre,
            skid,
            turbo,
            traction,
            transmission,
            gear_up,
            gear_down,
            backfire,
            next_one_shot: 0,
            last_gear: None,
            shift_cooldown: 0,
            last_throttle: 0.0,
            last_rpm: None,
        };
        eprintln!("[vettura-audio] FSB fallback: {}", fallback.summary());
        Ok(fallback)
    }

    /// 每帧把车辆状态映射到各层采样。
    ///
    /// 关键点：Core API 的 `Channel::set_frequency` 单位是 Hz，不是倍率；
    /// 这里必须用 `set_pitch`（1.0 = 原速）。
    fn update(&mut self, system: &System, cockpit: bool, params: VehicleParams) {
        let rpm_target = params.rpm.max(0.0);
        let rpm = match self.last_rpm {
            Some(previous) => {
                let alpha = if rpm_target > previous { 0.30 } else { 0.18 };
                previous + (rpm_target - previous) * alpha
            }
            None => rpm_target,
        };
        self.last_rpm = Some(rpm);
        let throttle = params.throttle.clamp(0.0, 1.0);
        let speed_norm = (params.speed.max(0.0) / 250.0).clamp(0.0, 1.0);
        let slip = params.slip.max(0.0);

        let idle_ref = self
            .engine_idle
            .first()
            .map_or(1000.0, |sample| sample.reference_rpm)
            .max(1.0);
        let rpm_norm = ((rpm - idle_ref) / (9000.0 - idle_ref).max(1.0)).clamp(0.0, 1.0);

        // 怠速层：只在低转出现，并在 idle_ref 之上 45% 的窗口内淡出。
        // 以前它一直以固定音量参与混音，高转时被拉成尖锐啸叫。
        let idle_fade = 1.0 - ((rpm - idle_ref * 0.90) / (idle_ref * 0.45)).clamp(0.0, 1.0);
        for sample in &self.engine_idle {
            let volume = if sample.usable(cockpit, rpm) {
                GAIN_IDLE * (0.55 + 0.45 * throttle) * idle_fade
            } else {
                0.0
            };
            let pitch = (rpm / sample.reference_rpm.max(1.0)).clamp(0.85, 1.20);
            apply(sample.channel, Some(pitch), volume);
        }

        // on/off 之间用等功率交叉：throttle=0 全是收油录音，=1 全是给油录音，
        // 中间不会出现两层同时满音量的"糊"。
        let half_pi = std::f32::consts::FRAC_PI_2;
        let on_share = (throttle * half_pi).sin();
        let off_share = (throttle * half_pi).cos();
        Self::mix_layer(
            &self.engine_on,
            cockpit,
            rpm,
            GAIN_ON * on_share * (0.60 + 0.40 * rpm_norm),
        );
        Self::mix_layer(
            &self.engine_off,
            cockpit,
            rpm,
            GAIN_OFF * off_share * (0.35 + 0.65 * rpm_norm),
        );

        if let Some(wind) = &self.wind {
            let volume = if wind.usable(cockpit, rpm) {
                GAIN_WIND * speed_norm.powf(1.4)
            } else {
                0.0
            };
            apply(wind.channel, Some(0.9 + 0.3 * speed_norm), volume);
        }
        if let Some(tyre) = &self.tyre {
            let volume = if tyre.usable(cockpit, rpm) {
                GAIN_TYRE * speed_norm
            } else {
                0.0
            };
            apply(tyre.channel, Some(0.85 + 0.4 * speed_norm), volume);
        }
        if let Some(skid) = &self.skid {
            let slip_norm = ((slip - 0.05) / 0.30).clamp(0.0, 1.0);
            apply(skid.channel, None, GAIN_SKID * slip_norm);
        }
        if let Some(turbo) = &self.turbo {
            // 有真实增压压力时直接跟它（含涡轮迟滞）；0 时退回原来的
            // "油门 × 转速"近似，兼容无涡轮车与老调用点。
            let turbo_drive = if params.turbo_bar > 0.0 {
                (params.turbo_bar / 1.5).clamp(0.0, 1.0)
            } else {
                throttle * rpm_norm
            };
            apply(turbo.channel, None, GAIN_TURBO * turbo_drive);
        }
        if let Some(traction) = &self.traction {
            let slip_norm = ((slip - 0.20) / 0.35).clamp(0.0, 1.0);
            apply(traction.channel, None, GAIN_TRACTION * slip_norm * throttle);
        }
        for (gear, sample) in &self.transmission {
            let volume = if *gear == params.gear {
                GAIN_TRANSMISSION * (0.25 + 0.75 * speed_norm)
            } else {
                0.0
            };
            apply(sample.channel, Some(1.0), volume);
        }

        // 换挡：挡位变化时播一次对应方向的一次性采样。`upsh*` / `dwsh*` 是
        // 30–90 秒的循环层，不能当换挡声（roles.rs 的时长规则已排除）。
        self.shift_cooldown = self.shift_cooldown.saturating_sub(1);
        if let Some(previous) = self.last_gear
            && params.gear != previous
            && previous != 0
            && params.gear != 0
            && self.shift_cooldown == 0
        {
            let upshift = params.gear > previous;
            let shift_rpm = (rpm / 9000.0).clamp(0.0, 1.0);
            let pitch = if upshift {
                0.96 + 0.08 * shift_rpm
            } else {
                0.88 + 0.06 * shift_rpm
            };
            let sounds = if upshift {
                self.gear_up.clone()
            } else {
                self.gear_down.clone()
            };
            self.play_one_shot(system, &sounds, ONE_SHOT_VOLUME, pitch, cockpit);
            self.shift_cooldown = 10;
        }
        self.last_gear = Some(params.gear);

        // 松油门时的高转回火。
        if self.last_throttle > 0.35 && throttle < 0.10 && rpm > 5000.0 {
            let sounds = self.backfire.clone();
            self.play_one_shot(system, &sounds, BACKFIRE_VOLUME, 1.0, cockpit);
        }
        self.last_throttle = throttle;
    }

    /// 把一层相邻转速的采样按等功率权重混合。
    fn mix_layer(layer: &[LoopSample], cockpit: bool, rpm: f32, volume: f32) {
        if volume <= 0.0 {
            for sample in layer {
                apply(sample.channel, None, 0.0);
            }
            return;
        }
        let selection = Self::crossfade(layer, cockpit, rpm);
        for (index, sample) in layer.iter().enumerate() {
            let share = selection
                .iter()
                .find(|(selected, _)| *selected == index)
                .map_or(0.0, |(_, weight)| *weight);
            let pitch = (rpm / sample.reference_rpm.max(1.0))
                .clamp(ENGINE_PITCH_MIN, ENGINE_PITCH_MAX);
            apply(sample.channel, Some(pitch), volume * share);
        }
    }

    /// 选出当前转速下应该发声的两条相邻采样，并给等功率权重。
    fn crossfade(layer: &[LoopSample], cockpit: bool, rpm: f32) -> Vec<(usize, f32)> {
        let usable: Vec<usize> = layer
            .iter()
            .enumerate()
            .filter(|(_, sample)| sample.usable(cockpit, rpm))
            .map(|(index, _)| index)
            .collect();
        // 区间全不匹配（数据不全/转速在红线外）时退回全部可用采样，不要静音。
        let usable = if usable.is_empty() {
            layer
                .iter()
                .enumerate()
                .filter(|(_, sample)| sample.view.matches(cockpit))
                .map(|(index, _)| index)
                .collect()
        } else {
            usable
        };
        // 车外视角优先车尾（排气侧）录音：同时有车头/车尾两套时只留一侧，
        // 两组不同位置的录音叠在一起会产生梳状滤波和明显的"薄"。
        let usable = if !cockpit
            && usable
                .iter()
                .any(|index| layer[*index].position == SamplePosition::Rear)
        {
            usable
                .into_iter()
                .filter(|index| layer[*index].position != SamplePosition::Front)
                .collect()
        } else {
            usable
        };
        let Some((first, last)) = usable.first().copied().zip(usable.last().copied()) else {
            return Vec::new();
        };
        if rpm <= layer[first].reference_rpm {
            return vec![(first, 1.0)];
        }
        if rpm >= layer[last].reference_rpm {
            return vec![(last, 1.0)];
        }
        for pair in usable.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            let (low, high) = (layer[a].reference_rpm, layer[b].reference_rpm);
            if rpm >= low && rpm <= high {
                let t = ((rpm - low) / (high - low).max(1.0)).clamp(0.0, 1.0);
                let angle = t * std::f32::consts::FRAC_PI_2;
                return vec![(a, angle.cos()), (b, angle.sin())];
            }
        }
        vec![(last, 1.0)]
    }

    /// 播放一次性音效：先以暂停态创建，设好 pitch/volume 再放，避免第一块
    /// 以 1.0 音量、原始音高出声（回火爆音的来源）。
    fn play_one_shot(
        &mut self,
        system: &System,
        sounds: &[OneShot],
        volume: f32,
        pitch: f32,
        cockpit: bool,
    ) {
        if sounds.is_empty() {
            return;
        }
        let wanted = if cockpit {
            SampleView::Int
        } else {
            SampleView::Ext
        };
        let specific: Vec<&OneShot> = sounds.iter().filter(|sound| sound.view == wanted).collect();
        let both: Vec<&OneShot> = sounds
            .iter()
            .filter(|sound| sound.view == SampleView::Both)
            .collect();
        let pool = match (!specific.is_empty(), !both.is_empty()) {
            (true, _) => specific,
            (false, true) => both,
            (false, false) => sounds.iter().collect(),
        };
        let index = self.next_one_shot % pool.len();
        self.next_one_shot = self.next_one_shot.wrapping_add(1);
        let Ok(channel) = system.play_sound(pool[index].sound, Some(self.group), true) else {
            return;
        };
        let _ = channel.set_pitch(pitch);
        let _ = channel.set_volume(volume);
        let _ = channel.set_paused(false);
    }

    fn summary(&self) -> String {
        fn names(samples: &[LoopSample]) -> String {
            samples
                .iter()
                .map(|sample| sample.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        }
        fn one(sample: &Option<LoopSample>) -> String {
            sample
                .as_ref()
                .map_or_else(|| "-".to_owned(), |sample| sample.name.clone())
        }

        let transmission = self
            .transmission
            .iter()
            .map(|(gear, sample)| format!("{gear}:{}", sample.name))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "idle=[{}] on=[{}] off=[{}] wind={} tyre={} skid={} turbo={} traction={} transmission=[{}] gear_up={} gear_down={} backfire={}",
            names(&self.engine_idle),
            names(&self.engine_on),
            names(&self.engine_off),
            one(&self.wind),
            one(&self.tyre),
            one(&self.skid),
            one(&self.turbo),
            one(&self.traction),
            transmission,
            self.gear_up.len(),
            self.gear_down.len(),
            self.backfire.len(),
        )
    }
}

/// 设置 pitch / 音量；任一操作失败都不打断整帧混音。
///
/// 采样数多、还有一次性音效抢声道，`Channel` 偶尔会失效（FMOD 会回收虚拟
/// 声道）。以前每个 `set_*` 都用 `?` 提前返回，一帧里后面的层就不更新了，
/// 听感表现为音量随机卡住。
fn apply(channel: Channel, pitch: Option<f32>, volume: f32) {
    if let Some(pitch) = pitch {
        let _ = channel.set_pitch(pitch);
    }
    let _ = channel.set_volume(volume);
}

/// 从候选里优先取精确名，否则取名字最短的（旁支采样通常名字更长）。
fn pick<'a>(candidates: &[&'a FsbSample], preferred: &[&str]) -> Option<&'a FsbSample> {
    preferred
        .iter()
        .find_map(|wanted| {
            candidates
                .iter()
                .find(|sample| sample.name.eq_ignore_ascii_case(wanted))
                .copied()
        })
        .or_else(|| {
            candidates
                .iter()
                .min_by_key(|sample| sample.name.len())
                .copied()
        })
}

/// 把一个 FSB 子采样变成循环 channel，并挂到车辆总线上。
fn loop_sample(
    system: &System,
    group: ChannelGroup,
    sample: &FsbSample,
    reference_rpm: f32,
) -> Result<LoopSample> {
    // `Channel::set_loop_count(-1)` 要求采样 mode 带 LOOP_NORMAL；FSB 里的
    // 采样默认不一定是循环点，先显式打开。
    sample.sound.set_mode(Mode::LOOP_NORMAL).map_err(fmod_error)?;
    // 以暂停态创建：设完 loop/音量/音量斜坡再放，避免装载瞬间全音量。
    let channel = system
        .play_sound(sample.sound, Some(group), true)
        .map_err(fmod_error)?;
    channel.set_loop_count(-1).map_err(fmod_error)?;
    channel.set_volume_ramp(true).map_err(fmod_error)?;
    channel.set_volume(0.0).map_err(fmod_error)?;
    channel.set_paused(false).map_err(fmod_error)?;
    Ok(LoopSample {
        name: sample.name.clone(),
        _sound: sample.sound,
        channel,
        reference_rpm: reference_rpm.max(1.0),
        rpm_range: sample.rpm_range,
        view: sample.view,
        position: sample_position(&sample.name.to_ascii_lowercase()),
    })
}

/// 从 bank 里找出所有 FSB5 块，逐块创建容器并收集子采样。
///
/// AC bank 里经常不止一个 FSB5（F1 2008 的第二个块只放了一条
/// `f2008_int_off_hi`）；只取第一个会漏采样。
fn collect_fsb_samples(
    system: &System,
    bank_bytes: &[u8],
    cache_dir: Option<&Path>,
    car_id: &str,
) -> Result<CollectedSamples> {
    let mut containers = Vec::new();
    let mut samples = Vec::new();
    let mut temp_files = TempFiles::default();
    // Studio bank 的 INST/PMLB 给出每个采样录制时的转速；比从采样名猜准。
    let automation = crate::bank::automation_by_subsound(bank_bytes);
    if !automation.is_empty() {
        eprintln!(
            "[vettura-audio] rpm automation from bank: {}",
            automation.len()
        );
    }
    let dir = cache_dir.map_or_else(std::env::temp_dir, Path::to_path_buf);
    let _ = std::fs::create_dir_all(&dir);
    let mut subsound_index = 0usize;
    for (index, chunk) in fsb_chunks(bank_bytes).into_iter().enumerate() {
        // libfmod 的 Core `create_sound` 只接受文件路径；FMOD 对 OPENMEMORY 的
        // FSB 容器要求 exinfo 显式给长度，写临时文件更稳。
        let file = dir.join(format!(
            "vettura_{car_id}_{}_{index}.fsb",
            unique_suffix()
        ));
        std::fs::write(&file, chunk)?;
        let container = system
            .create_sound(file.to_string_lossy().as_ref(), Mode::DEFAULT, None)
            .map_err(fmod_error)?;
        let count = container.get_num_sub_sounds().map_err(fmod_error)?;
        for sub_index in 0..count {
            let sound = container.get_sub_sound(sub_index).map_err(fmod_error)?;
            // FSB 的子采样顺序就是 WAV 块里记的 index；先取走再判空名，
            // 否则跳过的采样会让后面的 root 错位。
            let info = automation.get(subsound_index);
            subsound_index += 1;
            let name = sound.get_name(256).unwrap_or_default();
            if name.is_empty() {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            let duration_ms = sound
                .get_length(libfmod::ffi::FMOD_TIMEUNIT_MS)
                .unwrap_or(0);
            let range = info.map(|entry| (entry.start_rpm, entry.end_rpm));
            samples.push(FsbSample {
                view: sample_view(&lower),
                // autopitch 根 > 区间中点 > 名字里的转速，依次降级。
                reference_rpm: info
                    .and_then(|entry| entry.root_rpm)
                    .or_else(|| range.map(|(start, end)| (start + end) * 0.5))
                    .or_else(|| reference_rpm(&lower)),
                rpm_range: range,
                duration_ms,
                name,
                sound,
            });
        }
        containers.push(container);
        temp_files.push(file);
    }

    // 同一辆车的 FSB 里可能有重名采样（例如 Porsche 的 `idle` 出现两次），
    // 保留第一个即可，避免创建重复 channel。
    let mut seen = std::collections::HashSet::new();
    samples.retain(|sample| seen.insert(sample.name.to_ascii_lowercase()));

    if !samples.is_empty() {
        eprintln!(
            "[vettura-audio] FSB samples ({}): {:?}",
            samples.len(),
            samples
                .iter()
                .map(|sample| sample.name.as_str())
                .collect::<Vec<_>>()
        );
    }

    Ok(CollectedSamples {
        containers,
        samples,
        temp_files,
    })
}

/// 临时文件名后缀：避免同一进程里多次加载同一辆车时互相覆盖。
fn unique_suffix() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    (now << 8) | (seq & 0xff)
}

/// 按 FSB5 头里的长度切出 bank 内的所有 FSB5 块。
fn fsb_chunks(bank_bytes: &[u8]) -> Vec<&[u8]> {
    let mut chunks = Vec::new();
    let mut search = 0;
    while search + 4 <= bank_bytes.len() {
        let Some(relative) = bank_bytes[search..]
            .windows(4)
            .position(|window| window == b"FSB5")
        else {
            break;
        };
        let start = search + relative;
        if start + 0x30 <= bank_bytes.len() {
            let header = &bank_bytes[start..start + 0x30];
            let sample_headers = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
            let name_table = u32::from_le_bytes(header[16..20].try_into().unwrap()) as usize;
            let data = u32::from_le_bytes(header[20..24].try_into().unwrap()) as usize;
            let length = 0x30usize
                .saturating_add(sample_headers)
                .saturating_add(name_table)
                .saturating_add(data);
            if length > 0x30 && start + length <= bank_bytes.len() {
                chunks.push(&bank_bytes[start..start + length]);
                search = start + length;
                continue;
            }
        }
        search = start + 4;
    }
    chunks
}

/// 没有转速标注时把这一类采样均分到怠速..`top` rpm。
fn synthetic_reference(idle_ref: f32, index: usize, total: usize, top: f32) -> f32 {
    let low = (idle_ref * 1.4).max(1200.0);
    let high = top.max(low + 1000.0);
    if total <= 1 {
        (low + high) * 0.5
    } else {
        low + (high - low) * index as f32 / (total - 1) as f32
    }
}

pub(super) fn fmod_error<E: std::fmt::Display>(error: E) -> AudioError {
    AudioError::Fmod(error.to_string())
}
