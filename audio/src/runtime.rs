//! AC bank 的播放层：FMOD Studio 运行时 + 参数转发。
//!
//! AC1 的车模音效就是 FMOD Studio bank。之前因为"没有 kunos 的 `common.bank`
//! 就没有总线路由"而绕开 Studio、改从 bank 里切 FSB5 自己混——那条路要维护一份
//! "哪个采样对应哪个转速"的目录，而这份目录 bank 里并不存在（`INST` 只给区间与
//! 音高根，层怎么叠由 `CTRL`/`CURV` 决定），只能靠猜，越猜越偏。
//!
//! 现在改成 Studio 直通：master bank 随包放 `bundled/audio/`，车 bank 原样加载，
//! 事件用 `GUIDs.txt` 的 GUID 查，参数按事件**自己声明**的名字转发。音色、分层、
//! 交叉淡入全部由 Kunos 的工程决定，我们不再复刻它的混音规则。
//!
//! 动态链接，SDK 二进制不入库；本地 SDK 由 `scripts/fetch_fmod.py` 拉到
//! `.cache/fmod/`，build.rs 只定位并链接。

#[cfg(fmod_sdk_found)]
mod studio;

use std::path::Path;

#[cfg(fmod_sdk_found)]
use studio::StudioBackend;

use crate::error::{AudioError, Result};
use crate::manifest::SoundManifest;

/// 每帧推进混音用的车辆状态。
///
/// 这里的字段都能直接对上某个事件的参数名（`rpms` / `throttle` / `speed` /
/// `drivetrain_speed` / `boost` / …）；事件没有的参数会被自动忽略。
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
    /// 四个轮子里最大的侧偏角，弧度。`skid_*` 没有参数，靠它算实例音量。
    pub slip: f32,
    /// 刹车踏板 0..1。`wheel` 事件的 `brake` 参数（刹车啸叫）。
    pub brake: f32,
    /// 轮胎载荷（归一化：`1.0` = 静态单角载荷）。`0` = 调用方没提供，
    /// 打滑层退回 slip 判定。官方 `[SKIDS] ENTRY_POINT` 判的就是这个量。
    pub tyre_load: f32,
    /// 涡轮增压压力，bar。映射到 `turbo` 事件的 `boost[0..1]`。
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
            brake: 0.0,
            tyre_load: 0.0,
            turbo_bar: 0.0,
        }
    }
}

/// 车与听者的空间状态。
///
/// `Distance` / `Event Cone Angle` 是 Studio 的**内置参数**：只读，由 3D 属性算出来。
/// 所以这里给的位置与朝向就是距离衰减、锥角、多普勒的全部输入——不要去
/// `setParameterValue("Distance", …)`，那是无效调用（`READONLY` 参数会被拒）。
#[derive(Debug, Clone, Copy)]
pub struct SpatialState {
    pub car_position: [f32; 3],
    /// 车头朝向（世界空间单位向量）。引擎声挂点与 `Event Cone Angle` 都用它。
    pub car_forward: [f32; 3],
    pub listener_position: [f32; 3],
    /// 听者前方（相机朝向）。Godot 里是 `-basis.z`。
    pub listener_forward: [f32; 3],
    /// 听者上方（`basis.y`）。
    pub listener_up: [f32; 3],
    /// 距离衰减的陡峭程度，落到 `System::set3DSettings` 的 **rolloff scale** 上：
    /// 1.0 是 FMOD 默认，**越大衰减越快**（实测 60 m 处 7.0 直接静音）。
    /// AC 的 `engine.ini DISTANCE_SCALE=6` / `sounds.ini [GEAR_EXT] DISTANCE_SCALE=7`
    /// 是同一个量。
    pub distance_scale: f32,
    /// 额外的直达声遮挡（0 = 无，1 = 全遮）。车体自身的遮挡由后端按几何算，
    /// 这个值是给游戏侧补的（车库门、隧道口之类）。
    pub occlusion: f32,
}

impl Default for SpatialState {
    fn default() -> Self {
        Self {
            car_position: [0.0; 3],
            car_forward: [0.0, 0.0, -1.0],
            listener_position: [0.0; 3],
            listener_forward: [0.0, 0.0, -1.0],
            listener_up: [0.0, 1.0, 0.0],
            distance_scale: 1.0,
            occlusion: 0.0,
        }
    }
}

