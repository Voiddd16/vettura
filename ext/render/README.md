# vettura-ext-render（ext/render/）

视觉兼容扩展：AC 材质 / `ext_config` / FX 的检查入口。

## 注册的类

| 类 | 基类 | 用途 |
| --- | --- | --- |
| `AcVisualCompat` | `RefCounted` | 扫描一个 AC mod，报告材质、`ext_config.ini` 与 FX 模块的兼容情况 |

## 依赖

- 纯 Rust：`vettura-render`（材质配方、ext_config 绑定、FX 模块）
- 胶水：`vettura-godot-common`
- **不依赖任何其它扩展**

## 构建

```bash
cargo build --manifest-path ext/render/Cargo.toml
```

产物：`target/debug/libvettura_ext_render.dylib`，由
[`vettura_render.gdextension`](vettura_render.gdextension) 加载。
