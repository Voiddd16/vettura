@tool
extends EditorExportPlugin

## 编译时内置资源的导出钩子：
## 1. 自动塞额外文件：`res://bundled_runtime.json`（模式/指纹/默认车库）；
##    压缩模式下再把 `res://bundled/_payload.zip` 塞成 `res://bundled_payload.zip`。
## 2. 按平台裁剪：不压缩模式下跳过 `desktop_only/`（移动端）或 `mobile_only/`（桌面）。
## 3. 压缩模式下跳过整个 `res://bundled/` 原始目录，只留注入的 zip 与配置。
##
## 配置文件 `res://bundled/export_config.json` 由 scripts/bundle_resources.py 生成；
## 没有它（普通编辑器运行 / 没用 --bundle）时本插件什么都不做。

const CONFIG_PATH := "res://bundled/export_config.json"
const PAYLOAD_SRC := "res://bundled/_payload.zip"
const RUNTIME_OUT := "res://bundled_runtime.json"
const PAYLOAD_OUT := "res://bundled_payload.zip"
const BUNDLE_PREFIX := "res://bundled/"

var _compress := false
var _mobile := false
var _active := false


func _get_name() -> String:
	return "Vettura Bundled Resources"


func _export_begin(features: PackedStringArray, is_debug: bool, path: String, flags: int) -> void:
	# `build.py --no-bundle` 通过环境变量否决：本插件只看 `export_config.json` 是否
	# 存在，无法区分"这次构建要不要带资源"，而那个文件是上一次构建的产物，
	# 不否决的话 payload 会继续被塞进包。
	if OS.get_environment("VETTURA_BUNDLE_DISABLE") == "1":
		_active = false
		print("[vettura-bundle] VETTURA_BUNDLE_DISABLE=1：跳过内置资源（--no-bundle）")
		return
	var config := _read_json(CONFIG_PATH)
	_active = not config.is_empty()
	if not _active:
		return
	_compress = bool(config.get("compress", false))
	_mobile = _is_mobile(features)

	var runtime := {
		"format": 1,
		"compress": _compress,
		"build_id": String(config.get("build_id", "")),
		"default_garage": String(config.get("default_garage", "")),
		"platform": "mobile" if _mobile else "desktop",
	}
	add_file(RUNTIME_OUT, JSON.stringify(runtime).to_utf8_buffer(), false)

	if _compress:
		var data := FileAccess.get_file_as_bytes(PAYLOAD_SRC)
		if data.is_empty():
			push_warning("[vettura-bundle] 压缩模式但 payload 不存在：" + PAYLOAD_SRC)
		else:
			add_file(PAYLOAD_OUT, data, false)
	print("[vettura-bundle] 导出 %s：compress=%s platform=%s → %s" % [
			path.get_file(), str(_compress), "mobile" if _mobile else "desktop", RUNTIME_OUT])


func _export_file(path: String, type: String, features: PackedStringArray) -> void:
	if not _active or not path.begins_with(BUNDLE_PREFIX):
		return
	if _compress:
		# 原始目录不进包，运行时只解插件注入的 payload。
		skip()
		return
	var lowered := path.to_lower()
	if _mobile and lowered.contains("/desktop_only/"):
		skip()
	elif not _mobile and lowered.contains("/mobile_only/"):
		skip()


func _is_mobile(features: PackedStringArray) -> bool:
	for tag: String in features:
		if tag in ["Android", "iOS", "mobile", "Web"]:
			return true
	return false


func _read_json(path: String) -> Dictionary:
	if not FileAccess.file_exists(path):
		return {}
	var parsed: Variant = JSON.parse_string(FileAccess.get_file_as_string(path))
	return parsed if parsed is Dictionary else {}
