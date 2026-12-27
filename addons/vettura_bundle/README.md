# Vettura Bundled Resources（EditorExportPlugin）

随编译器内置的 `bundled/` 资源使用的导出钩子。只在编辑器 / 导出时生效；
`addons/*` 被 `export_presets.cfg` 排除，不会进游戏包。

- `plugin.cfg` + `editor_plugin.gd`：在 `[editor_plugins]` 里注册导出插件；
- `export_plugin.gd`：
  - `_export_begin()` 注入 `res://bundled_runtime.json`（模式、指纹、默认车库、
    平台）；`auto` 模式再注入 `res://bundled_payload.zip`；
  - `_export_file()` 在 `auto` 模式跳过整个 `res://bundled/` 原始目录，
    在 `none` 模式按平台跳过 `desktop_only/`（移动端）或 `mobile_only/`（桌面）。

配置来源 `res://bundled/export_config.json` 由 `scripts/bundle_resources.py`
生成（构建脚本 `scripts/build.py --bundle --bundle-compress auto|none` 调用）。
文件不存在时插件不做任何事，普通开发构建不受影响。

详见 [`../../docs/bundled-resources/bundled-resources.md`](../../docs/bundled-resources/bundled-resources.md) 与
[`../../bundled/README.md`](../../bundled/README.md)（中英双语）。
