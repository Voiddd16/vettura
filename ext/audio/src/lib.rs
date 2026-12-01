//! Vettura 音频扩展：FMOD Studio runtime 的 Godot 节点。
//!
//! 只注册 `FmodSystem`。音频解析与 FMOD 调用都在纯 Rust 的 `vettura-audio` 里，
//! 本扩展不依赖任何其它扩展——车目录通过 `load_car_path()` 传字符串进来。

#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

mod fmod_system;

struct VetturaAudio;

#[gdextension]
unsafe impl ExtensionLibrary for VetturaAudio {
    /// 本扩展自己的 tracing subscriber（全局 dispatcher 按 dylib 独立）。
    fn on_stage_init(stage: InitStage) {
        if stage == InitStage::Scene {
            vettura_godot_common::logging::init_for("audio");
        }
    }

    fn on_main_loop_frame() {
        vettura_godot_common::logging::poll_config_reload();
    }
}
