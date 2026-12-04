extends Node
## 模组根目录（Android 共享存储 / 桌面自选目录）：一层薄封装，负责
## 「用户选一个空文件夹当软件根目录 → 在其中创建 `mods/` → 持久化」。
##
## 为什么移动端必须这样：
## - `user://` 在 Android 上是 `/data/data/<包名>/files`，文件管理器进不去，
##   几 GB 的车模/赛道根本放不进来；
## - SAF（`content://`）只有 Godot 自己能读，Rust 侧的 `std::fs`（KN5/ACD/INI
##   解析、JNI 之外的贴图读取）完全进不去，所以**必须拿真实路径**；
## - 真实路径读取共享存储需要「所有文件访问」（`MANAGE_EXTERNAL_STORAGE`）。
##   没有它时只能引导用户去系统设置里打开，见 `permission_state()`。
##
## 选目录本身用**系统选择器**（`pick_root()` → `DisplayServer.file_dialog_show`）：
## Android 上就是 SAF 的「选择文件夹」界面，桌面是原生对话框。Android 拿到的是
## `content://.../tree/primary%3Avettura`，`resolve_selected_path()` 再把它翻回
## `/storage/emulated/0/vettura` 这种 Rust 读得懂的真实路径。
##
## 桌面端没有这条约束：`ModLibrary` 仍会自动发现 `res://mods`、`user://mods`
## 和可执行文件旁的 `mods/`；这里设置的根目录只是**额外**多加一个扫描根。
##
## 约定：
## - 根目录本身必须是**空文件夹**（或已经是当前根目录、或里面只有 `mods/`），
##   避免用户误选 `Download` 这种塞满东西的目录，让扫描跑到无关文件上；
## - 游戏只往根目录里写三个子目录：
##   `mods/`（导入的车模落 `mods/imported_cars/`）、
##   `logs/`（日志 / 崩溃转储 / 诊断包）、
##   `config/`（玩家可编辑的 `weekends/` 与 `rulesets/`）。
##   不建其它文件，用户随时可以整个目录搬走。

signal root_changed(path: String)
## 系统选择器回来时发一次：`apply_selected_path()` 的结果，用户取消时
## `code == CODE_CANCELED`。用信号而不是让调用方传 Callable——选择器开着的时候
## 面板可能已经被关掉，回调绑在 autoload 上才不会打到已释放的对象。
signal root_pick_finished(result: Dictionary)

const SECTION := "mods"
const KEY_ROOT := "root"
const MODS_DIR_NAME := "mods"
const IMPORT_DIR_NAME := "imported_cars"
## 日志目录名。日志默认落在软件根目录下的 `logs/`（与 `mods/` 同级），
## 因为移动端 `user://` 用户进不去。校验根目录时必须把它算作"自己的目录"。
const LOGS_DIR_NAME := "logs"
## 玩家可编辑配置的目录名（`config/weekends` / `config/rulesets`）。
const CONFIG_DIR_NAME := "config"
const WEEKENDS_DIR_NAME := "weekends"
const RULESETS_DIR_NAME := "rulesets"
## Android 内部共享存储；SD 卡是 `/storage/<UUID>/`，由 `browsable_roots()` 补。
const ANDROID_SHARED_ROOT := "/storage/emulated/0"
## 与 `export_presets.cfg` 的 `package/unique_name` 保持一致：
## 拉起「所有文件访问」系统页需要 `package:<包名>`。
const ANDROID_PACKAGE := "com.vettura.game"
## `Intent.FLAG_ACTIVITY_NEW_TASK`：用 Application 上下文启动 Activity 时必须带。
const FLAG_ACTIVITY_NEW_TASK := 0x10000000
## 「去授权」的降级链（顺序同官方写法）：精确页 → 所有应用列表 → 应用详情页。
const GRANT_ACTIONS := [
	"android.settings.MANAGE_APP_ALL_FILES_ACCESS_PERMISSION",
	"android.settings.MANAGE_ALL_FILES_ACCESS_PERMISSION",
	"android.settings.APPLICATION_DETAILS_SETTINGS",
]

## `validate_root()` / `set_root()` 的结果码。UI 用 `describe()` 翻成人话。
## 结果码：成功。名字不能叫 `OK`——那是内置的 `Error.OK`，会撞车。
const CODE_OK := ""
const ERR_NOT_ABSOLUTE := "not_absolute"
const ERR_MISSING := "missing"
const ERR_NOT_DIR := "not_dir"
const ERR_UNREADABLE := "unreadable"
const ERR_NOT_EMPTY := "not_empty"
const ERR_NOT_WRITABLE := "not_writable"
## 目录可写，但 `mods/` 就是建不出来（少见：分区存储 / 只读挂载）。
const ERR_MODS_DIR := "mods_dir_failed"
## 系统选择器回了一个映射不到真实目录的 URI（例如「下载」这种非存储卷 provider）。
const ERR_UNMAPPED_URI := "unmapped_uri"
## 用户在选择器里按了返回 / 取消（不是错误）。
const CODE_CANCELED := "canceled"

