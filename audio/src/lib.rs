//! Assetto Corsa 车模音频：bank 发现 + FMOD Studio 播放。
//!
//! AC1 的车模音效就是 FMOD Studio bank。本 crate 做三件事：
//!
//! 1. 读 `sfx/GUIDs.txt`，拿到事件名与 GUID（[`guids`]）；
//! 2. 定位 `sfx/<car_id>.bank`（[`manifest`]）；
//! 3. 交给 FMOD Studio：`common.bank` 提供总线，车 bank 提供事件，参数按事件
//!    自己声明的名字转发（[`runtime`]）。
//!
//! 我们**不再**从 bank 里切 FSB5 自己分层——那需要一份"哪个采样在哪个转速"的
//! 目录，而 bank 里没有这份目录，只能猜。音色与分层交回 Kunos 的工程。
//!
//! SDK 版本（`docs/audio.md`）：
//!
//! - 锁定 FMOD Engine SDK **2.02.22**，`libfmod` 锁 **~2.222**；
//! - 只动态链接，SDK 二进制不入库；本地由主工程脚本下载到 `.cache/fmod/`。
//!
//! 没找到本地 SDK 时，build.rs 会输出 `fmod_sdk_missing`，`AudioEngine` 保留 API
//! 但 `start()` 返回 [`AudioError::NotLinked`]，因此 workspace 仍能编译/测试。

pub mod error;
pub mod guids;
pub mod manifest;
pub mod runtime;
pub mod sound;

pub use error::{AudioError, Result};
pub use guids::{SoundEvent, parse_events, parse_events_for};
pub use manifest::{GUIDS_NAME, SFX_DIR, SoundManifest};
pub use runtime::{AudioEngine, SpatialState, VehicleParams};
pub use sound::{EnginePosition, SoundConfig};
