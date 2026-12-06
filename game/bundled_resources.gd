extends Node
## 编译时内置资源：把资源落到真实文件系统，让 Rust 的 `std::fs` 也能读。
##
## 两种模式由 `scripts/build.py --bundle-compress auto|none` 决定，导出时
## `addons/vettura_bundle/export_plugin.gd` 会注入 `res://bundled_runtime.json`：
## - auto（压缩）：原始 bundled/ 被插件跳过，zip 作为 `res://bundled_payload.zip`
##   进包，这里首次启动解压到 `user://mods/bundled/`；
## - none（不压缩）：原始文件按平台裁剪后原样进包，这里只做逐文件拷贝，不解压。
##
## Android 上 Rust 读不了 APK 内的 `res://`，所以两种模式都要落到真实路径。
## 没打内置资源的普通开发构建里三个来源都不存在，本节点直接跳过。

signal bundled_ready(result: Dictionary)

const BUNDLE_ROOT := "res://bundled"
const DEST := "user://mods/bundled"
const MARKER := "user://mods/.bundled_build_id"
const RUNTIME_CONFIG := "res://bundled_runtime.json"
const PAYLOAD := "res://bundled_payload.zip"
const BUILD_ID_NAME := "build_id.txt"
const DEFAULT_GARAGE_NAME := "default_garage.txt"
const EXPORT_CONFIG_NAME := "export_config.json"
const PAYLOAD_NAME := "_payload.zip"

var auto_sync := true
var _manifest := {}


func _ready() -> void:
	if auto_sync:
		call_deferred("ensure_bundled")


## 本次构建是否带了内置资源。
func has_bundle() -> bool:
	return FileAccess.file_exists(RUNTIME_CONFIG) \
			or FileAccess.file_exists(PAYLOAD) \
			or FileAccess.file_exists(BUNDLE_ROOT.path_join(BUILD_ID_NAME))


func manifest() -> Dictionary:
	return _manifest.duplicate(true)


## 是否是压缩模式（优先读导出插件注入的配置，编辑器里回落到 bundled/ 里的）。
func is_compressed() -> bool:
	return bool(_runtime_config().get("compress", false))


func _runtime_config() -> Dictionary:
	for path: String in [RUNTIME_CONFIG, BUNDLE_ROOT.path_join(EXPORT_CONFIG_NAME)]:
		if not FileAccess.file_exists(path):
			continue
		var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
		if parsed is Dictionary:
			return parsed
	return {}


## 默认车库的相对路径（例如 `garage/ltk_csr_garage`）。
func default_garage_rel() -> String:
	var value := String(_runtime_config().get("default_garage", ""))
	if not value.is_empty():
		return value
	return _read_line(BUNDLE_ROOT.path_join(DEFAULT_GARAGE_NAME))


func garage_path(base: String = DEST) -> String:
	var relative := default_garage_rel()
	return "" if relative.is_empty() else base.path_join(relative)


func ensure_bundled() -> Dictionary:
	if not has_bundle():
		return {"ok": false, "reason": "no_bundle", "files": 0}
	var result: Dictionary
	if is_compressed():
		# 导出包里是插件注入的 PAYLOAD；编辑器里直接跑时回落到 bundled/_payload.zip。
		var payload := PAYLOAD
		if not FileAccess.file_exists(payload):
			payload = BUNDLE_ROOT.path_join(PAYLOAD_NAME)
		result = extract_payload(payload, DEST, MARKER, String(_runtime_config().get("build_id", "")))
	else:
		result = sync(BUNDLE_ROOT, DEST, MARKER)
	_manifest = result.get("manifest", {})
	if bool(result.get("ok", false)):
		_apply_default_garage()
		var library := get_node_or_null("/root/ModLibrary")
		if library != null:
			library.rescan()
	bundled_ready.emit(result)
	return result


## 压缩模式：把 zip 解到 `dest`；`marker` 记录 build_id，内容没变就跳过。
func extract_payload(payload: String, dest: String, marker: String,
		build_id: String = "") -> Dictionary:
	var manifest := {"build_id": build_id,
			"default_garage": default_garage_rel(), "compress": true}
	if not FileAccess.file_exists(payload):
		push_warning("[bundled] 压缩模式但 payload 不存在：" + payload)
		return {"ok": false, "reason": "no_payload", "files": 0, "manifest": manifest}
	if build_id.is_empty():
		build_id = "payload:" + str(FileAccess.get_file_as_bytes(payload).size())
		manifest["build_id"] = build_id
	if _read_line(marker) == build_id and DirAccess.dir_exists_absolute(dest):
		return {"ok": true, "reason": "cached", "files": 0,
				"manifest": manifest, "extracted": false}
	if DirAccess.dir_exists_absolute(dest):
		_remove_tree(dest)
	DirAccess.make_dir_recursive_absolute(dest)
	var reader := ZIPReader.new()
	if reader.open(payload) != OK:
		push_warning("[bundled] payload 打不开：" + payload)
		return {"ok": false, "reason": "open_failed", "files": 0, "manifest": manifest}
	var count := 0
	for name: String in reader.get_files():
		var data := reader.read_file(name)
		var target := dest.path_join(name)
		DirAccess.make_dir_recursive_absolute(target.get_base_dir())
		var file := FileAccess.open(target, FileAccess.WRITE)
		if file == null:
			push_warning("[bundled] 写不了 %s/%s" % [dest, name])
			continue
		file.store_buffer(data)
		file.close()
		count += 1
	reader.close()
	_write_line(marker, build_id)
	print("[bundled] 已解压 %d 个文件：%s → %s（build %s）" % [count, payload, dest, build_id])
	return {"ok": true, "reason": "extracted", "files": count,
			"manifest": manifest, "extracted": true}


