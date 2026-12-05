//! Vettura 控制扩展：`ControlHub`——GDScript 与 `vettura-controls` 之间唯一的桥。
//!
//! 设计上刻意**不做**两件事：
//!
//! 1. 不自己做设备发现。手柄/触屏/体感在 GDScript 侧（`Input` / `InputEvent`）与
//!    将来的原生后端里读，这里只吃"原始采样"；
//! 2. 不自己写硬件。力反馈报文将来由原生后端发；这个扩展只把**语义与合成**
//!    （轴整形、多设备合并、七轨触觉、扭矩预算）交给 `vettura-controls`，并把结果
//!    以 `Dictionary` 交回 GDScript 去执行（现在的执行者是 `Input.start_joy_vibration`）。
//!
//! 这样"所有输入输出都走一条语义链"，但没有任何一层越界去碰它不该碰的东西。

#![allow(clippy::redundant_field_names)]

use godot::prelude::*;

mod hub;

struct VetturaControls;

#[gdextension]
unsafe impl ExtensionLibrary for VetturaControls {}
