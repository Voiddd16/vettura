extends Node
## 手机 HUD 布局冒烟：手机走紧凑布局、桌面/平板保持原布局。
##
## ```bash
## godot --headless --path . res://game/hud_mobile_smoke.tscn
## ```
##
## 守三件事：
## 1. 手机布局只留紧凑信息板与事件条，桌面那些小字面板必须收起；
## 2. 信息板要给底部转向滑杆/踏板留出位置（否则又压在一起，等于没优化）；
## 3. 子风格重写的是 `_layout_desktop()` 而不是 `_layout()`——重写错层会让手机
##    布局整段被跳过，而这个错误在桌面上完全看不出来。
##
## 不用真实世界状态：布局只依赖画布尺寸，`state == null` 时模块不画东西，
## 但矩形与可见性照样成立。

## 逻辑画布尺寸：16:9 手机横屏在 1280×720 + expand 拉伸下就是这个结果。
const CANVAS := Vector2(1600, 720)
## 竖屏（1280×720 基准 + expand 之后画布会变成 1280×2275 这种比例）。
const CANVAS_PORTRAIT := Vector2(1280, 2275)
## 底部触屏滑杆占的实际高度（`drive.gd::_build_touch_steering`：96 + 24 边距）。
const BOTTOM_RESERVE := 120.0

var _ok := true


func _ready() -> void:
	TranslationServer.set_locale("zh_CN")
	# 覆盖全部 14 个遥测家族风格：它们都重写了 `_layout_desktop()`，只测一两个
	# 的话，漏改的那个风格会在手机上露出一整面桌面面板。
	for id in ["telemetry", "broadcast", "retro", "endurance", "irdashies", "h2h",
			"blocks", "grandprix", "trackside", "racevision", "pitwall", "blade",
			"f1like", "racingline"]:
		await _check_family(id, CANVAS)
	# 竖屏：信息板宽度固定，必须按宽度反推缩放，否则会横向溢出。
	await _check_family("telemetry", CANVAS_PORTRAIT)
	await _check_scale()

	OS.set_environment("VETTURA_HUD_MOBILE", "")
	OS.set_environment("VETTURA_FORCE_TOUCH", "")

	if _ok:
		print("[hud-mobile-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[hud-mobile-smoke] FAIL")
		get_tree().quit(1)


func _check_family(id: String, canvas: Vector2) -> void:
	var hud := _make(id, canvas)
	OS.set_environment("VETTURA_HUD_MOBILE", "1")
	OS.set_environment("VETTURA_FORCE_TOUCH", "")
	hud.call("_layout")

	_expect(bool(hud.get("phone")), "%s：手机布局未生效" % id)
	var cluster: Control = hud.get_node_or_null("PhoneCluster")
	_expect(cluster != null and cluster.visible, "%s：紧凑信息板应可见" % id)

	# 桌面常驻面板在手机上必须收起；事件条（旗语/赛会/倒计时/成绩）保留。
	for node_name in ["SessionHeader", "DeltaBar", "TimingTower", "Splits", "TyreWidget",
			"StatusMfd", "ProximityRadar", "SpeedCluster", "InputTrace", "LapSummary",
			"RaceFeed", "BroadcastCard", "HeadToHead"]:
		var node: Control = hud.get_node_or_null(node_name)
		if node != null:
			_expect(not node.visible, "%s：%s 在手机上应隐藏" % [id, node_name])
	for node_name in ["FlagStrip", "RaceControlBanner", "PositionToast", "StartLights",
			"Classification"]:
		var node: Control = hud.get_node_or_null(node_name)
		if node != null:
			_expect(node.visible, "%s：%s 是事件类模块，手机上也必须显示" % [id, node_name])

	var rect := cluster.get_rect()
	var label := "%s@%dx%d" % [id, canvas.x, canvas.y]
	_expect(rect.position.x >= -0.5 and rect.end.x <= canvas.x + 0.5,
			"%s：信息板横向越界 %s" % [label, rect])
	_expect(rect.position.y >= -0.5 and rect.end.y <= canvas.y + 0.5,
			"%s：信息板纵向越界 %s" % [label, rect])
	var gap := canvas.y - rect.end.y
	_expect(gap >= BOTTOM_RESERVE, "%s：信息板压到底部滑杆（只留 %.0f px）" % [label, gap])
	_expect(rect.size.x >= canvas.x * 0.28, "%s：信息板太窄，手机上看不清（%.0f px）"
			% [label, rect.size.x])

	# 切回桌面布局：信息板隐藏、桌面面板回来。
	OS.set_environment("VETTURA_HUD_MOBILE", "0")
	hud.call("_layout")
	_expect(not bool(hud.get("phone")), "%s：强制桌面时应关闭手机布局" % id)
	_expect(not cluster.visible, "%s：桌面布局下信息板应隐藏" % id)
	var tyres: Control = hud.get_node_or_null("TyreWidget")
	if tyres != null:
		_expect(tyres.visible, "%s：桌面布局应显示轮胎面板" % id)
	hud.queue_free()


## 同一画布：手机基准 900 比桌面 1080 小，所以模块必须整体更大。
func _check_scale() -> void:
	var hud := _make("telemetry", CANVAS)
	OS.set_environment("VETTURA_HUD_MOBILE", "1")
	hud.call("_layout")
	var phone_scale := float(hud.get("s"))
	OS.set_environment("VETTURA_HUD_MOBILE", "0")
	hud.call("_layout")
	var desktop_scale := float(hud.get("s"))
	_expect(phone_scale > desktop_scale + 0.05,
			"手机布局应放大一档（手机 %.3f / 桌面 %.3f）" % [phone_scale, desktop_scale])
	hud.queue_free()


func _make(id: String, canvas: Vector2) -> Control:
	var script := load("res://game/hud/styles/%s/%s_hud.gd" % [id, id]) as Script
	var hud: Control = script.new()
	add_child(hud)
	# 固定尺寸，避免依赖无头窗口的默认大小（布局只看 `_canvas_size()`）。
	hud.set_anchors_preset(Control.PRESET_TOP_LEFT)
	hud.position = Vector2.ZERO
	hud.size = canvas
	return hud


func _expect(condition: bool, message: String) -> void:
	if condition:
		return
	_ok = false
	push_error("[hud-mobile-smoke] " + message)
	print("[hud-mobile-smoke] FAIL " + message)