const STATE_GRANTED := "granted"
const STATE_DENIED := "denied"

## 上一次系统选择器的一行诊断（`raw → 真实路径 → 结果码`）。面板在失败时把它
## 显示出来：真机上「选了文件夹却没反应」全靠这行定位是没回调 / 映射错 / 没权限。
var last_pick_debug := ""

## 系统选择器是否还开着（`pick_root()` 成功 → 到回调为止）。
var _picking := false

## 「去授权」到底走到哪一步：面板会把它显示出来，真机排查就靠这几行。
var _grant_trace: PackedStringArray = PackedStringArray()

## 写权限探针文件名；只在选目录时短暂出现，立刻删除。
const WRITE_PROBE := ".vettura_write_probe"


func _ready() -> void:
	# 根目录存在时补建 `mods/` 与 `config/` 子目录（用户可能把文件夹清空了，
	# 或者只同步了车包）。放到空闲帧，别和大厅首帧抢 IO。
	if not root().is_empty():
		call_deferred("ensure_mods_dir")
		call_deferred("ensure_user_dirs")


# ---------------------------------------------------------------- 路径

## 是否 Android 运行时（编辑器里跑 Android 导出验证时为 false）。
func is_android() -> bool:
	return OS.has_feature("android")


## 用户设置的根目录；未设置、或目录已被删掉时返回空字符串。
func root() -> String:
	var stored := String(GameSettings.get_value(SECTION, KEY_ROOT, "")).strip_edges()
	if stored.is_empty():
		return ""
	if not DirAccess.dir_exists_absolute(stored):
		return ""
	return _normalize(stored)


## 根目录下的 `mods/`；没有根目录时返回空字符串（调用方自行回落到 user://）。
func mods_dir() -> String:
	var base := root()
	return "" if base.is_empty() else base.path_join(MODS_DIR_NAME)


## 创建 `mods/`（幂等）；失败返回空字符串。
func ensure_mods_dir() -> String:
	var base := root()
	return "" if base.is_empty() else ensure_mods_dir_for(base)


## 建好根目录下本程序用的**数据子目录**（幂等）：`logs/`、`config/weekends`、
## `config/rulesets`。
##
## 为什么不"用到再建"：移动端这些目录是玩家唯一进得去的地方，空目录本身就是
## 说明书——他一眼看到 `config/rulesets/` 才知道可以往这儿丢赛规。Rust 侧第一
## 次用到时也会建，但那时候玩家已经看不到"可以放"这件事了。
func ensure_user_dirs() -> void:
	ensure_user_dirs_for(root())


func ensure_user_dirs_for(base: String) -> void:
	var target := _normalize(base)
	if target.is_empty():
		return
	for relative in [
		LOGS_DIR_NAME,
		CONFIG_DIR_NAME.path_join(WEEKENDS_DIR_NAME),
		CONFIG_DIR_NAME.path_join(RULESETS_DIR_NAME),
	]:
		DirAccess.make_dir_recursive_absolute(target.path_join(relative))


## 玩家可编辑配置的落点（`<根>/config`）；没有根目录时返回空字符串
## （调用方回落到 `user://`）。
func config_dir() -> String:
	var base := root()
	return "" if base.is_empty() else base.path_join(CONFIG_DIR_NAME)


## 「导入车模」的落点：有根目录时放进共享存储的 `mods/imported_cars/`，
## 否则退回应用私有目录。返回的是可直接给 `ProjectSettings.globalize_path()`
## 的路径（可能是 `user://` 形式）。
func import_dir() -> String:
	var mods := mods_dir()
	return mods.path_join(IMPORT_DIR_NAME) if not mods.is_empty() \
			else "user://%s/%s" % [MODS_DIR_NAME, IMPORT_DIR_NAME]


## 需要引导用户选目录吗：Android 上还没设置根目录。
func needs_setup() -> bool:
	return is_android() and root().is_empty()


## 供 UI 显示的一行说明。
func root_label() -> String:
	var base := root()
	return base if not base.is_empty() else I18n.t("未选择（仅扫描应用内目录）")


