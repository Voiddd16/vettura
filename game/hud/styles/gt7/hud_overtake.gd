extends "res://game/hud/styles/gt7/hud_module.gd"
## 超车弹窗：车辆预览 + 品牌/车型，从右侧滑入，4 秒后淡出。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const POPUP_W := 638.0
const POPUP_H := 378.0
const CAR_W := 490.0
const CAR_H := 276.0
const BG_Y := 236.0
const BG_H := 142.0

var _bg: Texture2D


func _ready() -> void:
	super()
	_bg = Gt7Theme.tex("overtake/background.png")


func _draw() -> void:
	if state == null or state.overtake.is_empty():
		return
	var data := state.overtake
	var total := float(data.get("total", 4.0))
	var timer := float(data.get("timer", 0.0))
	var elapsed := total - timer
	var alpha := 1.0
	if elapsed < 0.5:
		alpha = elapsed / 0.5
	elif timer < 0.5:
		alpha = timer / 0.5
	alpha = clampf(alpha, 0.0, 1.0)

	var bg_alpha := clampf(elapsed / 0.25, 0.0, 1.0)
	var slide := _out_sine(clampf(elapsed / 0.3, 0.0, 1.0))
	var bg_x := lerpf(80.0, 0.0, slide)
	Gt7Theme.image(self, _bg, rect(bg_x, BG_Y, POPUP_W, BG_H),
			Color(0, 0, 0, 0.4 * bg_alpha))

	var car_alpha := clampf(elapsed / 0.25, 0.0, 1.0)
	var car_y := BG_Y - BG_H + lerpf(50.0, 0.0, _out_sine(clampf(elapsed / 0.32, 0.0, 1.0)))
	var texture: Texture2D = data.get("texture")
	if texture != null:
		var car_rect := rect((POPUP_W - CAR_W) * 0.5, car_y - 40.0, CAR_W, CAR_H)
		Gt7Theme.image(self, texture, car_rect, Color(1, 1, 1, car_alpha))

	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)
	var font_medium := Gt7Theme.font(Gt7Theme.MEDIUM)
	var brand_alpha := clampf((elapsed - 0.15) / 0.4, 0.0, 1.0)
	var model_alpha := clampf((elapsed - 0.25) / 0.45, 0.0, 1.0)
	Gt7Theme.text_in(self, font_regular, String(data.get("brand", "")),
			rect(25.0, 286.0, 592.0, 30.0), 28 * s, Color(1, 1, 1, brand_alpha * alpha))
	Gt7Theme.text_in(self, font_medium, String(data.get("model", "")),
			rect(25.0, 331.0, 592.0, 32.0), 32 * s, Color(1, 1, 1, model_alpha * alpha))


func _out_sine(t: float) -> float:
	return sin(t * PI * 0.5)