// 车底接触阴影：跟随车辆、贴合地面的软质投影。
//
// 阴雨时 DirectionalLight3D 的 shadow_opacity 被压到 0.14，方向光阴影几乎
// 看不见；车身是深色、路面也是深色，"贴地感"完全靠这一层兜住。
//
// 形状不是圆盘：车身投影是一个圆角长条（长轴沿车头方向）。用圆角矩形 SDF
// 让中段实、四角软，比 `length(p)` 的椭圆更像车压出来的影子。平面尺寸由
// WeatherRig 按车模 AABB 给（略大于车身），法线跟随地面坡度。
shader_type spatial;
render_mode blend_mix, depth_draw_never, cull_disabled, unshaded;

uniform float strength : hint_range(0.0, 1.0) = 0.4;
// 车自带的剪影贴图（AC 的 body_shadow.png / tyre_n_shadow.png：白在黑底上的 RGB，
// 没有 alpha 通道）。有贴图就用贴图，没有才退回下面的程序化 SDF。
uniform sampler2D shadow_tex : hint_default_black, filter_linear, repeat_disable;
uniform bool use_texture = false;
uniform vec3 shadow_color : source_color = vec3(0.015, 0.016, 0.02);
// 圆角比例（0 = 直角矩形，1 = 椭圆）。
uniform float corner : hint_range(0.0, 1.0) = 0.55;

void fragment() {
	if (use_texture) {
		// 贴图的亮度就是遮蔽强度（AC 的原图最亮只有 ~0.75，所以给一点增益）。
		vec3 tex = texture(shadow_tex, UV).rgb;
		float mask = max(tex.r, max(tex.g, tex.b));
		ALBEDO = shadow_color;
		ALPHA = clamp(mask * 1.35, 0.0, 1.0) * strength;
	} else {
	vec2 p = UV * 2.0 - 1.0;
	// 圆角矩形 SDF（Inigo Quilez）：负值在内部，0 在边界。
	// `half_box` 必须明显小于 1：贴图边（p=±1）处的 sdf = 1-half_box 要大于
	// smoothstep 的上界，否则 alpha 在四边形边缘被**硬切**——那正是"一块深色
	// 方砖贴在路面上"的来源（上一版 half_box=1.0 就踩了这个）。
	vec2 half_box = vec2(0.62);
	vec2 q = abs(p) - half_box + vec2(corner);
	float sdf = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - corner;
	// 内侧实心，外侧在 0.42 处完全柔化；圈外仍有 ~0.3 的余量，边缘不会断。
	float a = 1.0 - smoothstep(-0.55, 0.42, sdf);
	// 中心再压一档：车轮/底盘正下方最暗，边缘是散射出来的淡影。
	a *= mix(0.82, 1.0, 1.0 - length(p * vec2(0.85, 0.9)));
	ALBEDO = shadow_color;
	ALPHA = clamp(a, 0.0, 1.0) * strength;
	}
}