## 系统选择器的候选起点：Android 从共享存储根 / SD 卡开始，桌面从「文档」开始。
func browsable_roots() -> PackedStringArray:
	var roots: PackedStringArray = PackedStringArray()
	if is_android():
		if DirAccess.dir_exists_absolute(ANDROID_SHARED_ROOT):
			roots.append(ANDROID_SHARED_ROOT)
		# /storage/emulated 与 /storage/self 是内部存储的别名，直接跳过；
		# 其余形如 `1234-ABCD` 的目录是外置 SD 卡卷。
		for volume: String in DirAccess.get_directories_at("/storage"):
			if volume == "emulated" or volume == "self":
				continue
			roots.append("/storage".path_join(volume))
		return roots
	var desktop := OS.get_system_dir(OS.SYSTEM_DIR_DOCUMENTS)
	if not desktop.is_empty():
		roots.append(desktop)
	var home := OS.get_system_dir(OS.SYSTEM_DIR_DESKTOP)
	if not home.is_empty() and not roots.has(home):
		roots.append(home)
	return roots


## 选择器打开时落在哪个目录：已设根目录就从它开始，否则取 `browsable_roots()` 的第一个。
func start_dir() -> String:
	var base := root()
	if not base.is_empty():
		return base
	var roots := browsable_roots()
	return roots[0] if not roots.is_empty() else ""


# ---------------------------------------------------------------- 系统选择器

## 打开**系统**的文件夹选择器（Android = SAF「选择文件夹」，桌面 = 原生对话框）。
##
## 结果不走 Callable，而是发 `root_pick_finished`（见上面的说明）。返回值只表示
## 「有没有弹出来」；用户取消时同样会发信号，`code == CODE_CANCELED`。
func pick_root() -> bool:
	if not DisplayServer.has_feature(DisplayServer.FEATURE_NATIVE_DIALOG):
		# 只有极少数平台（无原生对话框的嵌入式环境）会走到这里。
		print("[mod-root] 平台没有原生对话框特性，无法拉起系统选择器")
		return false
	var err := DisplayServer.file_dialog_show(
			I18n.t("选择模组根目录（必须为空文件夹）"),
			start_dir(), "", false, DisplayServer.FILE_DIALOG_MODE_OPEN_DIR,
			PackedStringArray(), Callable(self, "_on_system_dir_picked"))
	if err != OK:
		print("[mod-root] file_dialog_show 失败：%d" % err)
		return false
	_picking = true
	print("[mod-root] 已请求系统选择器，起点=%s" % start_dir())
	return true


## 系统选择器是否还在等结果：面板用它在「切回前台」时启动看门狗。
func is_picking() -> bool:
	return _picking


## `DisplayServer.file_dialog_show()` 的回调（`FILE_DIALOG_MODE_OPEN_DIR`）。
func _on_system_dir_picked(ok: bool, paths: PackedStringArray, _filter_index: int) -> void:
	_picking = false
	if not ok or paths.is_empty():
		print("[mod-root] 选择器取消或返回空：ok=%s paths=%s" % [ok, paths])
		root_pick_finished.emit({"ok": false, "code": CODE_CANCELED,
				"entries": 0, "dirs": 0, "files": 0})
		return
	root_pick_finished.emit(apply_selected_path(paths[0]))


## 把系统选择器的返回值翻成**真实文件系统路径**：
## - 桌面 / 编辑器：本来就是 `/Users/...` 这样的绝对路径，原样返回；
## - Android：SAF 回的是 `content://.../tree/<document-id>`，document-id 形如
##   `primary:vettura/cars`（内部存储）或 `1A2B-3C4D:foo`（SD 卡），
##   按卷标映射回 `/storage/...`；
## - 映射不出来（第三方网盘等没有卷标的 provider）返回空字符串。
##
## 一个 URI 可能对应多个候选路径（见 `candidate_paths()`），这里优先返回
## 磁盘上真的存在的那个，全都存在不了时退回第一个候选——让后面的校验去报
## 「文件夹不存在」，而不是在这里猜。
func resolve_selected_path(raw: String) -> String:
	var options := candidate_paths(raw)
	if options.is_empty():
		return ""
	for option: String in options:
		if DirAccess.dir_exists_absolute(option):
			return option
	return options[0]


