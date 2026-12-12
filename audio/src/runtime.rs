//! 直接调用 FMOD Core API 播放 AC bank 内嵌采样的音频引擎。
//!
//! AC1 是 FMOD Studio 1.08.12，`.bank` 是 Studio bank；但没有 kunos 的
//! `common.bank` / `common.strings.bank` 就没有 master bus 与路径表，
//! `Studio::getBus()` / 事件实例不可用；因此只用 Core API：
//!
//! 1. `System::create()` / `init()` 启动 FMOD Engine 2.02.22；
//! 2. 从 `.bank` 切出 FSB5，按采样名分配角色；
//! 3. `ChannelGroup` + `Limiter` 分层混音；
//! 4. 每帧把 rpm / throttle / 挡位映射成各层音量与音高。
//!
//! 动态链接，SDK 二进制不入库；本地 SDK 由 `scripts/fetch_fmod.py` 拉到
//! `.cache/fmod/`，build.rs 只定位并链接。

#[cfg(fmod_sdk_found)]
mod engine;
mod roles;

use std::path::Path;

#[cfg(fmod_sdk_found)]
use engine::FmodEngine;

use crate::error::{AudioError, Result};
use crate::manifest::SoundManifest;

/// 每帧推进混音用的车辆状态。
///
/// 不同 mod 的采样命名不同，但车辆状态是统一的：rpm 决定音高与转速层，
/// throttle 决定给油/收油层，speed 决定风噪与胎噪，slip 决定打滑声。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VehicleParams {
    pub rpm: f32,
    pub throttle: f32,
    /// 发动机负荷，当前只用于日志/未来扩展。
    pub load: f32,
    /// 车速 km/h。
    pub speed: f32,
    /// 当前挡位：`-1` 倒挡、`0` 空挡、`1` 一挡……
    pub gear: i32,
    /// 四个轮子里最大的侧偏角，弧度。
    pub slip: f32,
    /// 涡轮增压压力，bar。有真值时涡轮声跟随真实增压（含迟滞），
    /// `0` 时退回"油门 × 转速"近似——无涡轮车与老调用点都传 0。
    pub turbo_bar: f32,
}

impl Default for VehicleParams {
    fn default() -> Self {
        Self {
            rpm: 0.0,
            throttle: 0.0,
            load: 0.0,
            speed: 0.0,
            gear: 0,
            slip: 0.0,
            turbo_bar: 0.0,
        }
    }
}

/// FMOD 音频引擎封装。
///
/// 找不到本地 FMOD SDK（build.rs 输出 `fmod_sdk_missing`）时保留完整 API，但所有
/// 运行时操作都会返回 [`AudioError::NotLinked`]，这样没有 SDK 的贡献者也能编译。
#[derive(Debug)]
pub struct AudioEngine {
    #[cfg(fmod_sdk_found)]
    engine: Option<FmodEngine>,
    /// `data/sounds.ini`：风/胎/打滑/回火 的音量、音高与触发阈值。
    sound: crate::sound::SoundConfig,
}

impl AudioEngine {
    /// 编译时是否链接了 FMOD runtime。
    pub fn runtime_linked() -> bool {
        cfg!(fmod_sdk_found)
    }

    /// 启动 FMOD runtime，并把坐标系设为 Godot 的右手系。
    ///
    /// `max_channels <= 0` 时交给 FMOD 默认值。
    pub fn start(max_channels: u32) -> Result<Self> {
        #[cfg(fmod_sdk_found)]
        {
            Ok(Self {
                engine: Some(FmodEngine::start(max_channels)?),
                sound: crate::sound::SoundConfig::default(),
            })
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = max_channels;
            Err(AudioError::NotLinked)
        }
    }

    /// runtime 是否已经启动。
    pub fn is_ready(&self) -> bool {
        #[cfg(fmod_sdk_found)]
        {
            self.engine.is_some()
        }
        #[cfg(not(fmod_sdk_found))]
        {
            false
        }
    }

    /// 当前加载的 bank 对应车 ID。
    pub fn car_id(&self) -> Option<&str> {
        #[cfg(fmod_sdk_found)]
        {
            self.engine.as_ref().and_then(|engine| engine.car_id())
        }
        #[cfg(not(fmod_sdk_found))]
        {
            None
        }
    }

    /// 当前 manifest 里可用的事件名（仅诊断用：AC bank 的 Studio 事件不可播）。
    pub fn event_names(&self) -> Vec<&str> {
        #[cfg(fmod_sdk_found)]
        {
            self.engine
                .as_ref()
                .map(|engine| engine.event_names())
                .unwrap_or_default()
        }
        #[cfg(not(fmod_sdk_found))]
        {
            Vec::new()
        }
    }

    /// 设置 `data/sounds.ini` 解析出来的配置（在 `load_car` 之前或之后都行）。
    pub fn set_sound_config(&mut self, config: crate::sound::SoundConfig) {
        self.sound = config;
    }

    /// 当前生效的 `sounds.ini` 配置。
    pub fn sound_config(&self) -> &crate::sound::SoundConfig {
        &self.sound
    }

    /// FSB 解包临时文件的落点。Android 上必须传应用 cache 目录。
    pub fn set_cache_dir(&mut self, dir: impl AsRef<Path>) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_cache_dir(Some(dir.as_ref().to_path_buf()));
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = dir;
        }
    }

    /// 加载一个车模的 `.bank`，并建立 FSB 混音层。
    pub fn load_manifest(&mut self, manifest: &SoundManifest) -> Result<()> {
        self.sound = crate::sound::SoundConfig::for_car_dir(manifest.root());
        #[cfg(fmod_sdk_found)]
        {
            let engine = self.engine.as_mut().ok_or(AudioError::NotLinked)?;
            engine.load_manifest(manifest)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = manifest;
            Err(AudioError::NotLinked)
        }
    }

    /// 从车目录发现声音并立即加载。
    pub fn load_car(&mut self, car_root: impl AsRef<Path>) -> Result<Option<String>> {
        let manifest = SoundManifest::discover(&car_root)?;
        self.sound = crate::sound::SoundConfig::for_car_dir(&car_root);
        match manifest {
            Some(manifest) => {
                self.load_manifest(&manifest)?;
                Ok(Some(manifest.car_id().to_owned()))
            }
            None => Ok(None),
        }
    }

    /// 卸载当前车模的所有混音层。
    pub fn stop_car(&mut self) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.stop_car();
            }
        }
    }

    /// 座舱 / 车外视角：决定用 `_int` 还是 `_ext` 采样。
    pub fn set_view(&mut self, cockpit: bool) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_view(cockpit);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = cockpit;
        }
    }

    /// 推入本帧车辆状态；实际混音在 [`AudioEngine::update`] 里统一执行。
    pub fn set_vehicle_state(&mut self, params: VehicleParams) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_vehicle_state(params);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = params;
        }
    }

    /// 每帧推进 FMOD；Godot `_process` / `_physics_process` 调用一次。
    pub fn update(&mut self) -> Result<()> {
        #[cfg(fmod_sdk_found)]
        {
            let engine = self.engine.as_mut().ok_or(AudioError::NotLinked)?;
            engine.update(&self.sound)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            Ok(())
        }
    }

    /// 当前混音层选中的采样（诊断用）。
    pub fn fallback_summary(&self) -> Option<String> {
        #[cfg(fmod_sdk_found)]
        {
            self.engine
                .as_ref()
                .and_then(|engine| engine.fallback_summary())
        }
        #[cfg(not(fmod_sdk_found))]
        {
            None
        }
    }
}
