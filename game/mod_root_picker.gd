extends Control
## 模组根目录设置面板：**选目录一律交给系统选择器**，游戏里不再画目录列表。
##
## - Android：`ModRoots.pick_root()` 拉起 SAF 的「选择文件夹」界面，回的是
##   `content://.../tree/primary%3Avettura`；`ModRoots.resolve_selected_path()`
##   把它翻成 `/storage/emulated/0/vettura` 这种 Rust 读得懂的真实路径；
## - 桌面：同一个调用走原生 NSOpenPanel / 系统对话框，直接就是绝对路径；
## - 翻不出来（例如选到「下载」这类非存储卷）或文件夹不空时，这里只负责
##   把 `ModRoots.describe()` 的原因显示出来，让玩家重选。
##
## Android 11+ 直读共享存储还要「所有文件访问」，没授权时先盖一层授权卡片——
## 授权前点「选择文件夹」也只会白跑一趟。
##
## 校验规则见 `ModRoots.validate_root()`：必须是空文件夹（或已经是当前根目录、
## 或里面只有 `mods/`），并且能真的写文件。

signal root_selected(path: String)
signal closed

const SafeArea := preload("res://game/safe_area.gd")

@onready var _margin: MarginContainer = %Margin
@onready var _hint: Label = %Hint
@onready var _current_label: Label = %CurrentLabel
@onready var _status: Label = %StatusLabel
@onready var _pick_button: Button = %PickButton
@onready var _clear_button: Button = %ClearButton
@onready var _settings_button: Button = %SettingsButton
@onready var _close_button: Button = %CloseButton
@onready var _permission_overlay: Control = %PermissionOverlay
@onready var _permission_text: Label = %PermissionText
@onready var _grant_button: Button = %GrantButton
@onready var _recheck_button: Button = %RecheckButton
@onready var _dismiss_button: Button = %DismissButton
@onready var _permission_status: Label = %PermissionStatus
@onready var _self_check: Label = %SelfCheck

## 从系统选择器切回前台后，等回调的兜底计时器：真机上如果系统没把结果交回来，
## 至少要给玩家一句话，而不是永远停在「正在等待系统选择器…」。
var _watchdog: Timer
## 「去授权」之后盯着有没有真的跳走：跳走了就不弹提示，没跳走就退到应用详情页。
var _grant_timer: Timer
var _grant_stage := 0
var _focus_lost := false
## 上一次选中的路径（失败时「自检」拿它来显示，而不是显示旧的根目录）。
var _candidate := ""
## 玩家点过「仍然选择」：权限判定是我们猜的，不能让 UI 把人锁死。
var _permission_dismissed := false


func _ready() -> void:
	_apply_safe_area()
	get_viewport().size_changed.connect(_apply_safe_area)
	_pick_button.pressed.connect(_on_pick_pressed)
	_clear_button.pressed.connect(_on_clear_pressed)
	_settings_button.pressed.connect(_on_grant_pressed)
	_close_button.pressed.connect(_close)
	_grant_button.pressed.connect(_on_grant_pressed)
	_recheck_button.pressed.connect(_on_recheck_pressed)
	_dismiss_button.pressed.connect(_on_dismiss_pressed)
	ModRoots.root_pick_finished.connect(_on_root_pick_finished)
	ModRoots.root_changed.connect(_on_root_changed)
	GameInput.push_nav_handler(_handle_nav)
	_watchdog = Timer.new()
	_watchdog.one_shot = true
	_watchdog.wait_time = 6.0
	_watchdog.timeout.connect(_on_watchdog_timeout)
	add_child(_watchdog)
	_grant_timer = Timer.new()
	_grant_timer.one_shot = true
	_grant_timer.wait_time = 2.0
	_grant_timer.timeout.connect(_on_grant_timeout)
	add_child(_grant_timer)
	_settings_button.visible = ModRoots.is_android()
	_hint.text = _hint_text()
	_refresh()
	_pick_button.grab_focus()


func _exit_tree() -> void:
	GameInput.pop_nav_handler(_handle_nav)


func _handle_nav(_kind: String) -> bool:
	_close()
	return true


func _notification(what: int) -> void:
	# 从系统设置的授权页 / 系统文件选择器切回来时复查一次：授权卡片该消失，
	# 或者让状态回到正常。`_notification` 可能早于 `_ready`，先确认节点就绪。
	if what == NOTIFICATION_APPLICATION_FOCUS_OUT:
		# 说明真的跳到别的界面了（系统设置 / 文件选择器）。
		_focus_lost = true
		return
	if what != NOTIFICATION_APPLICATION_FOCUS_IN or not is_node_ready():
		return
	call_deferred("_refresh")
	# 选择器已经关了（回到前台），但回调还没来：起个计时器兜底。
	if ModRoots.is_picking() and _watchdog != null:
		_watchdog.start(6.0)


