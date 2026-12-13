//! Godot 节点：把 AC 车模的 bank 接到主项目。
//!
//! 职责边界：
//!
//! - `vettura-audio`：加载 master bank + 车 bank、查事件、转发参数；
//! - `FmodSystem`：Godot 节点，负责每帧 `update` 与参数转发；
//! - 主项目 GDScript：决定加载哪辆车、座舱/车外视角、每帧车辆状态。
//!
//! 必须先把 `common.bank`（总线/master bank）指给 runtime，否则车 bank 的事件
//! 没有总线可挂，起播即静音。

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

    /// 启动 FMOD Studio runtime。`max_channels <= 0` 表示用 96。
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

    /// `common.bank` 的位置（总线/master bank）。
    ///
    /// 不调用就按 `bundled/audio/` → 工作目录 → `.cache/ac/sfx/` 的顺序找。
    /// 内置资源落在 `user://mods/bundled/`，所以正常传
    /// `user://mods/bundled/audio/common.bank`。
    #[func]
    pub fn set_master_bank(&mut self, path: GString) -> bool {
        let path = native_path(&path);
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        if path.is_empty() {
            return self.fail("master bank path is empty");
        }
        engine.set_master_bank(path);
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

    /// `GUIDs.txt` 里登记的事件数量（诊断用）。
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

    /// 推入本帧车辆状态；每帧调用一次即可，参数转发在 `update` 里统一执行。
    ///
    /// 用字典而不是位置参数：这个接口原来是 9 个连续的 `f32`/`i64`，
    /// `slip`/`brake`/`tyre_load` 三个 0..1 的量挨在一起，调用方漏一个或换顺序
    /// 编译期完全看不出来——本项目已经因此漏过一次（整圈录制时 `brake` 没传，
    /// 播放出来的声音对不上）。改成按名字取，缺键就用上一帧的值。
    ///
    /// 键（都可省略）：
    ///
    /// | 键 | 含义 |
    /// | --- | --- |
    /// | `rpm` / `throttle` / `load` | 转速、油门 0..1、发动机负载 0..1 |
    /// | `speed` | 车速 **km/h**（事件参数 `speed` / `drivetrain_speed` 都是这个量级） |
    /// | `gear` | 挡位：`-1` 倒挡、`0` 空挡、`1` 一挡… |
    /// | `slip` | 四轮最大侧偏角（弧度） |
    /// | `brake` | 刹车踏板 0..1（`wheel` 事件用） |
    /// | `tyre_load` | 轮胎载荷归一化（`1.0` = 静态单角载荷），`0` = 没提供 |
    /// | `turbo_bar` | 真实涡轮压力（bar），无涡轮车传 0 |
    ///
    /// ```gdscript
    /// _audio.set_vehicle_state({
    ///     "rpm": rpm, "throttle": _throttle, "speed": _car.speed_kmh(),
    ///     "gear": _car.gear(), "slip": _car.max_wheel_slip_angle(),
    /// })
    /// ```
    #[func]
    pub fn set_vehicle_state(&mut self, state: Dictionary<Variant, Variant>) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        // 以当前值为基线：缺键沿用上一帧，而不是被悄悄清成 0。
        let params = engine.vehicle_params();
        // 取数值要兼容 GDScript 的 int（`"gear": 5` 是 INT，`"rpm": 3000.0` 是
        // FLOAT）。`Variant::to::<f64>()` 在 strict 模式下拒绝 INT，会直接 panic，
        // 所以两种都试一遍，非数值（字符串等）当作没传。
        let number = |key: &str| -> Option<f32> {
            let value = state.get(key)?;
            if let Ok(value) = value.try_to::<f64>() {
                return Some(value as f32);
            }
            value.try_to::<i64>().ok().map(|value| value as f32)
        };
        let params = VehicleParams {
            rpm: number("rpm").unwrap_or(params.rpm),
            throttle: number("throttle").unwrap_or(params.throttle),
            load: number("load").unwrap_or(params.load),
            speed: number("speed").unwrap_or(params.speed),
            gear: number("gear").map_or(params.gear, |gear| gear as i32),
            slip: number("slip").unwrap_or(params.slip),
            brake: number("brake").unwrap_or(params.brake),
            tyre_load: number("tyre_load").unwrap_or(params.tyre_load),
            turbo_bar: number("turbo_bar").unwrap_or(params.turbo_bar),
        };
        engine.set_vehicle_state(params);
        true
    }

    /// 断油转速：限转时放 `limiter` 事件。`0` 关闭。
    #[func]
    pub fn set_redline_rpm(&mut self, rpm: f32) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.set_redline_rpm(rpm);
        true
    }

    /// 车与相机的世界位姿 + 距离缩放（每帧调用一次）。
    ///
    /// 给的是 `Transform3D` 而不是裸坐标：`Distance` / `Event Cone Angle` 是 FMOD 的
    /// 内置参数，靠朝向算出来，只给位置会让锥角永远是 0。
    /// `distance_scale` 是 FMOD 的 rolloff scale：1.0 默认，越大衰减越快。
    #[func]
    pub fn set_spatial(&mut self, car: Transform3D, listener: Transform3D, distance_scale: f32) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        let mut spatial = engine.spatial();
        spatial.car_position = to_array(car.origin);
        spatial.car_forward = forward_of(car);
        spatial.listener_position = to_array(listener.origin);
        spatial.listener_forward = forward_of(listener);
        spatial.listener_up = up_of(listener);
        spatial.distance_scale = distance_scale;
        engine.set_spatial(spatial);
        true
    }

    /// 额外的直达声遮挡（0 = 无，1 = 全遮）。车体自身的遮挡后端会自己算，
    /// 这个值给游戏侧补（车库门、隧道口之类）。
    #[func]
    pub fn set_occlusion(&mut self, value: f32) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        let mut spatial = engine.spatial();
        spatial.occlusion = value.clamp(0.0, 1.0);
        engine.set_spatial(spatial);
        true
    }

    /// 卸载当前车模的 bank 与实例（换车前调用）。
    #[func]
    pub fn stop(&mut self) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.stop_car();
        self.manifest = None;
        true
    }

    /// 用内置资源里的 `common.bank`（`user://mods/bundled/audio/` 或 `res://bundled/audio/`）。
    ///
    /// 找不到返回 `false`，此时 runtime 会按自己的默认落点找（含 `.cache/ac/sfx/`）。
    #[func]
    pub fn use_bundled_master_bank(&mut self) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        for candidate in [
            "user://mods/bundled/audio/common.bank",
            "res://bundled/audio/common.bank",
        ] {
            let path = native_path(&GString::from(candidate));
            if std::path::Path::new(&path).is_file() {
                engine.set_master_bank(&path);
                return true;
            }
        }
        false
    }

    /// 设置一档音量（线性 0..1）：`master` / `engine` / `tyres` / `effects`。
    ///
    /// 分组对应 `common.bank` 里的总线组，见 `docs/audio.md`。
    #[func]
    pub fn set_volume(&mut self, group: GString, volume: f32) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        match engine.set_volume(group.to_string().as_str(), volume) {
            Ok(()) => true,
            Err(err) => self.fail(err),
        }
    }

    /// 暂停 / 恢复整条总线。设置弹窗打开、窗口切到后台时调用。
    #[func]
    pub fn set_paused(&mut self, paused: bool) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.set_paused(paused);
        true
    }

    /// 按住播放（喇叭）：按下调用，松开调 [`Self::stop_event`]。
    #[func]
    pub fn start_event(&mut self, name: GString) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.start_event(name.to_string().as_str());
        true
    }

    /// 停掉按住播放的事件。
    #[func]
    pub fn stop_event(&mut self, name: GString) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.stop_event(name.to_string().as_str());
        true
    }

    /// 手动触发一次性事件：`horn` / `door` / `limiter` 等由游戏侧决定时机的。
    #[func]
    pub fn trigger_event(&mut self, name: GString) -> bool {
        let Some(engine) = self.engine.as_mut() else {
            return self.fail("FMOD runtime is not ready");
        };
        engine.trigger(name.to_string().as_str());
        true
    }

    /// master 总线峰值（dBFS）。`-inf` 表示静音；≥ 0 表示削波。
    #[func]
    pub fn peak_db(&self) -> f32 {
        self.engine.as_ref().map_or(f32::NEG_INFINITY, AudioEngine::peak_db)
    }

    /// 后端摘要（诊断用）：事件数、常驻数、master bank 总线数。
    #[func]
    pub fn summary(&self) -> GString {
        self.engine
            .as_ref()
            .and_then(|engine| engine.summary())
            .map_or_else(GString::new, |summary| GString::from(summary.as_str()))
    }
}

fn to_array(vector: Vector3) -> [f32; 3] {
    [vector.x, vector.y, vector.z]
}

/// Godot 的前方是 `-basis.z`。
fn forward_of(transform: Transform3D) -> [f32; 3] {
    let axis = transform.basis.col_c();
    [-axis.x, -axis.y, -axis.z]
}

fn up_of(transform: Transform3D) -> [f32; 3] {
    let axis = transform.basis.col_b();
    [axis.x, axis.y, axis.z]
}

impl FmodSystem {
    /// 发现 bank 并交给 Studio 加载。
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
