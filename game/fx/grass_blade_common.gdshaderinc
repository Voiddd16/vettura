// GrassFX 草叶共享实现。由 grass_blade.gdshader（alpha-to-coverage）和
// grass_blade_scissor.gdshader（低端硬裁剪）包含；本文件不写 shader_type/render_mode。
//
// 形态：归一化草叶卡片（根 y=0、尖 y=1），实例 transform 的 X 控制簇宽、Y 控制草高；
// 图集负责剪影（内置风格化图集是底宽尖细的草叶），着色器负责根到尖的渐变、假 AO、
// 风浪、Flutter 和推草。全部风场计算在 vertex() 内完成，不靠脚本逐帧写时间。
//
// 约束：草属于 CSP ROUGH 类。wetness 只允许变暗 + 轻微贴伏，不增加高光/粗糙度。

// ---------------------------------------------------------------------------
// 渲染资源与输入
// ---------------------------------------------------------------------------
group_uniforms Atlas;
uniform sampler2D grass_atlas : source_color, filter_linear_mipmap, repeat_disable;
/** 图集行列数（列, 行）。与草地脚本读取的 TEXTURE_GRID 一致；一般不用手调。 */
uniform vec2 atlas_grid = vec2(2.0, 2.0);
// R=风-宏观带，G=风-细节，B=撒点阶段用的成簇密度（只给 GDScript 读），A=枯草/土色斑。
uniform sampler2D field_tex : filter_linear_mipmap, repeat_enable;

group_uniforms Wind;
/** 风场纹理覆盖的世界尺寸（米/循环）。调大：风浪带更宽、更疏；调小：风浪更密、更碎。 */
uniform float wind_noise_size : hint_range(8.0, 256.0) = 64.0;
/** 风向（世界 XZ，不必预归一化）。调这个参数比改脚本更直接；脚本会按天气覆盖它。 */
uniform vec2 wind_direction = vec2(0.85, 0.53);
/** 风浪摆幅。调大：草更贴地、风浪更夸张；调小：更直立、更安静。0 = 关闭风。 */
uniform float wind_strength : hint_range(0.0, 0.4) = 0.055;
/** 风浪与摇摆的频率倍率。调大：摆动和风浪推进更快；调小：更缓慢。 */
uniform float wind_speed : hint_range(0.0, 4.0) = 1.4;
/** 风浪带的移动倍率（相对 wind_speed）。调大：风浪沿风向扫得更快；调小：浪带几乎停住。 */
uniform float wind_noise_speed : hint_range(0.0, 4.0) = 1.0;
/** 天气风速的额外倍率（脚本按 WorldBody 风速给）。调大：整体风感更强；调小：更静态。 */
uniform float wind_gain : hint_range(0.0, 3.0) = 1.0;
/** 单株高频 Flutter 幅度。调大：草尖抖得更碎；调大过头会像触电，建议 0.15~0.5。 */
uniform float flutter_strength : hint_range(0.0, 2.0) = 0.32;
/** Flutter 频率（弧度/秒倍率）。调大：抖动更快；调小：更柔。 */
uniform float flutter_speed : hint_range(0.0, 14.0) = 5.5;

group_uniforms Blade;
/** 草高整体倍率（叠加在实例 Y 缩放上）。调大：草更高；调小：更贴地。 */
uniform float blade_height : hint_range(0.5, 2.0) = 1.0;
/** 每株静态歪斜幅度。调大：草更乱、更像野草；调小：更整齐。 */
uniform float random_lean : hint_range(0.0, 1.5) = 0.6;

group_uniforms Colors;
/** 颜色总倍率（对应 GRASS_FX 的 COLOR_FACTOR）。调大：整体更亮；调小：更沉。 */
uniform vec4 tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
/** 草皮底色，由草地脚本从地面草材质取平均色。它保证草叶和脚下地面同色相。 */
uniform vec4 ground_tint : source_color = vec4(1.0, 1.0, 1.0, 1.0);
// 下面两组是线性空间乘色（不是 sRGB 观感值），避免又掉进“写 0.45 却显示成 0.7”。
/** 根部线性乘色。调暗 = 根部更深绿；调亮 = 根部更接近草尖。 */
uniform vec4 root_tint = vec4(0.78, 0.90, 0.74, 1.0);
/** 草尖线性乘色。偏黄一点能做出浅黄绿草尖；超过 1 可用 Vector4 从脚本写。 */
uniform vec4 tip_tint = vec4(1.04, 1.02, 0.84, 1.0);
/** 根→尖渐变强度。调大：根深尖浅的对比更强；调小：更接近图集原色；0 = 关闭渐变。 */
uniform float gradient_strength : hint_range(0.0, 1.0) = 0.85;
/** 根部假 AO 强度。调大：根部更暗、草丛更有体积；调小：根部更平。 */
uniform float root_ao_strength : hint_range(0.0, 0.9) = 0.30;
/** 世界色斑强度（低频明暗变化）。调大：草地色块更明显；调小：更均匀。 */
uniform float variation_strength : hint_range(0.0, 0.5) = 0.14;
/** 地面枯草/土色斑强度（风场贴图 A 通道）。调大：露土/枯黄更多；调小：更绿。 */
uniform float dry_strength : hint_range(0.0, 1.0) = 0.26;
/** 草尖随机褪色强度。调大：更多草尖泛枯黄；调小：草尖更统一。 */
uniform float tip_fade_strength : hint_range(0.0, 1.0) = 0.30;
/** 草尖褪色目标色（线性空间）。默认是偏暗的枯草棕，别写成荧光黄。 */
uniform vec4 tip_fade_color = vec4(0.12, 0.10, 0.055, 1.0);

