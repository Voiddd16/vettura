# platform/ — 平台专用目录（导出期裁剪）

放**只给某一个平台**的脚本 / 场景 / 资源。导出时靠预设的 `exclude_filter` 裁掉
别的平台，产物里不会出现。

```
platform/<tag>/...     只有 <tag> 匹配本次导出才进包
platform/common/...    永远进包
```

| tag | 生效于 |
| --- | --- |
| `android` | Android 预设 |
| `ios` | iOS 预设 |
| `macos` | macOS 预设 |
| `windows` | Windows 预设 |
| `linux` | Linux 预设 |
| `desktop` | 任何**非 mobile** 导出（三平台通用差异放这里） |
| `common` | 所有导出 |

## 两条硬规则

1. **只能 `load()` 动态加载**，不能出现在 `.tscn` 里、也不能 `preload()`。
   被裁掉时静态引用会变成悬空路径，**运行时才炸**。
   `python3 scripts/check_platform_refs.py` 会拦住。
2. **边界尽量薄**。这里是"平台差一个实现"的地方，不是"再写一份游戏"。
   共享逻辑放回 `game/`，差异用门面（`ModRoots.is_android()` / `is_ios()`）选。

## 为什么不是插件 / 不是预处理器

- GDScript 没有 `#if`；
- `EditorExportPlugin._export_file` 在二进制 tokens 模式下**看不到 `.gd`**
  （实测，见 `docs/build/build-guide.md` §5.7），只有 `exclude_filter` 对脚本同样生效。

## 加了新预设怎么办

在 `export_presets.example.cfg` 里给新预设补 `exclude_filter`，然后：

```bash
python3 scripts/check_platform_excludes.py
cp export_presets.example.cfg export_presets.cfg
```