## 一个选择结果可能对应的所有真实路径（按可信度排序）。
##
## 为什么要多候选：SAF 的 tree id 除了标准的 `primary:vettura`，有的 provider /
## 有的机型会把它再包一层，回成
## `tree/primary%3Avettura/document/primary%3Avettura`；按整串映射会得到
## `/storage/emulated/0/vettura/document/primary:vettura` 这种不存在的路径。
## 与其猜规则，不如把「原样」和「在 `/document/` 处截断」都试一遍。
func candidate_paths(raw: String) -> PackedStringArray:
	var options: PackedStringArray = PackedStringArray()
	var value := _strip_scheme(raw)
	if value.is_empty():
		return options
	if value.begins_with("/"):
		options.append(_normalize(value))
		return options
	if not value.begins_with("content://"):
		return options

	# tree URI（选文件夹）/ document URI（选文件）的路径段。
	var marker := "/tree/"
	var offset := value.find(marker)
	if offset < 0:
		marker = "/document/"
		offset = value.find(marker)
	if offset < 0:
		return options
	var document_id := value.substr(offset + marker.length()).uri_decode()
	# 少数 provider 会在 tree id 后面挂 `/children`；注意别按第一个 `/` 截断——
	# 文档 id 本身就可以带子路径（`primary%3Avettura%2Fmods`）。
	if document_id.ends_with("/children"):
		document_id = document_id.substr(0, document_id.length() - "/children".length())

	var separator := document_id.find(":")
	if separator <= 0:
		return options
	var volume := document_id.substr(0, separator)
	var relative := document_id.substr(separator + 1)
	var base := ""
	if volume == "primary":
		base = _primary_storage()
	elif volume == "downloads":
		# 「下载」provider（系统选择器的默认落脚点之一）：tree id `downloads:foo`
		# 对应 `<内部存储>/Download/foo`。老版本这里直接拒绝，结果玩家在下载目录
		# 新建的文件夹怎么选都不生效。
		base = _primary_storage().path_join("Download")
	elif volume == "home":
		# DocumentsUI 的「文档」根。
		base = _primary_storage().path_join("Documents")
	elif _is_volume_id(volume):
		base = "/storage".path_join(volume)
	if base.is_empty():
		return options
	# 个别 provider 会给出 `primary:/vettura` 这种多一个斜杠的写法。
	while relative.begins_with("/"):
		relative = relative.substr(1)
	base = _normalize(base)
	for variant: String in [relative,
			_cut_at(relative, "/document/"), _cut_at(relative, "/tree/"),
			_cut_at(relative, "/document")]:
		var candidate := base if variant.is_empty() else _normalize(base.path_join(variant))
		if not options.has(candidate):
			options.append(candidate)
	return options


## 选择器返回后的一站式处理：挑候选路径 → 校验 → 设为根目录。
## 返回值是 `set_root()` 的结果（额外带 `raw` / `path`）；映射失败时 `code`
## 为 `ERR_UNMAPPED_URI`。
func apply_selected_path(raw: String) -> Dictionary:
	var options := candidate_paths(raw)
	if options.is_empty():
		last_pick_debug = "无法从 %s 解析出真实路径" % raw
		print("[mod-root] ", last_pick_debug)
		var failed := _result(ERR_UNMAPPED_URI, 0, 0, 0)
		failed["raw"] = raw
		return failed
	var chosen := options[0]
	for option: String in options:
		if DirAccess.dir_exists_absolute(option):
			chosen = option
			break
	var result := set_root(chosen)
	result["raw"] = raw
	result["path"] = chosen
	last_pick_debug = "%s → %s（%d 个候选）→ %s" % [raw, chosen, options.size(),
			"OK" if bool(result.get("ok", false)) else String(result.get("code", "?"))]
	print("[mod-root] 选择结果：", last_pick_debug)
	return result


# ---------------------------------------------------------------- 校验 / 设置

## 校验一个目录能不能当根目录。
##
## 返回 `{ok, code, entries, dirs, files}`：`entries` 是直接子项总数（不递归），
## 供 UI 提示「还有 N 个条目」。写入探针会真的建一个临时文件再删掉，
## 所以权限不足能在这一步就报出来，而不是等到加载 KN5 才失败。
func validate_root(path: String) -> Dictionary:
	var target := _normalize(path)
	if target.is_empty() or not target.is_absolute_path():
		return _result(ERR_NOT_ABSOLUTE, 0, 0, 0)
	if not DirAccess.dir_exists_absolute(target):
		# Android 上没有「所有文件访问」时，共享存储里的目录也会表现得「不存在」
		# （stat 直接失败）。这时报权限问题才有用，报「文件夹不存在」只会让人
		# 以为自己选错了地方。应用私有目录不受这个影响，排除掉。
		if is_android() and not target.begins_with("/data/") \
				and permission_state() == STATE_DENIED:
			return _result(ERR_UNREADABLE, 0, 0, 0)
		return _result(ERR_NOT_DIR if FileAccess.file_exists(target) else ERR_MISSING,
				0, 0, 0)
	if DirAccess.open(target) == null:
		# 目录在、但打不开：Android 上没有存储权限时就是这个表现。
		return _result(ERR_UNREADABLE, 0, 0, 0)

	var dirs: PackedStringArray = DirAccess.get_directories_at(target)
	var files: PackedStringArray = DirAccess.get_files_at(target)
	var total := dirs.size() + files.size()
	# 允许三种情况：空目录、已经是当前根目录（里面自然有 mods/）、
	# 或只含**本程序自己会创建**的子目录（`mods/` 与 `logs/`）——最后这条很实际：
	# 日志默认落在 `<根目录>/logs`，不认它的话，用户清掉设置后重选同一个目录
	# 会被判"非空"，指着自家生成的两个文件夹骂人。
	var only_ours := files.size() == 0 and dirs.size() > 0
	for name in dirs:
		if name != MODS_DIR_NAME and name != LOGS_DIR_NAME and name != CONFIG_DIR_NAME:
			only_ours = false
			break
	if total > 0 and target != root() and not only_ours:
		return _result(ERR_NOT_EMPTY, total, dirs.size(), files.size())
	if not _can_write(target):
		return _result(ERR_NOT_WRITABLE, total, dirs.size(), files.size())
	return {"ok": true, "code": CODE_OK, "entries": total,
			"dirs": dirs.size(), "files": files.size(), "path": target}


