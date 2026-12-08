extends RefCounted
## 把读数直接画进车模原生 LCD 贴图（`cockpit_LCD` / `cockpit_buttons.dds`）。
##
## **为什么不生成独立屏幕**：`docs/roadmap.md` §12 的"数码屏"在保时捷这类车模上
## 是 `cockpit_LCD` 一块四边形 + 一张烘焙好的 DDS——`79`、`0.4`、`MAP 1` 这些
## 数字就是原生字体。另造 Quad 贴七段数码管会浮在屏幕上方、字体也不对，
## 一眼假。这里改成**改写原生贴图本身**：数字和框线标签在同一张图上，
## 用同一套无衬线白字。
##
## 贴图是 1024×1024 DXT5 压缩的，运行时 `decompress()` 成可写 Image，
## 只在读数变化时对几个数字小矩形重画，再**重建** `ImageTexture` 并重新挂
## override 材质（`update()` 对 DDS 解出的图不刷新 GPU 侧，实测无效）。
## 一台车一份材质/贴图副本（多车共用车模缓存，不能改共享资源）。

## 贴图像素坐标。屏幕数字是三块**居中的白字格**（原生 `0.00` / `79` / `0.4`
## 就在这三行），格子 x=240..294、每行高约 40。数字高度 24、宽约 14 的窄体。
## 每个区域 `{key: telemetry 键, rect: [x, y, w, h], digits: 位数}`。
## 坐标来自 `cockpit_buttons.dds` 的像素标定（见 `docs/roadmap.md` §12）。
const FIELDS := [
	{"key": "speed_kmh", "rect": [240, 126, 54, 28], "digits": 3},    # 原 0.00（Oil temp 行）
	{"key": "gear", "rect": [240, 176, 54, 28], "digits": 2},          # 原 79（Water temp 行）
	{"key": "coolant_c", "rect": [240, 223, 54, 28], "digits": 3},     # 原 0.4（Water press 行）
]

## 贴图最短重画间隔（秒）。车速是整数、跑动时每秒变 10 多次，逐帧重建
## 1024² RGBA8（4 MB）+ 重挂 3 个网格材质会明显拖帧，还会漏 Texture RID。
const REDRAW_INTERVAL := 0.1

## 字形图集：12 格（0-9 + R/N），每格 18×26，**不透明黑底白字**。
## 注意不能用透明底：`Image.blit_rect` 会把透明像素的 alpha 一起贴上去，
## 那块区域在 opaque 材质里变成透明/黑掉，数字就"消失"了。
const GLYPH_PATH := "res://game/cockpit/lcd_glyphs.png"
const GLYPH_CHARS := "0123456789RN"
const GLYPH_W := 18
const GLYPH_H := 26
## 数字格的底色（原生是纯黑）。
const BACKGROUND := Color(0, 0, 0, 1)

var enabled := false
## 实际改写的贴图（供冒烟检查）。
var texture: ImageTexture

var _image: Image
var _work: Image
var _glyphs: Image
## 被改写贴图的网格与材质副本。更新时重新挂材质以强制刷新。
var _screen_meshes: Array[MeshInstance3D] = []
var _materials: Array[StandardMaterial3D] = []
var _last_values: Dictionary = {}
## 上次重画贴图以来的累计时间：读数每帧都可能变，但 1024² 贴图重建+重挂
## 材质很贵，限制到 `REDRAW_INTERVAL` 一次。
var _redraw_clock := 0.0


## 在 `model_root` 下找 `cockpit_LCD` 网格，复制它的材质与贴图以便安全改写。
func setup(model_root: Node3D) -> void:
	enabled = false
	if model_root == null:
		return
	var lcd: MeshInstance3D = null
	# 先找到 cockpit_LCD，拿到它的贴图对象实例 ID。
	for child in model_root.find_children("*", "MeshInstance3D", true, false):
		var mesh := child as MeshInstance3D
		if mesh != null and String(mesh.get_name()).to_upper() == "COCKPIT_LCD":
			lcd = mesh
			break
	if lcd == null or lcd.mesh == null:
		return
	var source := lcd.mesh.surface_get_material(0) as StandardMaterial3D
	if source == null or source.albedo_texture == null:
		return
	var source_tex := source.albedo_texture
	var tex_id := source_tex.get_instance_id()
	# 覆盖所有用同一个贴图对象的网格（cockpit_buttons / __lr / LCD 都共享）。
	# 按实例 ID 过滤，不会误伤别的 1024² 贴图。
	var screen_meshes: Array[MeshInstance3D] = []
	for child in model_root.find_children("*", "MeshInstance3D", true, false):
		var mesh := child as MeshInstance3D
		if mesh == null or mesh.mesh == null or mesh.mesh.get_surface_count() == 0:
			continue
		var mat := mesh.mesh.surface_get_material(0) as StandardMaterial3D
		if mat != null and mat.albedo_texture != null and mat.albedo_texture.get_instance_id() == tex_id:
			screen_meshes.append(mesh)
	var source_image := source.albedo_texture.get_image()
	if source_image == null:
		return
	_image = source_image.duplicate()
	if _image.is_compressed():
		_image.decompress()
	if _image.get_width() != 1024 or _image.get_height() != 1024:
		return
	# DDS 解出的图**带 mip 链**。`ImageTexture.create_from_image` 对带 mip 的
	# 图会创建异常（实测 GPU 侧不显示新内容）；先清掉 mip 再复制。
	if _image.has_mipmaps():
		_image.clear_mipmaps()
	_work = _image.duplicate()
	texture = ImageTexture.create_from_image(_work)
	for mesh in screen_meshes:
		var m := mesh.mesh.surface_get_material(0).duplicate() as StandardMaterial3D
		m.albedo_texture = texture
		mesh.set_surface_override_material(0, m)
		_screen_meshes.append(mesh)
		_materials.append(m)
	# res:// 在工程里就是真实文件路径；导出的 PCK 里也能用 ProjectSettings 解析。
	if not FileAccess.file_exists(GLYPH_PATH):
		return
	_glyphs = Image.load_from_file(ProjectSettings.globalize_path(GLYPH_PATH))
	if _glyphs == null or _glyphs.get_width() < GLYPH_W * GLYPH_CHARS.length():
		return
	# `blit_rect` 要求源/目标格式一致：DDS 解出多为 RGB8，PNG 是 RGBA8，
	# 统一转成目标格式后再贴。
	if _glyphs.get_format() != _work.get_format():
		_glyphs.convert(_work.get_format())
	enabled = true


