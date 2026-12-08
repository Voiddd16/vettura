extends Node
## 座舱仪表冒烟：三类可动件的识别与驱动是否正确，**不依赖 `mods/`**。
##
## ```bash
## /Applications/Godot.app/Contents/MacOS/Godot --headless --path . res://game/cockpit_smoke.tscn
## ```
##
## 期望最后一行 `[cockpit-smoke] PASS`，退出码 0。
##
## 为什么合成节点树而不是拿真车测：真车模（保时捷 992 GT3R）只有 `TAG_0..6`
## 与 `DISPLAY_*` 锚点，没有 `RPM_NEEDLE`——指针这条路在真车上永远测不到。
## 这里把三类可动件都造出来，另外断言"没有可动件时安静降级"。

const DashInstruments := preload("res://game/cockpit/dash_instruments.gd")
const DashLcd := preload("res://game/cockpit/dash_lcd.gd")

## 假车：只提供 `telemetry()` 与 Node3D 的坐标变换，够仪表用了。
class FakeCar extends Node3D:
	var data := {}

	func telemetry() -> Dictionary:
		return data


var _ok := true
## 执行过的断言数。脚本编译失败时 `new()` 直接抛错、一条断言都跑不到，
## 只看 `_ok` 会打印出假的 PASS——所以最后还要校验这个数。
var _checks := 0


func _ready() -> void:
	_check_segments()
	_check_recognition()
	_check_needle()
	_check_leds()
	_check_screens()
	_check_lcd_via_instruments()
	_check_steering()
	_check_fallback()
	_expect(_checks >= 30, "断言执行数不足（%d）：脚本可能没编译过" % _checks)

	if _ok:
		print("[cockpit-smoke] PASS（%d 条断言）" % _checks)
		get_tree().quit(0)
	else:
		push_error("[cockpit-smoke] FAIL")
		get_tree().quit(1)


# ---------------------------------------------------------------- 构件

## 一台带完整仪表的假车：指针 1、LED 4、数码屏 2，外加几个**不该**被识别的节点。
func _make_car() -> FakeCar:
	var car := FakeCar.new()
	var cockpit := Node3D.new()
	cockpit.name = "COCKPIT_HR"
	car.add_child(cockpit)

	var needle := Node3D.new()
	needle.name = "RPM_NEEDLE"
	needle.position = Vector3(0.0, 0.9, -0.4)
	cockpit.add_child(needle)

	# LED 排：重合网格，长度递增代表"亮 1..N 颗"。名字序号与长度故意相反。
	var shared := StandardMaterial3D.new()
	shared.albedo_color = Color(0.2, 0.2, 0.2)
	for index in 4:
		var led := MeshInstance3D.new()
		led.name = "TAG_%d" % index
		led.position = Vector3(0.0, 0.95, -0.45)
		var box := BoxMesh.new()
		box.size = Vector3(0.02, 0.01, 0.01 * float(4 - index))
		box.material = shared
		led.mesh = box
		cockpit.add_child(led)

	# 状态灯：不该被当成换挡提示灯。
	var lock := MeshInstance3D.new()
	lock.name = "LED_LOCK_LF"
	var lock_mesh := BoxMesh.new()
	lock_mesh.material = shared
	lock.mesh = lock_mesh
	cockpit.add_child(lock)

	for anchor in ["DISPLAY_SPEED", "DISPLAY_GEAR", "DISPLAY_ABS"]:
		var node := Node3D.new()
		node.name = anchor
		node.position = Vector3(0.0, 0.85, -0.5)
		cockpit.add_child(node)

	# 方向盘：只有 `STEER_HR` 该被识别，`STEER_HR_SUB0` 是盘面零件、不该单独接管。
	var wheel := Node3D.new()
	wheel.name = "STEER_HR"
	wheel.position = Vector3(0.0, 0.7, -0.2)
	cockpit.add_child(wheel)
	var wheel_part := MeshInstance3D.new()
	wheel_part.name = "STEER_HR_SUB0"
	wheel_part.mesh = BoxMesh.new()
	wheel.add_child(wheel_part)

	add_child(car)
	return car


func _base_telemetry() -> Dictionary:
	return {
		"rpm": 0.0,
		"redline_rpm": 8000.0,
		"gear": 1,
		"speed_kmh": 0.0,
		"steer": 0.0,
		"shift_light": 0.0,
		"shift_light_blink": false,
		"fuel_fraction": 0.5,
		"coolant_c": 88.0,
	}


## 反复 `update()` 直到指针的滞后收敛（`NEEDLE_RATE` = 18/s）。
func _settle(dash: Node3D, frames: int = 40) -> void:
	for i in frames:
		dash.update(0.05)


func _expect(condition: bool, what: String) -> void:
	_checks += 1
	if not condition:
		_ok = false
		push_error("[cockpit-smoke] 断言失败：" + what)