## 设为根目录：校验 → 建 `mods/` → 落盘 → 广播。失败时原样返回校验结果。
func set_root(path: String) -> Dictionary:
	var result := validate_root(path)
	if not bool(result.get("ok", false)):
		return result
	var target := String(result.get("path", ""))
	if ensure_mods_dir_for(target).is_empty():
		# 文件夹本身能写（验证时探针成功）却建不出 mods/：单独报，别和权限混在一起。
		return _result(ERR_MODS_DIR, int(result.get("entries", 0)),
				int(result.get("dirs", 0)), int(result.get("files", 0)))
	# 顺手把 `logs/`、`config/weekends`、`config/rulesets` 建出来，玩家一眼能看到
	# 该往哪儿放东西。
	ensure_user_dirs_for(target)
	GameSettings.set_value(SECTION, KEY_ROOT, target)
	GameSettings.save()
	root_changed.emit(target)
	return result


## 清掉根目录设置（只改配置，不动磁盘）。
func clear_root() -> void:
	if String(GameSettings.get_value(SECTION, KEY_ROOT, "")).is_empty():
		return
	GameSettings.set_value(SECTION, KEY_ROOT, "")
	GameSettings.save()
	root_changed.emit("")


## 把结果码翻成给玩家看的说明。带 `%s` / `%d` 的模板走 `I18n.t()` 格式化。
func describe(result: Dictionary) -> String:
	var code := String(result.get("code", CODE_OK))
	var entries := int(result.get("entries", 0))
	match code:
		CODE_OK:
			return I18n.t("这个文件夹可以用作模组根目录。")
		CODE_CANCELED:
			return I18n.t("已取消选择。")
		ERR_NOT_ABSOLUTE:
			return I18n.t("请选择一个真实存在的文件夹路径。")
		ERR_MISSING:
			return I18n.t("文件夹不存在。")
		ERR_NOT_DIR:
			return I18n.t("这是一个文件，不是文件夹。")
		ERR_UNREADABLE:
			return I18n.t("读不了这个文件夹：Android 需要在系统设置里打开「所有文件访问」权限。")
		ERR_NOT_EMPTY:
			return I18n.t("这个文件夹里还有 %d 个条目（文件夹 %d · 文件 %d）。请在系统选择器里新建一个空文件夹（例如 vettura）再选它。",
					[entries, int(result.get("dirs", 0)), int(result.get("files", 0))])
		ERR_NOT_WRITABLE:
			return I18n.t("没有写入权限：无法在这个文件夹里创建 mods/。")
		ERR_MODS_DIR:
			return I18n.t("这个文件夹能写文件，但创建 mods/ 子文件夹失败了（可能是系统的存储限制）。换一个文件夹试试，例如内部存储根目录下的 vettura。")
		ERR_UNMAPPED_URI:
			return I18n.t("系统选择器返回的位置没法对应到真实文件夹（可能是网盘 / 第三方文件管理器提供的目录）。请选「内部存储」或「下载」里的文件夹。")
	return I18n.t("无法使用这个文件夹。")


# ---------------------------------------------------------------- Android 权限

## 共享存储可读可写吗：`granted` / `denied`（非 Android 恒为 granted）。
##
## 判定以**真实写入**为准：我们真正需要的是「能在共享存储里建目录 / 写文件」，
## 「目录能不能列出来」并不等价——Android 11+ 未授权时也可能列出一部分目录，
## 老实现因此会把「没权限」误判成「已授权」，玩家选完目录才发现建不出 `mods/`。
func permission_state() -> String:
	if not is_android():
		return STATE_GRANTED
	var probe_root := root()
	if probe_root.is_empty():
		probe_root = _primary_storage()
	if DirAccess.dir_exists_absolute(probe_root) and _can_write(probe_root):
		return STATE_GRANTED
	# 写入失败时再看系统开关：有的机型不允许写内部存储根，但根目录在别处
	# （SD 卡 / 应用私有目录）时依然能用。
	var manager: Variant = _is_external_storage_manager()
	if manager is bool and bool(manager):
		return STATE_GRANTED
	return STATE_DENIED