impl SpatialState {
    /// 车到听者的距离（米）。
    pub fn distance(&self) -> f32 {
        distance(self.car_position, self.listener_position)
    }
}

/// 两点距离（米）。
pub(crate) fn distance(from: [f32; 3], to: [f32; 3]) -> f32 {
    let dx = to[0] - from[0];
    let dy = to[1] - from[1];
    let dz = to[2] - from[2];
    (dx * dx + dy * dy + dz * dz).sqrt()
}

/// FMOD 音频引擎封装。
///
/// 找不到本地 FMOD SDK（build.rs 输出 `fmod_sdk_missing`）时保留完整 API，但所有
/// 运行时操作都会返回 [`AudioError::NotLinked`]，这样没有 SDK 的贡献者也能编译。
#[derive(Debug)]
pub struct AudioEngine {
    #[cfg(fmod_sdk_found)]
    engine: Option<StudioBackend>,
    /// `data/sounds.ini` + `sfx/engine.ini`：打滑/风/胎/回火/车身的混音语义。
    sound: crate::sound::SoundConfig,
    /// 车 / 听者位置；默认都在原点。
    spatial: SpatialState,
    /// 最近一次推入的车辆状态。
    ///
    /// 留一份副本是为了支持**部分更新**：调用方只传变化的那几个量时，没传的键
    /// 沿用上一帧（[`AudioEngine::vehicle_params`]）。也能在没有链接 FMOD 的
    /// 构建里保存状态，行为与链接版一致。
    params: VehicleParams,
}

impl AudioEngine {
    /// 编译时是否链接了 FMOD runtime。
    pub fn runtime_linked() -> bool {
        cfg!(fmod_sdk_found)
    }

    /// 启动 FMOD Studio 运行时。
    ///
    /// `max_channels <= 0` 时用 96（事件实例 + 采样流各占一些）。
    pub fn start(max_channels: u32) -> Result<Self> {
        #[cfg(fmod_sdk_found)]
        {
            Ok(Self {
                engine: Some(StudioBackend::start(max_channels)?),
                sound: crate::sound::SoundConfig::default(),
                spatial: SpatialState::default(),
                params: VehicleParams::default(),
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
            self.engine.as_ref().and_then(StudioBackend::car_id)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            None
        }
    }

    /// 当前 bank 里可用的事件名（诊断用）。
    pub fn event_names(&self) -> Vec<&str> {
        #[cfg(fmod_sdk_found)]
        {
            self.engine
                .as_ref()
                .map(StudioBackend::event_names)
                .unwrap_or_default()
        }
        #[cfg(not(fmod_sdk_found))]
        {
            Vec::new()
        }
    }

    /// `common.bank` 的位置。不设就按 `bundled/audio/` → 工作目录 → `.cache`
    /// 的顺序找。
    pub fn set_master_bank(&mut self, path: impl AsRef<Path>) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_master_bank(path);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = path;
        }
    }

    /// 设置 `data/sounds.ini` 解析出来的配置（在 `load_car` 之前或之后都行）。
    pub fn set_sound_config(&mut self, config: crate::sound::SoundConfig) {
        #[cfg(fmod_sdk_found)]
        if let Some(engine) = self.engine.as_mut() {
            engine.set_engine_position(config.engine_position);
        }
        self.sound = config;
    }