group_uniforms Distance;
/** 远景淡出起始距离（米，3D 距离）。调大：更远才开始淡出；调小：更早收边。 */
uniform float fade_start : hint_range(0.0, 200.0) = 42.0;
/** 远景完全消失距离（米）。应等于撒点外半径，否则末端会一刀切。 */
uniform float fade_end : hint_range(1.0, 250.0) = 78.0;
/** 远景加宽起点（米）。调小：更早把远草加宽以维持密度；调大：更晚。 */
uniform float far_start : hint_range(0.0, 200.0) = 28.0;
/** 远景加宽结束距离（米）。调大：远处单株更宽、更稀但覆盖不断；调小：远草更细。 */
uniform float far_end : hint_range(1.0, 250.0) = 66.0;
/** 近景高密度层的半径（米）。由草地脚本按画质档位写入。 */
uniform float near_radius : hint_range(0.0, 100.0) = 26.0;
/** 近景层淡出带半宽（米）。调大：近景到远景密度过渡更柔；调小：更利落。 */
uniform float near_blend : hint_range(0.5, 10.0) = 2.5;

group_uniforms Interaction;
// 推草：xyz = 车世界坐标，w = 影响半径（0 = 关闭）；strength 由脚本按车速给。
uniform vec4 car_push_a = vec4(0.0, -1000.0, 0.0, 0.0);
uniform vec4 car_push_b = vec4(0.0, -1000.0, 0.0, 0.0);
uniform vec2 car_push_strength = vec2(0.0, 0.0);
/** 玩家/鼠标的世界位置（y 忽略）。用 material.set_shader_parameter 更新，全草地共享。 */
uniform vec3 player_position = vec3(0.0, -1000.0, 0.0);
/** 玩家拨草半径（米）。调大：更大一片草被拨开；调小：只影响脚边。 */
uniform float player_push_radius : hint_range(0.0, 20.0) = 2.2;
/** 玩家拨草强度。调大：草倒伏更狠；0 = 关闭；拨草不动时保持 0 也不会留下压痕。 */
uniform float player_push_strength : hint_range(0.0, 2.0) = 0.0;
group_uniforms;

/** 全局湿度（0~1），由 WeatherRig 广播；湿草会变暗、去饱和、略贴伏。 */
global uniform float wetness;

varying vec2 v_uv;
varying vec3 v_color;
varying float v_height;
varying float v_fade;
varying float v_layer_fade;
varying float v_variation;
varying float v_dry;
varying float v_tip_random;

// 世界方向 → 卡片模型空间。卡片基（right/up/back）是正交单位基，转置即可。
vec3 world_to_model(vec3 v, vec3 right, vec3 up, vec3 back) {
	return vec3(dot(v, right), dot(v, up), dot(v, back));
}

