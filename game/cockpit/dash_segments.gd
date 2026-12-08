extends RefCounted
## 七段数码管的 CPU 端绘制：把读数画进一张小贴图，供座舱数码屏使用。
##
## 为什么不用 `SubViewport`：全项目目前没有任何 RTT（后视镜才是第一处，见
## `docs/roadmap.md` §12），仪表不该为了一块 64×32 的数字屏开一条渲染通道。
## 这里直接在 `PackedByteArray` 上画像素，只在**读数变化**时重画，再用
## `ImageTexture.update()` 上传——一张小贴图的开销远小于一次额外场景提交。
##
## 段位布局（a 顶横、g 中横、d 底横、f 左上、b 右上、e 左下、c 右下）：
##
## ```
##  --a--
## |     |
## f     b
## |     |
##  --g--
## |     |
## e     c
## |     |
##  --d--
## ```

## 位掩码：a=1 b=2 c=4 d=8 e=16 f=32 g=64。
const MASKS := {
	"0": 63, "1": 6, "2": 91, "3": 79, "4": 102,
	"5": 109, "6": 125, "7": 7, "8": 127, "9": 111,
	"-": 64, " ": 0,
	# 七段画不出完整字母，只取形似的：小写 n = c e g，r = e g，
	# 空挡/倒挡是座舱里唯一会出现的字母。
	"n": 84, "N": 84, "r": 80, "R": 80,
}

## 字符格子之间的间隙（像素）。
const CELL_GAP := 2
## 段与格子边缘的留白（像素）。
const CELL_PAD := 1
## 段的粗细占格子短边的比例（0..1）。
const THICKNESS := 0.16

var texture: ImageTexture
## 贴图宽高（像素），按字符数与格子尺寸算出。
var width := 0
var height := 0

var _image: Image
var _data: PackedByteArray
var _cells := 0
var _cell_w := 0
var _cell_h := 0
var _last_text := ""
var _background := Color(0.0, 0.0, 0.0, 0.0)


## 建立贴图。`cells` = 字符数，`cell_w`/`cell_h` = 单个字符格子的像素尺寸。
func setup(cells: int, cell_w: int, cell_h: int, background: Color = Color(0, 0, 0, 0)) -> void:
	_cells = maxi(cells, 1)
	_cell_w = maxi(cell_w, 8)
	_cell_h = maxi(cell_h, 8)
	_background = background
	width = _cells * _cell_w + (_cells + 1) * CELL_GAP
	height = _cell_h + 2 * CELL_GAP
	_data = PackedByteArray()
	_data.resize(width * height * 4)
	_image = Image.create_from_data(width, height, false, Image.FORMAT_RGBA8, _data)
	texture = ImageTexture.create_from_image(_image)
	_last_text = ""
	_clear()


## 当前显示的文本（用于判断是否需要重画）。
func current_text() -> String:
	return _last_text


## 显示 `text`：右对齐进 `cells` 个格子，超出部分截断。
##
## 文本与上次相同、或颜色没变时直接返回——座舱读数多数时间是不变的
## （挡位、圈数），这一步把绝大多数帧的绘制都省掉。
func draw(text: String, color: Color) -> void:
	var padded := text
	if padded.length() > _cells:
		padded = padded.substr(padded.length() - _cells, _cells)
	var key := padded + "|" + color.to_html()
	if key == _last_text:
		return
	_last_text = key
	_clear()
	for index in padded.length():
		var mask: int = int(MASKS.get(padded[index], 0))
		if mask == 0:
			continue
		_draw_cell(index, mask, color)
	_image.set_data(width, height, false, Image.FORMAT_RGBA8, _data)
	texture.update(_image)


## 清成背景色。
func _clear() -> void:
	var bg := _background
	for i in range(0, _data.size(), 4):
		_data[i] = int(bg.r * 255.0)
		_data[i + 1] = int(bg.g * 255.0)
		_data[i + 2] = int(bg.b * 255.0)
		_data[i + 3] = int(bg.a * 255.0)


## 在第 `index` 个格子里按掩码画七段。
func _draw_cell(index: int, mask: int, color: Color) -> void:
	var x0 := CELL_GAP + index * (_cell_w + CELL_GAP)
	var y0 := CELL_GAP
	var pad := CELL_PAD
	var thick := maxi(int(round(minf(_cell_w, _cell_h) * THICKNESS)), 1)
	var left := x0 + pad
	var right := x0 + _cell_w - pad - 1
	var top := y0 + pad
	var bottom := y0 + _cell_h - pad - 1
	var middle := (top + bottom) / 2
	# 横段略短于满宽，两端各缩一个粗细，免得与竖段糊成一个实心块。
	var h_inset := thick
	if mask & 1:
		_rect(left + h_inset, top, right - h_inset, top + thick - 1, color)
	if mask & 64:
		_rect(left + h_inset, middle, right - h_inset, middle + thick - 1, color)
	if mask & 8:
		_rect(left + h_inset, bottom - thick + 1, right - h_inset, bottom, color)
	if mask & 32:
		_rect(left, top + h_inset, left + thick - 1, middle - 1, color)
	if mask & 2:
		_rect(right - thick + 1, top + h_inset, right, middle - 1, color)
	if mask & 16:
		_rect(left, middle + thick, left + thick - 1, bottom - h_inset, color)
	if mask & 4:
		_rect(right - thick + 1, middle + thick, right, bottom - h_inset, color)


## 填一个实心矩形（坐标含两端，越界自动夹住）。
func _rect(x_from: int, y_from: int, x_to: int, y_to: int, color: Color) -> void:
	var x_start := maxi(x_from, 0)
	var y_start := maxi(y_from, 0)
	var x_end := mini(x_to, width - 1)
	var y_end := mini(y_to, height - 1)
	if x_start > x_end or y_start > y_end:
		return
	var r := int(color.r * 255.0)
	var g := int(color.g * 255.0)
	var b := int(color.b * 255.0)
	var a := int(color.a * 255.0)
	for y in range(y_start, y_end + 1):
		var row := y * width * 4
		for x in range(x_start, x_end + 1):
			var offset := row + x * 4
			_data[offset] = r
			_data[offset + 1] = g
			_data[offset + 2] = b
			_data[offset + 3] = a
