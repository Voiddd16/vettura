extends Node3D
## 座舱仪表驱动（Phase 12）：让三维仪表动起来。
##
## **节点名驱动，不跑 CSP Lua**：`godot/kn5` 把 KN5 节点名原样 `set_name`，
## 所以 `RPM_NEEDLE` / `TAG_0` / `DISPLAY_SPEED` 这类名字可以直接按名寻址。
## `mods/imitate/acc-lua-examples/cars/dash_display_8100/dash_display_8100.lua`
## 只当**规则来源**（读它的命名与映射语义），不引入 Lua 运行时。
##
## **数据源唯一**：读数全部来自 `VehicleBody.telemetry()`——与 HUD 的
## `RaceHudState` 是同一份快照，仪表不另开一套接口（`shift_light` / `redline_rpm`
## 都在那份字典里）。
##
## **无元数据时按约定降级**：本地车模里没有 `digital_instruments.ini` 一类声明
## 文件，所以不依赖数据文件，全靠节点名约定。**识别不到就安静不动**——不报错、
## 不黑屏，座舱退回「只有 HUD 可读」的状态。

const DashSegments := preload("res://game/cockpit/dash_segments.gd")

## 指针满量程角（弧度）。约 230°，典型赛车仪表的扫角。
const NEEDLE_SWEEP := 4.0
## 指针跟随速率（1/s）。指针有惯性，直接绑转速会在断油点附近抖。
const NEEDLE_RATE := 18.0
## 转速指针的满量程 = 断油转速 × 这个系数（留一点余量，指针不会顶死在表盘尽头）。
const NEEDLE_REDLINE_MARGIN := 1.05
## 车速指针的默认满量程（km/h）。
const NEEDLE_SPEED_MAX := 320.0

## LED 排从绿到黄的进度分界、后段转红的分界（按排内位置 0..1）。
const LED_AMBER_FROM := 0.6
const LED_RED_FROM := 0.85
## 顶到断油点时整排闪烁的频率（Hz）。
const LED_BLINK_HZ := 8.0

## 数码屏默认尺寸（米）与贴图分辨率。
## 真车锚点贴在车模自带屏幕的表面上，太小会被原屏幕的亮蓝底盖住。
const SCREEN_HEIGHT := 0.030
## 从锚点朝驾驶位挪出的距离（米）。2 mm 不够：锚点往往在车模屏幕网格后面
## 一两厘米，不挪出来就被原屏幕遮住，数字完全看不见。
const SCREEN_LIFT := 0.025
const SCREEN_CELL := Vector2i(14, 22)
## 数码屏重画的最短间隔（秒）。读数变化才重画，这里只是兜底上限。
const SCREEN_MIN_INTERVAL := 0.05

## 读数文字颜色（数码屏与 LED 用同一套语义色）。
const COLOR_SPEED := Color(0.95, 0.97, 1.0)
const COLOR_GEAR := Color(1.0, 0.82, 0.25)
const COLOR_RPM := Color(1.0, 0.45, 0.3)
const COLOR_INFO := Color(0.6, 0.95, 0.7)

## 是否启用（识别不到任何可动件时为 `false`，`update()` 直接返回）。
var enabled := false
## 识别到的三类可动件数量，供冒烟与调试日志使用。
var needle_count := 0
var led_count := 0
var screen_count := 0

var _car: Node3D
var _needles: Array = []
var _leds: Array = []
var _screens: Array = []
var _blink_clock := 0.0
var _screen_clock := 0.0


## 在 `model_root`（车模根节点）下识别可动件。
##
## `eye_local` 是驾驶位视点在**车体坐标系**里的位置：数码屏靠它决定朝向
## （锚点 dummy 只有变换、没有法线信息，朝向只能反推）。
func setup(car: Node3D, model_root: Node3D, eye_local: Vector3) -> void:
	_car = car
	_needles.clear()
	_leds.clear()
	_screens.clear()
	if car == null or model_root == null:
		enabled = false
		return
	var eye := car.to_global(eye_local)
	_scan(model_root, eye)
	_sort_leds(car)
	needle_count = _needles.size()
	led_count = _leds.size()
	screen_count = _screens.size()
	enabled = needle_count + led_count + screen_count > 0


