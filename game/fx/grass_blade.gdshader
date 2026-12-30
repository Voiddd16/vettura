// GrassFX 草卡片（MultiMesh billboard）。
//
// 参考：
// - 掘金《[Godot] 使用 MultiMeshInstance3D 和 Shader 绘制可交互草》：
//   世界空间两层风场噪声、世界方向→模型空间的变换、按半径的推倒衰减；
// - `mods/imitate/acc-shaders/recreated/ksGrass_ps.fx`：txVariation 世界色斑、
//   RAINFX_WET、根部/叶片颜色层次；
// - `mods/imitate/acc-shaders/custom_objects/common/smoothA2C.hlsl`：A2C 软边；
// - GPUOpen 程序化草：保长弯曲、远处加宽补偿、法线朝天软化、根部自阴影。
//
// 硬约束：草属于 CSP ROUGH 类。wetness 只允许变暗 + 轻微贴伏，不允许
// 增加 roughness/specular 来“反光”。wetness 来自 project.godot 的 global
// uniform，由 WeatherRig 统一广播。
//
// 草地外观参考来源（模仿，不复制资产）：
// - CSP GrassFX（mods/imitate/acc-shaders/custom/grass/*、acc-extension-config
//   的 [GRASS_FX]）：SHAPE_SIZE / SHAPE_CUT / SHAPE_TIDY 的修剪形态语义，
//   以及软包裹光照 + 逆光透射的草叶着色；
// - OverTake「Grass Textures Pack for default tracks (2D Meshes)」（medievalcpu）：
//   更密的高分辨率草叶图集，以及远处草色向脚下草皮对齐，消除距离色带。
//
// 与上一版的差别：
// 1. 噪声全部换成一张可平铺噪声场贴图（`field_tex`）：顶点少算 ~28 次 hash、
//    片元少算 ~12 次 hash，移动端收益最大，视觉上反而更连贯（无 hash 台阶）；
// 2. billboard 只跟相机偏航（圆柱），俯视时草不会被“扳倒”，卡片平面就是
//    世界水平面的正投影，世界风/推倒可以直接投到卡片平面上；
// 3. 车推草：x/z 两辆车按半径把草推倒，推倒量按高度平方加权（根部不动）。
shader_type spatial;
render_mode cull_disabled, depth_draw_opaque, alpha_to_coverage;

uniform sampler2D grass_atlas : source_color, filter_linear_mipmap, repeat_disable;
// 可平铺噪声场，由 GrassFX 在 setup 时程序化生成（见 grass_fx.gd）：
// R = 风-宏观带、G = 风-细节、B = 成簇密度、A = 枯草/土色斑。
uniform sampler2D field_tex : filter_linear_mipmap, repeat_enable;
uniform float field_tile : hint_range(8.0, 256.0) = 64.0;

uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
// 地面色（赛道草材质的 albedo_color）：草叶必须和脚下的草皮同一个色相，
// 否则远看是一块“深色补丁”贴在亮绿地面上。GrassFX 的 COLOR_FACTOR 同义。
uniform vec4 ground_tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
uniform float wind_strength : hint_range(0.0, 0.4) = 0.055;
uniform float wind_speed : hint_range(0.0, 4.0) = 1.4;
uniform vec2 wind_dir = vec2(0.85, 0.53);
uniform float wind_gain : hint_range(0.0, 3.0) = 1.0;
uniform float fade_start : hint_range(0.0, 200.0) = 46.0;
uniform float fade_end : hint_range(1.0, 250.0) = 74.0;
uniform float far_start : hint_range(0.0, 200.0) = 28.0;
uniform float far_end : hint_range(1.0, 250.0) = 66.0;
uniform float variation_strength : hint_range(0.0, 0.5) = 0.14;
// 根部压暗只做“有一点根部阴影”，不是把半张卡片涂黑：0.5 会让远看整片草
// 比脚下地面暗一档，边界因此变成一条硬边。
uniform float root_darkness : hint_range(0.0, 0.8) = 0.28;
uniform float clump_strength : hint_range(0.0, 1.0) = 0.55;
// CSP GRASS_FX 形态语义：整株高度倍率、修剪程度、修剪整齐度（压低株高/歪斜差异）。
uniform float shape_size : hint_range(0.25, 3.0) = 1.0;
uniform float shape_cut : hint_range(0.0, 1.0) = 0.0;
uniform float shape_tidy : hint_range(0.0, 1.0) = 0.0;
// 远处草叶反照率向地面色收拢的强度，避免淡出前出现色相带。
uniform float ground_blend : hint_range(0.0, 1.0) = 0.65;

