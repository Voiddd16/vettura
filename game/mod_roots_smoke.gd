extends Node
## `ModRoots` 无头冒烟：模组根目录的校验、创建 mods/、持久化与 ModLibrary 收录。
##
## 用 `user://` 下的临时目录模拟「用户在共享存储里挑的空文件夹」，因此在
## 桌面 headless 和 Android 上都能跑（Android 上就是应用私有目录，语义一致）。
##
## ```bash
## godot --headless --path . res://game/mod_roots_smoke.tscn
## ```

const BASE := "user://mod_roots_smoke_tmp"

var _ok := true
var _original_root := ""


func _ready() -> void:
	_original_root = String(GameSettings.get_value("mods", "root", ""))
	_remove_recursive(ProjectSettings.globalize_path(BASE))
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(BASE))

	_test_missing_and_file()
	_test_not_empty()
	_test_own_dirs_only()
	_test_empty_root_flow()
	_test_reselect_and_clear()
	_test_resolve_selected_path()
	await _test_picker_scene()

	# 收尾：恢复玩家原来的根目录，删掉临时目录，重建索引。
	GameSettings.set_value("mods", "root", _original_root)
	GameSettings.save()
	_remove_recursive(ProjectSettings.globalize_path(BASE))
	ModLibrary.rescan()

	if _ok:
		print("[mod-roots-smoke] PASS")
		get_tree().quit(0)
	else:
		push_error("[mod-roots-smoke] FAIL")
		get_tree().quit(1)


## 不存在的目录 / 一个普通文件，都不能当根目录。
func _test_missing_and_file() -> void:
	var missing := _path("missing")
	_expect_code("不存在的目录", ModRoots.validate_root(missing), ModRoots.ERR_MISSING)

	var file_path := _dir("with_file").path_join("note.txt")
	_file(file_path)
	_expect_code("文件不是目录", ModRoots.validate_root(file_path), ModRoots.ERR_NOT_DIR)


## 非空目录必须被拒绝，并且报出条目数。
func _test_not_empty() -> void:
	var busy := _dir("busy")
	_file(busy.path_join("a.txt"))
	DirAccess.make_dir_recursive_absolute(busy.path_join("sub"))
	var result := ModRoots.validate_root(busy)
	_expect_code("非空目录", result, ModRoots.ERR_NOT_EMPTY)
	if int(result.get("entries", 0)) != 2:
		_fail("非空目录条目数应为 2，实际 %d" % int(result.get("entries", 0)))


## 只含本程序自己创建的子目录（`mods/` + `logs/`）时，必须仍被接受。
##
## 回归用：日志默认落在 `<根目录>/logs`，如果校验只认 `mods/`，用户清掉设置后
## 重选同一个目录会被判"非空"——指着自家生成的两个文件夹报错。
func _test_own_dirs_only() -> void:
	var root := _dir("own_dirs")
	DirAccess.make_dir_recursive_absolute(root.path_join("mods"))
	DirAccess.make_dir_recursive_absolute(root.path_join("logs"))
	DirAccess.make_dir_recursive_absolute(root.path_join("config/rulesets"))
	var result := ModRoots.validate_root(root)
	if not bool(result.get("ok", false)):
		_fail("只含 mods/ + logs/ + config/ 的目录不该被判为无效：%s" % ModRoots.describe(result))
	# 多一个陌生目录就要拒绝：这条防的是"误选 Download"。
	var strange := _dir("own_dirs_strange")
	DirAccess.make_dir_recursive_absolute(strange.path_join("mods"))
	DirAccess.make_dir_recursive_absolute(strange.path_join("logs"))
	DirAccess.make_dir_recursive_absolute(strange.path_join("photos"))
	_expect_code("含陌生目录", ModRoots.validate_root(strange), ModRoots.ERR_NOT_EMPTY)


