# GT7 HUD 素材（移植来源）

`fonts/`、`img/`、`sounds/` 来自 Assetto Corsa 插件 **GT7 HUD v1.3.1**
（作者 BrafMeToo + Inori），许可证见 `mods/GT7.HUD.-.v1.3.1/LICENSE`。

许可证要点（Prosperity 式）：

- 允许**自己修改、自己使用**（个人、非商业用途）；
- **不允许分发**修改后的软件或基于它的新作品。

因此 `fonts/`、`img/`、`sounds/` 被本目录的 `.gitignore` 排除：仓库公开时不会
把它们推上去。本机运行/导出 APK 前需要把这些目录从原 mod 拷回来：

```bash
SRC=mods/GT7.HUD.-.v1.3.1/assettocorsa/apps/lua/GT7HUD
cp -R "$SRC/fonts" "$SRC/img" "$SRC/sounds" game/hud/styles/gt7/assets/
```

如果仓库确定保持私有，删掉 `.gitignore` 即可把它们一起提交。
`img/damage/`、`img/mfd/` 等 HUD 未引用的目录已经从工作区删掉。

构建时也可以直接选择不带 GT7 素材：

```bash
python3 scripts/build.py apk --hud classic   # 打包经典 HUD，gt7 目录整体排除
```

> GT7 风格**代码**（`../*.gd`）不单独授权，随项目整体许可（仓库当前没有根
> LICENSE，默认保留所有权利）。上游素材的来源与限制见
> [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) 与
> [`LICENSE.GT7-HUD.txt`](LICENSE.GT7-HUD.txt)；这两份是**来源声明**，不是分发授权。
