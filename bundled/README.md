# 编译时内置资源 / Compile-time bundled resources

## 中文

这个目录放**必须随游戏分发**的资源，按类别分目录。它跟 `assets/`（Rust crate
`vettura-assets`）和 `mods/`（玩家几 GB 的模组根目录）完全分开。

```
bundled/
├── garage/     默认展厅车库（直接放模组目录，例如 garage/ltk_csr_garage/）
├── cars/       内置车辆模组（每辆车一个目录）
├── tracks/     内置赛道模组（每条赛道一个目录）
├── graphics/   图形资源：shader / 贴图 / HUD 主题，GDScript 可用 res://bundled/graphics/... 直接引用
├── audio/      音频资源：bank / 音效等
├── config/     配置：赛规包 / 周末清单等
├── export_config.json   构建脚本生成：压缩模式 / 指纹 / 默认车库
├── build_id.txt         构建脚本生成：内容指纹
└── _payload.zip         仅 auto 模式生成：压缩后的资源包
```

新增类别只需在 `bundled/` 下建目录：导出插件的裁剪规则和运行时同步都遍历整棵树，
不用改代码。

### 压缩开关

`scripts/build.py --bundle-compress auto|none`（默认 `auto`）：

| 模式 | 导出 | 安装后 |
| --- | --- | --- |
| `auto` | 资源压成 `res://bundled_payload.zip`，原始目录被 EditorExportPlugin 跳过 | 首次启动**自动解压**到 `user://mods/bundled/` |
| `none` | 原始文件原样进包，APK 条目标记为 `ZIP_STORED`（Godot 默认会 deflate）；按平台裁剪 | 只做**逐文件拷贝，不解压**，因为 Android 上 Rust 的 `std::fs` 读不了 APK 内的 `res://` |

`addons/vettura_bundle/export_plugin.gd` 负责：
- 自动塞额外文件：`res://bundled_runtime.json`（模式、指纹、默认车库、平台），
  `auto` 模式下再塞 `res://bundled_payload.zip`；
- 按平台裁剪：`none` 模式下跳过 `desktop_only/`（移动端）或 `mobile_only/`（桌面）。

### 用法

```bash
# auto：压缩 + 运行时自动解压
python3 scripts/build.py -p android+arm64 --flavor dev --profile release \
    --fmod --bundle --garage mods/ltk_csr_garage --export --yes

# none：不压缩 + 运行时不解压（只拷贝）
python3 scripts/build.py -p android+arm64 --bundle --bundle-compress none \
    --garage ltk_csr_garage --export --yes

# 只查看 bundled/ 现状
python3 scripts/bundle_resources.py --list
```

`--garage` / `--car` / `--track` 给 `bundled/<类别>/` 下的目录名；给其它路径时
脚本会先把目录拷进对应类别。**不传 `--garage` 时自动挑**（`bundle_resources.auto_garage()`）：
先看 `default_garage.txt` 已声明的，再看 `garage/` 下第一个目录，最后退到 `mods/` 里
第一个**车库**目录（跳过车模与赛道）。所以本地构建不用带参数就有默认展厅；CI 上既没 `bundled/` 也没
`mods/`（或只有车/赛道），挑不到就不打包默认车库，运行时车辆在大厅浮空展示。

### 分发边界

本目录的**内容不入库**（`.gitignore` 只放行这份 README），仓库也不提供任何成品包：
需要的人在本地用 `--garage` / `--car` / `--track` 填进来，所以 `build_id` 按机器不同。

默认行为是"有内容就带上"（`--bundle` 只是显式确认）。**把包发给别人时用
`--no-bundle` 明确关掉**——本地能玩的内容不等于有分发权。项目没有 CI，构建产物只在
本机产生，包内内容的授权由编译者自己负责。

### 限制

