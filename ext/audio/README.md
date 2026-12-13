# vettura-ext-audio（ext/audio/）

音频扩展：AC 车模 bank 的 Godot 节点（FMOD Studio 直通）。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `FmodSystem` | `Node3D` | 加载 master bank + 车 bank、每帧转发车辆状态、切座舱/车外事件 |

车辆目录通过 `load_car_path(car.car_root())` 传入字符串——本扩展**不依赖
`AcCar` 类型**，所以 audio 与 sim 可以各自独立加载。

## GDScript API

| 方法 | 说明 |
| --- | --- |
| `start(max_channels)` | 启动 FMOD Studio；建议 96 |
| `use_bundled_master_bank()` | 指向内置 `common.bank`；找不到返回 `false` |
| `set_master_bank(path)` | 显式指定 `common.bank` |
| `load_car_path(path)` | 定位 `<car>/sfx/<id>.bank`，按 GUID 查事件并起播常驻实例 |
| `set_view(cockpit)` | 座舱 `_int` / 车外 `_ext` |
| `set_vehicle_state(rpm, throttle, load, speed, gear, slip, brake, tyre_load, turbo_bar)` | 每帧一次 |
| `set_spatial(car: Transform3D, listener: Transform3D, distance_scale)` | 车/相机位姿 + rolloff scale |
| `set_occlusion(0..1)` | 额外的直达声遮挡 |
| `set_redline_rpm(rpm)` | 断油转速（`limiter` 事件） |
| `set_volume(group, v)` | `master` / `engine` / `tyres` / `effects` |
| `start_event(name)` / `stop_event(name)` | 按住播放（喇叭） |
| `set_paused(bool)` | 暂停整条总线（设置页 / 切后台） |
| `trigger_event(name)` | 一次性事件（`door` / `limiter`） |
| `stop()` | 卸载 bank 与实例 |
| `is_linked()` / `is_ready()` / `last_error()` / `summary()` / `peak_db()` | 诊断 |
| `event_names()` / `event_count()` / `event_guid(i)` | 只读诊断 |

`summary()` 形如 `studio: 19 事件（8 常驻）`；`peak_db()` 是 master 总线峰值，
`-inf` 表示静音，`>= 0` 表示削波——`probes/fmod_probe.tscn` 用它做验收。

## 依赖

- 纯 Rust：`vettura-audio`（bank 发现、事件表、参数转发）
- 胶水：`vettura-godot-common`
- **不依赖任何其它扩展**

## FMOD

```bash
python3 scripts/fetch_fmod.py                 # 拉桌面 SDK
python3 scripts/fetch_fmod.py --android       # 拉 Android 运行期库
cargo build --manifest-path ext/audio/Cargo.toml --features fmod
```

加载顺序是硬要求：`initialize → load_plugin(FMOD Distance Filter) → common.bank →
车 bank`。缺插件时车 bank 会以 `ERR_PLUGIN_MISSING (54)` 失败，导出时
`scripts/audio/pack_fmod.py` 负责把插件和 runtime 库一起拷进包。

不开 `fmod` 时扩展照常加载，`is_linked()` 返回 `false`，游戏静音运行。

产物：`target/debug/libvettura_ext_audio.dylib`，由
[`vettura_audio.gdextension`](vettura_audio.gdextension) 加载。
