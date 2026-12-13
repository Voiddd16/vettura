//! 真正的 FMOD 实现：Core API 直接播放 bank 内嵌的 FSB5 采样。
//!
//! AC1 用的是 FMOD Studio 1.08.12，车 `.bank` 是 Studio bank；但它只给车的人声数据，
//! master bus 与路径表在 kunos 的 `common.bank` / `common.strings.bank` 里。缺这两个
//! 文件时 `Bank::getBusCount() == 0`，事件 `start()` 后实例即销毁（`invalid handle`）。
//! 所以唯一能自足的路径是切出 FSB5、按事件参数表分层、用 Core API 自己混音。
//!
//! ```text
//! 每条采样 channel ──► ChannelGroup("vettura-car") ──► Limiter(-1 dB) ──► 输出
//! ```
//!
//! 仅当 build.rs 找到本地 SDK（`fmod_sdk_found`）时编译；否则
//! [`super::AudioEngine`] 保留 API，运行时操作返回 `NotLinked`。

use std::ffi::CString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use libfmod::{Channel, ChannelGroup, Dsp, DspType, Init, Mode, OutputType, Sound, System};

use super::VehicleParams;
use super::roles::{
    SamplePosition, SampleRole, SampleView, band_rpm, classify, reference_rpm, sample_position,
    sample_view,
};
use crate::bank::{ParameterSheet, sheets_for_event};
use crate::error::{AudioError, Result};
use crate::manifest::SoundManifest;

/// 车辆总线总音量。limiter 现在挂在 master（`-1 dB`），所以这里给的是"正常
/// 驾驶时峰值离 ceiling 还有几 dB"的余量；2.0（+6 dB）会让拉转时全程顶着
/// limiter（实测峰值恒为 -1.0 dBFS），降到 1.5（+3.5 dB）只在大瞬态触发。
const MASTER_GAIN: f32 = 1.5;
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
/// 事件驱动引擎层的统一增益。层内已做等功率归一，所以不再按 on/off 分增益；
/// AC 的原始设计是"收油层常驻 + 给油层按油门叠加"，不是互斥交叉。
const GAIN_ENGINE: f32 = 0.62;
const ONE_SHOT_VOLUME: f32 = 0.50;
const BACKFIRE_VOLUME: f32 = 0.45;
/// 引擎层允许的变调范围（相对采样录制转速）。AC 的 autopitch 本来就是宽范围，
/// 之前夹到 0.75–1.20 会让高转听起来"上不去"。
/// 变调范围。`decel` 这类一条覆盖 1000–7200 的老采样，低转需要 0.24 左右才算
/// 物理正确（点火频率 ∝ 转速）；夹到 0.6 会把低转拉高一个八度以上。
///
/// 上限 4.0：R8 V10 的 `3229c` 覆盖 5600–20000、录制在 3229，拉到 8500 红线需要
/// 2.63 倍；夹在 1.6 时实测 7000/8000 rpm 的主频只有理论的一半（291/583、
/// 333/667），放宽到 4.0 后回到 580/667（误差 <1%）。992 的层 root 都来自区间
/// 规则（max 需求 9000/7000 = 1.29），所以不受影响。
const ENGINE_PITCH_MIN: f32 = 0.32;
const ENGINE_PITCH_MAX: f32 = 4.00;
/// 过渡层的最大区间宽度：超过它就不是"换挡那一下"，而是覆盖整个转速域的稳态层。
///
/// 992 的 `upsh1` 5870–7400（1530）、`dwsh` 7000–9000（2000）都远小于它；
/// R8 的 `upshift` 是 2000–7800（5800），属于稳态层，只是名字撞上了 `upsh`。
const SHIFT_TRANSITION_MAX_WIDTH: f32 = 3000.0;

/// 换挡过渡层（`upsh*` / `dwsh*`）的发声窗口，按 60 Hz 帧计。
const SHIFT_HOLD_FRAMES: u32 = 14;
/// 过渡层权重：换挡瞬间 0.7，等功率归一后压不到引擎本体（它只是"呼"一下，
/// 不该盖过转速声）。
const TRANSITION_WEIGHT: f32 = 0.7;
/// 超转上限：官方 `engine.ini` 的顶层采样写 `OUT=15000`，超转/断油回弹时声音不断。
const OVER_REV_RPM: f32 = 15_000.0;
/// 高转层（区间下界在 4000 rpm 以上）的录制转速取**下界**而不是中点。
const HIGH_BAND_RPM: f32 = 4000.0;

/// 真正的 FMOD 实现：只在 build.rs 找到本地 SDK 时编译。
#[derive(Debug)]
pub(super) struct FmodEngine {
    system: System,
    /// 车辆总线：所有采样先挂到这里（带 2.0 倍增益），再进 master limiter。
    group: ChannelGroup,
    /// 车 / 听者位置，每帧算一次距离增益。
    spatial: super::SpatialState,
    /// 限幅器挂在 **master** 上：挂在车辆总线上会被 group 音量（×2.0 = +6 dB）
    /// 抬回来，峰值直接顶到 0 dBFS（实测 992 拉转时整段削波）。
    limiter: Dsp,
    master: ChannelGroup,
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

/// 换挡方向：`upsh*` 只在上挡发声，`dwsh*` 只在下挡发声。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShiftDirection {
    Up,
    Down,
}

/// 一次性音效（换挡、回火）。
#[derive(Debug, Clone, Copy)]
struct OneShot {
    sound: Sound,
    view: SampleView,
}

/// 引擎层：事件参数表（`rpms`）里的一条。
///
/// 与 [`LoopSample`] 的区别是"谁决定它存在"：这里每条层都由 bank 的
/// `<event> → rpms` 表给出，区间、油门门控、归属都不靠采样名猜。
#[derive(Debug)]
struct EngineLayer {
    name: String,
    channel: Channel,
    start_rpm: f32,
    end_rpm: f32,
    /// 录制转速（`pitch = rpm / root_rpm`）。
    root_rpm: f32,
    /// `throttle` 参数表给的门控窗口；`None` = 整个 rpm 区间常驻。
    throttle: Option<(f32, f32)>,
    /// 换挡过渡层：`Some(方向)` 表示它只在**同方向**的换挡窗口内发声。
    direction: Option<ShiftDirection>,
    position: SamplePosition,
}

/// 权重计算需要的混音参数（来自 `engine.ini` / `engineINT.ini`）。
#[derive(Debug, Clone, Copy)]
struct MixParams {
    /// 相邻层的交叉宽度（rpm，总宽；每侧一半）。
    crossfade: f32,
    /// 给油门控曲线的指数（`[PEDAL_MIX] GAMMA`，0.5 = 开方）。
    pedal_gamma: f32,
}

