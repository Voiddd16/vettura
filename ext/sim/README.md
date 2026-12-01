# vettura-ext-sim（ext/sim/）

仿真扩展：车辆、赛道与 Jolt 世界在 Godot 里的入口。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `AcCar` | `Resource` | 打开 AC 车目录，映射 `VehicleSpec`，实例化主模型，暴露音频发现结果 |
| `VehicleBody` | `Node3D` | 单车节点：独立模式自带 `Simulation`；世界模式由 `WorldBody` 驱动 |
| `WorldBody` | `Node3D` | Jolt 世界：赛道安装、多车调度、固定步长推进、圈速计时、遥测 |
| `VetturaLogger` | `RefCounted` | GDScript 日志 API：`reload` / `set_level` / `recent` / `dump` |

## 日志

本扩展在 `InitStage::Scene` 安装自己的 `tracing` subscriber。
`tracing` 的全局 dispatcher 按 dylib 独立，所以 kn5 / audio / render 也各自装
一份，写同一个日志文件（O_APPEND）。`VetturaLogger` 只能管理 sim 这份。

## 依赖

- 纯 Rust：`vettura-assets`、`vettura-physics`、`vettura-track`、`vettura-world`、`vettura-audio`、`vettura-kn5`
- 胶水：`vettura-godot-kn5`、`vettura-godot-common`
- **不依赖任何其它扩展**

## 构建

```bash
cargo build --manifest-path ext/sim/Cargo.toml
```

产物：`target/debug/libvettura_ext_sim.dylib`，由
[`vettura_sim.gdextension`](vettura_sim.gdextension) 加载。