## 每帧驱动。`delta` 秒。
func update(delta: float) -> void:
	if not enabled or _car == null or not is_instance_valid(_car):
		return
	if not _car.has_method("telemetry"):
		return
	var telemetry: Dictionary = _car.call("telemetry")
	_update_needles(delta, telemetry)
	_update_leds(delta, telemetry)
	_update_screens(delta, telemetry)


# ---------------------------------------------------------------- 识别

func _scan(root: Node3D, eye: Vector3) -> void:
	for child in root.find_children("*", "Node3D", true, false):
		var node := child as Node3D
		if node == null:
			continue
		var name := String(node.name).to_upper()
		if name.contains("NEEDLE"):
			_add_needle(node, name)
		elif _is_shift_led(name):
			_add_led(node)
		else:
			_add_screen(node, name, eye)


## 换挡提示灯排的命名约定：`TAG_<n>` / `SHIFT_LIGHT*` / `LIGHT_<n>` / `LED_<n>`。
##
## 明确排除带状态语义的灯（`LED_LOCK_*` 是胎压/锁止指示）：乱点亮会误导玩家。
func _is_shift_led(name: String) -> bool:
	if name.contains("LOCK") or name.contains("BLUE"):
		return false
	if name.begins_with("TAG_") and name.length() > 4:
		return name.substr(4).is_valid_int()
	if name.begins_with("LIGHT_") and name.length() > 6:
		return name.substr(6).is_valid_int()
	if name.begins_with("LED_") and name.length() > 4:
		return name.substr(4).is_valid_int()
	return name.begins_with("SHIFT_LIGHT") or name.begins_with("RPM_LED")


func _add_needle(node: Node3D, name: String) -> void:
	var kind := ""
	if name.contains("RPM"):
		kind = "rpm"
	elif name.contains("SPEED") or name.contains("KMH") or name.contains("MPH"):
		kind = "speed"
	if kind.is_empty():
		return
	_needles.append({
		"node": node,
		"rest": node.transform,
		"kind": kind,
		"angle": 0.0,
	})


func _add_led(node: Node3D) -> void:
	var mesh := node as MeshInstance3D
	if mesh == null or mesh.mesh == null:
		return
	# LED 节点在 KN5 里**共享同一个材质**（保时捷的 `TAG_*` 与 `LED_LOCK_*`
	# 都是材质 23）。直接改共享材质会把胎压灯一起点亮，所以先复制一份独占。
	var source := mesh.get_active_material(0)
	if source == null:
		return
	var material := source.duplicate() as StandardMaterial3D
	if material == null:
		return
	material.emission_enabled = true
	material.emission = Color.BLACK
	material.emission_energy_multiplier = 0.0
	mesh.set_surface_override_material(0, material)
	_leds.append({
		"node": mesh,
		"material": material,
		"color": Color.WHITE,
		"on": false,
	})


