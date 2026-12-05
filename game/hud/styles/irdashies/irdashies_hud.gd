extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## iRacing（irDashies）风格：右侧计时塔、左下输入轨迹、右下速度、左上轮胎。

func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var bottom := 1080.0
	_radar.visible = false
	_splits.visible = false
	_status.visible = false
	_feed.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_tyres, 28.0, 168.0, 336.0, 196.0)
	_place(_tower, right, 24.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_speed, ref_width - 668.0, bottom - 248.0, 640.0, 224.0)
	_place(_pedals, 28.0, bottom - 188.0, 420.0, 164.0)
	_place(_flags, ref_width * 0.5 - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, ref_width * 0.5 - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, ref_width * 0.5 - 180.0, 250.0, 360.0, 140.0)
	_place(_results, ref_width * 0.5 - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
