//! Assetto Corsa 车模音频：bank 发现 + FSB5 采样分层混音。
//!
//! AC1 是 FMOD Studio 1.08.12，`sfx/<car>.bank` 是 Studio bank；但没有 `common.bank`
//! （master bus）时拿不到 `bus:/`
//! 混音树，Studio 事件在 AC bank 上起不来。因此这个 crate 直接：
//!
//! 1. 读 `sfx/GUIDs.txt`，拿到事件名与 GUID（[`guids`]）；
//! 2. 定位 `sfx/<car_id>.bank`（[`manifest`]）；
//! 3. 从 bank 里切出 FSB5 采样，按事件参数表分层（`bank`）与名字兜底（`runtime::roles`）；
//! 4. `data/sounds.ini` 的音量/音高/触发阈值（[`sound`]）；
//! 5. 用 FMOD Core API 的 channel 分层混音，rpm/throttle/挡位驱动音量与音高。
//!
//! SDK 版本（`docs/audio.md`）：
//!
//! - 锁定 FMOD Engine SDK **2.02.22**，`libfmod` 锁 **~2.222**；
//! - 只动态链接，SDK 二进制不入库；本地由主工程脚本下载到 `.cache/fmod/`。
//!
//! 没找到本地 SDK 时，build.rs 会输出 `fmod_sdk_missing`，`AudioEngine` 保留 API
//! 但 `start()` 返回 [`AudioError::NotLinked`]，因此 workspace 仍能编译/测试。

pub mod bank;
pub mod error;
pub mod guids;
pub mod manifest;
pub mod runtime;
pub mod sound;

pub use error::{AudioError, Result};
pub use guids::{SoundEvent, parse_events, parse_events_for};
pub use manifest::{GUIDS_NAME, SFX_DIR, SoundManifest};
pub use runtime::{AudioEngine, ENGINE_FAR_M, ENGINE_NEAR_M, SpatialState, VehicleParams, distance_gain};
pub use sound::{EnginePosition, SoundConfig};