// 一根车/玩家对草的推倒量（世界空间，单位米）。衰减用 smoothstep 的平方，
// 贴车处最狠、半径外干净归零。玩家拨草复用同一套手感。
vec3 push_offset(vec3 center, float radius, float strength, vec2 world_xz) {
	if (radius <= 0.0 || strength <= 0.001) {
		return vec3(0.0);
	}
	vec2 delta = world_xz - center.xz;
	float dist = length(delta);
	float falloff = 1.0 - smoothstep(0.0, radius, dist);
	falloff *= falloff;
	if (falloff <= 0.0001) {
		return vec3(0.0);
	}
	vec2 dir = dist > 0.001 ? delta / dist : vec2(0.0, -1.0);
	// 往外推 + 轻微下压：草被压得贴地，而不是整体平移。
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

	// 圆柱 billboard：只取相机偏航，Y 轴恒为世界上方向。随机 yaw 在这里被相机朝向
	// 覆盖，所以不存在“草叶侧面对着镜头只剩一条线”的问题；世界风与推草可以直接
	// 投到卡片平面上。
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
	VERTEX.y *= blade_height;

	// 归一化草叶：UV.y=0 是根、1 是尖（网格由 GDScript 按这个约定生成）。
	// 后面根深尖浅、假 AO、风摆权重、推草权重全部只用这一个 h，避免根部/草尖方向打架。
	float height = UV.y;
	float bend = height * height;
	// 实例色 alpha 不再当相位：相位从 INSTANCE_ID hash 来；alpha 留作扩展，不影响颜色。
	float instance_hash = fract(sin(float(INSTANCE_ID) * 12.9898 + 4.1414) * 43758.5453);
	float phase = instance_hash * 6.2831853;

	// INSTANCE_CUSTOM: x=图集格编号，y=草尖褪色随机，w=1 表示近景高密度层。
	float cell = INSTANCE_CUSTOM.x;
	vec2 cell_xy = vec2(mod(cell, atlas_grid.x), floor(cell / atlas_grid.x));
	// 实例 UV.x 从左到右、UV.y 从根到尖；图集里的格子以左上角为原点。
	v_uv = vec2((cell_xy.x + UV.x) / atlas_grid.x, (cell_xy.y + 1.0 - UV.y) / atlas_grid.y);

	// 远处加宽补偿：实例数量不随距离变，靠更宽的单株撑住密度，避免“远处秃”。
	float far = smoothstep(far_start, far_end, dist);
	VERTEX.x *= mix(1.0, 1.85, far);

	// 每株一点固定歪斜：全竖直的卡片像针床，微倾才像草。幅度限制在草高以内，
	// 免得 0.12~0.35 m 的小草被歪成大片纸片。
	float lean = (fract(instance_hash * 7.13) - 0.5) * random_lean * 0.6;
	VERTEX.x += lean * height * VERTEX.y;

	// 风场图按世界 XZ 采样并沿风向滚动。R 通道取有符号值（亮区顺风、暗区逆风），
	// G 给高频细节，形成一条条扫过草地的风浪带；不额外取 curl 梯度，控制顶点采样数。
	vec2 field_uv = world_xz / wind_noise_size;
	vec2 wind_dir = normalize(wind_direction + vec2(1e-5, 0.0));
	float t = TIME * wind_speed;
	vec2 scroll = wind_dir * (TIME * wind_speed * wind_noise_speed);
	float macro = textureLod(field_tex, field_uv - scroll * 0.018, 0.0).r;
	float detail = textureLod(field_tex, field_uv * 2.7 + scroll * 0.045, 0.0).g;
	// 一张贴图同时给低频色斑（R）和枯草斑（A）；A 和 R 都在同一 UV 上，省一次采样。
	vec4 patch = textureLod(field_tex, field_uv * 0.53 + vec2(0.19, 0.43), 0.0);

	float swell = clamp((macro - 0.5) * 2.4, -1.0, 1.0);
	float gust = clamp(swell * 0.85 + (detail - 0.5) * 0.7, -1.0, 1.0);
	float sway = 1.0 + 0.28 * sin(t * 1.7 + phase);
	vec2 wind_world = wind_dir * gust * wind_strength * wind_gain * sway * 2.8;

	// Flutter：高频小抖动 + 垂直于风向的细碎摆动，叠在风浪上但不改变浪带方向。
	float flutter_a = sin(TIME * flutter_speed + phase * 3.0)
		+ 0.45 * sin(TIME * flutter_speed * 1.73 + phase * 1.4 + world_xz.x * 0.35 + world_xz.y * 0.27);
	vec2 wind_cross = vec2(-wind_dir.y, wind_dir.x);
	wind_world += wind_cross * flutter_a * flutter_strength * wind_strength * wind_gain;
	wind_world += wind_dir * sin(TIME * flutter_speed + phase) * flutter_strength * wind_strength * wind_gain;

	vec3 wind_model = world_to_model(
		vec3(wind_world.x, -0.18 * length(wind_world), wind_world.y),
		cam_right, cam_up, cam_back
	);
	VERTEX += wind_model * bend;

	// 推草：贴车/贴玩家处倒伏，外缘平滑收住；根部不动（高度平方加权）。
	vec3 push_world = push_offset(car_push_a.xyz, car_push_a.w, car_push_strength.x, world_xz)
		+ push_offset(car_push_b.xyz, car_push_b.w, car_push_strength.y, world_xz)
		+ push_offset(player_position, player_push_radius, player_push_strength, world_xz);
	VERTEX += world_to_model(push_world, cam_right, cam_up, cam_back) * bend;

	// 湿草轻微贴伏下垂，不是整体缩放；颜色变化在 fragment 里做。
	float wet = clamp(wetness, 0.0, 1.0);
	VERTEX.y -= wet * 0.10 * bend;
	VERTEX.x += wet * 0.16 * bend;

	// 距离与近景层的可见度。近景高密度层用 near_radius 淡出，远景层一直铺到 fade_end。
	v_height = height;
	v_color = COLOR.rgb;
	v_fade = 1.0 - smoothstep(fade_start, fade_end, dist);
	v_layer_fade = INSTANCE_CUSTOM.w > 0.5
		? 1.0 - smoothstep(near_radius - near_blend, near_radius + near_blend, dist)
		: 1.0;
	v_variation = 1.0 + variation_strength * (patch.r * 2.0 - 1.0);
	v_dry = smoothstep(0.58, 0.92, patch.a);
	v_tip_random = INSTANCE_CUSTOM.y;

	// 已被距离/近景层淡出的株直接塌缩成零面积三角形：不开片元、不写深度。
	// 这比只把 ALPHA 设 0 更省，尤其能挡住块粒度造成的“近景圈外空转草”。
	if (v_layer_fade <= 0.001 || v_fade <= 0.001) {
		VERTEX = vec3(0.0);
	}
}

