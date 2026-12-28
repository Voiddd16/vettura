# 发版清单（SemVer / alpha · beta · rc）

版本号遵循 SemVer：`MAJOR.MINOR.PATCH[-prerelease]`，预发布阶段依次为
`alpha`（功能未齐、内部验证）→ `beta`（功能基本齐、公开收反馈）→
`rc`（功能冻结、只修严重问题）→ 正式版（去掉后缀）。
`0.1.0-beta.1 < 0.1.0`，预发布版本永远低于对应正式版。

**两条正交的轴**：版本号表示发布阶段；`--flavor dev|release` 表示构建风味。
beta 用 `dev` flavor 发包：release 编译参数（去符号）+ debug 导出模板 +
强制日志 + 大厅构建戳，便于志愿者回报问题；正式版用 `release` flavor。
定义见 [`../plans/build-flavor.md`](../plans/build-flavor.md) 与
[`build-guide.md`](build-guide.md)。

## 1. 版本号同步（唯一真源是 `project.godot`）

| 落点 | 说明 |
| --- | --- |
| `project.godot` 的 `config/version` | 唯一真源，驱动 `game/build_info.json` 与「关于」页 |
| 各 crate 的 `Cargo.toml`（当前 20 个） | `version = "<新版本>"` |
| 各 crate 的 `Cargo.lock`（当前 20 个） | **不手改**：改完 manifest 后跑 `cargo check`，逐 crate 自动更新 |
| `export_presets.example.cfg` | `version/name`、`application/short_version`、`application/version`；Windows 的 `product_version` / `file_version` 保持数字四段；Android `version/code` 递增 1 |
| 本机 `export_presets.cfg`（不入库） | 同步同上；CI 每个 job 从 `example.cfg` 复制 |
| `CHANGELOG.md` | 把 `## 未发布` 改为 `## <版本> —— <日期>`，写清本版定位与已知边界，再留一个新的 `## 未发布` |

`game/build_info.json` 是生成物，由 `scripts/build/build_info.py` 在导出前
`stamp()` 重写，不要手改。

## 2. 发版前验证

1. 工作区干净，且 tag 打在干净提交上（不在脏工作区打 tag）。
2. `python3 scripts/build.py check`（逐 crate `cargo check` + `clippy -D warnings`）
3. `python3 scripts/build.py test`（逐 crate `cargo test`）
4. `python3 scripts/prepare_fmod_addon.py --check`
5. 关键 headless 冒烟（`--quit-after N` 是帧数不是秒）：
   `game/i18n_smoke.tscn`、`game/controls_smoke.tscn`、`game/garage_smoke.tscn`、
   `game/drive_smoke.tscn`、`probes/weekend_probe.tscn` 等。

## 3. 提交、打 tag、推送

沿用仓库的 release 分支约定（如 `release/0.1.0`）：

```bash
git checkout -b release/<minor>
# ... 版本同步与验证 ...
git commit -m "chore(release): 升到 <版本>"
git tag -a v<版本> -m "Vettura <版本>：一句话说明"
git push origin release/<minor>:main
git push origin v<版本>
```

## 4. CI 出包与发布

```bash
gh workflow run dev-build.yml --ref main       # Windows / Linux / Android dev 包，保留 1 天
gh workflow run nightly.yml --ref main -f flavor=dev  # macOS arm64 / Linux / Android，保留 90 天
gh run watch <run-id> --exit-status
gh run download <run-id> -D build/release
gh release create v<版本> --prerelease --title "Vettura <版本>" --notes-file <notes> build/release/*
```

两条工作流都显式传 `--no-bundle`（不带任何 mod 内容，产物可公开分发）。
`dev-build.yml` 只由 `dev` / `dev/**` 分支的 push 或手动触发，推 `main` 不会
自动跑它；`nightly.yml` 支持 `workflow_dispatch` 选 flavor。

`addons/fmod` 是生成目录、不入库：两条工作流的每个构建 job 都会先用
`prepare_fmod_addon.py --from-github latest` 从 `prepare-fmod.yml` 的成功制品
还原对应平台插件（制品保留 1 天，过期时先手动触发一次 `prepare-fmod.yml`）。

## 5. 预发布之后的递增

`beta.N` → 修完一轮反馈 `beta.N+1` → 稳定后 `rc.1` → 无严重问题则去掉后缀
发正式版；每次递增都要重走上面的同步与验证清单。
