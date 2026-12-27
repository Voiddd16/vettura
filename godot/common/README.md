# vettura-godot-common（godot/common/）

各扩展共用的 Godot 胶水：**日志**与 **`res://` / `user://` 路径解析**。

## 边界（重要）

**本 crate 不定义任何 `GodotClass`。** 它会被同时链接进 kn5 / sim / audio / render
四个 `.dylib`；一旦在这里注册类，多个扩展加载时就会重复注册同一个类名并报错。
类一律放在各自的 `ext/*` 里。

## 模块

| 模块 | 职责 |
| --- | --- |
| `logging/` | 全局 `tracing` subscriber（环形缓冲 + 控制台 + 滚动文件）、`user://log.cfg` 解析与热重载、warn 聚合、panic 转储 |
| `paths.rs` | `res://` / `user://` → 文件系统路径（`ProjectSettings::globalize_path` 的统一封装） |

## 日志由谁安装

`tracing` 的全局 dispatcher 按 dylib 独立，所以**每个扩展**都在
`InitStage::Scene` 调 `logging::init_for("<扩展名>")`，各装一份 subscriber，写
同一个 `user://log.cfg` 指定的文件（O_APPEND）。即 5 个扩展中只有
kn5 / sim / audio / render 四个装 subscriber（4/5），`ext/controls` 不装。
`VetturaLogger` 只管理 sim 那份。

## 验证

```bash
cargo check --manifest-path godot/common/Cargo.toml
```