func _unhandled_input(event: InputEvent) -> void:
	var key := event as InputEventKey
	if key != null and key.pressed and not key.echo \
			and key.physical_keycode == KEY_ESCAPE:
		get_viewport().set_input_as_handled()
		_close()


func _apply_safe_area() -> void:
	SafeArea.apply(_margin)


func _hint_text() -> String:
	if ModRoots.is_android():
		return I18n.t("点「选择文件夹」会打开系统的文件夹选择器。请选一个空文件夹（选择器里可以新建，例如 /storage/emulated/0/vettura），游戏会在里面创建 mods/。")
	return I18n.t("点「选择文件夹」会打开系统的文件夹选择器。请选一个空文件夹，游戏会在里面创建 mods/。之后把车模 / 赛道 / 车库文件夹放进去即可。")


# ---------------------------------------------------------------- 状态

func _refresh() -> void:
	var needs_permission := ModRoots.is_android() \
			and ModRoots.permission_state() != ModRoots.STATE_GRANTED
	_permission_overlay.visible = needs_permission and not _permission_dismissed
	_permission_text.text = ModRoots.permission_hint()
	# 没权限时先别让玩家白跑一趟系统选择器，但「仍然选择」能强行往下走。
	_pick_button.disabled = needs_permission and not _permission_dismissed
	_clear_button.visible = not ModRoots.root().is_empty()
	_current_label.text = I18n.t("当前根目录：%s", [ModRoots.root_label()])
	_self_check.text = _self_check_text()


## 自检：把「权限 / 目录是否存在 / 能不能写 / mods 建没建出来」摊开写。
## 真机上「选完目录但没有 mods/」只看一句错误是查不出原因的。
func _self_check_text() -> String:
	var target := _candidate if not _candidate.is_empty() else ModRoots.root()
	if target.is_empty():
		return I18n.t("自检：还没有可用的根目录。")
	var info := ModRoots.diagnose(target)
	var lines := PackedStringArray()
	if ModRoots.is_android():
		var granted := ModRoots.permission_state() == ModRoots.STATE_GRANTED
		lines.append(I18n.t("权限：%s", [I18n.t("已授权") if granted else I18n.t("未授权")]))
	lines.append(I18n.t("目录：%s · 可写：%s · mods/：%s · %d 个条目", [target,
			I18n.t("是") if bool(info.get("writable", false)) else I18n.t("否"),
			I18n.t("已创建") if bool(info.get("has_mods", false)) else I18n.t("缺失"),
			int(info.get("entries", 0))]))
	if not bool(info.get("exists", false)):
		lines.append(I18n.t("这个路径在当前权限下看不到（不存在，或没有读权限）。"))
	return "\n".join(lines)


func _on_dismiss_pressed() -> void:
	_permission_dismissed = true
	_refresh()


func _on_root_changed(_path: String) -> void:
	_refresh()


func _on_pick_pressed() -> void:
	_status.text = I18n.t("正在等待系统选择器…")
	if ModRoots.pick_root():
		# 长超时先挂上：万一系统压根没把选择器拉起来（焦点不会变），也要有兜底；
		# 从选择器切回前台时会被改短成 6 秒（真正的回调窗口）。
		_watchdog.start(90.0)
		return
	# 平台没有原生对话框时退一步：仍用 Godot 自带的目录对话框（桌面才会走到）。
	_open_fallback_dialog()


## 只在没有原生对话框的平台上用：Godot 自己的 FileDialog（游戏内目录列表）。
func _open_fallback_dialog() -> void:
	var dialog := FileDialog.new()
	dialog.title = I18n.t("选择模组根目录（必须为空文件夹）")
	dialog.access = FileDialog.ACCESS_FILESYSTEM
	dialog.file_mode = FileDialog.FILE_MODE_OPEN_DIR
	dialog.use_native_dialog = false
	dialog.current_dir = ModRoots.start_dir()
	dialog.dir_selected.connect(_apply_selection)
	dialog.canceled.connect(func() -> void: _status.text = I18n.t("已取消选择。"))
	dialog.close_requested.connect(dialog.queue_free)
	add_child(dialog)
	dialog.popup_centered_ratio(0.75)


