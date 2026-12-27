extends Node3D
## `FmodAudio`（fmod-gdextension）的最小冒烟：加载 `common.bank` + 真实车模 bank，
## 确认事件能查到、常驻实例能起播、一次性事件能触发；`peak_db()` 读 Godot Master
## 总线峰值（FMOD 输出经 Godot Audio Bus + On Demand 进入 Godot 混音）。
##
## 用法（需先把 `addons/fmod` 的本地库放好，项目里已随仓库提供各平台库）：
##
##     /Applications/Godot.app/Contents/MacOS/Godot --headless --path .. \
##         res://probes/fmod_probe.tscn
##
## 期望输出：
##     [fmod] soundbank=<...>.bank
##     [fmod] loaded car=<car_id>
##     [fmod] summary= studio: 19 事件（8 常驻）
##     [fmod] peak= -9.x dBFS
##     [fmod] PASS
##
## 插件库缺失或 bank 不兼容时返回非 0，用来把"环境问题"和"代码问题"分开。

## 默认用仓库里自带 bank 的保时捷；`FMOD_PROBE_CAR` 可覆盖成任意车模目录。
const CAR_DIR_DEFAULT := "res://mods/trr_porsche_992_gt3r"

var _audio: FmodAudio
var _ok := true

func _ready() -> void:
	_audio = FmodAudio.new()
	add_child(_audio)

	if not _audio.start(96):
		_fail("start failed: " + _audio.last_error())
		_finish()
		return
	if not _audio.use_bundled_master_bank():
		print("[fmod] 没找到内置 common.bank，用默认落点")

	var car_dir := CAR_DIR_DEFAULT
	if not DirAccess.dir_exists_absolute(car_dir):
		for candidate in ["res://bundled/cars/trr_porsche_992_gt3r",
				"user://mods/bundled/cars/trr_porsche_992_gt3r"]:
			if DirAccess.dir_exists_absolute(candidate):
				car_dir = candidate
				break
	var override := OS.get_environment("FMOD_PROBE_CAR")
	if not override.is_empty():
		car_dir = override
	var car := AcCar.new()
	if not car.open(car_dir):
		_fail("car.open failed")
		_finish()
		return

	print("[fmod] soundbank=", car.soundbank_path())
	print("[fmod] has_sound=", car.has_sound())

	if not _audio.load_car_path(car.car_root(), car):
		_fail("load_car failed: " + _audio.last_error())
		_finish()
		return
	print("[fmod] loaded car=", _audio.car_id())
	print("[fmod] summary=", _audio.summary())

	if _audio.summary().is_empty():
		_fail("no events loaded")
	if not _audio.set_view(false):
		_fail("set_view failed: " + _audio.last_error())
	# `FMOD_PROBE_RPM` 可把转速推到红线附近，量最坏的削波情况。
	var rpm := 6000.0
	var rpm_override := OS.get_environment("FMOD_PROBE_RPM")
	if not rpm_override.is_empty():
		rpm = float(rpm_override)
	var state := {
		"rpm": rpm, "throttle": 0.85, "load": 0.6, "speed": 260.0, "gear": 5,
		"slip": 0.0, "brake": 0.0, "tyre_load": 0.0, "turbo_bar": 0.0,
	}
	if not _audio.set_vehicle_state(state):
		_fail("set_vehicle_state failed: " + _audio.last_error())
	# 3D：车在原点朝 -Z，相机在车后 8 m、高 1.5 m（默认机位），走一遍距离/锥角链路。
	var car_xform := Transform3D(Basis(), Vector3.ZERO)
	# `FMOD_PROBE_CAM=front` 把相机放到车头前：听者与排气口的连线穿过车体，
	# 用来验证车体遮挡真的在起作用（峰值应比车尾低几个 dB）。
	var cam_z := 8.0
	if OS.get_environment("FMOD_PROBE_CAM") == "front":
		cam_z = -8.0
	var cam_z_override := OS.get_environment("FMOD_PROBE_CAM_Z")
	if not cam_z_override.is_empty():
		cam_z = absf(float(cam_z_override)) * signf(cam_z)
	var cam_xform := Transform3D(Basis(), Vector3(0.0, 1.5, cam_z))
	# `FMOD_PROBE_DIST` 覆盖距离缩放（官方 track 相机用 7）：越大衰减越慢。
	var dist_scale := 1.0
	var dist_override := OS.get_environment("FMOD_PROBE_DIST")
	if not dist_override.is_empty():
		dist_scale = float(dist_override)
	if not _audio.set_spatial(car_xform, cam_xform, dist_scale):
		_fail("set_spatial failed: " + _audio.last_error())
	# 限转：把红线设到 8000，`FMOD_PROBE_RPM=8500` 时 `limiter` 会开始弹。
	_audio.set_redline_rpm(8000.0)
	# 设置页的三档音量：能铺到总线组即可（值本身听不出对错，只看调用不报错）。
	for group: String in ["master", "engine", "tyres", "effects"]:
		if not _audio.set_volume(group, 1.0):
			_fail("set_volume(%s) failed: %s" % [group, _audio.last_error()])
	# 暂停/恢复总线：设置页与切后台都走它。
	_audio.set_paused(true)
	_audio.set_paused(false)
	# 喇叭是"按住播"：起、停各一次，确认长按接口没断。
	if not _audio.start_event("horn"):
		_fail("start_event(horn) failed: " + _audio.last_error())
	_audio.stop_event("horn")
	# 一次性事件（回火）走的是"建实例 → 起播 → 自己停"，也在这里确认接线没断。
	if not _audio.trigger_event("backfire_ext"):
		_fail("trigger_event failed: " + _audio.last_error())

	# 跑半秒，量 master 峰值：既要出声（>-40 dBFS），又不能削波（<0 dBFS）。
	await get_tree().create_timer(0.6).timeout
	var peak: float = _audio.peak_db()
	print("[fmod] peak= %.1f dBFS" % peak)
	# 距离/遮挡用 `FMOD_PROBE_*` 做对照时，静音可能是**预期结果**（60 m × rolloff 7
	# 就是听不见），这时只要求不削波。
	var diagnostic := not OS.get_environment("FMOD_PROBE_DIST").is_empty() \
			or not OS.get_environment("FMOD_PROBE_CAM_Z").is_empty()
	if peak >= 0.0:
		_fail("clipping (peak %.1f dBFS)" % peak)
	elif not diagnostic and (is_inf(peak) or peak < -40.0):
		_fail("no audible output (peak %.1f dBFS)" % peak)
	_finish()

func _finish() -> void:
	print("[fmod] PASS" if _ok else "[fmod] FAIL")
	get_tree().quit(0 if _ok else 1)

func _fail(message: String) -> void:
	push_error("[fmod] " + message)
	_ok = false
