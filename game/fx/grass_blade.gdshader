// GrassFX 草叶（Forward+/Mobile，MSAA 下的 alpha-to-coverage 外壳）。
// 公共 uniform / vertex / fragment 在 grass_blade_common.gdshaderinc。
shader_type spatial;
render_mode cull_disabled, depth_draw_opaque, alpha_to_coverage;

#include "res://game/fx/grass_blade_common.gdshaderinc"