## 空目录 → 设为根目录 → 自动建 mods/ → ModLibrary 能扫到里面的车。
func _test_empty_root_flow() -> void:
	var root := _dir("root")
	var result := ModRoots.set_root(root)
	if not bool(result.get("ok", false)):
		_fail("空目录设为根目录失败：%s" % ModRoots.describe(result))
		return
	if String(GameSettings.get_value("mods", "root", "")) != root:
		_fail("根目录没有写进设置：%s" % String(GameSettings.get_value("mods", "root", "")))
	var mods := ModRoots.mods_dir()
	if mods != root.path_join("mods"):
		_fail("mods 目录路径不对：%s" % mods)
	if not DirAccess.dir_exists_absolute(mods):
		_fail("没有在根目录里创建 mods/：%s" % mods)
	# 数据子目录：日志与玩家可编辑配置（`config/weekends`、`config/rulesets`）。
	for relative in ["logs", "config/weekends", "config/rulesets"]:
		if not DirAccess.dir_exists_absolute(root.path_join(relative)):
			_fail("没有在根目录里创建 %s/" % relative)
	if ModRoots.config_dir() != root.path_join("config"):
		_fail("config_dir() 不对：%s" % ModRoots.config_dir())
	if ModRoots.import_dir() != mods.path_join("imported_cars"):
		_fail("导入目录没有跟着根目录走：%s" % ModRoots.import_dir())
	if not ModLibrary.roots().has(mods):
		_fail("ModLibrary 没有把 %s 当成扫描根" % mods)

	# 造一台合成车，确认收录链路通（分类逻辑本身由 mod_library_smoke 覆盖）。
	var car := mods.path_join("pack/cars/smoke_car")
	DirAccess.make_dir_recursive_absolute(car)
	_file(car.path_join("data.acd"))
	_file(car.path_join("smoke_car.kn5"))
	ModLibrary.rescan()
	var entry = ModLibrary.find(car)
	if entry == null or entry.kind != "car":
		_fail("根目录里的车模没有被收录：%s" % car)

	# 自检（面板展示用）要如实反映磁盘：存在 / 可写 / mods 建出来了。
	var info := ModRoots.diagnose(root)
	if not bool(info.get("exists", false)) or not bool(info.get("writable", false)) \
			or not bool(info.get("has_mods", false)):
		_fail("diagnose 没有反映真实状态：%s" % [info])
	var missing := ModRoots.diagnose(_path("nope"))
	if bool(missing.get("exists", false)):
		_fail("diagnose 把不存在的目录报成了存在")

	# mods/ 不存在时 `ensure_mods_dir_for()` 要能补出来（以磁盘为准，不信返回值）。
	var fresh := _dir("fresh")
	var created := ModRoots.ensure_mods_dir_for(fresh)
	if created != fresh.path_join("mods") or not DirAccess.dir_exists_absolute(created):
		_fail("ensure_mods_dir_for 没有真的建出 mods/：%s" % created)

	# 重新校验当前根目录（此时里面已经有 mods/）必须仍然合法。
	var again := ModRoots.validate_root(root)
	if not bool(again.get("ok", false)):
		_fail("当前根目录不该被判为无效：%s" % ModRoots.describe(again))


## 清除根目录后，共享存储里的 mod 立刻从索引里消失。
func _test_reselect_and_clear() -> void:
	var root := _dir("root")
	ModRoots.set_root(root)
	ModRoots.clear_root()
	if not ModRoots.root().is_empty():
		_fail("清除根目录后 root() 仍返回 %s" % ModRoots.root())
	if not ModRoots.mods_dir().is_empty():
		_fail("清除根目录后 mods_dir() 仍返回 %s" % ModRoots.mods_dir())
	ModLibrary.rescan()
	if ModLibrary.find(root.path_join("mods/pack/cars/smoke_car")) != null:
		_fail("清除根目录后仍能扫到测试车模")


