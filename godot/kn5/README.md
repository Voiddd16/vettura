# vettura-godot-kn5（godot/kn5/）

KN5 → Godot 的**转换胶水**：解析结果 → `ArrayMesh` / `StandardMaterial3D` /
内嵌 DDS 贴图 / 分帧加载任务。

## 边界（重要）

**不定义任何 `GodotClass`。** 它被 `ext/kn5` 与 `ext/sim` 同时链接：
- `ext/kn5` 用它实现 `Kn5File` / `Kn5SceneBuilder`；
- `ext/sim` 用它给 `AcCar` 实例化车模、给 `WorldBody` 加载赛道视觉模型。

如果在这里放类，两个扩展会重复注册。类只在 `ext/kn5` 里。

## 模块

| 模块 | 职责 |
| --- | --- |
| `convert` | 纯数据转换（坐标、节点名、材质参数），可单测 |
| `cache` | 按文件共享的三级缓存：KN5 解析结果 / 解码贴图 / 材质 |
| `texture` | 内嵌 DDS 解码（含 mip 修补） |
| `material` | AC 材质 → `StandardMaterial3D` |
| `mesh` | 网格顶点 → `ArrayMesh`，dummy / 网格节点实例化。移动端额外用 `ImporterMesh::generate_lods()` 生成 LOD 链（桌面不生成） |
| `builder` | 节点树扁平化成任务列表，支持分帧切片（`Build`） |
| `scene` | `instantiate()` 入口（一次做完） |
| `merge` | 静态子网格合并（按「材质 × 空间块」，移动端 64 m / 桌面 200 m）；移动端给合并批次同样生成 LOD |

## 验证

```bash
cargo check --manifest-path godot/kn5/Cargo.toml
```
