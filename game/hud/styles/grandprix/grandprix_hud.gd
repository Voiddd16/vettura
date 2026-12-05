extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## 大奖赛（Grand Prix）风格：计时塔 + 轮胎 + 底部大速度，去掉雷达和状态墙，
## 接近转播/开轮式座舱的视线布局。

func _layout_desktop() -> void:
	super()
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	_splits.visible = false
	_status.visible = false
	_radar.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_place(_header, 28.0, 24.0, 336.0, 76.0)
	_place(_delta, 28.0, 108.0, 336.0, 42.0)
	_place(_tower, 28.0, 158.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_speed, centre - 340.0, 800.0, 680.0, 240.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