/// 参与权重计算的字段（不含 channel），把纯函数和 FMOD 句柄解耦。
#[derive(Debug, Clone, Copy)]
struct LayerGate {
    start_rpm: f32,
    end_rpm: f32,
    throttle: Option<(f32, f32)>,
    direction: Option<ShiftDirection>,
}

impl EngineLayer {
    fn gate(&self) -> LayerGate {
        LayerGate {
            start_rpm: self.start_rpm,
            end_rpm: self.end_rpm,
            throttle: self.throttle,
            direction: self.direction,
        }
    }

    /// 变调倍数。FEV 的 `INST` 没有 autopitch 根，真正的 pitch 曲线在
    /// `CTRL`/`CURV` 里（还没解出来），所以录制转速只能从区间推：
    ///
    /// - 区间锚在 0（怠速录音，0..1200）→ 取**上界**：它是在怠速转速录的，
    ///   取中点 600 会让怠速永远以 1.6 倍速播放（之前最明显的"尖"就是它）；
    /// - 高转层（下界 ≥ 4000）→ 取**下界**：这些层是低转录的、靠变调拉到高转的
    ///   （实测 `acc_rear_3` 的原始基频只相当于 ~6200 rpm，而表里给的区间是
    ///   7000–9000）。取中点会让 pitch 在 7000–9000 停在 1.0 附近，**转速拉高
    ///   音调不动**，升挡也就听不出掉音；取下界后这段才能继续往上走；
    /// - 其余（跨中低转的宽带层，例如 `decel` 1000–7000）取区间中点 —— 这条
    ///   已被实测验证：它的中点 4000 与录音基频推算出的转速一致。
    fn root_rpm(start_rpm: f32, end_rpm: f32) -> f32 {
        if start_rpm <= 1.0 {
            end_rpm.max(1.0)
        } else if start_rpm >= HIGH_BAND_RPM {
            start_rpm
        } else {
            ((start_rpm + end_rpm) * 0.5).max(1.0)
        }
    }

    fn pitch(&self, rpm: f32) -> f32 {
        pitch_ratio(rpm, self.root_rpm)
    }
}

/// 一个视角（车外 / 车内）的引擎层，来自该视角事件的参数表。
#[derive(Debug, Default)]
struct EngineSet {
    event: String,
    layers: Vec<EngineLayer>,
}

impl EngineSet {
    fn is_empty(&self) -> bool {
        self.layers.is_empty()
    }

