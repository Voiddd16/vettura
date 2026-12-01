extends Control
## 车模库管理面板：导入 / 选择 / 重命名 / 删除 / 搜索，**外加这辆车的涂装**。
##
## 涂装和车辆选择放在同一个面板里：选车 → 右侧立刻列出这台车的 `skins/`，
## 选涂装当场写 `GameSettings.skin_for_car()`，回大厅/驾驶就用新的。
## （展厅是另一个页面，仍走独立的 `livery_picker`。）
##
## 车辆列表来自统一的 `ModLibrary`：递归扫描 `mods/` 并自动识别车辆，不再由
## 本面板自己遍历目录。列表只保存轻量元信息；目录大小、`.kn5` 数量、物理
## 数据这些**贵的东西一律懒加载**——只有真正选中一台车时才去扫文件。
##
## 导入的 mod 写进 `<模组根目录>/mods/imported_cars/`（没设根目录时退回
## `user://mods/imported_cars/`），和玩家手动放进 mods 目录的车一样被自动发现。
##
## 用法：
##
## ```gdscript
## var garage_scene: PackedScene = preload("res://game/garage.tscn")
## var garage: Control = garage_scene.instantiate()
## garage.car_selected.connect(_on_garage_car_selected)
## add_child(garage)
## ```

## 导入落点：有模组根目录时写进共享存储的 `mods/imported_cars/`（Android 上
## 玩家能在文件管理器里看到、也能备份），否则退回应用私有目录。见 `ModRoots`。
func _import_root() -> String:
	var root := ModRoots.import_dir()
	return root if root.ends_with("/") else root + "/"

const SafeArea := preload("res://game/safe_area.gd")

## 单台车的元信息。`size_bytes` / `kn5_count` 留空 = 还没算过（懒加载）。
class GarageCar:
	var name: String
	var folder_name: String
	var path: String
	var size_bytes: int = -1
	var kn5_count: int = -1
	var data_present: bool = false

## 选择了一台车（"载入预览"）：把目录路径交出去。
signal car_selected(car_path: String)
## 面板自己关掉了（「返回」）：宿主用来恢复被它藏起来的 HUD 等 UI。
signal closed
## 需要刷新列表（导入/删除/重命名后）。
signal library_changed
## 选了某台车的涂装（`skin_id` 空 = 原厂外观）。宿主据此决定是否重建预览。
signal livery_changed(car_path: String, skin_id: String)

@onready var _search: LineEdit = %SearchBox
@onready var _list: ItemList = %CarList
@onready var _info: Label = %InfoLabel
@onready var _import_button: Button = %ImportButton
@onready var _load_button: Button = %LoadButton
@onready var _rename_button: Button = %RenameButton
@onready var _delete_button: Button = %DeleteButton
@onready var _open_button: Button = %OpenButton
@onready var _close_button: Button = %CloseButton
@onready var _margin: MarginContainer = %Margin
@onready var _livery_list: ItemList = %LiveryList
@onready var _livery_header: Label = %LiveryHeader
@onready var _livery_preview: TextureRect = %LiveryPreview

## 全部车（不过滤），与 `_list` 的下标一一对应。
var _cars: Array[GarageCar] = []
## 当前车可用的涂装：第 0 项固定是原厂外观（`id` 为空）。
var _liveries: Array[Dictionary] = []
var _livery_texture: Texture2D
## 搜索关键字（小写）。
var _filter := ""

func _ready() -> void:
	_search.text_changed.connect(_on_search_changed)
	_list.item_selected.connect(_on_car_selected)
	_list.item_activated.connect(func(_index: int) -> void: _on_load_pressed())
	_livery_list.item_selected.connect(_on_livery_selected)
	_import_button.pressed.connect(_on_import_pressed)
	_load_button.pressed.connect(_on_load_pressed)
	_rename_button.pressed.connect(_on_rename_pressed)
	_delete_button.pressed.connect(_on_delete_pressed)
	_open_button.pressed.connect(_on_open_pressed)
	_close_button.pressed.connect(_close)
	GameInput.push_nav_handler(_handle_nav)
	I18n.language_changed.connect(_on_language_changed)
	_search.placeholder_text = I18n.t("搜索车模名称…")
	_apply_safe_area()
	get_viewport().size_changed.connect(_apply_safe_area)
	refresh()


func _exit_tree() -> void:
	GameInput.pop_nav_handler(_handle_nav)


func _handle_nav(_kind: String) -> bool:
	_close()
	return true