func _on_root_pick_finished(result: Dictionary) -> void:
	if _watchdog != null:
		_watchdog.stop()
	if not is_inside_tree():
		return
	if String(result.get("code", "")) == ModRoots.CODE_CANCELED:
		_status.text = I18n.t("已取消选择。")
		return
	_candidate = String(result.get("path", ""))
	if not bool(result.get("ok", false)):
		_status.text = _failure_text(result)
		_refresh()
		return
	_announce(String(result.get("path", "")))


## 系统一直没把结果交回来（焦点回来了但信号没发）。
func _on_watchdog_timeout() -> void:
	if ModRoots.is_picking() and is_inside_tree():
		_status.text = I18n.t("系统没有返回选择结果。请再点一次「选择文件夹」，或换一个文件夹试试。")


## 失败时把「系统给了什么 → 我解析成了什么 → 为什么不行」一起写出来。
## 真机上只报一句「文件夹不存在」根本没法判断是没权限、映射错，还是选错了目录。
func _failure_text(result: Dictionary) -> String:
	var text := ModRoots.describe(result)
	var raw := String(result.get("raw", ""))
	var path := String(result.get("path", ""))
	if raw.is_empty():
		return text
	if not path.is_empty() and path != raw:
		text += "\n" + I18n.t("系统返回：%s", [_shorten(raw)])
		text += "\n" + I18n.t("解析为：%s", [path])
	else:
		text += "\n" + I18n.t("系统返回：%s", [_shorten(raw)])
	return text


## 状态区只有几行，长 URI 截断显示（完整内容照旧写进日志）。
func _shorten(value: String) -> String:
	return value if value.length() <= 96 else value.substr(0, 96) + "…"


## 游戏内兜底对话框选完后校验 + 设为根目录；成功就发 `root_selected` 并关掉自己。
func _apply_selection(path: String) -> void:
	var result := ModRoots.set_root(path)
	if not bool(result.get("ok", false)):
		_status.text = ModRoots.describe(result)
		return
	_announce(String(result.get("path", path)))


func _announce(target: String) -> void:
	_status.text = I18n.t("模组根目录已设为：%s", [target])
	_refresh()
	root_selected.emit(target)
	_close()


## 提示要写在**授权卡片里面**：卡片盖在整张面板上，只写 `_status` 会被挡住，
## 表现就是「点了没反应」。见 `_grant_feedback()`。
func _on_grant_pressed() -> void:
	_focus_lost = false
	_grant_stage = 0
	var mode := ModRoots.request_permission()
	if mode.is_empty():
		_grant_feedback(_manual_hint())
		return
	_grant_feedback(I18n.t("已请求打开系统设置：打开「所有文件访问」后返回游戏。"))
	_grant_timer.start()


## 「去授权」2 秒后还没离开游戏前台 = 系统页没打开（ROM 没实现那个 action）。
## 退一步开应用详情页；再不行就把手动步骤写清楚。
func _on_grant_timeout() -> void:
	if _focus_lost or not is_inside_tree():
		return
	if _grant_stage == 0:
		_grant_stage = 1
		if not ModRoots.open_app_details().is_empty():
			_grant_feedback(I18n.t("没跳到「所有文件访问」页，已改为打开应用详情页：进「权限」里打开。"))
			_grant_timer.start()
			return
	_grant_feedback(_manual_hint())


## 两个地方都写：授权卡片里的状态行（卡片盖住面板时唯一的可见处），以及面板
## 自己的状态行（遮罩没显示时，玩家可能点的是「打开系统设置」）。
func _grant_feedback(text: String) -> void:
	_permission_status.text = text
	_status.text = text


## 自动跳转失败时给的手动路径；后面附上 Java 侧走到哪一步（真机排查靠它）。
func _manual_hint() -> String:
	var text := I18n.t("没能自动打开系统设置，请手动进：设置 → 应用 → Vettura → 权限 → 所有文件访问（管理所有文件）。")
	var trace := ModRoots.grant_debug_text()
	if not trace.is_empty():
		text += "\n" + I18n.t("（诊断：%s）", [trace])
	return text


## 「重新检查」：清掉提示与「仍然选择」，重新探一次权限。
func _on_recheck_pressed() -> void:
	_permission_dismissed = false
	_candidate = ""
	_grant_stage = 0
	_permission_status.text = ""
	if _grant_timer != null:
		_grant_timer.stop()
	_refresh()


func _on_clear_pressed() -> void:
	ModRoots.clear_root()
	_status.text = I18n.t("已清除模组根目录设置（磁盘上的文件没有动）。")
	_refresh()


func _close() -> void:
	closed.emit()
	queue_free()