void fragment() {
	vec4 tex = texture(grass_atlas, v_uv);
	float height = clamp(v_height, 0.0, 1.0);

	// 远景淡出不用均匀 alpha：相机贴地时 fade 带会被压缩成一条横线，按屏幕像素
	// 散列逐个剔除会把边界化成颗粒。LOD 不在这里按距离做（见 grass_fx.gd 的块级
	// 保守 LOD），这里只负责草叶自身的可见度。
	float dither = fract(sin(dot(floor(FRAGCOORD.xy), vec2(12.9898, 78.233))) * 43758.5453);
	float dissolve = clamp((v_fade - dither) * 6.0 + 0.5, 0.0, 1.0);
	float coverage = tex.a * v_fade * v_layer_fade * dissolve;

	vec3 base = tex.rgb * tint.rgb * ground_tint.rgb * v_color * v_variation;
	vec3 grad = mix(root_tint.rgb, tip_tint.rgb, smoothstep(0.0, 1.0, height));
	vec3 color = base * mix(vec3(1.0), grad, gradient_strength);
	// 根部假 AO：根部最暗，向草尖平滑回到 1；不额外读 AO 贴图。
	color *= 1.0 - root_ao_strength * (1.0 - height) * (1.0 - height);
	// 地面枯草斑（来自风场贴图 A） + 草尖按实例随机褪色（custom.y），都混到同一
	// 枯草棕，避免出现第三种“荧光黄”。
	float dry_ground = v_dry * dry_strength;
	float dry_tip = smoothstep(0.62, 1.0, v_tip_random) * smoothstep(0.25, 1.0, height) * tip_fade_strength;
	color = mix(color, tip_fade_color.rgb * (0.7 + 0.3 * v_variation), clamp(dry_ground + dry_tip, 0.0, 1.0));

	// 不完全去饱和，保留一点色相但让明度主导，避免荧光绿。
	float luma = dot(color, vec3(0.299, 0.587, 0.114));
	color = mix(vec3(luma), color, 0.72);
	// 湿草：变暗、去饱和、微偏冷；不提高粗糙度/高光，保持 ROUGH 类。
	float wet = clamp(wetness, 0.0, 1.0);
	color = mix(color, vec3(luma * 0.86, luma * 0.94, luma * 1.04), wet * 0.30);
	color *= (1.0 - 0.16 * wet);
	ALBEDO = color;

	// A2C 外壳（Forward+/Mobile）：用覆盖率柔和抗锯齿；低端/兼容外壳（GRASS_ALPHA_SCISSOR）
	// 改成不依赖 MSAA 的硬裁剪，避免在无 MSAA 设备上整张卡片变成不透明矩形。
#ifdef GRASS_ALPHA_SCISSOR
	if (coverage < 0.5) {
		discard;
	}
#else
	ALPHA = coverage;
#endif

	// 草叶不是薄平面：世界 up 当受光法线，再和卡片法线柔和混合；BACKLIGHT 给透光，
	// 这样背面和逆光不会纯黑。
	vec3 up_view = normalize((VIEW_MATRIX * vec4(0.0, 1.0, 0.0, 0.0)).xyz);
	NORMAL = normalize(mix(up_view, NORMAL, 0.25));
	BACKLIGHT = tex.rgb * v_color * vec3(0.08, 0.13, 0.04);
	ROUGHNESS = 1.0;
	SPECULAR = 0.03;
}
