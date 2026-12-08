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
const DashSegments := preload("res://game/cockpit/dash_segments.gd")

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

	# LED 排：KN5 里它们共享同一个材质，所以这里也共享，验证独占复制。
	var shared := StandardMaterial3D.new()
	shared.albedo_color = Color(0.2, 0.2, 0.2)
	for index in 4:
		var led := MeshInstance3D.new()
		led.name = "TAG_%d" % index
		# 故意让名字顺序与空间顺序**相反**：排序必须按位置，不能按名字。
		led.position = Vector3(0.03 - 0.02 * index, 0.95, -0.45)
		var box := BoxMesh.new()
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

	add_child(car)
	return car


func _base_telemetry() -> Dictionary:
	return {
		"rpm": 0.0,
		"redline_rpm": 8000.0,
		"gear": 1,
		"speed_kmh": 0.0,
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

## 七段数码管：掩码与"读数不变不重画"。
func _check_segments() -> void:
	var segments := DashSegments.new()
	segments.setup(3, 14, 22)
	_expect(segments.texture != null, "数码屏应创建贴图")
	_expect(segments.width > 0 and segments.height > 0, "贴图尺寸应为正")
	segments.draw("123", Color.WHITE)
	_expect(segments.current_text().begins_with("123"), "文本应记录为 123")
	# 文本与颜色都没变时直接返回：第二次画不应改变状态键。
	var key := segments.current_text()
	segments.draw("123", Color.WHITE)
	_expect(segments.current_text() == key, "同样的读数不该重画")
	# 超长文本截断到格子数。
	segments.draw("12345", Color.WHITE)
	_expect(segments.current_text().begins_with("345"), "超长文本应保留末几位")
	# 倒挡/空挡字母要有掩码，否则会画成空白。
	_expect(int(DashSegments.MASKS["R"]) != 0, "倒挡字母应有段位")
	_expect(int(DashSegments.MASKS["N"]) != 0, "空挡字母应有段位")


func _check_recognition() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	dash.setup(car, car, Vector3(0.0, 1.02, 0.05))
	_expect(dash.enabled, "有可动件时应启用")
	_expect(dash.needle_count == 1, "应识别 1 根指针，实际 %d" % dash.needle_count)
	_expect(dash.led_count == 4, "应识别 4 颗换挡灯（LED_LOCK 不算），实际 %d" % dash.led_count)
	_expect(dash.screen_count == 2, "应识别 2 块数码屏（DISPLAY_ABS 不算），实际 %d"
			% dash.screen_count)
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


## LED 排：按 `shift_light` 逐个点亮、独占材质、顶到断油点闪烁。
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
	# 排序按空间位置：车头朝 -Z 时 +X 是右侧，x 最小的在最左、先亮。
	# 合成节点故意让名字序号与位置相反，所以排第一的应该是 `TAG_3`。
	var order := dash.led_order()
	_expect(order.size() == 4 and order[0] == "TAG_3" and order[3] == "TAG_0",
			"LED 排应按空间位置排序（实际 %s）" % [order])
	var first_material := leds[0].get_active_material(0) as StandardMaterial3D
	_expect(first_material != null, "LED 应有材质")
	_expect(leds[0].get_active_material(0) != leds[1].get_active_material(0),
			"每颗 LED 应独占一份材质")
	_expect(first_material.emission_energy_multiplier == 0.0, "初始应全灭")

	data["shift_light"] = 0.5
	dash.update(0.016)
	var lit := 0
	for led in leds:
		if (led.get_active_material(0) as StandardMaterial3D).emission_energy_multiplier > 0.0:
			lit += 1
	_expect(lit == 2, "shift_light=0.5 应亮 2 颗，实际 %d" % lit)

	data["shift_light"] = 1.0
	dash.update(0.016)
	lit = 0
	for led in leds:
		if (led.get_active_material(0) as StandardMaterial3D).emission_energy_multiplier > 0.0:
			lit += 1
	_expect(lit == 4, "shift_light=1 应全亮，实际 %d" % lit)

	# 闪烁：亮灭交替，且至少有一个相位是全灭。
	data["shift_light_blink"] = true
	var saw_off := false
	for i in 20:
		dash.update(0.02)
		var any := false
		for led in leds:
			if (led.get_active_material(0) as StandardMaterial3D).emission_energy_multiplier > 0.0:
				any = true
		if not any:
			saw_off = true
	_expect(saw_off, "顶到断油点时整排应闪烁（出现全灭相位）")

	# 状态灯不该被点亮：它仍用共享材质的原样（我们没给它 override）。
	var lock := car.get_node("COCKPIT_HR/LED_LOCK_LF") as MeshInstance3D
	_expect(lock.get_surface_override_material(0) == null, "状态灯不该被接管")
	dash.queue_free()
	car.queue_free()


## 数码屏：读数文本、挡位字母、无数据留空、朝向驾驶位。
func _check_screens() -> void:
	var car := _make_car()
	var dash := DashInstruments.new()
	car.add_child(dash)
	var eye := Vector3(0.0, 1.02, 0.05)
	dash.setup(car, car, eye)
	var data := _base_telemetry()
	car.data = data

	data["speed_kmh"] = 123.4
	data["gear"] = 3
	dash.update(0.1)
	_expect(dash.screen_text("speed") == "123", "车速屏应显示 123，实际 '%s'"
			% dash.screen_text("speed"))
	_expect(dash.screen_text("gear") == "3", "挡位屏应显示 3，实际 '%s'"
			% dash.screen_text("gear"))
	var speed_screen := car.get_node("COCKPIT_HR/DISPLAY_SPEED/VetturaDash_DISPLAY_SPEED") as MeshInstance3D
	var gear_screen := car.get_node("COCKPIT_HR/DISPLAY_GEAR/VetturaDash_DISPLAY_GEAR") as MeshInstance3D
	_expect(speed_screen != null, "车速屏应生成")
	_expect(gear_screen != null, "挡位屏应生成")

	# 屏幕正面（+Z）应朝向驾驶位视点。
	var normal := speed_screen.global_transform.basis.z.normalized()
	var to_eye := (car.to_global(eye) - speed_screen.global_position).normalized()
	_expect(normal.dot(to_eye) > 0.9, "数码屏应朝向驾驶位（点积 %.3f）" % normal.dot(to_eye))

	# 挡位字母：倒挡 R、空挡 N。
	data["gear"] = -1
	dash.update(0.1)
	_expect(dash.screen_text("gear") == "R", "倒挡应显示 R，实际 '%s'"
			% dash.screen_text("gear"))
	data["gear"] = 0
	dash.update(0.1)
	_expect(dash.screen_text("gear") == "N", "空挡应显示 N，实际 '%s'"
			% dash.screen_text("gear"))

	# 圈数走 `set_lap`（不在 telemetry 里）；这台车没有圈数屏，调用不该报错。
	dash.set_lap(7)
	_expect(dash.screen_text("lap") == "", "没有圈数屏时应返回空串")
	dash.queue_free()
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
