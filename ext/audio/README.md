# vettura-ext-audio（ext/audio/）

音频扩展：FMOD Studio runtime 的 Godot 节点。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `FmodSystem` | `Node3D` | 每帧 `update`、播放/停止事件、参数、3D 听者 |

车辆目录通过 `load_car_path(car.car_root())` 传入字符串——本扩展**不依赖
`AcCar` 类型**，所以 audio 与 sim 可以各自独立加载。

## 依赖

- 纯 Rust：`vettura-audio`（`sfx/GUIDs.txt`、bank 定位、FMOD 直连）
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