## 不压缩模式：把 `source` 整棵树原样拷到 `dest`（不解压）。
## `marker` 记录 build_id，内容没变就跳过。
func sync(source: String, dest: String, marker: String) -> Dictionary:
	var build_id := _read_line(source.path_join(BUILD_ID_NAME))
	if build_id.is_empty():
		build_id = String(_runtime_config().get("build_id", ""))
	var garage := _read_line(source.path_join(DEFAULT_GARAGE_NAME))
	if garage.is_empty():
		garage = default_garage_rel()
	var manifest := {
		"build_id": build_id,
		"default_garage": garage,
		"compress": false,
	}
	if not build_id.is_empty() and _read_line(marker) == build_id \
			and DirAccess.dir_exists_absolute(dest):
		return {"ok": true, "reason": "cached", "files": 0,
				"manifest": manifest, "copied": false}
	if DirAccess.dir_exists_absolute(dest):
		_remove_tree(dest)
	DirAccess.make_dir_recursive_absolute(dest)
	var count := _copy_tree(source, dest)
	_write_line(marker, build_id)
	print("[bundled] 已同步 %d 个文件：%s → %s（build %s）" % [count, source, dest, build_id])
	return {"ok": true, "reason": "synced", "files": count,
			"manifest": manifest, "copied": true}


func _copy_tree(source: String, dest: String) -> int:
	var count := 0
	for name: String in DirAccess.get_files_at(source):
		if name.ends_with(".import") or name.ends_with(".uid"):
			continue
		if name in [EXPORT_CONFIG_NAME, PAYLOAD_NAME, BUILD_ID_NAME]:
			continue
		var data := FileAccess.get_file_as_bytes(source.path_join(name))
		var file := FileAccess.open(dest.path_join(name), FileAccess.WRITE)
		if file == null:
			push_warning("[bundled] 写不了 %s/%s" % [dest, name])
			continue
		file.store_buffer(data)
		file.close()
		count += 1
	for name: String in DirAccess.get_directories_at(source):
		DirAccess.make_dir_recursive_absolute(dest.path_join(name))
		count += _copy_tree(source.path_join(name), dest.path_join(name))
	return count


func _read_line(path: String) -> String:
	if not FileAccess.file_exists(path):
		return ""
	return FileAccess.get_file_as_string(path).strip_edges().split("\n")[0]


func _write_line(path: String, value: String) -> void:
	DirAccess.make_dir_recursive_absolute(path.get_base_dir())
	var file := FileAccess.open(path, FileAccess.WRITE)
	if file == null:
		return
	file.store_string(value + "\n")
	file.close()


## 没有玩家自定义车库时，用内置车库当默认展厅。
## 是否保留玩家现有的车库路径：必须是**真实存在**的目录。
##
## 不能只判空：`GameSettings.get_value` 查不到时会回落到 DEFAULTS 里的
## `res://mods/ltk_csr_garage`，而随包发行时 `mods/` 并不在 APK 内，这个路径不存在。
## 只判空的话内置车库永远写不进设置，只能靠大厅"第一个可展示场景"的兜底，
## 属于碰运气，而且选择器里会留着一个无效路径。
func keeps_garage_path(current: String) -> bool:
	return not current.is_empty() and DirAccess.dir_exists_absolute(current)


func _apply_default_garage() -> void:
	var path := garage_path()
	if path.is_empty() or not DirAccess.dir_exists_absolute(path):
		return
	if keeps_garage_path(String(GameSettings.get_value("garage", "mod_path", ""))):
		return
	GameSettings.set_value("garage", "mod_path", path)
	GameSettings.save()
	print("[bundled] 默认车库 → %s" % path)


func _remove_tree(path: String) -> void:
	var dir := DirAccess.open(path)
	if dir == null:
		return
	dir.list_dir_begin()
	var name := dir.get_next()
	while not name.is_empty():
		if dir.current_is_dir():
			_remove_tree(path.path_join(name))
		else:
			dir.remove(name)
		name = dir.get_next()
	dir.list_dir_end()
	DirAccess.remove_absolute(path)
