extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## 复古（Retro）风格：琥珀单色、计时塔在右、轮胎在左、速度在底部中央。
## 颜色用 `modulate` 整体压成暖色，版式仍是同一套部件。

func _ready() -> void:
	super()
	modulate = Color(1.0, 0.86, 0.60)


func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	_radar.visible = false
	_status.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_tyres, 28.0, 168.0, 336.0, 196.0)
	_place(_tower, right, 24.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_splits, right, 34.0 + float(mini(6, maxi(1, _rows()))) * 38.0, 336.0, 52.0)
	_place(_speed, centre - 320.0, 832.0, 640.0, 224.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
