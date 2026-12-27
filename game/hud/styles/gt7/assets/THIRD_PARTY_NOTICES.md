# 第三方来源与许可声明

## 本仓库包含什么

`game/hud/styles/gt7/assets/` 下的全部文件都是**本项目生成的可分发素材**，不含
任何第三方素材文件：

- **字体**：Barlow Semi Condensed，SIL Open Font License 1.1，
  许可证全文见 [`fonts/OFL.txt`](fonts/OFL.txt)。
- **图片**：`scripts/gen_hud_assets.py` 用几何原语（圆角矩形、渐变、线条、
  多边形）现画的白色遮罩/线稿，无外部来源。
- **音效**：`beep.mp3` 由脚本用 880 Hz 正弦波合成。

## 设计参考

HUD 的布局与信息组织参考了 Assetto Corsa 的「GT7 HUD v1.3.1」
（Inori 原作、BrafMeToo 维护；许可为 Prosperity 式，只允许个人自用、禁止分发）。

**本仓库不包含该 mod 的任何文件**，也不分发其字体、图片或音效。该 mod 的许可
只约束它自己的文件，不适用于本仓库的生成素材；其许可中的 Excluded Material
也明确不覆盖 Gran Turismo / Sony 的商标与设计。

「Gran Turismo」是 Sony Interactive Entertainment 的商标。本项目与 Sony
Interactive Entertainment、Polyphony Digital 无关联，也未获其认可。

## 与项目代码许可的关系

HUD 代码与生成素材都随 Vettura 项目整体许可：**MIT + NO CLAUDE License
（MITNC-1.0）**（见仓库根 [`LICENSE`](../../../../../LICENSE)）。字体
Barlow Semi Condensed 仍按 SIL OFL 1.1 单独授权（见 [`fonts/OFL.txt`](fonts/OFL.txt)），
不属于项目许可的授权范围。第三方组件与资源的完整边界见仓库根
[`THIRD_PARTY_NOTICES.md`](../../../../../THIRD_PARTY_NOTICES.md)。