## 数码屏锚点：按名字决定显示什么读数。
##
## 认识的才生成——`DISPLAY_ABS` / `DISPLAY_TC` / `DISPLAY_TYRE_*` 这类没有
## 直接读数的锚点不动（ABS/TC 状态在 HUD 上已有，座舱里画一块空屏只是噪声）。
func _add_screen(node: Node3D, name: String, eye: Vector3) -> void:
	var spec := _screen_spec(name)
	if spec.is_empty():
		return
	var segments := DashSegments.new()
	segments.setup(int(spec["cells"]), SCREEN_CELL.x, SCREEN_CELL.y, Color(0, 0, 0, 0))
	var aspect := float(segments.width) / float(segments.height)
	var holder := MeshInstance3D.new()
	var quad := QuadMesh.new()
	quad.size = Vector2(SCREEN_HEIGHT * aspect, SCREEN_HEIGHT)
	holder.mesh = quad
	var material := StandardMaterial3D.new()
	material.shading_mode = BaseMaterial3D.SHADING_MODE_UNSHADED
	material.albedo_texture = segments.texture
	material.transparency = BaseMaterial3D.TRANSPARENCY_ALPHA
	material.cull_mode = BaseMaterial3D.CULL_DISABLED
	# 座舱里车顶挡住日光，单靠 albedo 数字会暗到看不见（ai_lap 的座舱探针
	# 实测：接上了数码屏却几乎看不出数字）。让数字自己发光，像真车的屏幕。
	material.emission_enabled = true
	material.emission_texture = segments.texture
	material.emission_energy_multiplier = 3.0
	holder.material_override = material
	holder.cast_shadow = GeometryInstance3D.SHADOW_CASTING_SETTING_OFF
	holder.name = "VetturaDash_" + name
	node.add_child(holder)
	# 锚点 dummy 只有变换、没有尺寸与法线信息：让屏幕**面向驾驶位视点**，
	# 沿法线朝视点挪 2 mm 避免和仪表台共面 z-fighting。相对车体恒定，算一次即可。
	var to_eye := eye - node.global_position
	if to_eye.length_squared() > 1.0e-8:
		var local := node.global_transform.affine_inverse() * eye
		var direction := local.normalized()
		var up := Vector3.UP if absf(direction.dot(Vector3.UP)) < 0.95 else Vector3.RIGHT
		# `looking_at` 让 -Z 指向目标；QuadMesh 的正面是 +Z，所以取反方向。
		holder.basis = Basis.looking_at(-direction, up)
		holder.position = direction * SCREEN_LIFT
	_screens.append({
		"kind": String(spec["kind"]),
		"segments": segments,
		"material": material,
		"holder": holder,
		"color": spec["color"],
		"cells": int(spec["cells"]),
	})


## 名字 → 显示什么读数。空字典 = 不认识，跳过。
func _screen_spec(name: String) -> Dictionary:
	if name == "DISPLAY_SPEED":
		return {"kind": "speed", "cells": 3, "color": COLOR_SPEED}
	if name == "DISPLAY_GEAR":
		return {"kind": "gear", "cells": 1, "color": COLOR_GEAR}
	if name == "DISPLAY_RPM":
		return {"kind": "rpm", "cells": 4, "color": COLOR_RPM}
	if name == "CURRENT_LAP" or name == "DISPLAY_LAP":
		return {"kind": "lap", "cells": 2, "color": COLOR_INFO}
	if name == "DISPLAY_FUEL":
		return {"kind": "fuel", "cells": 3, "color": COLOR_INFO}
	if name == "DISPLAY_WATERTEMP" or name == "DISPLAY_WATERTEMP1":
		return {"kind": "coolant", "cells": 3, "color": COLOR_INFO}
	return {}


## LED 排按**空间位置**排序，不按名字：节点名里的序号和实际左右顺序没有保证
## （`TAG_0..6` 恰好有序，但 `LIGHT_*` / `LED_*` 未必）。
func _sort_leds(car: Node3D) -> void:
	if _leds.size() < 2:
		return
	_leds.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		var node_a := a["node"] as Node3D
		var node_b := b["node"] as Node3D
		var pa: Vector3 = car.to_local(node_a.global_position)
		var pb: Vector3 = car.to_local(node_b.global_position)
		return pa.x < pb.x)
	var total := _leds.size()
	for index in total:
		var position := float(index) / float(maxi(total - 1, 1))
		var color := Color(0.1, 1.0, 0.25)
		if position >= LED_RED_FROM:
			color = Color(1.0, 0.15, 0.1)
		elif position >= LED_AMBER_FROM:
			color = Color(1.0, 0.75, 0.1)
		_leds[index]["color"] = color


# ---------------------------------------------------------------- 驱动