## 手机旋转 / 分屏变化时重算安全区边距：面板各按钮不被刘海、挖孔挡住。
func _apply_safe_area() -> void:
	SafeArea.apply(_margin)

## 用 `ModLibrary` 的最新扫描结果重建车辆列表。打开面板时主动 rescan，
## 这样用户运行中把车丢进 mods/ 目录后重新打开也能看到。
func refresh() -> void:
	_cars.clear()
	ModLibrary.rescan()
	for entry in ModLibrary.cars():
		var car := GarageCar.new()
		car.name = entry.display_name
		car.folder_name = entry.folder_name
		car.path = entry.path
		_cars.append(car)

	_cars.sort_custom(func(a: GarageCar, b: GarageCar) -> bool:
			return a.name.naturalcasecmp_to(b.name) < 0)
	_apply_filter()
	_list.grab_focus()
	library_changed.emit()

func _on_language_changed(_locale: String) -> void:
	_search.placeholder_text = I18n.t("搜索车模名称…")
	var selected := _list.get_selected_items()
	if not selected.is_empty():
		_on_car_selected(selected[0])


## 搜索：只重排已有数据，绝不碰磁盘。
func _on_search_changed(text: String) -> void:
	_filter = text.strip_edges().to_lower()
	_apply_filter()

## 把过滤后的车灌进列表控件。
func _apply_filter() -> void:
	_list.clear()
	for car in _cars:
		var haystack := (car.name + " " + car.folder_name).to_lower()
		if _filter.is_empty() or haystack.contains(_filter):
			var index := _list.add_item(car.name)
			# 用路径做列表项身份，显示名重复也不会选错车。
			_list.set_item_metadata(index, car.path)
	_select_first()

func _select_first() -> void:
	if _list.item_count > 0:
		_list.select(0)
		_on_car_selected(0)
	else:
		_info.text = I18n.t("还没有车模。点「导入」选一个目录或 zip。")
		_load_button.disabled = true
		_rename_button.disabled = true
		_delete_button.disabled = true
		_open_button.disabled = true
		_liveries.clear()
		_livery_list.clear()
		_livery_preview.texture = null

## 选中一台车：只有这一刻才去扫它的文件（懒加载的核心）。
func _on_car_selected(index: int) -> void:
	if index < 0 or index >= _list.item_count:
		return
	var car := _visible_car(index)
	if car == null:
		return
	_ensure_stats(car)
	# 涂装跟车走：选一台车就把它的 skins/ 列出来（读 AcCar 是懒加载，只在这一刻做）。
	_refresh_liveries(car)
	_update_info(car)
	for button in [_load_button, _rename_button, _delete_button, _open_button]:
		button.disabled = false


## 右侧信息区。涂装那行取的是「当前保存的选择」，所以换涂装后要重刷一次。
func _update_info(car: GarageCar) -> void:
	var lines: PackedStringArray = PackedStringArray([
			I18n.t("名称：%s", [car.name]),
			I18n.t("目录：%s", [car.folder_name]),
			I18n.t("路径：%s", [car.path]),
			I18n.t("大小：%s", [_human_bytes(car.size_bytes)]),
			I18n.t("网格：%d 个 .kn5", [car.kn5_count]),
			I18n.t("物理数据：%s", ["data.acd" if car.data_present
					else I18n.t("缺失（只能看不能开）")]),
			I18n.t("涂装：%s", [_current_livery_name(car.path)]),
	])
	_info.text = "\n".join(lines)


## 当前涂装的显示名（空 id = 原厂外观）。
func _current_livery_name(car_path: String) -> String:
	var saved := GameSettings.skin_for_car(car_path)
	if saved.is_empty():
		return I18n.t("原厂外观")
	for row: Dictionary in _liveries:
		if String(row.get("id", "")) == saved:
			return String(row.get("name", saved))
	return saved

## 取“当前可见的第 index 行”对应的车（搜索时列表是过滤视图）。
func _visible_car(index: int) -> GarageCar:
	if index < 0 or index >= _list.item_count:
		return null
	var path := String(_list.get_item_metadata(index))
	for car in _cars:
		if car.path == path:
			return car
	return null

