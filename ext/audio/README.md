# vettura-ext-audio（ext/audio/）

音频扩展：AC 车模 FSB 混音的 Godot 节点。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `FmodSystem` | `Node3D` | 每帧推进混音、接收车辆状态、切换座舱/车外采样 |

车辆目录通过 `load_car_path(car.car_root())` 传入字符串——本扩展**不依赖
`AcCar` 类型**，所以 audio 与 sim 可以各自独立加载。

## GDScript API

| 方法 | 说明 |
| --- | --- |
| `start(max_channels)` | 启动 FMOD；建议 96 |
| `set_cache_dir(path)` | FSB 解包落点（Android 必须传 `OS.get_cache_dir()`） |
| `load_car_path(path)` | 定位 `<car>/sfx/<id>.bank` 并建立混音层 |
| `set_view(cockpit)` | 座舱 `_int` / 车外 `_ext` |
| `set_vehicle_state(rpm, throttle, load, speed, gear, slip)` | 每帧调用一次 |
| `stop()` | 卸载混音层 |
| `is_linked()` / `is_ready()` / `last_error()` / `fallback_summary()` | 诊断 |
| `event_names()` / `event_count()` / `event_guid(i)` | 只读诊断（AC 事件不可直接播放） |

**没有** `play()` / `set_parameter()` / `set_listener()`：AC bank 是 FEV 容器，
没有 Studio 的 `bus:/` 混音树，事件实例起不来（见 `docs/audio.md`）。

## 依赖

- 纯 Rust：`vettura-audio`（bank/FSB 解析、混音）
- 胶水：`vettura-godot-common`
- **不依赖任何其它扩展**

## FMOD

```bash
python3 scripts/fetch_fmod.py                 # 拉桌面 SDK
python3 scripts/fetch_fmod.py --android       # 拉 Android 运行期库
cargo build --manifest-path ext/audio/Cargo.toml --features fmod
```

不开 `fmod` 时扩展照常加载，`is_linked()` 返回 `false`，游戏静音运行。

产物：`target/debug/libvettura_ext_audio.dylib`，由
[`vettura_audio.gdextension`](vettura_audio.gdextension) 加载。
