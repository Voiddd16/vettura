//! Vettura 视觉兼容扩展：AC 材质 / `ext_config` / FX 的检查入口。
//!
//! 只注册 `AcVisualCompat`。解析逻辑在纯 Rust 的 `vettura-render` 里。

#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

mod visual_compat;

struct VetturaRender;

#[gdextension]
unsafe impl ExtensionLibrary for VetturaRender {
    /// 本扩展自己的 tracing subscriber（全局 dispatcher 按 dylib 独立）。
    fn on_stage_init(stage: InitStage) {
        if stage == InitStage::Scene {
            vettura_godot_common::logging::init_for("render");
        }
    }

    fn on_main_loop_frame() {
        vettura_godot_common::logging::poll_config_reload();
    }
}
