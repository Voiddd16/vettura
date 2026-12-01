# 第三方来源与许可声明（GT7 HUD 素材）

本目录的字体/图片/音效来自 Assetto Corsa 插件 **GT7 HUD v1.3.1**，不是 Vettura
项目的原创素材，也不在本项目的任何许可范围内。

| 项目 | 内容 |
| --- | --- |
| 上游 | GT7 HUD v1.3.1（Assetto Corsa CSP Lua app） |
| 作者 | Inori（原作）、BrafMeToo（维护者） |
| 许可 | Prosperity 式自定义许可；版权署名 Evian McKeown、Bert Vanhaeke |
| 来源 | <https://www.overtake.gg/downloads/gt7-hud.56420/> |
| 许可全文 | [`LICENSE.GT7-HUD.txt`](LICENSE.GT7-HUD.txt)（逐字复制，未修改） |

## 这份声明做了什么 / 没做什么

- **做了**：如实标注来源、作者与许可，附上许可全文，方便审计与追溯。
- **没做**：它**不是**授权。上游许可只允许个人、非商业、自己使用，并明确
  **禁止分发**软件本体、修改版或基于它的新作品；把许可文件放进仓库不会产生
  任何分发权。
- 上游许可还有一节 **Excluded Material**：只覆盖作者有权授权的部分，**不覆盖**
  Gran Turismo / Sony Interactive Entertainment / Polyphony Digital 的商标、
  设计或第三方素材。因此即使遵守上游许可，GT7 素材本身仍需权利人授权。

「Gran Turismo」是 Sony Interactive Entertainment 的商标。本项目与 Sony
Interactive Entertainment、Polyphony Digital 无关联，也未获其认可。

## 本仓库实际分发的内容

`fonts/`、`img/`、`sounds/` 被本目录的 `.gitignore` 排除，**不在公开仓库里**；
公开构建使用 `python3 scripts/build.py apk --hud classic`（不含 GT7 素材）。
本目录只保留本声明与上游许可原文。

## 与 Vettura 自身代码许可的关系

GT7 风格 HUD 的 GDScript 代码**不单独授权**，随 Vettura 项目整体许可。仓库当前
没有根 `LICENSE`，因此默认适用「保留所有权利」；如果以后给项目加上根许可，
本目录代码跟随根许可（除非根许可里另有例外）。

据项目作者说明，Vettura 的 HUD 代码为独立实现，不包含上游 mod 的 Lua 代码；
如后续引入任何上游代码，该部分仍受上游许可约束。

上游许可只约束上游的代码/素材，不能替代项目自身的许可；两者互不扩张。