## 根据遥测重画数字。`changed` 为真时贴图已更新。
func update(delta: float, telemetry: Dictionary) -> bool:
	if not enabled:
		return false
	_redraw_clock += delta
	var values := {}
	for field in FIELDS:
		values[String(field["key"])] = _format(String(field["key"]), telemetry)
	if values == _last_values:
		return false
	# 读数变了，但还没到重画间隔：留着下一帧再画（`_last_values` 先不更新，
	# 否则这次变化会被永久丢掉）。
	if _redraw_clock < REDRAW_INTERVAL:
		return false
	_redraw_clock = 0.0
	_last_values = values
	_work.copy_from(_image)
	for field in FIELDS:
		var key := String(field["key"])
		_stamp(str(values[key]), field["rect"], int(field["digits"]))
	# `ImageTexture.update()` 对从 DDS 解出的图像不刷新 GPU 侧（实测 get_image
	# 始终返回旧像素）；改材质属性也不会触发重传。这里重建贴图，并**重新挂
	# override 材质**——只有 `set_surface_override_material` 会强制刷新。
	texture = ImageTexture.create_from_image(_work)
	for index in _materials.size():
		_materials[index].albedo_texture = texture
		_screen_meshes[index].set_surface_override_material(0, _materials[index])
	return true


## 读数 → 文本。空值留白，不画"0"误导。
func _format(key: String, telemetry: Dictionary) -> String:
	match key:
		"coolant_c":
			var value := float(telemetry.get("coolant_c", 0.0))
			return "" if value <= 0.0 else str(int(round(value)))
		"gear":
			var gear := int(telemetry.get("gear", 0))
			if gear < 0:
				return "R"
			if gear == 0:
				return "N"
			return str(gear)
		"speed_kmh":
			return str(int(round(absf(float(telemetry.get("speed_kmh", 0.0))))))
	return ""


## 在贴图的数字格里画黑底 + 原生风格白字（按字形图集 blit，居中）。
func _stamp(text: String, rect: Array, digits: int) -> void:
	var x := int(rect[0])
	var y := int(rect[1])
	var w := int(rect[2])
	var h := int(rect[3])
	_work.fill_rect(Rect2i(x, y, w, h), BACKGROUND)
	if text.is_empty() or _glyphs == null:
		return
	# 只保留能画的字符（数字 / R / N）。
	var shown := ""
	for index in text.length():
		var ch := text[index]
		if GLYPH_CHARS.contains(ch):
			shown += ch
	# 超长保留**末** N 位：车速 1234 显示 "234" 比 "123" 更接近真实值。
	if shown.length() > digits:
		shown = shown.substr(shown.length() - digits)
	if shown.is_empty():
		return
	# 居中：原生三个数字格都是居中对齐。
	var total_w := shown.length() * GLYPH_W
	var px := x + (w - total_w) / 2
	var py := y + (h - GLYPH_H) / 2
	for index in shown.length():
		var digit := GLYPH_CHARS.find(shown[index])
		if digit < 0:
			continue
		var src := Rect2i(digit * GLYPH_W, 0, GLYPH_W, GLYPH_H)
		var dst := Vector2i(px + index * GLYPH_W, py)
		# 图集是不透明黑底白字，整块 blit：黑底融入区域，白字露出来。
		_work.blit_rect(_glyphs, src, dst)


## 冒烟用：读回某个数字区的像素，确认确实被改写过。
func pixel_at(x: int, y: int) -> Color:
	return _work.get_pixel(x, y)
