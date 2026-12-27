# vettura-audio

AC 车模声音**元数据**库：解析 `sfx/GUIDs.txt` 事件表，并定位 `sfx/<car_id>.bank`。

> 音频播放已从 Rust 迁出：原来的 `AudioEngine` / `FmodSystem` / `WavWriterNrt`
> 已删除，改由 `addons/fmod`（fmod-gdextension）与 GDScript `FmodAudio` 负责，
> 见 [`game/audio/fmod_audio.gd`](../game/audio/fmod_audio.gd)。本 crate 不再依赖
> FMOD、不链接 `libfmod`，只被 `ext/sim` 的 `AcCar` 用来诊断车模事件。

## 模块地图

| 文件 | 职责 |
| --- | --- |
| `guids.rs` | 解析 `sfx/GUIDs.txt`：事件名 ↔ GUID 表 |
| `manifest.rs` | `SoundManifest`：定位 `sfx/<car_id>.bank`、事件表 |
| `error.rs` | `AudioError` |

## 使用方

- `ext/sim` 的 `AcCar.has_sound()` / `soundbank_path()` / `sound_event_names()`；
- `probes/fmod_probe.gd`、`probes/ai_lap.gd` 的 `soundbank_path()` 诊断输出。

## 验证

```bash
cargo test --manifest-path audio/Cargo.toml
python3 scripts/build.py host
/Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://probes/fmod_probe.tscn
```

运行时细节见 [`docs/audio/audio-integration.md`](../docs/audio/audio-integration.md)。