## 系统选择器的返回值 → 真实路径：Android 给的是 SAF 的 content:// tree URI。
func _test_resolve_selected_path() -> void:
	var shared := ModRoots.ANDROID_SHARED_ROOT
	# 内部存储：primary:<相对路径>，`%3A` = ":"，`%2F` = "/"。
	var primary := ModRoots.resolve_selected_path(
			"content://com.android.externalstorage.documents/tree/primary%3Avettura")
	if primary != shared.path_join("vettura"):
		_fail("primary 卷映射不对：%s" % primary)
	var nested := ModRoots.resolve_selected_path(
			"content://com.android.externalstorage.documents/tree/primary%3Avettura%2Fmods")
	if nested != shared.path_join("vettura/mods"):
		_fail("primary 子目录映射不对：%s" % nested)
	# 未编码的 URI（有些 provider 不给转义）也要能处理。
	var plain := ModRoots.resolve_selected_path(
			"content://com.android.externalstorage.documents/tree/primary:vettura")
	if plain != shared.path_join("vettura"):
		_fail("未编码 tree URI 映射不对：%s" % plain)
	# SD 卡卷标是 4-4 位十六进制。
	var sdcard := ModRoots.resolve_selected_path(
			"content://com.android.externalstorage.documents/tree/1A2B-3C4D%3Acars%2Fgt3")
	if sdcard != "/storage/1A2B-3C4D/cars/gt3":
		_fail("SD 卡卷映射不对：%s" % sdcard)
	# 桌面 / 兜底对话框给的就是绝对路径。
	if ModRoots.resolve_selected_path("/storage/emulated/0/vettura/") \
			!= shared.path_join("vettura"):
		_fail("绝对路径没有被规范化：%s"
				% ModRoots.resolve_selected_path("/storage/emulated/0/vettura/"))
	if ModRoots.resolve_selected_path("file:///tmp/vettura") != "/tmp/vettura":
		_fail("file:// 没有被剥掉 scheme")
	# 「下载」provider 是系统选择器的默认落脚点：`downloads:foo` → <内部存储>/Download/foo。
	# 老版本把它整个拒掉，玩家在下载目录里建的文件夹怎么选都不生效。
	var downloads := "content://com.android.providers.downloads.documents/tree/downloads%3Avettura"
	if ModRoots.resolve_selected_path(downloads) != shared.path_join("Download/vettura"):
		_fail("下载 provider 映射不对：%s" % ModRoots.resolve_selected_path(downloads))
	if ModRoots.resolve_selected_path(
			"content://com.android.providers.media.documents/tree/home%3Acars") \
			!= shared.path_join("Documents/cars"):
		_fail("home provider 映射不对")
	# 没有卷标的第三方 provider（网盘）仍然要明确拒绝，而不是猜一个路径。
	var foreign := "content://com.example.cloud/tree/whatever%3Afoo"
	if not ModRoots.resolve_selected_path(foreign).is_empty():
		_fail("无卷标 provider 不该映射出路径")
	_expect_code("无卷标 provider", ModRoots.apply_selected_path(foreign),
			ModRoots.ERR_UNMAPPED_URI)

	# 有的 provider 把 tree id 再包一层 `/document/<同一个 id>`：整串映射会得到
	# `/storage/emulated/0/vettura/document/primary:vettura` 这种不存在的路径。
	# 候选里必须同时有「原样」和「截断后」两个，才可能命中真实目录。
	var wrapped := "content://com.android.externalstorage.documents/tree/primary%3Avettura/document/primary%3Avettura"
	var options := ModRoots.candidate_paths(wrapped)
	if options.size() < 2:
		_fail("嵌套 document URI 只给出了 %d 个候选：%s" % [options.size(), options])
	if options[0] != shared.path_join("vettura/document/primary:vettura"):
		_fail("嵌套 document URI 首个候选不对：%s" % options[0])
	if not options.has(shared.path_join("vettura")):
		_fail("嵌套 document URI 没有给出截断候选：%s" % [options])