// 车推草：xyz = 车世界坐标，w = 影响半径（0 = 关闭）；strength 由 GrassFX
// 按车速给（停着的车也压草，但不会把草掀起来）。
uniform vec4 car_push_a = vec4(0.0, -1000.0, 0.0, 0.0);
uniform vec4 car_push_b = vec4(0.0, -1000.0, 0.0, 0.0);
uniform vec2 car_push_strength = vec2(0.0, 0.0);

global uniform float wetness;

varying vec2 v_uv;
varying vec3 v_color;
varying vec2 v_field_uv;
varying float v_height;
varying float v_fade;
varying float v_far;

// 世界方向 → 卡片模型空间。卡片基（right/up/back）是正交单位基，转置即可。
vec3 world_to_model(vec3 v, vec3 right, vec3 up, vec3 back) {
	return vec3(dot(v, right), dot(v, up), dot(v, back));
}

// 一辆车对草的推倒量（世界空间，单位米）。
// 衰减用 smoothstep 的平方近似文章里的 falloff curve：贴车处最狠、半径外
// 干净归零，不会留下一个圆形硬边。
vec3 car_push_offset(vec4 car, float strength, vec2 world_xz) {
	if (car.w <= 0.0 || strength <= 0.001) {
		return vec3(0.0);
	}
	vec2 delta = world_xz - car.xz;
	float dist = length(delta);
	float falloff = 1.0 - smoothstep(0.0, car.w, dist);
	falloff *= falloff;
	if (falloff <= 0.0001) {
		return vec3(0.0);
	}
	vec2 dir = dist > 0.001 ? delta / dist : vec2(0.0);
	// 往外推 + 轻微下压：草被车头压得贴地，而不是整体平移。
	return vec3(dir.x, -0.45, dir.y) * falloff * strength;
}

