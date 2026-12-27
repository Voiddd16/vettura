//! Assetto Corsa 车模声音清单：`sfx/GUIDs.txt` 事件表与 `sfx/<car_id>.bank` 定位。
//!
//! 这里只保留**不碰 FMOD 的元数据解析**，供 `ext/sim` 的 `AcCar` 查询、诊断用。
//! 实际播放、混音与 WAV/AVI 录制由 GDScript 的 `FmodAudio` + fmod-gdextension
//! （Godot Audio Bus + On Demand）负责，本 crate 不再链接 FMOD。

pub mod error;
pub mod guids;
pub mod manifest;

pub use error::{AudioError, Result};
pub use guids::{SoundEvent, parse_events, parse_events_for};
pub use manifest::{GUIDS_NAME, SFX_DIR, SoundManifest};
