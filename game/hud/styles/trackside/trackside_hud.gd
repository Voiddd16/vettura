extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## 赛道边（Trackside）风格：计时塔与分段是主角，速度缩到右下，轮胎在右上；
## 雷达、状态墙和输入轨迹收起，像赛道边计时屏。

func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var bottom := 1080.0
	_radar.visible = false
	_status.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_tower, 28.0, 158.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_splits, 28.0, 168.0 + float(mini(6, maxi(1, _rows()))) * 38.0, 336.0, 52.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_speed, right - 300.0, bottom - 248.0, 640.0, 224.0)
	_place(_flags, ref_width * 0.5 - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, ref_width * 0.5 - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, ref_width * 0.5 - 180.0, 250.0, 360.0, 140.0)
	_place(_results, ref_width * 0.5 - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
