extends Node
## 验证内置资源同步：造一棵临时资源树，调用 BundledResources.sync()，
## 检查文件落地、manifest、build_id 缓存。
##
##   Godot --headless --path . res://game/bundled_resources_smoke.tscn

func _ready() -> void:
	var root := "user://bundled_resources_smoke_tmp"
	var source := root.path_join("source")
	var dest := root.path_join("dest")
	var marker := root.path_join("marker.txt")
	_remove_tree(root)
	DirAccess.make_dir_recursive_absolute(source.path_join("garage/g"))
	DirAccess.make_dir_recursive_absolute(source.path_join("graphics"))
	_write(source.path_join("build_id.txt"), "abc123")
	_write(source.path_join("default_garage.txt"), "garage/g")
	_write(source.path_join("garage/g/model.kn5"), "fake-kn5")
	_write(source.path_join("graphics/logo.png.import"), "should-skip")
	_write(source.path_join("graphics/shader.gdshader"), "shader")

	var helper := Node.new()
	helper.set_script(load("res://game/bundled_resources.gd"))
	helper.auto_sync = false
	add_child(helper)
	var result: Dictionary = helper.sync(source, dest, marker)
	assert(result.get("ok") == true, "同步失败：%s" % result)
	assert(result.get("reason") == "synced", "应重新同步")
	assert(FileAccess.file_exists(dest.path_join("garage/g/model.kn5")), "KN5 没拷出来")
	assert(not FileAccess.file_exists(dest.path_join("graphics/logo.png.import")), ".import 应跳过")
	assert((result.get("manifest", {}) as Dictionary).get("default_garage") == "garage/g", "manifest 没读到车库")

	var second: Dictionary = helper.sync(source, dest, marker)
	assert(second.get("reason") == "cached", "第二次应命中缓存，实际 %s" % second)

	# 压缩模式：用 bundle_resources.py 生成的真实 payload 验证解压。
	if FileAccess.file_exists("res://bundled/_payload.zip"):
		var zdest := root.path_join("unpacked")
		var zres: Dictionary = helper.extract_payload(
				"res://bundled/_payload.zip", zdest, root.path_join("zmarker.txt"))
		assert(zres.get("ok") == true, "payload 解压失败：%s" % zres)
		assert(int(zres.get("files", 0)) > 0, "payload 没解出文件")
		var garage := zdest.path_join(helper.default_garage_rel())
		assert(DirAccess.dir_exists_absolute(garage), "payload 车库没解出来：%s" % garage)
		var z2: Dictionary = helper.extract_payload(
				"res://bundled/_payload.zip", zdest, root.path_join("zmarker.txt"))
		assert(z2.get("reason") == "cached", "payload 第二次应命中缓存")

	# 默认车库守卫：要求目录真实存在。设置层的缺省值是 res://mods/ltk_csr_garage，
	# 在随包发行的设备上并不存在；只判空会让内置车库永远写不进设置。
	var existing := root.path_join("existing_garage")
	DirAccess.make_dir_recursive_absolute(existing)
	assert(not helper.keeps_garage_path(""), "空路径不该保留")
	assert(not helper.keeps_garage_path("user://definitely_missing_dir"),
			"不存在的路径不该保留（否则内置车库永远写不进去）")
	assert(helper.keeps_garage_path(existing), "真实存在的目录应该保留")

	_remove_tree(root)
	print("[bundled-resources-smoke] PASS")
	get_tree().quit(0)


func _write(path: String, text: String) -> void:
	var file := FileAccess.open(path, FileAccess.WRITE)
	assert(file != null, "写不了 %s" % path)
	file.store_string(text)
	file.close()


func _remove_tree(path: String) -> void:
	if not DirAccess.dir_exists_absolute(path):
		return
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
