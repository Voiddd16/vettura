//! Vettura 仿真扩展：把车辆、赛道与 Jolt 世界接到 Godot。
//!
//! 注册的类：
//! - `AcCar`：AC 车目录资源（解析 + 物理参数 + 实例化车模）；
//! - `VehicleBody`：单车节点（独立步进或挂到世界下）；
//! - `WorldBody`：Jolt 世界节点（赛道、多车、计时、遥测）；
//! - `VetturaLogger`：GDScript 侧日志 API（reload / set_level / recent / dump）；
//! - `VetturaRaceCatalog`：赛规 / 周末清单的目录查询（设置页下拉用，不依赖世界状态）。
//!
//! 日志的全局 subscriber 由本扩展在 `InitStage::Scene` 安装一次；kn5 / audio /
//! render 扩展只发 `tracing` 事件，会自然汇入同一个进程级 subscriber。

#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

mod ac_car;
mod logger;
mod race_catalog;
mod vehicle_body;
mod world;

struct VetturaSim;

#[gdextension]
unsafe impl ExtensionLibrary for VetturaSim {
    fn on_stage_init(stage: InitStage) {
        // 日志必须早于任何业务场景事件装上，否则早期事件仍可能丢失。
        if stage == InitStage::Scene {
            vettura_godot_common::logging::init_for("sim");
        }
    }

    // 每帧低频轮询（内部 0.5s 节流）：日志配置热重载 + warn 聚合 flush。
    // 注意不要加 `#[cfg(since_api)]`——那是 godot-ffi 内部 build.rs 的 cfg，
    // 不会传播到本 crate，加了会被静默裁掉。
    fn on_main_loop_frame() {
        vettura_godot_common::logging::poll_config_reload();
    }

    /// 引擎关闭前清空跨文件贴图去重表。
    ///
    /// 去重表用 `thread_local` 持有 `Gd<ImageTexture>` 强引用；留到进程退出才
    /// 析构会访问已销毁的引擎指针并 SIGABRT。每个扩展各自持有一份缓存副本，
    /// 所以每个用到 KN5 胶水的扩展都要清自己的。
    fn on_stage_deinit(stage: InitStage) {
        if stage == InitStage::Scene {
            vettura_godot_kn5::cache::clear_texture_cache();
        }
    }
}
