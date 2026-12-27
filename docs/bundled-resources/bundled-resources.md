# 编译时内置资源（`bundled/`）

`scripts/build.py --bundle` 把项目根的 `bundled/` 目录打进游戏包，有**压缩 /
不压缩**两种模式。它跟 `assets/`（Rust crate `vettura-assets`）和 `mods/`
（玩家几 GB 的模组根目录）完全分开。

## 目录约定

```
bundled/
├── garage/     默认展厅车库（直接放模组目录，例如 garage/ltk_csr_garage/）
├── cars/       内置车辆模组（每辆车一个目录）
├── tracks/     内置赛道模组（每条赛道一个目录）
├── graphics/   shader / 贴图 / HUD 主题，GDScript 可用 res://bundled/graphics/...
├── audio/      bank / 音效
├── config/     赛规包 / 周末清单
├── export_config.json   构建生成：compress / build_id / default_garage
├── build_id.txt         构建生成：内容指纹
└── _payload.zip         仅 auto 模式生成
```

## 压缩开关

`--bundle-compress auto|none`（默认 `auto`）：

- **`auto`**：`scripts/build/bundle_resources.py` 把资源压成
  `bundled/_payload.zip`；`EditorExportPlugin` 跳过整个 `res://bundled/` 原始目录，
  把 zip 作为 `res://bundled_payload.zip` 塞进包。运行时
  `game/bundled_resources.gd`（autoload `BundledResources`）首次启动解压到
  `user://mods/bundled/`，再让 `ModLibrary` 重扫。
- **`none`**：原始文件按 `include_filter="bundled/*"` 进包，导出后把 APK 里
  `assets/bundled/*` 改成 `ZIP_STORED`（Godot 默认 deflate）；运行时只做逐文件
  拷贝，**不解压**。这不拷不行——Android 上 Rust（`std::fs` 读 KN5/ACD/INI）
  访问不了 APK 内的 `res://`，必须落到真实路径。

两种模式都用 `build_id` 做缓存，内容没变时跳过解压/拷贝。

## EditorExportPlugin

`addons/vettura_bundle/` 是专用的导出钩子（`plugin.cfg` + `EditorPlugin` +
`EditorExportPlugin`），在 `[editor_plugins]` 里启用，`addons/*` 被排除所以不进包：

- `_export_begin()`：注入 `res://bundled_runtime.json`（模式、指纹、默认车库、
  平台）；`auto` 模式再注入 `res://bundled_payload.zip`；
- `_export_file()`：`auto` 模式跳过整个 `bundled/` 原始目录；`none` 模式按平台
  裁剪——跳过 `desktop_only/`（移动端）或 `mobile_only/`（桌面）。

没有 `res://bundled/export_config.json`（没用 `--bundle` 的普通开发构建）时插件
什么都不做。

## 用法

```bash
# auto：压缩 + 运行时自动解压
python3 scripts/build.py -p android+arm64 --flavor dev --profile release \
    --fmod --bundle --garage mods/ltk_csr_garage --export --yes

# none：不压缩 + 运行时不解压
python3 scripts/build.py -p android+arm64 --bundle --bundle-compress none \
    --garage ltk_csr_garage --export --yes

# 对外分享：即使 bundled/ 有内容也不打进包
python3 scripts/build.py -p android+arm64 --fmod --no-bundle --export --yes

# 查看现状
python3 scripts/bundle_resources.py --list
```

`--garage` / `--car` / `--track` 给 `bundled/<类别>/` 下的目录名；给别的路径时
脚本会先拷进 `bundled/` 对应类别。不传 `--garage` 时取 `garage/` 下第一个目录；
都没有时从 `mods/` 里挑第一个**车库**目录（跳过车模与赛道）。找不到默认车库就不打包，
大厅里车辆浮空展示，不会自动拿赛道模组当车库。

## 分发边界

`bundled/` 的内容**不入库**（`.gitignore` 只放行 `README.md`），本仓库也不发布任何
带内容的成品包：需要的人在本机用 `--garage/--car/--track` 填进去，因此 `build_id`
按机器不同。

默认行为是「有内容就带上」（`--bundle` 只是显式确认，方便本地反复迭代）。**把包交给
别人之前用 `--no-bundle` 关掉**——本地能玩的内容不等于有分发权。项目没有 CI，构建
只在本机发生，包内内容的授权由编译者负责。

这条也和「不做空 bundle 检查」一致：既然没有统一的构建机，检查没有意义；
真正的护栏是 `--no-bundle` 的显式开关与 `.gitignore`。

## 限制

- 内置车辆/赛道只是随包分发的第一份内容，玩家仍可在选择页覆盖；
- **同一个源重复打包是"刷新"不是"再来一份"**：`--track mods/daytona_2017` 打两次
  仍然只有 `bundled/tracks/daytona_2017`。以前会建出 `daytona_2017-2`，包里两条
  同名赛道，游戏里列表出现两份（看着像"赛道打重复了"）；
- `.import` / `.uid` 不会拷到 `user://`：它们是 Godot 编辑器给 `res://` 下文件生成的
  侧车文件，`bundle_resources._is_junk()` 打包时就滤掉。**别把这条去掉** ——
  `RIM.dds.uid` 的 stem 是 `rim.dds`，漏进涂装目录会顶掉真正的贴图（解码失败后
  静默退回内嵌贴图，玩家看到"涂装没加载"），`godot/kn5/src/cache.rs` 的
  `Livery::scan()` 另有一道同样的过滤；
- `export_config.json` / `build_id.txt` / `_payload.zip` 由构建脚本生成，
  手工编辑会在下次构建被覆盖。

双语说明见 [`../../bundled/README.md`](../../bundled/README.md)。