    fn names(&self) -> String {
        self.layers
            .iter()
            .map(|layer| layer.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

impl Drop for EngineSet {
    fn drop(&mut self) {
        for layer in &self.layers {
            let _ = layer.channel.stop();
        }
    }
}

/// 从 FSB 里收集到的一个采样。
#[derive(Debug, Clone)]
struct FsbSample {
    name: String,
    sound: Sound,
    /// FSB 子采样序号：事件参数表就是按它挂采样的。
    subsound: usize,
    view: SampleView,
    reference_rpm: Option<f32>,
    /// bank 自带的 autopitch 根（`INST@69`，单位 rpm）。官方车都有；没有的
    /// mod 这里是 `None`，只能用区间推。
    bank_root: Option<f32>,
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
    /// 事件驱动的引擎层：车外（`engine_ext`）与车内（`engine_int`）各一套。
    /// 两套都建好，`set_view` 只是切换用哪一套 —— 不再靠 `_ext` / `_int` 采样名。
    engine_ext: EngineSet,
    engine_int: EngineSet,
    /// 老路径：bank 没有事件参数表（不是 FEV，或换过 FMOD 版本）时按名字分三层。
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
    /// 换挡过渡层的发声窗口（帧）：`upsh*` / `dwsh*` 只在换挡瞬间响。
    shift_hold: u32,
    shift_dir: Option<ShiftDirection>,
    last_throttle: f32,
    /// 平滑后的 rpm：物理起步时 rpm 会瞬跳，采样 pitch 跟着跳会发出"啾"声。
    last_rpm: Option<f32>,
}

impl FallbackAudio {
    fn uses_event_layers(&self) -> bool {
        !self.engine_ext.is_empty() || !self.engine_int.is_empty()
    }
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

        // limiter 挂 master：车辆总线带 ×2.0 增益，如果 limiter 挂在车辆总线上，
        // group 音量会把限幅后的信号再抬 6 dB，峰值直接顶到满刻度。
        let master = system.get_master_channel_group().map_err(fmod_error)?;
        let limiter = system
            .create_dsp_by_type(DspType::Limiter)
            .map_err(fmod_error)?;
        limiter
            .set_parameter_float(libfmod::ffi::FMOD_DSP_LIMITER_CEILING, -1.0)
            .map_err(fmod_error)?;
        limiter
            .set_parameter_float(libfmod::ffi::FMOD_DSP_LIMITER_RELEASETIME, 80.0)
            .map_err(fmod_error)?;
        master
            .add_dsp(libfmod::ffi::FMOD_CHANNELCONTROL_DSP_TAIL, limiter)
            .map_err(fmod_error)?;

        Ok(Self {
            system,
            group,
            spatial: super::SpatialState::default(),
            limiter,
            master,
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

    pub(super) fn set_spatial(&mut self, spatial: super::SpatialState) {
        self.spatial = spatial;
    }

    pub(super) fn set_vehicle_state(&mut self, params: VehicleParams) {
        self.params = params;
    }

    /// 把车辆状态应用到混音并推进 FMOD。每帧调用一次，参数只在这里消费：
    /// 之前由 `set_vehicle_parameters` 逐次调用会让 rpm 平滑被重复执行。
    pub(super) fn update(&mut self, sound: &crate::sound::SoundConfig) -> Result<()> {
        // 距离增益乘在车辆总线上：分层混音都在这条总线里，一处生效。
        let gain = self.spatial.gain();
        let _ = self.group.set_volume(MASTER_GAIN * gain);
        if let Some(fallback) = self.fallback.as_mut() {
            fallback.update(&self.system, self.cockpit, self.params, sound, gain);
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
            manifest,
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
        let _ = self.master.remove_dsp(self.limiter);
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
        manifest: &SoundManifest,
    ) -> Result<Self> {
        let car_id = manifest.car_id();
        let CollectedSamples {
            containers,
            samples,
            temp_files,
        } = collect_fsb_samples(system, bank_bytes, cache_dir, car_id)?;
        if samples.is_empty() {
            return Err(AudioError::UnknownEvent("FSB5 samples".to_owned()));
        }

        // 第一优先：bank 自己的事件参数表。`VETTURA_AUDIO_LEGACY=1` 可以强制
        // 回到按名字分层的旧路径，方便 A/B 对比听感。
        let legacy_forced = std::env::var("VETTURA_AUDIO_LEGACY")
            .is_ok_and(|value| !value.is_empty() && value != "0");
        let (engine_ext, engine_int) = if legacy_forced {
            (EngineSet::default(), EngineSet::default())
        } else {
            build_engine_sets(system, group, bank_bytes, &samples, manifest)?
        };
        let event_layers = !engine_ext.is_empty() || !engine_int.is_empty();
        if event_layers {
            eprintln!(
                "[vettura-audio] 引擎层来自事件参数表：ext=[{}] int=[{}]",
                engine_ext.names(),
                engine_int.names()
            );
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
            let role = classify(&sample.name, sample.duration_ms);
            // 引擎层已经由事件参数表接管；同一条采样不要再建一条名字猜出来的
            // channel（会白占声道，也可能和事件层叠两次）。
            if event_layers
                && matches!(
                    role,
                    SampleRole::Idle | SampleRole::EngineOn | SampleRole::EngineOff
                )
            {
                continue;
            }
            match role {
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

        // 换挡一次性音效优先取 `gear_ext` / `gear_int` 的 `state` 表：
        // AC 的官方语义是 `state` 0 = 降挡、1 = 升挡（Audio Pipeline 1.9），
        // 表里就是「0..0.5 → 降挡采样、0.5..1 → 升挡采样」。这样连"哪条是
        // 升挡声"都不用看名字猜；名字规则只留给没有 state 表的老 bank。
        if let Some((sheet_up, sheet_down)) = sheet_gear_pools(bank_bytes, manifest, &samples)
            && (!sheet_up.is_empty() || !sheet_down.is_empty())
        {
            gear_up = sheet_up;
            gear_down = sheet_down;
        }

        // 交叉淡化按录制转速选相邻采样，必须先排序。
        for layer in [&mut engine_idle, &mut engine_on, &mut engine_off] {
            layer.sort_by(|a, b| a.reference_rpm.total_cmp(&b.reference_rpm));
        }

        let legacy_layers = !engine_idle.is_empty() || !engine_on.is_empty() || !engine_off.is_empty();
        if !event_layers && !legacy_layers {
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
            engine_ext,
            engine_int,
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
            shift_hold: 0,
            shift_dir: None,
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
    fn update(
        &mut self,
        system: &System,
        cockpit: bool,
        params: VehicleParams,
        sound: &crate::sound::SoundConfig,
        _distance_gain: f32,
    ) {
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

        let idle_ref = self.idle_reference();
        let rpm_norm = ((rpm - idle_ref) / (9000.0 - idle_ref).max(1.0)).clamp(0.0, 1.0);

        if self.uses_event_layers() {
            self.mix_engine_set(cockpit, rpm, throttle, sound);
        } else {
            // 老路径：bank 没有事件参数表时按名字分三层 + 等功率 on/off 交叉。
            // 怠速层只在 idle_ref 之上 45% 的窗口内淡出，不参与高转混音。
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
        }

        // 风 / 胎 / 打滑的**曲线形状**取 `data/sounds.ini`，绝对电平仍用我们自己的
        // 分层配比（`GAIN_*`）——官方给的是各自总线上的比例，直接当总线增益会把
        // 风噪放大近 5 倍。
        let speed_ms = params.speed.max(0.0) / 3.6;
        let wind_shape = if sound.wind_volume_gain > 0.0 {
            sound.wind_volume(speed_ms) / sound.wind_volume_gain
        } else {
            0.0
        };
        if let Some(wind) = &self.wind {
            let volume = if wind.usable(cockpit, rpm) {
                GAIN_WIND * wind_shape
            } else {
                0.0
            };
            let pitch = sound.speed_pitch(
                speed_ms,
                sound.wind_pitch_reference,
                sound.wind_pitch_gain,
            );
            apply(wind.channel, Some(pitch), volume);
        }

        let tyre_shape = if sound.tyre_volume_gain > 0.0 {
            sound.tyre_volume(speed_ms) / sound.tyre_volume_gain
        } else {
            0.0
        };
        if let Some(tyre) = &self.tyre {
            let volume = if tyre.usable(cockpit, rpm) {
                GAIN_TYRE * tyre_shape
            } else {
                0.0
            };
            let pitch = sound.speed_pitch(
                speed_ms,
                sound.tyre_pitch_reference,
                sound.tyre_pitch_gain,
            );
            apply(tyre.channel, Some(pitch), volume);
        }
        if let Some(skid) = &self.skid {
            let slip_norm = ((slip - 0.05) / 0.30).clamp(0.0, 1.0);
            // `[SKIDS] ENTRY_POINT` 判的是轮胎载荷：载荷不到阈值时打滑声不进来
            // （空转的空轮不该啸叫）。调用方没给载荷（=0）就只用 slip。
            let load_gate = if params.tyre_load > 0.0 {
                ((params.tyre_load - sound.skid_entry_point)
                    / (1.0 - sound.skid_entry_point).max(0.05))
                .clamp(0.0, 1.0)
            } else {
                1.0
            };
            let slip_norm = slip_norm * load_gate;
            let pitch = sound.skid_pitch_base + sound.skid_pitch_gain * speed_norm;
            apply(
                skid.channel,
                Some(pitch.clamp(0.3, 2.0)),
                GAIN_SKID * slip_norm * sound.skid_mix_volume,
            );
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
            // 换挡过渡层：只有和这次换挡**同方向**的层才会响。
            self.shift_hold = SHIFT_HOLD_FRAMES;
            self.shift_dir = Some(if upshift {
                ShiftDirection::Up
            } else {
                ShiftDirection::Down
            });
        }
        self.last_gear = Some(params.gear);
        self.shift_hold = self.shift_hold.saturating_sub(1);

        // 松油门回火：阈值照官方 sounds.ini 的默认值，不再用"0.35 → 0.10 且 rpm>5000"
        // 这套拍脑袋的数（那套在 3500–5000 rpm 区间永远不响）。
        if self.last_throttle > sound.backfire_trigger_gas
            && throttle < sound.backfire_max_gas
            && (sound.backfire_min_rpm..=sound.backfire_max_rpm).contains(&rpm)
        {
            let sounds = self.backfire.clone();
            self.play_one_shot(system, &sounds, BACKFIRE_VOLUME, 1.0, cockpit);
        }
        self.last_throttle = throttle;
    }

    /// 当前视角的怠速参考转速：优先用事件表里的 idle 层区间上界。
    fn idle_reference(&self) -> f32 {
        let set = if self.engine_int.is_empty() {
            &self.engine_ext
        } else {
            &self.engine_int
        };
        set.layers
            .iter()
            .find(|layer| layer.start_rpm <= 1.0)
            .map(|layer| layer.end_rpm)
            .or_else(|| {
                self.engine_idle
                    .first()
                    .map(|sample| sample.reference_rpm)
            })
            .unwrap_or(1200.0)
            .max(1.0)
    }

    /// 事件驱动混音：区间覆盖 → 油门门控 → 换挡窗口 → 车尾优先 → 等功率归一。
    ///
    /// 和旧路径的关键区别：
    /// 1. 不区分 on/off 互斥交叉 —— AC 的 bank 里"收油层常驻、给油层按油门叠加"
    ///    （`engine_int` 的 `throttle` 表把 `onthrottle` 挂在 0.2–1.0 上）；
    /// 2. 门控全空时不再"退回全层"，而是让所有不覆盖的层静音（区间就是权威）；
    /// 3. 同一 rpm 覆盖多条时按等功率归一，而不是只取相邻两条。
    fn mix_engine_set(
        &mut self,
        cockpit: bool,
        rpm: f32,
        throttle: f32,
        sound: &crate::sound::SoundConfig,
    ) {
        let (preferred, other) = if cockpit {
            (&self.engine_int, &self.engine_ext)
        } else {
            (&self.engine_ext, &self.engine_int)
        };
        // 只有一套表时（有的 mod 只发布 engine_ext）两边都用它，别让座舱静音。
        let (active, inactive) = if preferred.is_empty() {
            (other, preferred)
        } else {
            (preferred, other)
        };
        for layer in &inactive.layers {
            apply(layer.channel, None, 0.0);
        }
        if active.is_empty() {
            return;
        }

        // 混音参数来自 `engine.ini` / `engineINT.ini`（车外 500 / 车内 400，
        // GAMMA=0.5，MIX_VOLUME 车外 1.0 / 车内 0.75）。
        let mix = MixParams {
            crossfade: sound.engine.crossfade(cockpit),
            pedal_gamma: sound.engine.pedal_gamma,
        };

        // 换挡包络：换挡后 14 帧内线性衰减到 0。
        // `None` = 不在换挡窗口里；`Some(方向)` = 正在这个方向的换挡窗口内。
        let shift_phase = if self.shift_hold > 0 {
            self.shift_dir
        } else {
            None
        };
        let envelope = (self.shift_hold as f32 / SHIFT_HOLD_FRAMES as f32).clamp(0.0, 1.0);
        let mut weights: Vec<f32> = active
            .layers
            .iter()
            .map(|layer| {
                layer_weight(
                    layer.gate(),
                    shift_phase,
                    envelope,
                    rpm,
                    throttle,
                    mix,
                )
            })
            .collect();

        // 车外视角同时有车头/车尾录音时只留车尾：两组不同位置的录音叠在一起
        // 会产生梳状滤波，听感明显变薄。
        if !cockpit
            && active
                .layers
                .iter()
                .zip(&weights)
                .any(|(layer, weight)| *weight > 0.0 && layer.position == SamplePosition::Rear)
        {
            for (layer, weight) in active.layers.iter().zip(weights.iter_mut()) {
                if layer.position == SamplePosition::Front {
                    *weight = 0.0;
                }
            }
        }

        let power: f32 = weights.iter().map(|weight| weight * weight).sum();
        let scale = if power > 1e-6 {
            power.sqrt().recip()
        } else {
            0.0
        };
        // 转速越高越响（和旧路径的 `0.55 + 0.45 × rpm_norm` 一个思路）：
        // 归一化会把总功率压成 1，如果没有这条，低转多层反而比高转单层更响。
        let rpm_gain = 0.55 + 0.45 * ((rpm - 900.0) / 7600.0).clamp(0.0, 1.0);
        // `MIX_VOLUME`：官方车内是 0.75，等于车外减 2.5 dB。
        let loudness = (0.75 + 0.25 * throttle) * rpm_gain * sound.engine.mix_volume(cockpit);
        for (layer, weight) in active.layers.iter().zip(&weights) {
            let volume = if *weight <= 0.0 {
                0.0
            } else {
                GAIN_ENGINE * loudness * weight * scale
            };
            apply(layer.channel, Some(layer.pitch(rpm)), volume);
        }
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
        fn names_of(set: &EngineSet) -> String {
            set.names()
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
        if self.uses_event_layers() {
            return format!(
                "engine: ext=[{}] ({}) int=[{}] ({}) wind={} tyre={} skid={} turbo={} traction={} transmission=[{}] gear_up={} gear_down={} backfire={}",
                names_of(&self.engine_ext),
                self.engine_ext.event,
                names_of(&self.engine_int),
                self.engine_int.event,
                one(&self.wind),
                one(&self.tyre),
                one(&self.skid),
                one(&self.turbo),
                one(&self.traction),
                transmission,
                self.gear_up.len(),
                self.gear_down.len(),
                self.backfire.len(),
            );
        }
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

/// 起一条常驻循环 channel：暂停态创建 → 设 loop → 设 0 音量 → 放开。
///
/// `Channel::set_loop_count(-1)` 要求采样 mode 带 `LOOP_NORMAL`；FSB 里的采样
/// 默认不一定带循环点，先显式打开。
fn start_loop_channel(system: &System, group: ChannelGroup, sound: Sound) -> Result<Channel> {
    sound.set_mode(Mode::LOOP_NORMAL).map_err(fmod_error)?;
    let channel = system
        .play_sound(sound, Some(group), true)
        .map_err(fmod_error)?;
    channel.set_loop_count(-1).map_err(fmod_error)?;
    channel.set_volume_ramp(true).map_err(fmod_error)?;
    channel.set_volume(0.0).map_err(fmod_error)?;
    channel.set_paused(false).map_err(fmod_error)?;
    Ok(channel)
}

/// 用 `gear_ext` / `gear_int` 的 `state` 表建换挡一次性音效池。
///
/// `state` 的官方语义（AC Audio Pipeline 1.9）：**0 = 降挡，1 = 升挡**。表里
/// 每个条目带一段 `state` 区间，取区间中点判方向：`< 0.5` 归降挡。
///
/// 有一个坑：992 的 `gear_int` 把两个方向都指向 `gearup`（车内没有降挡录音，
/// 是 mod 的数据缺口）。这种"两个方向同一批采样"的情况当作占位处理 —— 丢掉
/// 车内那一份，座舱降挡就会退回车外那条 `geardnEXT`，而不是拿升挡声顶替。
///
/// 返回 `None` 表示这辆车没有 gear 事件 / 没有 state 表，调用方保留名字规则。
fn sheet_gear_pools(
    bank_bytes: &[u8],
    manifest: &SoundManifest,
    samples: &[FsbSample],
) -> Option<(Vec<OneShot>, Vec<OneShot>)> {
    let mut found_sheet = false;
    let mut up: Vec<(bool, usize)> = Vec::new();
    let mut down: Vec<(bool, usize)> = Vec::new();

    for (event, in_cockpit) in [("gear_ext", false), ("gear_int", true)] {
        let Some(guid) = manifest.event_guid_for_type(event) else {
            continue;
        };
        for sheet in sheets_for_event(bank_bytes, guid) {
            if sheet.parameter != "state" {
                continue;
            }
            found_sheet = true;
            for entry in sheet.entries {
                if !samples.iter().any(|sample| sample.subsound == entry.subsound) {
                    continue;
                }
                if (entry.start + entry.end) * 0.5 < 0.5 {
                    down.push((in_cockpit, entry.subsound));
                } else {
                    up.push((in_cockpit, entry.subsound));
                }
            }
        }
    }

    if !found_sheet {
        return None;
    }

    // 车内两个方向是同一批采样 → 视为占位，丢掉车内的降挡。
    let int_up: Vec<usize> = up.iter().filter(|(int, _)| *int).map(|(_, s)| *s).collect();
    let int_down: Vec<usize> = down.iter().filter(|(int, _)| *int).map(|(_, s)| *s).collect();
    if !int_down.is_empty() && int_down.iter().all(|subsound| int_up.contains(subsound)) {
        down.retain(|(in_cockpit, _)| !in_cockpit);
    }

    let to_pool = |entries: &[(bool, usize)]| -> Vec<OneShot> {
        entries
            .iter()
            .filter_map(|(in_cockpit, subsound)| {
                samples
                    .iter()
                    .find(|sample| sample.subsound == *subsound)
                    .map(|sample| OneShot {
                        sound: sample.sound,
                        view: if *in_cockpit {
                            SampleView::Int
                        } else {
                            SampleView::Ext
                        },
                    })
            })
            .collect()
    };
    Some((to_pool(&up), to_pool(&down)))
}

/// 建两套事件层：车外 `engine_ext` 与车内 `engine_int`。
fn build_engine_sets(
    system: &System,
    group: ChannelGroup,
    bank_bytes: &[u8],
    samples: &[FsbSample],
    manifest: &SoundManifest,
) -> Result<(EngineSet, EngineSet)> {
    let mut sets = Vec::new();
    for event in ["engine_ext", "engine_int"] {
        let Some(guid) = manifest.event_guid_for_type(event) else {
            sets.push(EngineSet::default());
            continue;
        };
        let sheets = sheets_for_event(bank_bytes, guid);

        sets.push(build_engine_set(system, group, samples, &sheets, event)?);
    }
    let int = sets.pop().unwrap_or_default();
    let ext = sets.pop().unwrap_or_default();
    Ok((ext, int))
}

/// 用某个事件的参数表建引擎层。
fn build_engine_set(
    system: &System,
    group: ChannelGroup,
    samples: &[FsbSample],
    sheets: &[ParameterSheet],
    event: &str,
) -> Result<EngineSet> {
    let Some(rpm_sheet) = sheets.iter().find(|sheet| sheet.parameter == "rpms") else {
        return Ok(EngineSet::default());
    };
    let throttle_sheet = sheets.iter().find(|sheet| sheet.parameter == "throttle");

    // 同一条采样可以占多个 layer 槽（`idle`×5 / `decel_rear`×3）：按子采样归并，
    // 区间取并集。
    let mut bands: Vec<(usize, f32, f32)> = Vec::new();
    for entry in &rpm_sheet.entries {
        match bands
            .iter_mut()
            .find(|(subsound, _, _)| *subsound == entry.subsound)
        {
            Some((_, start, end)) => {
                *start = start.min(entry.start);
                *end = end.max(entry.end);
            }
            None => bands.push((entry.subsound, entry.start, entry.end)),
        }
    }
    bands.sort_by(|left, right| left.1.total_cmp(&right.1).then(left.2.total_cmp(&right.2)));

    // 同名的两条录音只留第一条；同一次录音的多个麦克风副本（`acc_rear_3` /
    // `acc_rear_far3` / `acc_front`，区间完全一样）也只留一条 —— 两条一起播是
    // 两个只差几个百分点的基频同时响，听感是"拍频 + 变薄"，不是双倍的厚度。
    let mut candidates: Vec<(&FsbSample, f32, f32)> = Vec::new();
    let mut seen_names = std::collections::HashSet::new();
    for (subsound, start, end) in bands {
        let Some(sample) = samples.iter().find(|sample| sample.subsound == subsound) else {
            continue;
        };
        if !seen_names.insert(sample.name.to_ascii_lowercase()) {
            continue;
        }
        candidates.push((sample, start, end));
    }
    // 先留"最近的那支麦克风"，再用它去吞掉同一次录音更窄的副本。
    candidates.sort_by_key(|(sample, _, _)| mic_rank(&sample.name));
    let mut kept: Vec<(&FsbSample, f32, f32)> = Vec::new();
    for candidate in candidates {
        let (_, start, end) = candidate;
        let base = layer_base(&candidate.0.name);
        let swallowed = kept.iter().any(|(other, other_start, other_end)| {
            layer_base(&other.name) == base
                && mic_rank(&other.name) <= mic_rank(&candidate.0.name)
                && *other_start <= start
                && *other_end >= end
        });
        if !swallowed {
            kept.push(candidate);
        }
    }
    kept.sort_by(|left, right| left.1.total_cmp(&right.1).then(left.2.total_cmp(&right.2)));

    // 官方 `engine.ini` 里顶层采样的 `OUT=15000`（红线两倍）：超转时声音不能断。
    // bank 的 `PMLB` 只写到红线附近（992 是 9000），直接用就会在 9300 rpm 以上静音。
    let bands_end = kept.iter().map(|(_, _, end)| *end).fold(0.0_f32, f32::max);
    let mut layers = Vec::new();
    for (sample, start, end) in kept {
        let subsound = sample.subsound;
        layers.push(EngineLayer {
            name: sample.name.clone(),
            channel: start_loop_channel(system, group, sample.sound)?,
            start_rpm: start,
            end_rpm: top_extension(end.max(start + 1.0), &bands_end),
            // 有 autopitch 根就用它（官方车全都有，值来自 FMOD 工程的
            // `AutopitchModulator.root`）；没有（992 这类 mod）才退回按区间推。
            root_rpm: sample
                .bank_root
                .or_else(|| root_rpm_from_name(&sample.name))
                .unwrap_or_else(|| EngineLayer::root_rpm(start, end.max(start + 1.0))),
            throttle: throttle_sheet
                .and_then(|sheet| {
                    sheet
                        .entries
                        .iter()
                        .find(|entry| entry.subsound == subsound)
                        .map(|entry| (entry.start, entry.end))
                }),
            direction: shift_direction(&sample.name, start, end),
            position: sample_position(&sample.name.to_ascii_lowercase()),
        });
    }

    // 诊断：`VETTURA_AUDIO_ROOTS=1` 打印每层的区间、录制转速与 7000 rpm 时的
    // pitch，用来确认 autopitch 根有没有接上。
    if std::env::var_os("VETTURA_AUDIO_ROOTS").is_some() {
        for layer in &layers {
            eprintln!("[roots] {:<18} {:5.0}..{:5.0} root={:6.0} pitch@7000={:.2}",
                layer.name, layer.start_rpm, layer.end_rpm, layer.root_rpm, layer.pitch(7000.0));
        }
    }
    Ok(EngineSet {
        event: event.to_owned(),
        layers,
    })
}

/// `upsh*` / `dwsh*` 是引擎 `rpms` 表里的**换挡过渡层**，换挡瞬间才发声。
///
/// 这是全链路唯一保留的采样名判定：它们和普通层一样只挂在 `rpms` 表上，FEV 里
/// 没有单独的开关字段（`BEFB` / `LCNT` 那层还没解出来）。解出来后删掉这里。
/// 落在最上沿的层把区间外推到 `OVER_REV_RPM`，和官方 `OUT=15000` 一致。
fn top_extension(end_rpm: f32, band_max: &f32) -> f32 {
    if end_rpm >= *band_max - 1.0 && end_rpm < OVER_REV_RPM {
        OVER_REV_RPM
    } else {
        end_rpm
    }
}

/// 麦克风优先级：车尾近麦 0 > 车尾远麦 1 > 车头 2 > 没标位置 3。
fn mic_rank(name: &str) -> u8 {
    let name = name.to_ascii_lowercase();
    let rear = name.contains("rear") || name.contains("back");
    if rear && name.contains("far") {
        1
    } else if rear {
        0
    } else if name.contains("front") {
        2
    } else {
        3
    }
}

/// 从采样名里抠录制转速：官方 bank 的引擎层名字直接写着它。
///
/// `ext_z4gt3_on_2500` / `fa01_on_4500` / `5531b` / `7570a_off` / `9326a` 都对，
/// 而 `acc_rear_3`（一位数）、`upsh1`、`onthrottle` 不会误判 —— 只认 3–5 位、
/// 且落在 700–15000 的数字段。
fn root_rpm_from_name(name: &str) -> Option<f32> {
    let name = name.to_ascii_lowercase();
    let mut best = None;
    let mut current = String::new();
    for ch in name.chars().chain(std::iter::once(' ')) {
        if ch.is_ascii_digit() {
            current.push(ch);
            continue;
        }
        if (3..=5).contains(&current.len())
            && let Ok(value) = current.parse::<f32>()
            && (700.0..=OVER_REV_RPM).contains(&value)
        {
            best = Some(value);
        }
        current.clear();
    }
    best
}

/// 去掉麦克风/视角/编号后剩下的"这是哪一次录音"。
///
/// `upsh_rear_far3` / `upsh_rear_3` / `upsh_front` 都归到 `upsh`；`decel_front1`
/// 归到 `decel`。只在**同一个 base** 内部做副本合并，避免把
/// `on_low`（1000–5000）和 `on_high`（4000–8000）这种真正不同的层误删。
fn layer_base(name: &str) -> String {
    let name = name.to_ascii_lowercase().replace("rear", "").replace("front", "");
    let name = name.replace("back", "").replace("far", "");
    name.split('_')
        .filter(|part| !part.is_empty() && !part.chars().all(|c| c.is_ascii_digit()))
        .collect::<Vec<_>>()
        .join("_")
}

/// 名字里的换挡方向 —— **只对窄区间生效**。
///
/// 过渡层录的是换挡那一下，区间宽度只有 1.5–2.2k rpm；而 `upshift` 这种名字在
/// 有的 bank 里是覆盖 2000–7800 的稳态层（R8 V10 就是），只按名字判会把它当瞬态，
/// 结果是 2000–7800 整段稳态少一层。所以加了区间宽度门槛。
fn shift_direction(name: &str, start_rpm: f32, end_rpm: f32) -> Option<ShiftDirection> {
    if end_rpm - start_rpm > SHIFT_TRANSITION_MAX_WIDTH {
        return None;
    }
    let name = name.to_ascii_lowercase();
    if name.contains("upsh") {
        Some(ShiftDirection::Up)
    } else if name.contains("dwsh") {
        Some(ShiftDirection::Down)
    } else {
        None
    }
}

/// `pitch = rpm / 录制转速`，夹在 [`ENGINE_PITCH_MIN`]..[`ENGINE_PITCH_MAX`]。
fn pitch_ratio(rpm: f32, root_rpm: f32) -> f32 {
    (rpm / root_rpm.max(1.0)).clamp(ENGINE_PITCH_MIN, ENGINE_PITCH_MAX)
}

/// 单层在某个 rpm / 油门 / 换挡相位下的权重。
///
/// 过渡层（`upsh*` / `dwsh*`）是瞬态：它代表"正在换挡"这件事，不是一段稳态
/// 音色，所以只认**方向 + 包络**，不吃 rpm 区间 —— `upsh*` 录的是 5200–7400
/// 那一段，但 8600 升挡时同样要响。反方向的那条一条都不能响：之前升降挡不分
/// 方向，升挡时放的全是 `dwsh*` 的换挡摩擦声，听起来像打滑。
fn layer_weight(
    gate: LayerGate,
    shift_phase: Option<ShiftDirection>,
    envelope: f32,
    rpm: f32,
    throttle: f32,
    mix: MixParams,
) -> f32 {
    if let Some(needed) = gate.direction {
        return if shift_phase == Some(needed) {
            TRANSITION_WEIGHT * envelope
        } else {
            0.0
        };
    }
    let mut weight = coverage(gate.start_rpm, gate.end_rpm, rpm, mix.crossfade);
    if weight <= 0.0 {
        return 0.0;
    }
    if let Some((low, high)) = gate.throttle {
        weight *= throttle_window(throttle, low, high, mix.pedal_gamma);
    }
    weight
}

/// 区间覆盖率：区间内 1.0，**区间外**各 12%（至少 120 rpm）线性淡出。
///
/// 淡出必须朝外：朝内的话，相邻两层的交界点（A 的 end == B 的 start）会同时
/// 变成 0，那一段直接塌掉（实测 7000 rpm 掉 5 dB）。朝外后交界处两层都是 1.0，
/// 由等功率归一分配，过渡反而平滑。
///
/// 旧实现是"只播相邻两条 + 门控全空退回全层"：前者在重叠区间漏采样，后者会在
/// 6200–7000 这种空档把五条完全不同音高的录音一起放出来。
fn coverage(start: f32, end: f32, rpm: f32, crossfade: f32) -> f32 {
    // 淡出宽度 = 官方 `CROSSFADE_RANGE` 的一半（每侧）：车外 500 → 250 rpm，
    // 车内 400 → 200 rpm。以前是"区间宽度 12% 夹 120–300"，纯拍的；宽区间
    // （`decel` 一条覆盖 6200 rpm）会横向吃掉 300 rpm 和下一层叠在一起。
    let fade = (crossfade * 0.5).max(50.0);
    if rpm < start - fade || rpm > end + fade {
        return 0.0;
    }
    if rpm < start {
        return ((rpm - (start - fade)) / fade).clamp(0.0, 1.0);
    }
    if rpm > end {
        return (((end + fade) - rpm) / fade).clamp(0.0, 1.0);
    }
    1.0
}

/// 参数窗口：归一化到 `[low, high]` 后按 `gamma` 上升。
///
/// 官方 `[PEDAL_MIX] GAMMA=0.5` 的注释是 "gamma<1 will increase the power side
/// faster"，即 `throttle^0.5`。以前用的是 `low` 处 15% 线性淡入，等于把给油层
/// 在 0.2–0.32 之间缓慢挤进来，和官方的开方曲线差得远。
///
/// `COAST_GAMMA=1.1` 目前不参与：我们的 `decel` 是常驻层（没有 coast 门控），
/// 这一点和官方 `LOAD_MODE=TWO_POINTS` 的收油侧一致。
fn throttle_window(value: f32, low: f32, high: f32, gamma: f32) -> f32 {
    if value < low || value > high {
        return 0.0;
    }
    let span = (high - low).max(1e-3);
    ((value - low) / span).clamp(0.0, 1.0).powf(gamma.max(0.05))
}

/// 把一个 FSB 子采样变成循环 channel，并挂到车辆总线上。
fn loop_sample(
    system: &System,
    group: ChannelGroup,
    sample: &FsbSample,
    reference_rpm: f32,
) -> Result<LoopSample> {
    let channel = start_loop_channel(system, group, sample.sound)?;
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
            let subsound = subsound_index;
            let info = automation.get(subsound);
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
            let bank_root = info.and_then(|entry| entry.root_rpm);
            samples.push(FsbSample {
                view: sample_view(&lower),
                // autopitch 根 > 区间中点 > 名字里的转速，依次降级。
                reference_rpm: bank_root
                    .or_else(|| range.map(|(start, end)| (start + end) * 0.5))
                    .or_else(|| reference_rpm(&lower)),
                bank_root,
                rpm_range: range,
                duration_ms,
                name,
                sound,
                subsound,
            });
        }
        containers.push(container);
        temp_files.push(file);
    }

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

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试默认用官方车外的参数（CROSSFADE_RANGE=500、GAMMA=0.5）。
    const MIX: MixParams = MixParams {
        crossfade: 500.0,
        pedal_gamma: 0.5,
    };

    fn steady(start: f32, end: f32) -> LayerGate {
        LayerGate {
            start_rpm: start,
            end_rpm: end,
            throttle: None,
            direction: None,
        }
    }

    fn transition(name: &str, start: f32, end: f32) -> LayerGate {
        LayerGate {
            start_rpm: start,
            end_rpm: end,
            throttle: None,
            direction: shift_direction(name, start, end),
        }
    }

    #[test]
    fn upshift_only_opens_upsh_layers() {
        let upsh = transition("upsh_rear_3", 5200.0, 7400.0);
        let dwsh = transition("dwsh_rear", 5200.0, 7400.0);
        // 升挡瞬间：8600 rpm，远高于 upsh 层的区间上界，仍然要响；
        // 反方向的 dwsh 一条都不能响（之前这里错放了降挡摩擦声）。
        assert!(layer_weight(upsh, Some(ShiftDirection::Up), 1.0, 8600.0, 1.0, MIX) > 0.0);
        assert_eq!(layer_weight(dwsh, Some(ShiftDirection::Up), 1.0, 8600.0, 1.0, MIX), 0.0);
    }

    #[test]
    fn downshift_only_opens_dwsh_layers() {
        let upsh = transition("upsh_rear_3", 5200.0, 7400.0);
        let dwsh = transition("dwsh_rear", 5200.0, 7400.0);
        assert!(layer_weight(dwsh, Some(ShiftDirection::Down), 1.0, 7400.0, 0.0, MIX) > 0.0);
        assert_eq!(layer_weight(upsh, Some(ShiftDirection::Down), 1.0, 7400.0, 0.0, MIX), 0.0);
    }

    #[test]
    fn transition_layers_are_silent_outside_the_shift_window() {
        let upsh = transition("upsh1", 5200.0, 7400.0);
        assert_eq!(layer_weight(upsh, None, 0.0, 6300.0, 1.0, MIX), 0.0);
    }

    #[test]
    fn transition_envelope_decays() {
        let upsh = transition("upsh_front", 5200.0, 7400.0);
        let loud = layer_weight(upsh, Some(ShiftDirection::Up), 1.0, 6300.0, 1.0, MIX);
        let quiet = layer_weight(upsh, Some(ShiftDirection::Up), 0.3, 6300.0, 1.0, MIX);
        assert!((loud - TRANSITION_WEIGHT).abs() < 1e-4);
        assert!(quiet < loud * 0.35);
    }

    #[test]
    fn wide_upshift_named_layer_stays_steady() {
        // R8 V10 的 `upshift` 覆盖 2000–7800，是稳态层；按名字判会把它当瞬态，
        // 结果是这段稳态少一层。
        assert_eq!(shift_direction("upshift", 2000.0, 7800.0), None);
        // 992 的窄区间过渡层仍然生效。
        assert_eq!(
            shift_direction("upsh1", 5870.0, 7400.0),
            Some(ShiftDirection::Up)
        );
        assert_eq!(
            shift_direction("dwsh_rear", 6800.0, 9000.0),
            Some(ShiftDirection::Down)
        );
        assert_eq!(shift_direction("decel", 1000.0, 7000.0), None);
    }

    #[test]
    fn pitch_follows_rpm_without_being_cut_in_half() {
        // R8 V10 的 `3229c`：录在 3229，拉到 8500 需要 2.63 倍。
        // 旧上限 1.6 时实测主频只有理论的一半（291 vs 583）。
        assert!((pitch_ratio(8500.0, 3229.0) - 2.63).abs() < 0.02);
        assert!((pitch_ratio(7000.0, 3229.0) - 2.17).abs() < 0.02);
        // 992 的层（root 从区间推，最大需求 9000/7000）不受影响。
        assert!((pitch_ratio(9000.0, 7000.0) - 1.29).abs() < 0.02);
        // 极端值仍然被夹住，不会把采样拉到荒谬。
        assert_eq!(pitch_ratio(20_000.0, 1647.0), ENGINE_PITCH_MAX);
        assert_eq!(pitch_ratio(500.0, 8000.0), ENGINE_PITCH_MIN);
    }

    #[test]
    fn crossfade_width_comes_from_engine_ini() {
        let layer = steady(1000.0, 3000.0);
        // 车外 500 → 每侧 250：3200（超出 200）还有 0.2 尾音，3300 静音。
        let wide = MixParams {
            crossfade: 500.0,
            pedal_gamma: 0.5,
        };
        assert!((layer_weight(layer, None, 0.0, 3200.0, 1.0, wide) - 0.2).abs() < 1e-3);
        assert_eq!(layer_weight(layer, None, 0.0, 3300.0, 1.0, wide), 0.0);
        // 车内 400 → 每侧 200：3150 还有 0.25，3200 已经静音。
        let narrow = MixParams {
            crossfade: 400.0,
            pedal_gamma: 0.5,
        };
        assert!((layer_weight(layer, None, 0.0, 3150.0, 1.0, narrow) - 0.25).abs() < 1e-3);
        assert_eq!(layer_weight(layer, None, 0.0, 3200.0, 1.0, narrow), 0.0);
    }

    #[test]
    fn pedal_gamma_lifts_the_power_side_earlier() {
        let gated = LayerGate {
            start_rpm: 1000.0,
            end_rpm: 9000.0,
            throttle: Some((0.2, 1.0)),
            direction: None,
        };
        // 官方 GAMMA=0.5：throttle 0.4 时归一化 0.25 → 开方后 0.5。
        let official = layer_weight(gated, None, 0.0, 5000.0, 0.4, MIX);
        assert!((official - 0.5).abs() < 1e-3);
        // 线性（旧行为）只有 0.25。
        let linear = layer_weight(
            gated,
            None,
            0.0,
            5000.0,
            0.4,
            MixParams {
                crossfade: 500.0,
                pedal_gamma: 1.0,
            },
        );
        assert!((linear - 0.25).abs() < 1e-3);
        assert!(official > linear);
    }

    #[test]
    fn roots_can_come_from_sample_names() {
        // 官方 bank 把录制转速写进名字里。
        assert_eq!(root_rpm_from_name("ext_z4gt3_on_2500"), Some(2500.0));
        assert_eq!(root_rpm_from_name("fa01_on_4500"), Some(4500.0));
        assert_eq!(root_rpm_from_name("5531b"), Some(5531.0));
        assert_eq!(root_rpm_from_name("7570a_off"), Some(7570.0));
        // 一位数编号、没有数字的名字不能误判。
        assert_eq!(root_rpm_from_name("acc_rear_3"), None);
        assert_eq!(root_rpm_from_name("upsh1"), None);
        assert_eq!(root_rpm_from_name("onthrottle"), None);
        assert_eq!(root_rpm_from_name("ext_z4gt3_idle"), None);
    }

    #[test]
    fn top_layer_is_extended_past_redline() {
        // 顶层（区间上沿就是全表最大值）外推到 15000，超转不断声。
        assert_eq!(top_extension(9000.0, &9000.0), OVER_REV_RPM);
        // 中间层不动。
        assert_eq!(top_extension(7400.0, &9000.0), 7400.0);
        // 已经写过 15000 的不再改。
        assert_eq!(top_extension(16_000.0, &16_000.0), 16_000.0);

        let acc = LayerGate {
            start_rpm: 7000.0,
            end_rpm: OVER_REV_RPM,
            throttle: None,
            direction: None,
        };
        assert!(layer_weight(acc, None, 0.0, 10_000.0, 1.0, MIX) > 0.0);
    }

    #[test]
    fn root_rpm_follows_the_layer_kind() {
        // 怠速层锚在 0：取上界，否则怠速永远 1.6 倍速。
        assert_eq!(EngineLayer::root_rpm(0.0, 1200.0), 1200.0);
        // 跨中低转的宽带层：取中点（已被实测验证）。
        assert_eq!(EngineLayer::root_rpm(1000.0, 7000.0), 4000.0);
        // 高转层：取下界，让它继续往上变调。
        assert_eq!(EngineLayer::root_rpm(7000.0, 9000.0), 7000.0);
        assert_eq!(EngineLayer::root_rpm(6800.0, 9000.0), 6800.0);
    }

    #[test]
    fn mic_copies_of_one_take_share_a_base() {
        // 同一次录音的三支话筒：base 都是 `acc`，靠 mic_rank 排序。
        assert_eq!(layer_base("acc_rear_far3"), "acc");
        assert_eq!(layer_base("acc_rear_3"), "acc");
        assert_eq!(layer_base("acc_front"), "acc");
        assert!(mic_rank("acc_rear_3") < mic_rank("acc_rear_far3"));
        assert!(mic_rank("acc_rear_far3") < mic_rank("acc_front"));
        // 换挡层同理。
        assert_eq!(layer_base("upsh_rear_far3"), "upsh");
        assert_eq!(layer_base("upsh1"), "upsh1");
        // 真正不同的层不能被归到一起。
        assert_ne!(layer_base("decel_rear"), layer_base("onthrottle"));
        assert_ne!(layer_base("decel"), layer_base("acc1"));
    }

    #[test]
    fn steady_layers_still_respect_rpm_and_throttle_windows() {
        let acc = steady(7000.0, 9000.0);
        assert!(layer_weight(acc, None, 0.0, 8000.0, 1.0, MIX) > 0.0);
        assert_eq!(layer_weight(acc, None, 0.0, 6000.0, 1.0, MIX), 0.0);

        let gated = LayerGate {
            start_rpm: 1000.0,
            end_rpm: 9000.0,
            throttle: Some((0.2, 1.0)),
            ..steady(1000.0, 9000.0)
        };
        assert_eq!(layer_weight(gated, None, 0.0, 5000.0, 0.0, MIX), 0.0);
        assert!(layer_weight(gated, None, 0.0, 5000.0, 0.8, MIX) > 0.0);
    }
}
