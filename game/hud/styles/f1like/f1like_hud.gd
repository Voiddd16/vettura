extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## F1 风格：计时塔 + 下三分之一 + 速度，去掉雷达与状态墙。

const Card := preload("res://game/hud/styles/telemetry/tm_broadcast.gd")

var _card


func _build() -> void:
	super()
	_card = _add(Card, "BroadcastCard")


func _layout_desktop() -> void:
	super()
	var left := 28.0
	var right := ref_width - 28.0 - 336.0
	var centre := ref_width * 0.5
	_splits.visible = false
	_status.visible = false
	_radar.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_card.visible = true
	_place(_header, left, 24.0, 336.0, 76.0)
	_place(_delta, left, 108.0, 336.0, 42.0)
	_place(_tower, left, 158.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_speed, ref_width - 668.0, 832.0, 640.0, 224.0)
	_place(_card, left, 924.0, 700.0, 120.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