## 列出这台车的涂装（含「原厂外观」），并选中当前已保存的那个。
func _refresh_liveries(car: GarageCar) -> void:
	_liveries.clear()
	_livery_list.clear()
	_livery_preview.texture = null
	_livery_texture = null
	_liveries.append({"id": "", "name": I18n.t("原厂外观"), "preview": ""})

	if ClassDB.class_exists("AcCar"):
		var opened := AcCar.new()
		if opened.open(car.path):
			for skin: Dictionary in opened.liveries():
				_liveries.append(skin)
		else:
			push_warning("[garage] 涂装列表打不开：%s" % car.path)

	var current := GameSettings.skin_for_car(car.path)
	var selected := 0
	for index in _liveries.size():
		var row: Dictionary = _liveries[index]
		var id := String(row.get("id", ""))
		var label := I18n.t("原厂外观") if id.is_empty() \
				else String(row.get("name", id))
		var item := _livery_list.add_item(label)
		_livery_list.set_item_metadata(item, index)
		_livery_list.set_item_tooltip(item, id)
		if id == current:
			selected = index
	_livery_list.select(selected)
	_livery_header.text = I18n.t("涂装") if _liveries.size() > 1 \
			else I18n.t("涂装（这辆车没有额外涂装）")
	_on_livery_selected(selected)


## 选涂装：立刻落盘（回大厅/驾驶就用这个），并更新预览图。
func _on_livery_selected(index: int) -> void:
	if index < 0 or index >= _liveries.size():
		return
	var car := _selected()
	if car == null:
		return
	var row: Dictionary = _liveries[index]
	var id := String(row.get("id", ""))
	_show_livery_preview(String(row.get("preview", "")))
	if GameSettings.skin_for_car(car.path) == id:
		return
	GameSettings.set_skin_for_car(car.path, id)
	GameSettings.save()
	livery_changed.emit(car.path, id)
	# 信息区跟着更新，玩家不用猜现在选的是哪套。
	_update_info(car)


func _show_livery_preview(file: String) -> void:
	_livery_preview.texture = null
	_livery_texture = null
	if file.is_empty() or not FileAccess.file_exists(file):
		return
	var image := Image.new()
	if image.load(file) != OK or image.is_empty():
		return
	if image.get_width() > 640:
		image.resize(640, int(640.0 * image.get_height() / image.get_width()),
				Image.INTERPOLATE_LANCZOS)
	_livery_texture = ImageTexture.create_from_image(image)
	_livery_preview.texture = _livery_texture


## 惰性统计：目录大小 / .kn5 数量 / data.acd 是否存在。
func _ensure_stats(car: GarageCar) -> void:
	if car.size_bytes >= 0:
		return
	car.size_bytes = 0
	car.kn5_count = 0
	car.data_present = FileAccess.file_exists(car.path.path_join("data.acd"))

	var dir := DirAccess.open(car.path)
	if dir == null:
		return
	var queue: Array = [car.path]
	# 防御：极端深的目录不要递归爆栈。
	while not queue.is_empty():
		var directory: String = queue.pop_front()
		var scanning := DirAccess.open(directory)
		if scanning == null:
			continue
		scanning.list_dir_begin()
		var entry := scanning.get_next()
		while entry != "":
			var full := directory.path_join(entry)
			if scanning.current_is_dir():
				queue.append(full)
			else:
				var file := FileAccess.open(full, FileAccess.READ)
				if file != null:
					car.size_bytes += file.get_length()
					file.close()
				if full.to_lower().ends_with(".kn5") and full.get_file() != "lod_gen.kn5":
					car.kn5_count += 1
			entry = scanning.get_next()
		scanning.list_dir_end()

## 「导入」：桌面用内置文件对话框（会调起系统原生面板）；Android 用系统
## 文件选择器（SAF）。
##
## 为什么 Android 不能直接用内置 `FileDialog`：
## - Android 11+ 分区存储下应用没有全盘扫描权限，`ACCESS_FILESYSTEM`
##   列不出 `/storage/emulated/0`，点开也是空列表；
## - 内置对话框是个内嵌 `Window`，在部分安卓设备/引擎版本上不渲染（表现为
##   点了按钮没反应）。
## 系统 `file_dialog_show` 由引擎封装：用户选完后，引擎把选中的文件/目录
## 拷进应用缓存目录并回传真实路径，不需要申请存储权限。
func _on_import_pressed() -> void:
	if OS.has_feature("android"):
		_import_via_system_dialog()
	else:
		_import_via_embedded_dialog()


func _import_via_embedded_dialog() -> void:
	var picker := FileDialog.new()
	picker.file_mode = FileDialog.FILE_MODE_OPEN_ANY
	picker.access = FileDialog.ACCESS_FILESYSTEM
	picker.current_dir = OS.get_system_dir(OS.SYSTEM_DIR_DESKTOP)
	picker.title = I18n.t("选择车模目录或 zip")
	picker.dir_selected.connect(_import_from.bind(picker))
	picker.file_selected.connect(_import_from.bind(picker))
	add_child(picker)
	picker.popup_centered_ratio(0.7)


