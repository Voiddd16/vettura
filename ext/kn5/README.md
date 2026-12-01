# vettura-ext-kn5（ext/kn5/）

KN5 扩展：把 Assetto Corsa 的 `.kn5` 容器变成 Godot 资源与节点。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `Kn5File` | `Resource` | 加载 `.kn5`、查统计、按需构建 `ArrayMesh` / 材质、实例化 |
| `Kn5SceneBuilder` | `RefCounted` | 分帧加载：`start → step(预算) → root`，避免单帧卡顿 |

## 依赖

- 纯 Rust：`vettura-kn5`（解析）
- 胶水：`vettura-godot-kn5`（转换/缓存）、`vettura-godot-common`（路径）
- **不依赖任何其它扩展**

## 构建

```bash
cargo build --manifest-path ext/kn5/Cargo.toml
```

产物：`target/debug/libvettura_ext_kn5.dylib`（Linux `.so` / Windows `.dll`），
由 [`vettura_kn5.gdextension`](vettura_kn5.gdextension) 加载。
