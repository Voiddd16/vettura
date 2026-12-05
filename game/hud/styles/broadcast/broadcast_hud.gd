extends "res://game/hud/styles/telemetry/telemetry_hud.gd"
## 转播（Broadcast）风格：电视字幕式的下三分之一、左侧计时塔、右上轮胎、右下雷达。
## 与遥测风格共用全部部件，只换排版与信息取舍。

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
	var bottom := 1080.0
	_splits.visible = false
	_status.visible = false
	_feed.visible = false
	_pedals.visible = false
	_lapcard.visible = false
	_toast.visible = false
	_card.visible = true
	_place(_header, left, 24.0, 336.0, 76.0)
	_place(_delta, left, 108.0, 336.0, 42.0)
	_place(_tower, left, 158.0, 336.0, 26.0 + float(mini(6, maxi(1, _rows()))) * 38.0)
	_place(_tyres, right, 54.0, 336.0, 196.0)
	_place(_radar, right, 268.0, 336.0, 336.0)
	_place(_speed, ref_width - 668.0, bottom - 248.0, 640.0, 224.0)
	_place(_card, left, bottom - 156.0, 700.0, 120.0)
	_place(_flags, centre - 360.0, 96.0, 720.0, 28.0)
	_place(_banner, centre - 360.0, 130.0, 720.0, 40.0)
	_place(_lights, centre - 180.0, 250.0, 360.0, 140.0)
	_place(_results, centre - 320.0, 300.0, 640.0, 420.0)


func _rows() -> int:
	return 6 if state == null else clampi(state.cars.size(), 1, 6)
