//! Vettura 的 KN5 扩展：把 `.kn5` 容器变成 Godot 资源与节点。
//!
//! 本扩展只注册两个类：[`Kn5File`](kn5_file::Kn5File) 与
//! [`Kn5SceneBuilder`](builder::Kn5SceneBuilder)。所有解析、贴图解码、材质与
//! 网格生成都在 `vettura_godot_kn5` 胶水库里（那里不定义任何 `GodotClass`，
//! 所以 sim 扩展也能安全链接同一份实现）。

#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

mod builder;
mod kn5_file;

struct VetturaKn5;

#[gdextension]
unsafe impl ExtensionLibrary for VetturaKn5 {
    /// 本扩展自己的 tracing subscriber（`tracing` 的全局 dispatcher 是
    /// 静态链接进每个 dylib 的，彼此不共享）。
    fn on_stage_init(stage: InitStage) {
        if stage == InitStage::Scene {
            vettura_godot_common::logging::init_for("kn5");
        }
    }

    /// `log.cfg` 热重载（本 dylib 自己的 subscriber）。
    fn on_main_loop_frame() {
        vettura_godot_common::logging::poll_config_reload();
    }

    /// 引擎关闭前清空本扩展的跨文件贴图去重表。
    ///
    /// 去重表用 `thread_local` 持有 `Gd<ImageTexture>` 强引用；留到进程退出才
    /// 析构会访问已销毁的引擎指针并 SIGABRT。每个扩展各自持有一份缓存副本，
    /// 所以每个扩展都要在 Scene 阶段 deinit 时清自己的。
    fn on_stage_deinit(stage: InitStage) {
        if stage == InitStage::Scene {
            vettura_godot_kn5::cache::clear_texture_cache();
        }
    }
}
