extends Node3D
## `FmodSystem` 的最小冒烟：启动 FMOD、加载真实 AC 车模 bank、建立 FSB 混音层。
##
## 用法（macOS，需先 `cargo build --manifest-path ext/audio/Cargo.toml --features fmod`）：
##
##     /Applications/Godot.app/Contents/MacOS/Godot --headless --path .. \
##         res://probes/fmod_probe.tscn
##
## 期望输出：
##     [fmod] start= true
##     [fmod] car= ... bank= <.bank 绝对路径>
##     [fmod] layers= idle=[...] on=[...] ...
##     [fmod] PASS
##
## 没有 SDK 或 bank 不兼容时返回非 0，用来把"环境问题"和"代码问题"分开。

## 默认用仓库里自带 bank 的保时捷；`FMOD_PROBE_CAR` 可覆盖成任意车模目录。
const CAR_DIR_DEFAULT := "res://mods/trr_porsche_992_gt3r"

var _audio: FmodSystem
var _ok := true

func _ready() -> void:
	_audio = FmodSystem.new()
	add_child(_audio)

	if not _audio.start(96):
		_fail("start failed: " + _audio.last_error())
		_finish()
		return
	if not _audio.set_cache_dir(OS.get_cache_dir()):
		_fail("set_cache_dir failed: " + _audio.last_error())

	var car_dir := CAR_DIR_DEFAULT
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

	if not _audio.load_car_path(car.car_root()):
		_fail("load_car failed: " + _audio.last_error())
		_finish()
		return
	print("[fmod] loaded car=", _audio.car_id())
	print("[fmod] layers=", _audio.fallback_summary())

	if _audio.fallback_summary().is_empty():
		_fail("no FSB layers")
	if not _audio.set_view(false):
		_fail("set_view failed: " + _audio.last_error())
	if not _audio.set_vehicle_state(6000.0, 0.5, 0.25, 120.0, 3, 0.0, 0.0, 0.0):
		_fail("set_vehicle_state failed: " + _audio.last_error())

	# 让混音跑几帧，确认每帧 update 不报错。
	for _frame in 3:
		await get_tree().process_frame
	_finish()

func _finish() -> void:
	print("[fmod] PASS" if _ok else "[fmod] FAIL")
	get_tree().quit(0 if _ok else 1)

func _fail(message: String) -> void:
	push_error("[fmod] " + message)
	_ok = false