void vertex() {
	vec3 instance_scale = vec3(
		length(MODEL_MATRIX[0].xyz),
		length(MODEL_MATRIX[1].xyz),
		length(MODEL_MATRIX[2].xyz)
	);
	vec3 world_pos = MODEL_MATRIX[3].xyz;
	vec2 world_xz = world_pos.xz;
	// 实例原点的视空间长度即相机距离（INV_VIEW_MATRIX 的平移在顶点阶段不可靠）。
	float dist = length((VIEW_MATRIX * vec4(world_pos, 1.0)).xyz);

	// 圆柱 billboard：只取相机偏航，Y 轴恒为世界上方向。整机位俯仰时草不会
	// 被扳倒；卡片平面等于世界水平面的正投影，世界风/推倒可以直接投上去。
	vec3 cam_forward = -INV_VIEW_MATRIX[2].xyz;
	cam_forward.y = 0.0;
	if (dot(cam_forward, cam_forward) < 1e-6) {
		cam_forward = vec3(0.0, 0.0, -1.0);
	}
	cam_forward = normalize(cam_forward);
	vec3 cam_up = vec3(0.0, 1.0, 0.0);
	vec3 cam_right = normalize(cross(cam_forward, cam_up));
	vec3 cam_back = -cam_forward;
	MODELVIEW_MATRIX = VIEW_MATRIX * mat4(
		vec4(cam_right, 0.0),
		vec4(cam_up, 0.0),
		vec4(cam_back, 0.0),
		vec4(world_pos, 1.0)
	);
	VERTEX *= instance_scale;

	vec2 field_uv = world_xz / field_tile;
	float height = UV.y;
	float bend = height * height;
	// 每株一个相位（实例色 alpha），同时当“随机数”用：风摆不同频，歪斜也不同。
	float phase = COLOR.a * 6.2831853;

	// 远处加宽补偿：实例数量不随距离变，靠更宽的单株撑住密度，避免“远处秃”。
	float far = smoothstep(far_start, far_end, dist);
	VERTEX.x *= mix(1.0, 1.85, far);

	// CSP GRASS_FX 形态：SHAPE_SIZE 整株高度，SHAPE_CUT 修剪后的矮化，
	// SHAPE_TIDY 让同一片草的株高差异更整齐（赛道“刚剪过 / 久未剪”）。
	float height_scale = shape_size * mix(1.0, 0.60, shape_cut);
	VERTEX.y *= height_scale;

	// 世界空间团块：同一片草地有疏有密，株高也跟着变。
	float clump = textureLod(field_tex, field_uv, 0.0).b;
	float clump_height = mix(0.72, 1.18, smoothstep(0.12, 0.86, clump));
	VERTEX.y *= mix(1.0, clump_height, 1.0 - shape_tidy * 0.55);

	// 叶片从根到尖收窄，避免“上下同宽”的纸片。
	VERTEX.x *= mix(1.0, 0.26, height);
	// 每株一点固定歪斜：全竖直的卡片像针床，微倾才像草；修剪整齐度越低越整齐。
	float lean = (fract(phase * 7.13) - 0.5) * 0.7 * mix(1.0, 0.5, shape_tidy);
	VERTEX.x += lean * height;

	// 世界空间风场：两层不同尺度/滚动速度的噪声（文章的 wind_noise +
	// wind_noise2 叠加），低频带决定整片倒向、高频给单株抖动。
	float t = TIME * wind_speed;
	vec2 dir = normalize(wind_dir + vec2(1e-5, 0.0));
	vec2 scroll = dir * t;
	float macro = textureLod(field_tex, field_uv - scroll * 0.018, 0.0).r;
	float detail = textureLod(field_tex, field_uv * 2.7 + scroll * 0.045, 0.0).g;
	float gust = max((macro - 0.45) * 1.8 + (detail - 0.5) * 0.7 + 0.42, 0.0);
	float sway = 1.0 + 0.28 * sin(t * 1.7 + phase);
	vec2 wind_world = dir * gust * wind_strength * wind_gain * sway * 3.2;
	// 侧向相位抖动：整片草不会像一块板子一起摆。
	wind_world += vec2(sin(t * 2.3 + phase), cos(t * 1.9 + phase * 1.3))
		* wind_strength * wind_gain * gust * 0.55;
	vec3 wind_model = world_to_model(
		vec3(wind_world.x, -0.18 * length(wind_world), wind_world.y),
		cam_right, cam_up, cam_back
	);
	VERTEX += wind_model * bend;

	// 车推草：贴车处整片倒伏，外缘平滑收住；根部不动（已按高度平方加权）。
	vec3 push_world = car_push_offset(car_push_a, car_push_strength.x, world_xz)
		+ car_push_offset(car_push_b, car_push_strength.y, world_xz);
	VERTEX += world_to_model(push_world, cam_right, cam_up, cam_back) * bend;

	// 湿草轻微贴伏下垂，不是整体缩放。
	float wet = clamp(wetness, 0.0, 1.0);
	VERTEX.y -= wet * 0.10 * bend;
	VERTEX.x += wet * 0.16 * bend;

	v_uv = UV;
	v_color = COLOR.rgb;
	v_field_uv = field_uv;
	v_height = height;
	// 距离淡出放顶点：每株算一次，不必逐像素再算相机距离。
	v_fade = 1.0 - smoothstep(fade_start, fade_end, dist);
	// 远景色对齐区间比淡出更早开始，让草在消失前先和脚下草皮同色。
	v_far = smoothstep(far_start, fade_end, dist);
}

