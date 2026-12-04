extends Node
## 统一日志出口：把 GDScript 的事件送进 Rust 的 tracing（落文件 + 环形缓冲）。
##
## 为什么不直接用 `print`：
## - `print` 只到 stdout，包一关就没了，志愿者报障时拿不到任何页面上下文；
## - 分通道之后（core / load / race / ui / audio）各通道有独立的级别与保留策略，
##   大厅可以啰嗦、比赛只留关键事件。
##
## 使用约定（详见 `docs/logging.md`「插桩约定」）：
## - `warn` / `error` 会**同时**调 `push_warning` / `push_error`，编辑器里照旧
##   可见、Debugger 面板照旧亮，只是多落一份到文件——所以它们可以放心替换；
## - 只在「志愿者报障时你会想知道」的事件上调用；临时的调试输出请继续用 `print`；
## - `*_smoke.gd` 与 `probes/` 里的 `print` / `push_error` 是**输出契约**，
##   不要换成这里——冒烟脚本和探针靠 stdout 判断成败。
##
## ```gdscript
## Log.info("进入车库", "ui")
## Log.warn("车模缺失，回退默认车", "load")
## Log.error("赛道清单解析失败：%s" % error, "load")
## ```
##
## 扩展没加载（或日志被配置关掉）时全部安静降级，不报错——和 `VetturaLogger`
## 其余方法的行为一致。

## 当前运行阶段（写进每条日志的 `phase` 字段）：boot / lobby / loading /
## drive / showroom。由场景切换时调用 `set_phase()`。
var phase := "boot"

var _logger: Object = null


func _ready() -> void:
	info("日志出口就绪（phase=%s）" % phase, "core")


func _exit_tree() -> void:
	# 收尾必须报一次统计：丢弃与乱序不报，等于假装它们没发生。
	var logger := _ensure_logger()
	if logger != null:
		info(logger.stats(), "core")


func debug(message: String, channel: String = "ui") -> void:
	_emit("debug", channel, message)


func info(message: String, channel: String = "ui") -> void:
	_emit("info", channel, message)


## 警告：先走 Godot 的 `push_warning`（编辑器可见），再落文件。
func warn(message: String, channel: String = "ui") -> void:
	push_warning(message)
	_emit("warn", channel, message)


## 错误：先走 Godot 的 `push_error`（Debugger 面板红字），再落文件。
func error(message: String, channel: String = "ui") -> void:
	push_error(message)
	_emit("error", channel, message)


## 切换运行阶段。只在真的换了场景/环节时调，别每帧调。
func set_phase(next_phase: String) -> void:
	if next_phase == phase:
		return
	info("阶段切换 %s -> %s" % [phase, next_phase], "core")
	phase = next_phase
	var logger := _ensure_logger()
	if logger != null:
		logger.set_phase(next_phase)


func _ensure_logger() -> Object:
	if _logger == null:
		# 扩展可能没加载（例如只跑纯 GDScript 的冒烟）；此时静默降级。
		if not ClassDB.class_exists("VetturaLogger"):
			return null
		_logger = VetturaLogger.new()
	return _logger


func _emit(level: String, channel: String, message: String) -> void:
	var logger := _ensure_logger()
	if logger == null:
		return
	logger.log(level, channel, message)


# ---------------------------------------------------------------- 通道便捷入口
# 替换 `push_warning(...)` 时用这些：函数名一次替换完，不用给每个调用补通道参数，
# 而且"这个文件属于哪个通道"在替换面上直接可见。


func core_warn(message: String) -> void:
	warn(message, "core")


func core_error(message: String) -> void:
	error(message, "core")


func load_warn(message: String) -> void:
	warn(message, "load")


func load_error(message: String) -> void:
	error(message, "load")


func race_warn(message: String) -> void:
	warn(message, "race")


func race_error(message: String) -> void:
	error(message, "race")


func audio_warn(message: String) -> void:
	warn(message, "audio")


func audio_error(message: String) -> void:
	error(message, "audio")


func ui_warn(message: String) -> void:
	warn(message, "ui")


func ui_error(message: String) -> void:
	error(message, "ui")