## Android 系统文件选择器：目录（整包车模）与文件（.zip）都允许选。
## 4.7 签名：`(title, current_directory, filename, show_hidden, mode,
## filters: PackedStringArray, callback, parent_window_id = 0)`。
func _import_via_system_dialog() -> void:
	var error := DisplayServer.file_dialog_show(
			I18n.t("选择车模目录或 zip"),
			ProjectSettings.globalize_path(_import_root()),
			"",                                  # 初始文件名：不预选
			true,                                # show hidden
			DisplayServer.FILE_DIALOG_MODE_OPEN_ANY,
			PackedStringArray(),                 # filters：空 = 不筛类型
			_on_system_dialog_result)
	if error != OK:
		push_warning("[garage] 系统文件选择器不可用（错误码 %d），回落内置对话框" % error)
		_import_via_embedded_dialog()


## `file_dialog_show` 回调：`(status, 选中路径, 过滤器下标)`。
func _on_system_dialog_result(status: bool, paths: PackedStringArray,
		_filter_index: int) -> void:
	if not status or paths.is_empty():
		print("[garage] 导入已取消")
		return
	_import_from(paths[0], null)

## 把外部路径复制/解压成 `<模组根目录>/mods/imported_cars/<名字>/`，然后刷新列表。
## `picker` 只在桌面分支有值（用于关闭对话框）；Android 回调进来时是 null。
func _import_from(source: String, picker: FileDialog = null) -> void:
	if picker != null:
		picker.queue_free()
	var name: String = source.get_file().get_basename()
	DirAccess.make_dir_recursive_absolute(ProjectSettings.globalize_path(_import_root()))
	var target := ProjectSettings.globalize_path(_import_root().path_join(name))

	if source.to_lower().ends_with(".zip"):
		if not _unpack(source, target):
			_warn(I18n.t("解压失败：%s", [source]))
			return
	elif ModLibrary.classify_path(source) != null \
			or FileAccess.file_exists(source.path_join("data.acd")) \
			or DirAccess.dir_exists_absolute(source.path_join("data")):
		_copy_directory(source, target)
	elif source.to_lower().ends_with(".kn5"):
		# 单个 .kn5：旁边只要再有一个 data 目录就能开；裸 .kn5 也允许导入看模型。
		_copy_file(source, target.path_join(name + ".kn5"))
	else:
		_warn(I18n.t("不是车模：%s", [source]))
		return

	# mods 目录变了，refresh() 会重建索引再刷新列表。
	refresh()
	# 选中刚导入的那台（zip 可能把车包在多层目录里，按路径前缀找）。
	var imported_root := ProjectSettings.globalize_path(target)
	for index in _list.item_count:
		var visible := _visible_car(index)
		if visible != null and ProjectSettings.globalize_path(visible.path).begins_with(imported_root):
			_list.select(index)
			_on_car_selected(index)
			break

func _unpack(archive: String, target: String) -> bool:
	var reader := ZIPReader.new()
	if reader.open(archive) != OK:
		return false
	DirAccess.make_dir_recursive_absolute(target)
	for entry in reader.get_entries():
		if entry.filename.ends_with("/"):
			DirAccess.make_dir_recursive_absolute(target.path_join(entry.filename))
			continue
		var where: String = target.path_join(entry.filename)
		DirAccess.make_dir_recursive_absolute(where.get_base_dir())
		var file := FileAccess.open(where, FileAccess.WRITE)
		if file != null:
			file.store_buffer(reader.read_file(entry.filename))
			file.close()
		else:
			push_warning("[garage] 写入失败：%s" % where)
	reader.close()
	return true

## 目录递归拷贝；同路径（源 == 目标）时跳过。
func _copy_directory(source: String, target: String) -> void:
	if source == target:
		return
	if DirAccess.dir_exists_absolute(target):
		_warn(I18n.t("同名车模已存在：%s", [name_of(target)]))
		return
	DirAccess.make_dir_recursive_absolute(target)
	var dir := DirAccess.open(source)
	if dir == null:
		return
	var queue: Array = [[source, target]]
	while not queue.is_empty():
		var pair: Array = queue.pop_front()
		var from: String = pair[0]
		var to: String = pair[1]
		var listing := DirAccess.open(from)
		if listing == null:
			continue
		listing.list_dir_begin()
		var entry := listing.get_next()
		while entry != "":
			var source_path := from.path_join(entry)
			var target_path := to.path_join(entry)
			if listing.current_is_dir():
				DirAccess.make_dir_recursive_absolute(target_path)
				queue.append([source_path, target_path])
			else:
				_copy_file(source_path, target_path)
			entry = listing.get_next()
		listing.list_dir_end()