## 目录自检：面板把结果显示出来，真机上「选完没建出 mods/」一眼就能看出卡在哪。
## `path` 为空时检查当前根目录。
func diagnose(path: String = "") -> Dictionary:
	var target := _normalize(path) if not path.is_empty() else root()
	var info := {"path": target, "exists": false, "writable": false,
			"has_mods": false, "entries": 0}
	if target.is_empty() or not DirAccess.dir_exists_absolute(target):
		return info
	var dirs: PackedStringArray = DirAccess.get_directories_at(target)
	var files: PackedStringArray = DirAccess.get_files_at(target)
	info["exists"] = true
	info["entries"] = dirs.size() + files.size()
	info["has_mods"] = dirs.has(MODS_DIR_NAME)
	info["writable"] = _can_write(target)
	return info


## 申请共享存储权限：Android 11+ 只能去系统设置里开「所有文件访问」，
## 更老的系统直接弹运行时权限对话框。返回是否已发起。
func request_permission() -> String:
	if not is_android():
		return ""
	var release := OS.get_version()
	if release.is_valid_int() and int(release) <= 10:
		# 老系统的存储权限还是普通运行时权限，能直接弹框。
		OS.request_permission("android.permission.WRITE_EXTERNAL_STORAGE")
		return "runtime"
	return open_storage_settings()


## 拉起系统的「所有文件访问」授权页；返回实际使用的 action（空字符串 = 全部失败）。
##
## 三个坑（都在真机上踩过 / 从 `java_class_wrapper.cpp` 里确认过）：
## 1. `OS.shell_open("package:…")` 在 Android 上必失败——Godot 把它包成
##    `Intent(ACTION_VIEW)`，`package:` 没有 Activity 能处理；
## 2. `JavaClassWrapper` 生成方法表用的是 `getDeclaredMethods()`（**只含本类声明的
##    方法**），但 `JavaObject::callp()` 会沿父类链查找，所以
##    `activity.startActivity(intent)` 能走到 `ContextWrapper.startActivity`；
## 3. 静态入口必须是类自己声明的：`Godot.getInstance(Context)` 是 public static，
##    拿到 Godot 实例后再 `getActivity()` 就是**真正的 Activity**——和官方写法一致。
##    用 Application 起 Activity 还得自己加 `FLAG_ACTIVITY_NEW_TASK`，而且部分 ROM
##    会把它开在别的任务里，这就是「点了没反应」的由来。
##
## 降级链和官方 Kotlin 一致：精确页 → 「所有应用」列表页 → 应用详情页。
func open_storage_settings() -> String:
	_grant_trace.clear()
	if not is_android():
		return ""
	var activity: Variant = _activity_context()
	if activity != null:
		_trace("Activity 上下文就绪")
		# Activity 自己启动页签，不需要 NEW_TASK。
		var used := _try_actions(activity, false)
		if not used.is_empty():
			return used
	else:
		_trace("拿不到 Activity")
	# 退路：Application 上下文（必须带 NEW_TASK）。
	var application: Variant = _app_context()
	if application != null:
		_trace("改用 Application 上下文 + NEW_TASK")
		var used := _try_actions(application, true)
		if not used.is_empty():
			return used
	else:
		_trace("拿不到 Application")
	return ""


## 应用详情页（设置 → 应用 → Vettura）：所有机型都有，里面能进「权限」。
func open_app_details() -> String:
	if not is_android():
		return ""
	var new_task := false
	var context: Variant = _activity_context()
	if context == null:
		context = _app_context()
		new_task = true
	if context == null:
		return ""
	if _start_settings_intent(context,
			"android.settings.APPLICATION_DETAILS_SETTINGS", new_task):
		_trace("已请求打开应用详情页")
		return "android.settings.APPLICATION_DETAILS_SETTINGS"
	return ""


## 依次尝试各个 action，返回第一个「至少把调用发出去了」的。
func _try_actions(context: Variant, new_task: bool) -> String:
	for action: String in GRANT_ACTIONS:
		if _start_settings_intent(context, action, new_task):
			print("[mod-root] 已请求打开：%s" % action)
			return action
	return ""


