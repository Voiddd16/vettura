extends RefCounted
## HUD 里一辆车的状态：节点、品牌/车型、AI 线进度、名次与车距。

var node: Node3D
## 原始生成顺序（0 = 玩家），赛会数据按这个下标对齐。
var index := 0
## 计时塔/结果里的三字母代号；同款车会加数字区分。
var code := ""
var name := ""
var brand := ""
var model := ""
var car_path := ""
var is_player := false
var preview: Texture2D

var telemetry: Dictionary = {}

## 当前圈内的进度，`0..1`（沿 AI 线）。
var progress := 0.0
var prev_progress := 0.0
## 已完成圈数（玩家取引擎值，AI 由进度回绕累计）。
var laps := 0
## 排序键：圈数 + 进度。
var total := 0.0
var last_lap := -1.0
var best_lap := -1.0
var lap_started_at := -1.0

var position := 0
var gap_ahead := NAN
var gap_behind := NAN
var gap_leader := NAN

var was_ahead := false
var ahead_since := -1.0
var last_overtake_time := -100.0


func speed_kmh() -> float:
	return float(telemetry.get("speed_kmh", 0.0))


func gear() -> int:
	return int(telemetry.get("gear", 0))


func rpm() -> float:
	return float(telemetry.get("rpm", 0.0))
