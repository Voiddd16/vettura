extends Node3D
## 工程自带的最小可用性冒烟场景。
##
## 验收目标：通过 GDExtension 把真实 AC 车放到真实 AC 赛道上，并让 Jolt 推着走。
## 故意不用 Input、相机、HUD，控制量直接写在脚本里，退出码即结果。
##
## 用法（macOS）：
##
## ```bash
## /Applications/Godot.app/Contents/MacOS/Godot --headless \
##     --path /path/to/your/godot/project \
##     res://probes/baseline.tscn
## ```
##
## 期望：控制台输出 `[baseline] ...` 前缀的行，最后一行 `[baseline] PASS`，
## 退出码 `0`。任一步失败都会 `push_error` + `quit(1)`。

## 参考车（文档里的例子是 F1 2008）。本地 `mods/` 换过车包时按 `FALLBACK_CARS` 退，
## 也可以用环境变量 `BASELINE_CAR` 显式指定；一个都没有就 SKIP（退出码 0）。
const CAR_DIR := "res://mods/F1 2008 by Cimmerian_Iter/assettocorsa/content/cars/cim_2008_ferrari"
const FALLBACK_CARS := [
    "res://mods/trr_porsche_992_gt3r",
    "res://mods/TRR_GT3_audi_r8_lms_evo_ii",
    "res://mods/bmw_m4_gt3_acc",
]
const TRACK_DIR := "res://mods/daytona_2017"
const TRACK_LAYOUT := "roadcourse"

## 跑多少秒后收工。F1 从静止起步，20 秒足够拉开数百米；本场景不追求整圈。
const RUN_S := 20.0

## 全程开 ABS / TC：只验证车能被推动。
const DRIVER_AIDS := [true, true]

var _world: WorldBody
var _car_dir := CAR_DIR
var _car: VehicleBody
var _elapsed := 0.0
var _start: Vector3
var _max_contacts := 0

func _ready() -> void:
    _car_dir = _resolve_car_dir()
    if _car_dir.is_empty():
        print("[baseline] SKIP: 本地没有可用车模（mods/ 缺参考车与回退列表）")
        get_tree().quit(0)
        return

    _world = WorldBody.new()
    add_child(_world)

    if not _world.load_track(TRACK_DIR, TRACK_LAYOUT):
        push_error("[baseline] load_track failed")
        get_tree().quit(1)
        return
    print("[baseline] track=", _world.track_root(), " layout=", _world.track_layout(),
            " objects=", _world.track_object_count())

    print("[baseline] car=", _car_dir)
    _car = _world.spawn_vehicle_from_path(_car_dir)
    if _car == null:
        push_error("[baseline] spawn_vehicle_from_path failed")
        get_tree().quit(1)
        return
    print("[baseline] spawned=", _car.name, " wheels=", _car.bound_wheels(),
            " vehicles=", _world.vehicle_count())

    _start = _car.position

func _physics_process(delta: float) -> void:
    if _car == null or _world == null:
        return

    _elapsed += delta
    _max_contacts = max(_max_contacts, _contacts())

    # 全油门 + 方向盘打正：验证“能跑”，不验证“能跑好”。
    _car.set_controls(1.0, 0.0, 0.0, false, false, DRIVER_AIDS[0], DRIVER_AIDS[1])

    # 每秒一行 telemetry，既能看出“卡住”，也能看出它在往哪个方向跑。
    if int(_elapsed) != int(_elapsed - delta):
        print("[baseline] t=%.1f pos=%s speed=%.1f km/h gear=%d rpm=%.0f contacts=%d lap=%.2f"
                % [_elapsed, str(_car.position), _car.speed_kmh(), _car.gear(),
                   _car.engine_rpm(), _contacts(), _world.lap_time_s()])

    if _elapsed >= RUN_S:
        _finish()

## 参考车 → 回退列表 → `BASELINE_CAR`：都找不到返回空串（调用方 SKIP）。
func _resolve_car_dir() -> String:
    var override := OS.get_environment("BASELINE_CAR")
    if not override.is_empty():
        return override
    for path in [CAR_DIR] + FALLBACK_CARS:
        if DirAccess.dir_exists_absolute(ProjectSettings.globalize_path(path)):
            return path
    return ""


func _contacts() -> int:
    var count := 0
    for index in 4:
        if _car.wheel_contact(index):
            count += 1
    return count

func _finish() -> void:
    var moved := _start.distance_to(_car.position)
    print("[baseline] finished moved=%.1f m max_contacts=%d speed=%.1f km/h laps=%d last=%.2f"
            % [moved, _max_contacts, _car.speed_kmh(), _world.laps(), _world.last_lap_s()])

    var ok := true
    if moved < 50.0:
        push_error("[baseline] car moved only %.1f m" % moved)
        ok = false
    if _max_contacts < 2:
        push_error("[baseline] car lost the track (max contacts=%d)" % _max_contacts)
        ok = false
    if not is_finite(_car.position.x) or not is_finite(_car.position.y) or not is_finite(_car.position.z):
        push_error("[baseline] car position is not finite")
        ok = false
    if _world.laps() == 0:
        # 一圈未必能在 20 秒内完成，只提示不作为失败条件——本场景验“能开”，
        # 圈速的正确性交给 `_world.lap_time_s()` / `laps()` 与单独测试。
        push_warning("[baseline] no full lap within the smoke window")

    if ok:
        print("[baseline] PASS")
        get_tree().quit(0)
    else:
        push_error("[baseline] FAIL")
        get_tree().quit(1)
