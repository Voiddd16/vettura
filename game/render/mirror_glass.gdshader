// 后视镜玻璃：把 `CarMirror` 渲的后视画面贴到车模的镜面网格上。
//
// AC 的做法（`MirrorTextureRenderer`，见 docs/references/rustyac-code-snippets.md）是**全游戏一张**
// 4:1 的纹理（宽 = `[MIRROR] SIZE`，高 = 宽/4），在画主画面之前渲、隐藏本车、
// 不带阴影。镜面玻璃只是把这张纹理按 UV 贴上去，所以同一张纹理能同时喂左右镜、
// 座舱镜和车外镜。
//
// 这里不做环境反射叠加：AC 的镜子也是纯贴图 + 一点色调，加了反而糊。
shader_type spatial;
render_mode unshaded, cull_disabled, depth_draw_opaque;

uniform sampler2D mirror_tex : filter_linear, repeat_disable;
// 镜面网格的 UV 未必是标准朝向：允许翻转/裁剪到纹理的一块。
uniform vec2 uv_scale = vec2(1.0, 1.0);
// 玻璃在屏幕上的矩形（xy = 左上角，zw = 尺寸，都是 0..1 的屏幕比例）。
// 车模的镜面 UV 是退化的（实测整块都是 (1,0)），所以不能按 UV 采样；
// 按屏幕矩形把这块玻璃映射到整张后视纹理上，是唯一稳定的做法。
uniform vec4 screen_rect = vec4(0.0, 0.0, 1.0, 1.0);
uniform vec2 uv_offset = vec2(0.0, 0.0);
uniform bool flip_y = false;
// 镜面 UV 的朝向因车模而异（左右镜的 U 轴常常反着走）。用 90° 步进旋转 +
// 翻转两个旋钮就能对齐大多数车，不必逐车写 shader 变体。
uniform int quarter_turns = 0;
// 镜子本身是玻璃：压一点亮度、给一点冷色，避免和车漆一样抢眼。
uniform float tint = 0.92;
uniform vec3 tint_color : source_color = vec3(0.92, 0.96, 1.0);

void fragment() {
	// 镜面网格的 UV 在 AC 车模里是**退化**的（实测整块玻璃都是 (1,0)）：原版镜子
	// 用屏幕空间投影采样，不用 UV。这里同样按屏幕位置取镜面纹理的一块窗口。
	vec2 local = (SCREEN_UV - screen_rect.xy) / max(screen_rect.zw, vec2(0.0001));
	vec2 uv = local - 0.5;
	for (int i = 0; i < quarter_turns; i++) {
		uv = vec2(uv.y, -uv.x);
	}
	uv = uv * uv_scale + 0.5 + uv_offset;
	if (flip_y) {
		uv.y = 1.0 - uv.y;
	}
	vec3 col = texture(mirror_tex, uv).rgb * tint_color * tint;
	ALBEDO = col;
}
