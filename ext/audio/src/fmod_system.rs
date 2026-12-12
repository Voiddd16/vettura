//! Godot 节点：把 AC 车模的 FSB 混音接到主项目。
//!
//! 职责边界：
//!
//! - `vettura-audio`：解析 bank / FSB、按车辆状态混音；
//! - `FmodSystem`：Godot 节点，负责每帧 `update` 与参数转发；
//! - 主项目 GDScript：决定加载哪辆车、座舱/车外视角、每帧车辆状态。
//!
//! 不再暴露 Studio 事件接口：AC bank 是 FEV 容器，没有 Studio 的 `bus:/`
//! 混音树，事件实例在 bank 上起不来（`Bank::getBusCount() == 0`）。

use std::fmt;
use std::path::PathBuf;

use godot::classes::{INode3D, Node3D};
use godot::prelude::*;
use vettura_audio::{AudioEngine, SoundManifest, VehicleParams};

use vettura_godot_common::paths::native_path;

/// 每帧推进 FMOD 混音，并接收车辆状态。
#[derive(GodotClass)]
#[class(base = Node3D, init)]
pub struct FmodSystem {
    base: Base<Node3D>,
    engine: Option<AudioEngine>,
    manifest: Option<SoundManifest>,
    last_error: GString,
}

impl FmodSystem {
    /// 记录错误并统一返回 `false`，让 GDScript 侧调用点简洁。
    fn fail(&mut self, message: impl fmt::Display) -> bool {
        let message = message.to_string();
        self.last_error = GString::from(message.as_str());
        godot_error!("FmodSystem: {}", message);
        false
    }
}

#[godot_api]
impl INode3D for FmodSystem {
    /// 每帧推进混音；不依赖 Godot 物理帧。
    /// WAV 录制模式下改由 GDScript 在物理帧里显式调用 `step_audio()`，
    /// 让混音进度跟随仿真时间而不是墙钟时间。
    fn process(&mut self, _delta: f64) {
        if std::env::var_os("VETTURA_AUDIO_WAV").is_some() {
            return;
        }
        if let Some(engine) = self.engine.as_mut()
            && let Err(err) = engine.update()
        {
            self.last_error = GString::from(err.to_string().as_str());
            godot_error!("FmodSystem update failed: {}", err);
        }
    }
}

