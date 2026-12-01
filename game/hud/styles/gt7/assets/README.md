# GT7 风格 HUD 素材（已替换为可分发版本）

本目录**不再包含** GT7 / 上游「GT7 HUD」mod 的任何文件。当前全部素材由
[`scripts/gen_hud_assets.py`](../../../../../scripts/gen_hud_assets.py) 生成，
可随仓库分发：

| 类型 | 来源 | 许可 |
| --- | --- | --- |
| `fonts/` | **Barlow Semi Condensed**（Google Fonts） | SIL Open Font License 1.1，见 [`fonts/OFL.txt`](fonts/OFL.txt) |
| `img/` | 脚本用几何原语现画的白色遮罩/线稿 | 与项目代码同许可 |
| `sounds/beep.mp3` | 脚本用 880 Hz 正弦波合成 | 与项目代码同许可 |

重新生成（会覆盖本目录，不影响 `mods/`）：

```bash
python3 scripts/gen_hud_assets.py          # 覆盖 assets/{fonts,img,sounds}
python3 scripts/gen_hud_assets.py --check  # 只检查 Pillow / ffmpeg / 字体缓存
```

## 为什么不用原素材

原素材来自 Assetto Corsa 的「GT7 HUD v1.3.1」，其许可只允许个人自用、禁止分发；
字体还是 Helvetica 衍生（Linotype/Adobe）与 Arkitech（明确 “Do not distribute”）。
把许可文件一起放进来不会产生分发权，所以本项目改为自绘 + OFL 字体 + 合成音效。

设计上仍参考了 GT7 HUD 的布局思路，来源与许可记录见
[`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md)。
