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

const DashLcd := preload("res://game/cockpit/dash_lcd.gd")

## 指针满量程角（弧度）。约 230°，典型赛车仪表的扫角。
const NEEDLE_SWEEP := 4.0
## 指针跟随速率（1/s）。指针有惯性，直接绑转速会在断油点附近抖。
const NEEDLE_RATE := 18.0
## 转速指针的满量程 = 断油转速 × 这个系数（留一点余量，指针不会顶死在表盘尽头）。
const NEEDLE_REDLINE_MARGIN := 1.05
## 车速指针的默认满量程（km/h）。
const NEEDLE_SPEED_MAX := 320.0

## 换挡灯整排闪烁的周期（秒）。与 HUD 的 limiter 同相位（`tm_speed.gd` 0.16 s）。
const LED_BLINK_PERIOD := 0.16
## 灯位读数的平滑速率（1/s）：滤掉换挡点附近的转速抖动，避免相邻两颗乱跳。
const LED_SMOOTH_RATE := 10.0

## 方向盘跟随前轮转角的速率（1/s）。纯追踪 AI 的 `steer` 每帧都有几十转
## 量级的抖动，车有惯性感觉不到，但盘面 ×12 放大后就是持续的高频颤。
## 18 的时间常数约 55 ms：能滤掉这种抖，转向响应又不明显迟滞。
const STEERING_SMOOTH_RATE := 18.0

## 方向盘转角 = 前轮转角 × 转向比。赛车约 12:1（前轮 ±30° ↔ 方向盘 ±360°）。
## 用 `steer`（物理侧的实际前轮角，弧度）而不是 `steering` 输入值：输入是
## 转到底的意图，实际前轮角有速率限制，直接跟输入会转得比车快。
const STEERING_RATIO := 12.0

## 是否启用（识别不到任何可动件时为 `false`，`update()` 直接返回）。
var enabled := false
## 识别到的三类可动件数量，供冒烟与调试日志使用。
var needle_count := 0
var led_count := 0
var screen_count := 0

var _car: Node3D
var _needles: Array = []
var _leds: Array = []
var _steering: Array = []
## 原生 LCD 贴图改写（数字画在车模自己的屏幕上，不造独立 Quad）。
var _lcd: DashLcd
var _blink_clock := 0.0
## 方向盘显示角（弧度，已平滑）；只在视觉层用，不影响物理转向。
var _steer_angle := 0.0
## 灯位读数的平滑状态（见 LED_SMOOTH_RATE）。
var _level := 0.0


## 在 `model_root`（车模根节点）下识别可动件。
##
## `eye_local` 是驾驶位视点在**车体坐标系**里的位置：数码屏靠它决定朝向
## （锚点 dummy 只有变换、没有法线信息，朝向只能反推）。
func setup(car: Node3D, model_root: Node3D, eye_local: Vector3) -> void:
	_car = car
	_needles.clear()
	_leds.clear()
	_steering.clear()
	_lcd = null
	if car == null or model_root == null:
		enabled = false
		return
	var eye := car.to_global(eye_local)
	_scan(model_root, eye)
	_sort_leds(car)
	# 原生屏幕：改写 `cockpit_LCD` 的贴图，不生成独立屏幕。
	_lcd = DashLcd.new()
	_lcd.setup(model_root)
	needle_count = _needles.size()
	led_count = _leds.size()
	screen_count = 0 if _lcd == null or not _lcd.enabled else DashLcd.FIELDS.size()
	enabled = needle_count + led_count + screen_count > 0


## 每帧驱动。`delta` 秒。
func update(delta: float) -> void:
	if not enabled or _car == null or not is_instance_valid(_car):
		return
	if not _car.has_method("telemetry"):
		return
	var telemetry: Dictionary = _car.call("telemetry")
	_update_needles(delta, telemetry)
	_update_steering(delta, telemetry)
	_update_leds(delta, telemetry)
	if _lcd != null and _lcd.enabled:
		_lcd.update(telemetry)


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
		elif _is_steering_wheel(name):
			_add_steering_wheel(node)
		# 数码屏不再按 `DISPLAY_*` 锚点造 Quad：直接改写 `cockpit_LCD`
		# 原生贴图（见 setup 里的 `_lcd`）。锚点信息仍保留在 KN5 里，
		# 但 AC 原生并没有给这些锚点配字体贴图，造 Quad 只会显得假。


## 方向盘节点：AC 车模常用 `STEER_HR`（高清）/ `STEER_LR`（低模），也有直接
## 叫 `STEER` / `STEERING_WHEEL` 的。**必须精确匹配**：`STEER_HR_SUB0..4`
## 是方向盘上的网格零件，名字也含 STEER，但它们跟着父节点转就行。
func _is_steering_wheel(name: String) -> bool:
	var upper := name.to_upper()
	return upper == "STEER_HR" or upper == "STEER_LR" \
			or upper == "STEER" or upper == "STEERING_WHEEL"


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