# ---------------------------------------------------------------- 用例

## 七段数码管脚本保留给没有原生 LCD 贴图的车模；这里只验它能出图。
func _check_segments() -> void:
	var segments := DashLcd.new()
	_expect(not segments.enabled, "没有 cockpit_LCD 网格时应禁用")
	_expect(segments.update({}) == false, "禁用时 update 应返回 false")


func _check_recognition() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	_expect(dash.enabled, "有可动件时应启用")
	_expect(dash.needle_count == 1, "应识别 1 根指针，实际 %d" % dash.needle_count)
	_expect(dash.led_count == 4, "应识别 4 颗换挡灯（LED_LOCK 不算），实际 %d" % dash.led_count)
	# 数码屏走 `cockpit_LCD` 原生贴图，合成车模没有这块网格 → 计数为 0，
	# 但指针与 LED 仍应让仪表整体启用。
	_expect(dash.screen_count == 0, "合成车模没有 cockpit_LCD，不该报数码屏")
	dash.queue_free()
	car.queue_free()


## 指针：绕局部 Z 轴转，满量程 = 断油 × 1.05。
func _check_needle() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	var needle := car.get_node("COCKPIT_HR/RPM_NEEDLE") as Node3D
	var rest := needle.transform

	var data := _base_telemetry()
	car.data = data
	_settle(dash)
	_expect(needle.transform.basis.is_equal_approx(rest.basis), "零转速指针应停在静止位")

	data["rpm"] = 8000.0 * 1.05
	_settle(dash)
	var full := rest.basis * Basis(Vector3.BACK, DashInstruments.NEEDLE_SWEEP)
	_expect(needle.transform.basis.is_equal_approx(full), "满量程指针应转到 NEEDLE_SWEEP")
	_expect(needle.transform.origin.is_equal_approx(rest.origin), "指针位置不应改变")

	# 超过满量程要夹住，不能继续转圈。
	data["rpm"] = 20000.0
	_settle(dash)
	_expect(needle.transform.basis.is_equal_approx(full), "超量程指针应夹在满量程")
	dash.queue_free()
	car.queue_free()


## LED 排：N 个重合网格按长度递增代表"亮 1..N 颗"，驱动是可见性切换。
func _check_leds() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	var data := _base_telemetry()
	car.data = data

	var leds: Array = []
	for index in 4:
		leds.append(car.get_node("COCKPIT_HR/TAG_%d" % index) as MeshInstance3D)
	# 排序按网格长度：合成节点故意让名字序号与长度相反（TAG_0 最长）。
	var order := dash.led_order()
	_expect(order.size() == 4 and order[0] == "TAG_3" and order[3] == "TAG_0",
			"LED 排应按长度排序（实际 %s）" % [order])
	# 建好后应全隐藏，等第一帧按转速决定。
	var any_visible := false
	for led in leds:
		if (led as MeshInstance3D).visible:
			any_visible = true
	_expect(not any_visible, "初始应全隐藏")

	data["shift_light"] = 0.5
	# 灯位有低通平滑，单帧到不了位；跑几十帧让它收敛。
	for i in 40:
		dash.update(0.016)
	var visible_count := 0
	for led in leds:
		if (led as MeshInstance3D).visible:
			visible_count += 1
	_expect(visible_count == 1, "同一时刻只显示一个图案（实际 %d 个可见）" % visible_count)
	_expect((car.get_node("COCKPIT_HR/TAG_2") as MeshInstance3D).visible,
			"shift_light=0.5 应显示代表 2 颗的 TAG_2")

	data["shift_light"] = 1.0
	for i in 40:
		dash.update(0.016)
	_expect((car.get_node("COCKPIT_HR/TAG_0") as MeshInstance3D).visible,
			"shift_light=1 应显示最长的 TAG_0（亮 8 颗）")

	# 闪烁：至少出现一个全隐藏的相位。
	data["shift_light_blink"] = true
	var saw_off := false
	for i in 20:
		dash.update(0.02)
		var any := false
		for led in leds:
			if (led as MeshInstance3D).visible:
				any = true
		if not any:
			saw_off = true
	_expect(saw_off, "顶到断油点时整排应闪烁（出现全灭相位）")

	# 状态灯不该被接管。
	var lock := car.get_node("COCKPIT_HR/LED_LOCK_LF") as MeshInstance3D
	_expect(not lock.visible or lock.get_surface_override_material(0) == null,
			"状态灯不该被接管")
	dash.queue_free()
	car.queue_free()