- 内置车辆/赛道只是随包分发的第一份内容，玩家仍可在车库/赛道选择页覆盖；
- `.import` / `.uid` 文件不会拷到 `user://`（Godot 的导入元数据，运行时无用）；
- `export_config.json` / `build_id.txt` / `_payload.zip` 由构建脚本生成，手工编辑会被覆盖。

## English

This directory holds resources that **must ship with the game**, grouped by
category. It is separate from `assets/` (the Rust crate `vettura-assets`) and
`mods/` (the player's multi-gigabyte mod root).

```
bundled/
├── garage/     default showroom garage (drop a mod folder here, e.g. garage/ltk_csr_garage/)
├── cars/       built-in car mods (one folder per car)
├── tracks/     built-in track mods (one folder per track)
├── graphics/   shaders / textures / HUD themes — GDScript can use res://bundled/graphics/...
├── audio/      sound banks / effects
├── config/     ruleset bundles / weekend plans
├── export_config.json   generated: compress mode / fingerprint / default garage
├── build_id.txt         generated: content fingerprint
└── _payload.zip         generated in auto mode only: compressed resource payload
```

Add a new category by simply creating a directory under `bundled/`: the export
plugin's pruning rules and the runtime sync both walk the whole tree.

### Compression switch

`scripts/build.py --bundle-compress auto|none` (default `auto`):

| Mode | Export | After install |
| --- | --- | --- |
| `auto` | Resources compressed to `res://bundled_payload.zip`; raw directory skipped by the EditorExportPlugin | First launch **auto-extracts** to `user://mods/bundled/` |
| `none` | Raw files shipped as-is; APK entries marked `ZIP_STORED` (Godot deflates by default); per-platform pruning | **Plain copy only, no decompression** — Rust's `std::fs` cannot read `res://` inside the APK on Android |

`addons/vettura_bundle/export_plugin.gd`:
- injects extra files: `res://bundled_runtime.json` (mode, fingerprint, default
  garage, platform) and, in `auto` mode, `res://bundled_payload.zip`;
- prunes per platform in `none` mode: skips `desktop_only/` on mobile and
  `mobile_only/` on desktop.

### Usage

```bash
# auto: compress + auto-extract at runtime
python3 scripts/build.py -p android+arm64 --flavor dev --profile release \
    --fmod --bundle --garage mods/ltk_csr_garage --export --yes

# none: no compression + no decompression at runtime (copy only)
python3 scripts/build.py -p android+arm64 --bundle --bundle-compress none \
    --garage ltk_csr_garage --export --yes

# Inspect bundled/ contents
python3 scripts/bundle_resources.py --list
```

`--garage` / `--car` / `--track` take a directory name under `bundled/<category>/`;
any other path is copied into the matching category first. **Without `--garage` it is
auto-picked** (`bundle_resources.auto_garage()`): the declared `default_garage.txt` first,
then the first directory under `garage/`, then the first garage directory in `mods/`
(cars and tracks are skipped). So a local build already has a default showroom with no
extra flags; on CI neither `bundled/` nor `mods/` exists (or only cars/tracks), nothing
is picked, no default garage is bundled, and the lobby shows the car floating.

### Distribution boundary

**No content in this directory is version-controlled** (`.gitignore` only lets this
README through) and no ready-made build is published from this repository: you fill
it in locally via `--garage` / `--car` / `--track`, so `build_id` differs per machine.

The default is "bundle whatever is here" (`--bundle` only makes it explicit). **Pass
`--no-bundle` before handing a build to anyone else** — content you may run locally is
not necessarily content you may redistribute. There is no CI: builds only happen on
your machine, and whoever compiles owns the licensing of what's inside.

### Limitations

- Bundled cars/tracks are just the first copy shipped with the game; players can
  still override them in the garage/track picker.
- `.import` / `.uid` files are not copied to `user://` (Godot import metadata).
- `export_config.json`, `build_id.txt` and `_payload.zip` are generated by the
  build script; manual edits are overwritten on the next build.