## 方向盘：记录静止变换，之后按前轮转角 × 转向比绕方向柱转。
func _add_steering_wheel(node: Node3D) -> void:
	_steering.append({
		"node": node,
		"rest": node.transform,
	})


func _add_led(node: Node3D) -> void:
	var mesh := node as MeshInstance3D
	if mesh == null or mesh.mesh == null:
		return
	# 换挡灯排的经典做法：**N 个完全重合的网格，长度递增**，每个网格就是
	# "点亮 1..N 颗"的现成图案（保时捷 `TAG_7` 最短 = 1 段，`TAG_0` 最长 = 8 段）。
	# 驱动是**可见性切换**，不是材质自发光——改 emission 会让长短网格叠着亮。
	# 但暗座舱里白点本身不亮，所以给材质加一层自发光：只有可见的那个会显示。
	var source := mesh.get_active_material(0)
	if source is StandardMaterial3D:
		var material := (source as StandardMaterial3D).duplicate() as StandardMaterial3D
		material.emission_enabled = true
		material.emission = Color(1.0, 0.92, 0.75)
		material.emission_energy_multiplier = 2.5
		mesh.set_surface_override_material(0, material)
	_leds.append({
		"node": mesh,
		"length": mesh.get_aabb().size.length(),
		"shown": mesh.visible,
	})


func _sort_leds(_car: Node3D) -> void:
	if _leds.size() < 2:
		return
	_leds.sort_custom(func(a: Dictionary, b: Dictionary) -> bool:
		return float(a["length"]) < float(b["length"]))
	for entry in _leds:
		var node: MeshInstance3D = entry["node"]
		node.visible = false
		entry["shown"] = false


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


## 方向盘：绕方向柱转。轴用局部 Z（`Vector3.BACK`），与 AC 方向盘节点约定一致
## （`STEER_HR` 的局部 -Z 朝车头，绕它转就是打方向）。
func _update_steering(delta: float, telemetry: Dictionary) -> void:
	if _steering.is_empty():
		return
	var steer := float(telemetry.get("steer", 0.0))
	if not is_finite(steer):
		return
	# 先平滑再转：AI 的前轮角有高频抖动，直接 ×12 会让盘面一直颤。
	var target := steer * STEERING_RATIO
	_steer_angle = lerpf(_steer_angle, target, 1.0 - exp(-STEERING_SMOOTH_RATE * delta))
	for entry in _steering:
		var node: Node3D = entry["node"]
		if not is_instance_valid(node):
			continue
		var rest: Transform3D = entry["rest"]
		node.transform = Transform3D(
				rest.basis * Basis(Vector3.BACK, _steer_angle), rest.origin)


func _update_leds(delta: float, telemetry: Dictionary) -> void:
	if _leds.is_empty():
		return
	var level := clampf(float(telemetry.get("shift_light", 0.0)), 0.0, 1.0)
	# 低通滤一下再量化：`shift_light` 是连续的，在换挡点附近 rpm 有几十转的
	# 抖动，直接 `ceil` 会让相邻两颗来回跳，看起来像"自己在闪"。
	# 平滑后只有真正的转速变化才会点亮下一颗。
	_level = lerpf(_level, level, 1.0 - exp(-LED_SMOOTH_RATE * delta))
	var blink := bool(telemetry.get("shift_light_blink", false))
	_blink_clock += delta
	# 与 HUD 的 limiter 同相位（`tm_speed.gd` 用 0.16 s 方波）。
	var blink_on := fmod(_blink_clock, LED_BLINK_PERIOD) > LED_BLINK_PERIOD * 0.5
	# `lit` = 应点亮几颗（0..N）；每个网格代表"亮 N 颗"的图案，长度递增。
	var lit := int(ceilf(_level * float(_leds.size())))
	if blink and not blink_on:
		lit = 0
	for index in _leds.size():
		var entry: Dictionary = _leds[index]
		var node: MeshInstance3D = entry["node"]
		if not is_instance_valid(node):
			continue
		# 索引 0 = 最短 = "亮 1 颗"，索引 N-1 = 最长 = "亮 N 颗"。
		var represent := index + 1
		var show := represent == lit
		if show == bool(entry["shown"]):
			continue
		entry["shown"] = show
		node.visible = show


func led_order() -> PackedStringArray:
	var names := PackedStringArray()
	for entry in _leds:
		names.append(String((entry["node"] as Node).name))
	return names