    /// 断油转速（用于 `limiter` 事件）；`0` 关闭。
    pub fn set_redline_rpm(&mut self, rpm: f32) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_redline_rpm(rpm);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = rpm;
        }
    }

    /// 设置一档音量（线性 0..1）：`master` / `engine` / `tyres` / `effects`。
    pub fn set_volume(&mut self, group: &str, volume: f32) -> Result<()> {
        #[cfg(fmod_sdk_found)]
        {
            let engine = self.engine.as_mut().ok_or(AudioError::NotLinked)?;
            engine.set_mix_volume(group, volume)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = (group, volume);
            Err(AudioError::NotLinked)
        }
    }

    /// 暂停 / 恢复整条总线（设置弹窗、切到后台）。
    pub fn set_paused(&mut self, paused: bool) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_paused(paused);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = paused;
        }
    }

    /// 按住播放的事件（喇叭）：按下调用，松开用 [`AudioEngine::stop_event`]。
    pub fn start_event(&mut self, name: &str) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.start_held(name);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = name;
        }
    }

    /// 停掉按住播放的事件。
    pub fn stop_event(&mut self, name: &str) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.stop_held(name);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = name;
        }
    }

    /// 设置车 / 听者位置（每帧调用）。
    pub fn set_spatial(&mut self, spatial: SpatialState) {
        self.spatial = spatial;
        #[cfg(fmod_sdk_found)]
        if let Some(engine) = self.engine.as_mut() {
            engine.set_spatial(spatial);
        }
    }

    /// 当前空间状态。
    pub fn spatial(&self) -> SpatialState {
        self.spatial
    }

    /// 当前生效的 `sounds.ini` 配置。
    pub fn sound_config(&self) -> &crate::sound::SoundConfig {
        &self.sound
    }

    /// 加载一个车模的 `.bank`，并起播常驻事件。
    pub fn load_manifest(&mut self, manifest: &SoundManifest) -> Result<()> {
        let config = crate::sound::SoundConfig::for_car_dir(manifest.root());
        self.set_sound_config(config);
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

    /// 卸载当前车模的事件实例与 bank。
    pub fn stop_car(&mut self) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.stop_car();
            }
        }
    }

    /// 座舱 / 车外视角：决定用 `_int` 还是 `_ext` 事件。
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

    /// 推入本帧车辆状态；参数转发在 [`AudioEngine::update`] 里统一执行。
    pub fn set_vehicle_state(&mut self, params: VehicleParams) {
        self.params = params;
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.set_vehicle_state(params);
            }
        }
    }

    /// 最近一次推入的车辆状态。
    ///
    /// 调用方做**部分更新**时的基线：只覆盖它真正知道的那几个量，其余沿用上一帧
    /// （例如车库只关心转速与油门，没有车速/挡位）。
    pub fn vehicle_params(&self) -> VehicleParams {
        self.params
    }

    /// 手动触发一次性事件（`horn` / `door` / `limiter` 这类由游戏侧决定时机的）。
    pub fn trigger(&mut self, name: &str) {
        #[cfg(fmod_sdk_found)]
        {
            if let Some(engine) = self.engine.as_mut() {
                engine.trigger(name);
            }
        }
        #[cfg(not(fmod_sdk_found))]
        {
            let _ = name;
        }
    }

    /// 每帧推进 Studio；Godot `_process` / `_physics_process` 调用一次。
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

    /// master 总线峰值（dBFS），验收用。
    pub fn peak_db(&self) -> f32 {
        #[cfg(fmod_sdk_found)]
        {
            self.engine
                .as_ref()
                .map_or(f32::NEG_INFINITY, StudioBackend::peak_db)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            f32::NEG_INFINITY
        }
    }

    /// 后端摘要（诊断用）：事件数、常驻数、master bank 总线条数。
    pub fn summary(&self) -> Option<String> {
        #[cfg(fmod_sdk_found)]
        {
            self.engine.as_ref().map(StudioBackend::summary)
        }
        #[cfg(not(fmod_sdk_found))]
        {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{SpatialState, distance};

    #[test]
    fn spatial_state_measures_distance() {
        let spatial = SpatialState {
            car_position: [0.0, 0.0, 0.0],
            listener_position: [0.0, 0.0, 30.0],
            ..SpatialState::default()
        };
        assert!((spatial.distance() - 30.0).abs() < 1e-3);
        assert!((distance([1.0, 2.0, 3.0], [1.0, 2.0, 3.0])).abs() < 1e-6);
    }

    #[test]
    fn default_orientation_matches_godot() {
        let spatial = SpatialState::default();
        // Godot 的相机默认看 -Z、上 +Y。
        assert_eq!(spatial.listener_forward, [0.0, 0.0, -1.0]);
        assert_eq!(spatial.listener_up, [0.0, 1.0, 0.0]);
        assert_eq!(spatial.distance_scale, 1.0);
        assert_eq!(spatial.occlusion, 0.0);
    }
}