void fragment() {
	vec4 tex = texture(grass_atlas, v_uv);

	// 成簇密度：两级噪声叠加，低频决定“这块地长不长草”，高频打散边缘。
	float clump = texture(field_tex, v_field_uv).b * 0.68
		+ texture(field_tex, v_field_uv * 2.3 + vec2(0.37, 0.61)).b * 0.32;
	float clump_mask = smoothstep(0.26, 0.70, clump);
	// 远处淡出不能是均匀 alpha：相机贴地时 fade 带被压缩到几个像素，均匀
	// 渐变会读成一条横线。改成按屏幕像素散列逐个剔除（dither dissolve），
	// 边界化成颗粒；`v_fade` 本身仍决定“该丢多少”，只是丢掉的方式变了。
	float dither = fract(sin(dot(floor(FRAGCOORD.xy), vec2(12.9898, 78.233))) * 43758.5453);
	float dissolve = clamp((v_fade - dither) * 6.0 + 0.5, 0.0, 1.0);
	ALPHA = tex.a * v_fade * dissolve * mix(1.0 - clump_strength, 1.0, clump_mask);

	// 世界空间低频色斑（ksGrass 的 txVariation 近似）+ 少量枯草/土色。
	float macro = texture(field_tex, v_field_uv * 0.37).r;
	float variation = 1.0 + variation_strength * (macro * 2.0 - 1.0);
	float dry = smoothstep(0.58, 0.92, texture(field_tex, v_field_uv * 0.53 + vec2(0.19, 0.43)).a);
	vec3 base = tex.rgb * tint.rgb * ground_tint.rgb * v_color * variation;
	vec3 root_col = base * (1.0 - root_darkness);
	// 叶尖只做极轻的暖偏（1.05/0.94/0.75 会把整片草染成黄绿，一眼“人造草皮”）。
	vec3 tip_col = base * vec3(1.04, 1.0, 0.86);
	vec3 color = mix(root_col, tip_col, smoothstep(0.0, 1.0, v_height));
	// 枯草色按线性空间给（图集现在是线性贴图），别用 sRGB 观感的亮棕。
	color = mix(color, vec3(0.12, 0.10, 0.055) * (0.7 + 0.3 * variation), dry * 0.32);

	// 远方草色对齐（Grass Textures Pack 0.3c 的 50 m 色差修正）：ground_tint
	// 是草地贴图的平均色倍率，乘 0.45 近似线性反照率，草叶淡出前先收过去，
	// 不会在远处留下一圈比草皮亮或暗的色带。
	vec3 ground_col = ground_tint.rgb * tint.rgb * 0.45;
	color = mix(color, ground_col, clamp(v_far, 0.0, 1.0) * ground_blend);

	float wet = clamp(wetness, 0.0, 1.0);
	// 去饱和：草不能是荧光绿；保留一点色相但让明度主导。
	float luma = dot(color, vec3(0.299, 0.587, 0.114));
	// Grass Textures Pack 的「slight bit saturation」：比旧版略增饱和度，但不荧光。
	color = mix(vec3(luma), color, 0.77);
	// 雨天着色（CSP `ac.configureGrassShading` 同义）：湿草更暗、更冷、更灰，
	// 不能只是整体乘一个 0.8——那样在阴雨光比下仍然像荧光绿。
	color = mix(color, vec3(luma * 0.86, luma * 0.94, luma * 1.04), wet * 0.30);
	// ROUGH 类：只变暗，不提高高光/金属度。
	color *= (1.0 - 0.16 * wet);
	ALBEDO = color;

	// 草叶不是薄平面：世界 up 当受光法线，再和卡片法线柔和混合。
	vec3 up_view = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	NORMAL = normalize(mix(up_view, NORMAL, 0.25));
	ROUGHNESS = 1.0;
	SPECULAR = 0.03;
}

// 草叶光照：软包裹漫反射 + 逆光透射（CSP 草叶着色思路）。
// 用 LIGHT/VIEW 关系做透射，太阳在草后方时叶尖发亮；LIGHT_COLOR 已带
// WeatherRig 算出的时刻色温，黄昏天然偏暖。ATTENUATION 保留阴影接触。
void light() {
	float ndl = dot(NORMAL, LIGHT);
	float diffuse = clamp(ndl, 0.0, 1.0);
	float wrap = clamp((ndl + 0.35) / 1.35, 0.0, 1.0);
	float back = pow(clamp(dot(-LIGHT, VIEW), 0.0, 1.0), 2.0)
		* (0.35 + 0.65 * clamp(v_height, 0.0, 1.0));
	// 湿叶透光弱一些；不提高粗糙度/高光，保持 ROUGH 类约束。
	float wet = clamp(wetness, 0.0, 1.0);
	float trans = back * mix(1.0, 0.5, wet);
	vec3 tinted = mix(vec3(1.0), vec3(1.18, 1.06, 0.72), 0.55);
	vec3 light_term = vec3(diffuse * 0.75 + wrap * 0.25) + tinted * (trans * 0.62);
	DIFFUSE_LIGHT += LIGHT_COLOR * ATTENUATION * light_term;
}
