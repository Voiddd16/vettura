extends Control
## 遥测 HUD 模块基类。
##
## 布局在 1080p 设计坐标里做：根节点按屏幕高度给每个模块一个矩形，模块在
## `_paint()` 里用设计像素直接画，基类把整个画布变换成 `scale` 倍。

const Look := preload("res://game/hud/styles/telemetry/tm_theme.gd")
const RaceHudState := preload("res://game/hud/shared/race_state.gd")

var state: RaceHudState
var s := 1.0


func _ready() -> void:
	mouse_filter = Control.MOUSE_FILTER_IGNORE
	set_process(true)


func _process(_delta: float) -> void:
	if state != null:
		queue_redraw()


func apply_scale(scale_factor: float) -> void:
	s = scale_factor
	queue_redraw()


func _draw() -> void:
	if state == null:
		return
	draw_set_transform(Vector2.ZERO, 0.0, Vector2(s, s))
	_paint()


## 子类实现；坐标系是 1080p 设计像素。
func _paint() -> void:
	pass


## 设计像素 → 本地像素。
func rect(x: float, y: float, w: float, h: float) -> Rect2:
	return Rect2(x * s, y * s, w * s, h * s)
