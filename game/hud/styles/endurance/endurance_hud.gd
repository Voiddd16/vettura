extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## 耐力（Endurance）风格：速度/挡位占据画面中心，计时和轮胎退到边角。

func _ready() -> void:
	super()
	modulate = Color(0.88, 0.95, 1.0)


func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	_tower.visible = false
	_splits.visible = false
	_radar.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_status, right, 258.0, 336.0, 268.0)
	_place(_speed, centre - 360.0, 740.0, 720.0, 252.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)
