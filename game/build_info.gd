extends RefCounted
## 构建信息（读 `res://game/build_info.json`，由 `scripts/build/build_info.py` 在导出前生成）。
##
## 用 `const BuildInfo := preload("res://game/build_info.gd")` 取用，**不要**
## 加 `class_name`：全局类名依赖 `.godot/global_script_class_cache.cfg`，而
## headless 冒烟/CI 在没有重新导入工程时读不到，会直接 parse error。
##
## 为什么用 `.json` 而不是 `.cfg`：Godot 导出时会丢弃未被 `include_filter` 命中的
## `.cfg` / `.txt`（实测过），`.json` 会保留、内容变了还会重新导入。构建信息必须
## 在包里可读，所以只能走 `.json`。
##
## 从编辑器直接跑（没跑过构建脚本）时文件不存在，全部字段降级成"未知的 dev 构建"
## ——**不报错**，因为"还没构建过"是正常状态，不是故障。

const PATH := "res://game/build_info.json"

## dev 构建在大厅右下角显示构建戳；release 不显示（信息收进「设置 · 关于」）。
const DEV_STAMP_FORMAT := "%s · %s · %s%s"

static var _data: Dictionary = {}
static var _loaded := false


## 原始字段：version / flavor / commit / branch / built_at / dirty / godot。
static func data() -> Dictionary:
	if _loaded:
		return _data
	_loaded = true
	_data = _fallback()
	var file := FileAccess.open(PATH, FileAccess.READ)
	if file == null:
		return _data
	var text := file.get_as_text()
	file.close()
	var parsed: Variant = JSON.parse_string(text)
	if parsed is Dictionary:
		for key: Variant in (parsed as Dictionary):
			_data[key] = (parsed as Dictionary)[key]
	return _data


static func flavor() -> String:
	return String(data().get("flavor", "dev"))


static func is_dev() -> bool:
	return flavor() == "dev"


static func version() -> String:
	return String(data().get("version", "0.0.0"))


## 大厅右下角那一行（只有 dev 用）。
static func stamp_text() -> String:
	var info := data()
	var dirty := "+dirty" if bool(info.get("dirty", false)) else ""
	return DEV_STAMP_FORMAT % [
		flavor(),
		_short_time(String(info.get("built_at", ""))),
		String(info.get("commit", "unknown")),
		dirty,
	]


## 「设置 · 关于」页的行：`[[标签, 值], …]`。标签是中文原文（i18n key）。
static func about_rows() -> Array:
	var info := data()
	var dirty := "是" if bool(info.get("dirty", false)) else "否"
	return [
		["版本", "v" + version()],
		["构建风味", flavor()],
		["构建时间", _short_time(String(info.get("built_at", "")))],
		["提交", String(info.get("commit", "unknown"))],
		["分支", String(info.get("branch", "unknown"))],
		["工作区未提交", dirty],
		["引擎", String(info.get("godot", "")) if String(info.get("godot", "")) != "" else "—"],
		["运行环境", "%s · %s" % [OS.get_name(), _arch()]],
	]


## iOS 的 `ISO` 时间串 → `YYYY-MM-DD HH:MM`；认不出来就原样返回。
static func _short_time(raw: String) -> String:
	if raw.length() < 16 or not raw.contains("T"):
		return "未知"
	return raw.substr(0, 16).replace("T", " ")


static func _arch() -> String:
	# Godot 没有直接给架构的 API；用 feature tag 判断（只会落在这几种）。
	for arch in ["arm64", "x86_64", "x86_32", "arm32"]:
		if OS.has_feature(arch):
			return arch
	return "unknown"


## 文件缺失时的兜底：把它当成"未标记的开发构建"，而不是错误。
static func _fallback() -> Dictionary:
	return {
		"version": String(ProjectSettings.get_setting("application/config/version", "0.0.0")),
		"flavor": "release" if OS.has_feature("release") else "dev",
		"commit": "unknown",
		"branch": "unknown",
		"built_at": "",
		"dirty": false,
		"godot": "",
	}