#[godot_api]
impl FmodSystem {
    /// WAV 录制模式下由物理帧调用一次，按仿真时间推进混音。
    #[func]
    pub fn step_audio(&mut self) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        match engine.update() {
            Ok(()) => true,
            Err(err) => self.fail(err),
        }
    }

    /// 当前构建是否链接了 FMOD runtime。
    #[func]
    pub fn is_linked(&self) -> bool {
        AudioEngine::runtime_linked()
    }

    /// 启动 FMOD runtime。`max_channels <= 0` 表示用 FMOD 默认值。
    ///
    /// FSB 解包会为每条循环采样常驻一个 channel，建议至少 64。
    #[func]
    pub fn start(&mut self, max_channels: i64) -> bool {
        let channels = u32::try_from(max_channels).unwrap_or(0);
        match AudioEngine::start(channels) {
            Ok(engine) => {
                self.engine = Some(engine);
                true
            }
            Err(err) => self.fail(err),
        }
    }

    /// FMOD runtime 是否可用。
    #[func]
    pub fn is_ready(&self) -> bool {
        self.engine.is_some()
    }

    /// 最近一次错误信息（空字符串表示没有错误）。
    #[func]
    pub fn last_error(&self) -> GString {
        self.last_error.clone()
    }

    /// FSB 解包临时文件的落点。Android 必须传 `OS.get_cache_dir()`。
    #[func]
    pub fn set_cache_dir(&mut self, path: GString) -> bool {
        let path = native_path(&path);
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        if path.is_empty() {
            return self.fail("cache dir is empty");
        }
        engine.set_cache_dir(PathBuf::from(path));
        true
    }

    /// 直接加载车目录（例如 `res://cars/ferrari`）。
    ///
    /// 这是与车辆解耦的入口：audio 扩展不依赖 `AcCar` 类型，GDScript 侧传
    /// `car.car_root()` 即可。
    #[func]
    pub fn load_car_path(&mut self, car_path: GString) -> bool {
        let path = native_path(&car_path);
        self.load_car_root(&PathBuf::from(path))
    }

    /// 当前 bank 对应车 ID。
    #[func]
    pub fn car_id(&self) -> GString {
        self.manifest
            .as_ref()
            .map(|manifest| GString::from(manifest.car_id()))
            .unwrap_or_default()
    }

    /// 当前 bank 路径；未加载时为空字符串。
    #[func]
    pub fn soundbank_path(&self) -> GString {
        self.manifest
            .as_ref()
            .map(|manifest| GString::from(manifest.bank_path().to_string_lossy().as_ref()))
            .unwrap_or_default()
    }

    /// `GUIDs.txt` 里可用事件数量（诊断用：AC bank 的事件不可直接播放）。
    #[func]
    pub fn event_count(&self) -> i64 {
        self.manifest
            .as_ref()
            .map_or(0, |manifest| manifest.events().len() as i64)
    }

    /// 当前 manifest 里可用的事件名。
    #[func]
    pub fn event_names(&self) -> PackedStringArray {
        self.manifest
            .as_ref()
            .map(|manifest| {
                manifest
                    .event_names()
                    .into_iter()
                    .map(GString::from)
                    .collect::<PackedStringArray>()
            })
            .unwrap_or_default()
    }

    /// 第 `index` 个事件名。
    #[func]
    pub fn event_name(&self, index: i64) -> GString {
        self.manifest
            .as_ref()
            .and_then(|manifest| manifest.events().get(index.max(0) as usize))
            .map(|event| GString::from(event.name.as_str()))
            .unwrap_or_default()
    }

    /// 第 `index` 个事件的 GUID。
    #[func]
    pub fn event_guid(&self, index: i64) -> GString {
        self.manifest
            .as_ref()
            .and_then(|manifest| manifest.events().get(index.max(0) as usize))
            .map(|event| GString::from(event.guid.as_str()))
            .unwrap_or_default()
    }

    /// 座舱 / 车外视角：决定用 `_int` 还是 `_ext` 采样。
    #[func]
    pub fn set_view(&mut self, cockpit: bool) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.set_view(cockpit);
        true
    }

    /// 推入本帧车辆状态；每帧调用一次即可，混音在 `update` 里统一执行。
    ///
    /// `slip` 传四个轮子里最大的侧偏角（弧度）；`turbo_bar` 传真实涡轮压力
    /// （bar），无涡轮车传 0，引擎会退回"油门 × 转速"近似。
    #[allow(clippy::too_many_arguments)]
    #[func]
    pub fn set_vehicle_state(
        &mut self,
        rpm: f32,
        throttle: f32,
        load: f32,
        speed: f32,
        gear: i64,
        slip: f32,
        tyre_load: f32,
        turbo_bar: f32,
    ) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.set_vehicle_state(VehicleParams {
            rpm,
            throttle,
            load,
            speed,
            gear: gear as i32,
            slip,
            tyre_load,
            turbo_bar,
        });
        true
    }

    /// 车 / 听者世界坐标与距离缩放（每帧调用）。
    ///
    /// `distance_scale`：车内/近景 1.0，TV / free 相机 7.0（官方 `DISTANCE_SCALE`）。
    #[func]
    pub fn set_spatial(&mut self, car: Vector3, listener: Vector3, distance_scale: f32) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.set_spatial(vettura_audio::SpatialState {
            car_position: [car.x, car.y, car.z],
            listener_position: [listener.x, listener.y, listener.z],
            distance_scale,
        });
        true
    }

    /// 卸载当前车模的混音层（换车前调用）。
    #[func]
    pub fn stop(&mut self) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.stop_car();
        self.manifest = None;
        true
    }

    /// 当前混音层选中的采样（诊断用）。
    #[func]
    pub fn fallback_summary(&self) -> GString {
        self.engine
            .as_ref()
            .and_then(|engine| engine.fallback_summary())
            .map_or_else(GString::new, |summary| GString::from(summary.as_str()))
    }
}

impl FmodSystem {
    /// 发现 bank 并建立 FSB 混音层。
    fn load_car_root(&mut self, root: &std::path::Path) -> bool {
        let manifest = match SoundManifest::discover(root) {
            Ok(Some(manifest)) => manifest,
            Ok(None) => return self.fail(format!("no car sound under {}", root.display())),
            Err(err) => return self.fail(err),
        };

        match self.engine.as_mut() {
            Some(engine) => match engine.load_manifest(&manifest) {
                Ok(()) => true,
                Err(err) => return self.fail(err),
            },
            None => return self.fail("FMOD runtime is not ready; call start() first"),
        };
        self.manifest = Some(manifest);
        true
    }
}
