// GrassFX 草叶低端外壳：移动端 low 档与 Compatibility 渲染器用。
// 不依赖 MSAA 的 alpha-to-coverage，片元里用 0.5 覆盖率硬裁剪，避免无 MSAA 时
// A2C 失效导致整张卡片变成不透明矩形；代价是边缘是硬边，没有 A2C 柔和。
shader_type spatial;
render_mode cull_disabled, depth_draw_opaque;

#define GRASS_ALPHA_SCISSOR
#include "res://game/fx/grass_blade_common.gdshaderinc"