## 构造 `Intent(action, package:<本包>)` 并 `startActivity`。
## 返回值只表示「调用发出去了」；真的跳没跳由面板的焦点变化判断。
func _start_settings_intent(context: Variant, action: String, new_task: bool) -> bool:
	var intent: Variant = _new_java("android.content.Intent")
	if intent == null:
		_trace("Intent 构造失败")
		return false
	intent.call("setAction", action)
	# 「所有应用」列表页不带 data（带了反而不认）；精确页 / 详情页要 package: URI。
	if not action.contains("MANAGE_ALL_FILES"):
		var uri_class: Variant = _wrap_class("android.net.Uri")
		if uri_class != null:
			var uri: Variant = uri_class.call("parse", "package:" + ANDROID_PACKAGE)
			if uri != null:
				intent.call("setData", uri)
	if new_task:
		intent.call("addFlags", FLAG_ACTIVITY_NEW_TASK)
	# 先问 PackageManager 有没有页面能处理：`startActivity` 抛
	# ActivityNotFoundException 会留下 pending 的 Java 异常，之后所有 JNI 调用
	# 都会跟着报错，比「没反应」更糟。
	if not _can_handle(context, intent):
		_trace("系统没有「%s」页面" % _action_label(action))
		return false
	if _java_has(context, "startActivity"):
		context.call("startActivity", intent)
		_trace("已调用 startActivity(%s)" % _action_label(action))
		return true
	_trace("上下文没有 startActivity")
	return false


## 系统里有没有能处理这个 Intent 的页面。
func _can_handle(context: Variant, intent: Variant) -> bool:
	if not _java_has(context, "getPackageManager"):
		return true  # 判断不了就试，反正后面还有降级
	var manager: Variant = context.call("getPackageManager")
	if manager == null:
		return true
	var resolved: Variant = manager.call("queryIntentActivities", intent, 0)
	if resolved == null:
		return true
	var count: Variant = resolved.call("size")
	return count is int and int(count) > 0


func _action_label(action: String) -> String:
	if action.contains("MANAGE_APP_ALL_FILES"):
		return "所有文件访问"
	if action.contains("MANAGE_ALL_FILES"):
		return "所有文件访问列表"
	if action.contains("APPLICATION_DETAILS"):
		return "应用详情"
	return action


## 真正的 Activity：`Godot.getInstance(application).getActivity()`。
## 比 `ActivityThread` 反射稳，也是官方 Android 代码里推荐的入口。
func _activity_context() -> Variant:
	var application: Variant = _app_context()
	if application == null:
		_trace("没有 Application，无法取 Activity")
		return null
	var godot_class: Variant = _wrap_class("org.godotengine.godot.Godot")
	if godot_class == null:
		_trace("Godot 类不可用")
		return null
	var instance: Variant = godot_class.call("getInstance", application)
	if instance == null:
		_trace("Godot.getInstance() 返回 null")
		return null
	var activity: Variant = instance.call("getActivity")
	if activity == null:
		_trace("getActivity() 返回 null")
		return null
	return activity


## 记一行「去授权」诊断：打日志，也给面板显示（真机上只能靠这几行定位）。
func _trace(line: String) -> void:
	_grant_trace.append(line)
	print("[mod-root] ", line)


## 面板显示用的诊断串。
func grant_debug_text() -> String:
	return " → ".join(_grant_trace)


## 权限说明（设置页/选择器共用）。
func permission_hint() -> String:
	return I18n.t("Android 需要「所有文件访问」权限才能读取共享存储里的车模与赛道。\n请在 设置 → 应用 → Vettura → 权限 中打开「所有文件访问（管理所有文件）」，然后回到游戏点「重新检查」。")


func _is_external_storage_manager() -> Variant:
	var environment: Variant = _wrap_class("android.os.Environment")
	if environment == null:
		return null
	var value: Variant = environment.call("isExternalStorageManager")
	return value if value is bool else null


## 内部共享存储的真实绝对路径（多用户 / 分身应用下不是固定 `/storage/emulated/0`）。
## 拿不到时退回常量，保证 SAF 的 `primary:` 卷仍能映射。
func _primary_storage() -> String:
	var environment: Variant = _wrap_class("android.os.Environment")
	if environment != null:
		var directory: Variant = environment.call("getExternalStorageDirectory")
		if directory != null:
			var path := String(directory.call("getAbsolutePath"))
			if path.begins_with("/"):
				return _normalize(path)
	return ANDROID_SHARED_ROOT


## SD 卡的卷标形如 `1A2B-3C4D`（4+4 位十六进制），对应 `/storage/1A2B-3C4D`。
func _is_volume_id(value: String) -> bool:
	if value.length() != 9 or value[4] != "-":
		return false
	for index in value.length():
		if index == 4:
			continue
		var character := value[index]
		var is_digit := character >= "0" and character <= "9"
		var is_hex := character.to_lower() >= "a" and character.to_lower() <= "f"
		if not is_digit and not is_hex:
			return false
	return true