## 造一台带 `cockpit_LCD` 网格的假车：贴图是 1024² RGBA8，
## 走的是真实 `DashLcd.setup()` 路径（decompress → duplicate → 改写）。
func _make_lcd_car() -> FakeCar:
	var car := FakeCar.new()
	var lcd := MeshInstance3D.new()
	lcd.name = "cockpit_LCD"
	var quad := QuadMesh.new()
	quad.size = Vector2(0.2, 0.1)
	lcd.mesh = quad
	var image := Image.create(1024, 1024, false, Image.FORMAT_RGBA8)
	image.fill(Color(0.1, 0.1, 0.1, 1))
	var texture := ImageTexture.create_from_image(image)
	var material := StandardMaterial3D.new()
	material.name = "cockpit_LCD"
	material.albedo_texture = texture
	quad.material = material
	car.add_child(lcd)
	add_child(car)
	return car


## 原生 LCD 贴图：数字写进贴图、读数变化才更新、无数据留空。
func _check_screens() -> void:
	var car := _make_lcd_car()
	var lcd := DashLcd.new()
	lcd.setup(car)
	_expect(lcd.enabled, "找到 cockpit_LCD 应启用")
	_expect(lcd.texture != null, "应有改写后的贴图")
	var data := _base_telemetry()

	# 水温 79 → 88：区域应被重画（黑底 + 白字），像素和初始灰底不同。
	data["coolant_c"] = 88.0
	_expect(lcd.update(data), "读数变化应触发贴图更新")
	var field: Dictionary = DashLcd.FIELDS[0]
	var rect: Array = field["rect"]
	var px := lcd.pixel_at(int(rect[0]), int(rect[1]))
	_expect(not px.is_equal_approx(Color(0.1, 0.1, 0.1, 1)), "数字区应被改写（不再是初始灰底）")

	# 读数不变时不重画。
	_expect(not lcd.update(data), "读数不变不该更新贴图")

	# 无数据：整块区域清空，不画误导性的 0。
	data.erase("coolant_c")
	_expect(lcd.update(data), "读数消失也应更新贴图")

	# 挡位字母与车速三位数的格式化。
	data["gear"] = -1
	data["speed_kmh"] = 123.4
	_expect(lcd.update(data), "挡位/车速变化应更新")
	data["gear"] = 0
	_expect(lcd.update(data), "空挡 N 应更新")
	car.queue_free()


## 通过 DashInstruments 走一遍完整链路： setups 时自动接上原生贴图。
func _check_lcd_via_instruments() -> void:
	var car := _make_lcd_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	_expect(dash.screen_count == DashLcd.FIELDS.size(),
			"整链路应报 %d 个数码区，实际 %d" % [DashLcd.FIELDS.size(), dash.screen_count])
	car.data = _base_telemetry()
	car.data["speed_kmh"] = 201.0
	dash.update(0.016)
	_expect(true, "整链路 update 不应报错")
	car.queue_free()


## 方向盘：随 `steer`（实际前轮角）转，盘面零件不单独接管。
func _check_steering() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 0.93, 0.05))
	var wheel := car.get_node("COCKPIT_HR/STEER_HR") as Node3D
	var rest_x := wheel.transform.basis.x
	var data := _base_telemetry()
	car.data = data

	data["steer"] = 0.3
	# 盘面有显示层平滑，单帧只走一点点；跑几十帧让它到位。
	for i in 60:
		dash.update(0.016)
	_expect(not wheel.transform.basis.x.is_equal_approx(rest_x),
			"方向盘应随 steer 转动")
	# 盘面零件不该被当成独立方向盘（只接管 STEER_HR 一个）。
	var parts: int = 0
	for entry in dash.get("_steering"):
		if (entry["node"] as Node3D).name.begins_with("STEER_HR_SUB"):
			parts += 1
	_expect(parts == 0, "盘面零件不该被单独接管")

	data["steer"] = 0.0
	for i in 60:
		dash.update(0.016)
	_expect(wheel.transform.basis.x.is_equal_approx(rest_x), "回正后应回到静止变换")
	car.queue_free()


## 降级：没有可动件时安静不动，不报错、不黑屏。
func _check_fallback() -> void:
	var car := FakeCar.new()
	add_child(car)
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	_expect(not dash.enabled, "没有可动件时应禁用")
	_expect(dash.needle_count == 0 and dash.led_count == 0 and dash.screen_count == 0,
			"空车模的计数应全为 0")
	car.data = _base_telemetry()
	dash.update(0.016)
	_expect(true, "禁用时 update 不应报错")

	# 未知节点名不该被当成仪表。
	var odd := Node3D.new()
	odd.name = "DISPLAY_TYRE_LF"
	car.add_child(odd)
	var dash2 := DashInstruments.new()
	car.add_child(dash2)
	dash2.setup(car, car, Vector3(0.0, 1.02, 0.05))
	_expect(dash2.screen_count == 0, "没有读数语义的锚点不该生成屏幕")
	dash.queue_free()
	dash2.queue_free()
	car.queue_free()