func _update_needles(delta: float, telemetry: Dictionary) -> void:
	var rpm := float(telemetry.get("rpm", 0.0))
	var redline := maxf(float(telemetry.get("redline_rpm", 8000.0)), 1.0)
	var speed := absf(float(telemetry.get("speed_kmh", 0.0)))
	for entry in _needles:
		var node: Node3D = entry["node"]
		if not is_instance_valid(node):
			continue
		var target := 0.0
		if entry["kind"] == "rpm":
			target = clampf(rpm / (redline * NEEDLE_REDLINE_MARGIN), 0.0, 1.0)
		else:
			target = clampf(speed / NEEDLE_SPEED_MAX, 0.0, 1.0)
		var angle := lerpf(float(entry["angle"]), target * NEEDLE_SWEEP,
				1.0 - exp(-NEEDLE_RATE * delta))
		entry["angle"] = angle
		# 约定绕节点局部 Z 轴转（dash_display_8100.lua 的 `rpmNeedleRotationAxis`）。
		var rest: Transform3D = entry["rest"]
		node.transform = Transform3D(
				rest.basis * Basis(Vector3.BACK, angle), rest.origin)


func _update_leds(delta: float, telemetry: Dictionary) -> void:
	if _leds.is_empty():
		return
	var level := clampf(float(telemetry.get("shift_light", 0.0)), 0.0, 1.0)
	var blink := bool(telemetry.get("shift_light_blink", false))
	_blink_clock += delta
	var lit := int(ceilf(level * float(_leds.size())))
	if blink and fmod(_blink_clock * LED_BLINK_HZ, 1.0) > 0.5:
		lit = 0
	for index in _leds.size():
		var entry: Dictionary = _leds[index]
		var node: MeshInstance3D = entry["node"]
		if not is_instance_valid(node):
			continue
		var on := index < lit
		if on == bool(entry["on"]):
			continue
		entry["on"] = on
		var material: StandardMaterial3D = entry["material"]
		material.emission = entry["color"] if on else Color.BLACK
		material.emission_energy_multiplier = 4.0 if on else 0.0


func _update_screens(delta: float, telemetry: Dictionary) -> void:
	if _screens.is_empty():
		return
	_screen_clock += delta
	var due := _screen_clock >= SCREEN_MIN_INTERVAL
	if due:
		_screen_clock = 0.0
	for entry in _screens:
		var segments: DashSegments = entry["segments"]
		var text := _screen_text(String(entry["kind"]), telemetry)
		if due or text != segments.current_text():
			segments.draw(text, entry["color"])


## 读数 → 屏幕文本。空串表示这一格不显示（无数据时留空而不是画 0）。
func _screen_text(kind: String, telemetry: Dictionary) -> String:
	match kind:
		"speed":
			return str(int(round(absf(float(telemetry.get("speed_kmh", 0.0))))))
		"gear":
			var gear := int(telemetry.get("gear", 0))
			if gear < 0:
				return "R"
			if gear == 0:
				return "N"
			return str(gear)
		"rpm":
			return str(int(round(float(telemetry.get("rpm", 0.0)) / 10.0)) * 10)
		"fuel":
			var fuel := float(telemetry.get("fuel_fraction", -1.0))
			if fuel < 0.0:
				return ""
			return "%3d" % int(round(fuel * 100.0))
		"coolant":
			var coolant := float(telemetry.get("coolant_c", 0.0))
			if coolant <= 0.0:
				return ""
			return str(int(round(coolant)))
	return ""


## 圈数由赛会数据提供，不在 `VehicleBody.telemetry()` 里；由调用方写入。
func set_lap(lap: int) -> void:
	for entry in _screens:
		if entry["kind"] == "lap":
			var segments: DashSegments = entry["segments"]
			segments.draw(str(maxi(lap, 0)), entry["color"])


## 某类数码屏当前显示的文本（调试与冒烟用）；没有该类屏幕时返回空串。
func screen_text(kind: String) -> String:
	for entry in _screens:
		if entry["kind"] == kind:
			var segments: DashSegments = entry["segments"]
			return segments.current_text().get_slice("|", 0)
	return ""


## 换挡灯排的节点名顺序（调试与冒烟用）：验证是按空间位置而不是按名字排的。
func led_order() -> PackedStringArray:
	var names := PackedStringArray()
	for entry in _leds:
		names.append(String((entry["node"] as Node).name))
	return names