## 拿一个能 `startActivity` 的 Context。
##
## Godot 没有把 Activity 暴露给脚本，这里用 `ActivityThread.currentApplication()`
## （进程内单例，返回 Application）。拿不到时返回 null，调用方回落到
## `OS.shell_open()`。
func _app_context() -> Variant:
	# 三条路都试：`ActivityThread` 是隐藏 API，个别 ROM 会拒绝；多留后路。
	var thread: Variant = _wrap_class("android.app.ActivityThread")
	if thread != null:
		var application: Variant = thread.call("currentApplication")
		if application != null:
			return application
		var instance: Variant = thread.call("currentActivityThread")
		if instance != null:
			var via_thread: Variant = instance.call("getApplication")
			if via_thread != null:
				return via_thread
	var globals: Variant = _wrap_class("android.app.AppGlobals")
	if globals != null:
		var via_globals: Variant = globals.call("getInitialApplication")
		if via_globals != null:
			return via_globals
	return null


## `JavaClassWrapper` 只在 Android 平台注册；桌面/编辑器里返回 null。
## 用 `Engine.get_singleton()` 而不是全局标识符，桌面端脚本才不会解析失败。
func _wrap_class(java_class: String) -> Variant:
	if not Engine.has_singleton("JavaClassWrapper"):
		return null
	var wrapper: Variant = Engine.get_singleton("JavaClassWrapper")
	if wrapper == null:
		return null
	var wrapped: Variant = wrapper.call("wrap", java_class)
	return wrapped if wrapped != null else null


## 构造一个 Java 实例。
##
## 坑：`JavaClass` 的方法表是**动态**的，`has_method()` 看不到里面的 Java 方法，
## 而且 4.7 把构造器注册在**类简名**下（`Intent`、`Uri`），不是老文档里的 `new`。
## 之前用 `has_method("new")` 当守门，结果一个 Java 调用都没执行过（按钮点了没反应）。
func _new_java(class_path: String) -> Variant:
	var java_class: Variant = _wrap_class(class_path)
	if java_class == null:
		return null
	var simple := class_path.get_slice(".", class_path.get_slice_count(".") - 1)
	if _java_has(java_class, simple):
		var instance: Variant = java_class.call(simple)
		if instance != null:
			return instance
	if _java_has(java_class, "new"):
		return java_class.call("new")
	return null


## Java 对象上有没有某个方法：用 `JavaClass/JavaObject` 自己的 `has_java_method()`，
## 判断不了就当作「有」，交给调用处按返回值 null 处理。
func _java_has(target: Variant, method: String) -> bool:
	if target == null:
		return false
	if target.has_method("has_java_method"):
		return bool(target.call("has_java_method", method))
	return true


# ---------------------------------------------------------------- 内部

func _normalize(path: String) -> String:
	var result := path.strip_edges()
	while result.length() > 1 and result.ends_with("/"):
		result = result.substr(0, result.length() - 1)
	return result


## 去掉 `file://` 前缀（有的平台直接回文件 URL）。
func _strip_scheme(path: String) -> String:
	var value := path.strip_edges()
	if value.begins_with("file://"):
		value = value.substr("file://".length())
	return value


## 在 `marker` 处截断（不含 marker）；没有 marker 时原样返回。
func _cut_at(value: String, marker: String) -> String:
	var index := value.find(marker)
	return value.substr(0, index) if index > 0 else value


func _result(code: String, entries: int, dirs: int, files: int) -> Dictionary:
	return {"ok": false, "code": code, "entries": entries,
			"dirs": dirs, "files": files}


## 在指定根目录（而不是当前根目录）里补建 mods/；`set_root()` 用。
##
## 以**磁盘结果**为准：`make_dir_recursive_absolute()` 在 Android 上对某些路径会
## 返回 OK 却没真建出来（分区存储 / 权限不足时尤其常见），所以建完一定回读确认，
## 失败再换一种写法（从父目录单步 `make_dir()`）。
func ensure_mods_dir_for(base: String) -> String:
	var target := _normalize(base)
	if target.is_empty():
		return ""
	var mods := target.path_join(MODS_DIR_NAME)
	if DirAccess.dir_exists_absolute(mods):
		return mods
	DirAccess.make_dir_recursive_absolute(mods)
	if DirAccess.dir_exists_absolute(mods):
		return mods
	var parent := DirAccess.open(target)
	if parent != null:
		parent.make_dir(MODS_DIR_NAME)
	# 返回值一概不信，只认 `dir_exists_absolute()`。
	return mods if DirAccess.dir_exists_absolute(mods) else ""


func _can_write(path: String) -> bool:
	var probe := path.path_join(WRITE_PROBE)
	var file := FileAccess.open(probe, FileAccess.WRITE)
	if file == null:
		return false
	file.store_string("vettura")
	file.close()
	DirAccess.remove_absolute(probe)
	return true