## 选择器场景本身也要能实例化：节点路径 / unique name 写错时这里会先炸。
func _test_picker_scene() -> void:
	var scene: PackedScene = load("res://game/mod_root_picker.tscn")
	if scene == null:
		_fail("模组目录选择器场景加载失败")
		return
	var panel := scene.instantiate()
	if panel.get_script() == null:
		_fail("选择器脚本没有挂上（多半是解析错误）")
		panel.free()
		return
	add_child(panel)
	await get_tree().process_frame
	# 桌面端没有共享存储权限这回事，授权卡片不该出现。
	if (panel.get_node("%PermissionOverlay") as Control).visible:
		_fail("桌面端不该显示授权卡片")
	# 选目录只有系统选择器一个入口：按钮文案 + 立即可点。
	var pick_button := panel.get_node("%PickButton") as Button
	if pick_button.text != I18n.t("选择文件夹…"):
		_fail("选择按钮文案不对：%s" % pick_button.text)
	if pick_button.disabled:
		_fail("桌面端的选择按钮不该是禁用的")
	# 没有模组根目录时「清除根目录」要隐藏（以及状态里要写清当前根目录）。
	if (panel.get_node("%ClearButton") as Button).visible:
		_fail("没有根目录时「清除根目录」不该显示")
	if not (panel.get_node("%CurrentLabel") as Label).text.contains(ModRoots.root_label()):
		_fail("当前根目录没有显示出来")
	# 「去授权」必须给出**看得见**的反馈：真机上原来把提示写到被授权卡片盖住的
	# `_status` 上，表现就是「点了没反应」。
	panel.call("_on_grant_pressed")
	if (panel.get_node("%PermissionStatus") as Label).text.is_empty():
		_fail("点「去授权」后没有任何提示")

	var self_check := (panel.get_node("%SelfCheck") as Label).text
	# 此时根目录已被清除，自检应明确说「还没有可用的根目录」。
	if ModRoots.root().is_empty():
		if self_check != I18n.t("自检：还没有可用的根目录。"):
			_fail("没有根目录时自检文案不对：%s" % self_check)
	elif not self_check.contains("mods/"):
		_fail("自检行没有显示 mods/ 状态：%s" % self_check)

	# 模拟系统选择器回调：autoload 发 `root_pick_finished` → 面板校验、落盘、
	# 发 `root_selected` 并关掉自己。这条链路就是真机上 SAF 返回后走的路径。
	var picked := _dir("picked")
	ModRoots.root_pick_finished.emit(ModRoots.apply_selected_path(picked))
	# `_close()` 是同步的：发完信号这一帧就该排进删除队列（下一帧才真释放，
	# 所以断言必须在这里做，`await` 之后对象已经没了）。
	if not panel.is_queued_for_deletion():
		_fail("设好根目录后面板没有自己关掉")
	if String(GameSettings.get_value("mods", "root", "")) != picked:
		_fail("面板没有把选中的目录写进设置")
	if not DirAccess.dir_exists_absolute(picked.path_join("mods")):
		_fail("面板没有在选中的目录里建 mods/")
	await get_tree().process_frame


func _expect_code(label: String, result: Dictionary, code: String) -> void:
	if bool(result.get("ok", false)) or String(result.get("code", "")) != code:
		_fail("%s：期望 %s，实际 %s" % [label, code, str(result)])


## 只算路径、不建目录（用来测“不存在”的分支）。
func _path(relative: String) -> String:
	return ProjectSettings.globalize_path(BASE.path_join(relative))


func _dir(relative: String) -> String:
	var path := _path(relative)
	DirAccess.make_dir_recursive_absolute(path)
	return path


func _file(path: String, contents: String = "") -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		_fail("无法写入 %s" % path)
		return
	file.store_string(contents)
	file.close()


## 先列全部条目再删：边遍历边删会漏掉后面的条目（测试目录必须真清干净）。
func _remove_recursive(target: String) -> void:
	var dir := DirAccess.open(target)
	if dir == null:
		return
	var entries := dir.get_directories()
	entries.append_array(dir.get_files())
	for entry: String in entries:
		var full := target.path_join(entry)
		if DirAccess.dir_exists_absolute(full):
			_remove_recursive(full)
		else:
			DirAccess.remove_absolute(full)
	DirAccess.remove_absolute(target)


func _fail(message: String) -> void:
	push_error("[mod-roots-smoke] " + message)
	_ok = false
