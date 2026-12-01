//! 各 Vettura 扩展共用的 Godot 胶水。
//!
//! **本 crate 不定义任何 `GodotClass`**：它会被同时链接进多个 `.dylib`
//! （kn5 / sim / audio / render），一旦在这里注册类，多个扩展加载时就会重复
//! 注册同一个类名并报错。类一律放在各自的 `ext/*` 里。
//!
//! - [`logging`]：全局 `tracing` subscriber（环形缓冲 + 控制台 + 滚动文件）、
//!   配置热重载、panic 转储；由 sim 扩展在 `InitStage::Scene` 安装一次，
//!   其它扩展只发 `tracing` 事件，事件会自然汇入同一个进程级 subscriber。
//! - [`paths`]：`res://` / `user://` → 文件系统路径。

pub mod logging;
pub mod paths;
