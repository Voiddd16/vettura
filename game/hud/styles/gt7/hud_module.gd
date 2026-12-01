extends Control
## GT7 HUD 模块基类：每帧重绘，尺寸随 2160 参考高度缩放。

const RaceHudState := preload("res://game/hud/styles/gt7/race_hud_state.gd")

var state: RaceHudState
## 参考像素 → 屏幕像素的倍率（屏幕高 / 2160）。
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


## 参考像素矩形 → 本地像素矩形。
func rect(x: float, y: float, w: float, h: float) -> Rect2:
	return Rect2(x * s, y * s, w * s, h * s)
