extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## Racing Line 风格：只看走线与身边战斗——h2h、delta、速度、轮胎。

const H2H := preload("res://game/hud/styles/telemetry/tm_h2h.gd")

var _h2h


func _build() -> void:
	super()
	_h2h = _add(H2H, "HeadToHead")


func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	_tower.visible = false
	_splits.visible = false
	_status.visible = false
	_radar.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_h2h, 28.0, 170.0, 380.0, 210.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_speed, centre - 320.0, 832.0, 640.0, 224.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)