func _copy_file(source: String, target: String) -> void:
	var reader := FileAccess.open(source, FileAccess.READ)
	if reader == null:
		return
	var writer := FileAccess.open(target, FileAccess.WRITE)
	if writer != null:
		writer.store_buffer(reader.get_buffer(reader.get_length()))
		writer.close()
	reader.close()

## 载入预览：把路径交出去，由调用方（主页面）真正实例化 KN5。
func _on_load_pressed() -> void:
	var car := _selected()
	if car:
		car_selected.emit(car.path)

## 重命名：直接改目录名（车模还没实例化，磁盘改名是最便宜的）。
func _on_rename_pressed() -> void:
	var car := _selected()
	if car == null:
		return
	var dialog := AcceptDialog.new()
	dialog.title = I18n.t("重命名车模")
	var input := LineEdit.new()
	input.text = car.folder_name
	input.custom_minimum_size = Vector2(360, 0)
	dialog.add_child(input)
	dialog.ok_button_text = I18n.t("确定")
	add_child(dialog)
	dialog.popup_centered()
	dialog.confirmed.connect(func() -> void:
			var fresh: String = input.text.strip_edges()
			if fresh.is_empty() or fresh.contains("/") or fresh.contains("\\"):
				_warn(I18n.t("名字不能为空或含路径分隔符"))
				return
			var destination: String = car.path.get_base_dir().path_join(fresh)
			if DirAccess.dir_exists_absolute(destination):
				_warn(I18n.t("已存在同名车模"))
				return
			var err := DirAccess.open(car.path.get_base_dir()).rename(car.path, destination)
			if err != OK:
				_warn(I18n.t("重命名失败：%d", [err]))
				return
			dialog.queue_free()
			refresh())

## 删除：目录整棵删掉，问都不问（用户主动点的删除按钮）。
func _on_delete_pressed() -> void:
	var car := _selected()
	if car == null:
		return
	var dialog := ConfirmationDialog.new()
	dialog.title = I18n.t("删除车模")
	dialog.dialog_text = I18n.t("确定删除「%s」？这会从磁盘上抹掉该目录。\n%s",
			[car.name, car.path])
	dialog.ok_button_text = I18n.t("删除")
	dialog.cancel_button_text = I18n.t("取消")
	add_child(dialog)
	dialog.popup_centered()
	dialog.confirmed.connect(func() -> void:
			_remove_recursive(car.path)
			dialog.queue_free()
			refresh())

func _remove_recursive(target: String) -> void:
	var dir := DirAccess.open(target)
	if dir == null:
		return
	dir.list_dir_begin()
	var entry := dir.get_next()
	while entry != "":
		var full := target.path_join(entry)
		if dir.current_is_dir():
			_remove_recursive(full)
			DirAccess.open(target).remove(entry)
		else:
			dir.remove(entry)
		entry = dir.get_next()
	dir.list_dir_end()
	DirAccess.open(target.get_base_dir()).remove(target.get_file())

## 在系统文件管理器里打开（macOS Finder / Windows Explorer）。
func _on_open_pressed() -> void:
	var car := _selected()
	if car == null:
		return
	OS.shell_open(car.path)

func _close() -> void:
	# 先发信号再销毁：宿主（main.gd）要恢复 HUD / 触摸层。
	closed.emit()
	queue_free()

func _selected() -> GarageCar:
	if _list.item_count == 0:
		return null
	return _visible_car(_list.get_selected_items()[0]
			if not _list.get_selected_items().is_empty() else 0)

func name_of(path: String) -> String:
	return path.get_file()

func _warn(message: String) -> void:
	push_warning("[garage] " + message)
	_info.text = "⚠ " + message

func _human_bytes(bytes: int) -> String:
	if bytes < 0:
		return I18n.t("（未计算）")
	var units := ["B", "KiB", "MiB", "GiB"]
	var value := float(bytes)
	var unit := 0
	while value > 1024.0 and unit < units.size() - 1:
		value /= 1024.0
		unit += 1
	return "%.1f %s" % [value, units[unit]]
