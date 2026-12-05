extends RefCounted
## HUD 风格注册表：构建期筛选 + 运行期可切换的唯一来源。
##
## 新风格只需在 `STYLES` 里加一条，并提供同名目录 `styles/<id>/`：
## - `script`：HUD 根脚本，必须实现 `setup(world, cars_meta)` /
##   `set_drive_input(t, b, s)` / `start_countdown(s)` / `countdown_active()`；
## - `assets`：运行必需的资源（缺一个就视为不可用，例如 GT7 的字体/贴图）。
##
## 构建脚本 `scripts/build/hud_build.py` 会把本次构建包含的风格写进
## `build_manifest.cfg`（gitignore）；没有该文件时（编辑器首次运行）按资源
## 是否存在自动判断。

const MANIFEST := "res://game/hud/build_manifest.cfg"

const STYLES := [
	{
		"id": "gt7",
		"name": "GT7",
		"script": "res://game/hud/styles/gt7/gt7_hud.gd",
		"assets": [
			"res://game/hud/styles/gt7/assets/fonts/ui-regular.ttf",
			"res://game/hud/styles/gt7/assets/fonts/timing.ttf",
			"res://game/hud/styles/gt7/assets/img/tach/background.png",
		],
	},
	{
		"id": "telemetry",
		"name": "遥测",
		"name_en": "Telemetry",
		"script": "res://game/hud/styles/telemetry/telemetry_hud.gd",
		"assets": [],
	},
	{
		"id": "broadcast",
		"name": "转播",
		"name_en": "Broadcast",
		"script": "res://game/hud/styles/broadcast/broadcast_hud.gd",
		"assets": [],
	},
	{
		"id": "retro",
		"name": "复古",
		"name_en": "Retro",
		"script": "res://game/hud/styles/retro/retro_hud.gd",
		"assets": [],
	},
	{
		"id": "endurance",
		"name": "耐力",
		"name_en": "Endurance",
		"script": "res://game/hud/styles/endurance/endurance_hud.gd",
		"assets": [],
	},
	{
		"id": "irdashies",
		"name": "iDash",
		"name_en": "iDash",
		"script": "res://game/hud/styles/irdashies/irdashies_hud.gd",
		"assets": [],
	},
	{
		"id": "h2h",
		"name": "头对头",
		"name_en": "Head to Head",
		"script": "res://game/hud/styles/h2h/h2h_hud.gd",
		"assets": [],
	},
	{
		"id": "blocks",
		"name": "积木",
		"name_en": "Blocks",
		"script": "res://game/hud/styles/blocks/blocks_hud.gd",
		"assets": [],
	},
	{
		"id": "grandprix",
		"name": "大奖赛",
		"name_en": "Grand Prix",
		"script": "res://game/hud/styles/grandprix/grandprix_hud.gd",
		"assets": [],
	},
	{
		"id": "trackside",
		"name": "赛道边",
		"name_en": "Trackside",
		"script": "res://game/hud/styles/trackside/trackside_hud.gd",
		"assets": [],
	},
	{
		"id": "racevision",
		"name": "RaceVision",
		"name_en": "RaceVision",
		"script": "res://game/hud/styles/racevision/racevision_hud.gd",
		"assets": [],
	},
	{
		"id": "pitwall",
		"name": "Pit Wall",
		"name_en": "Pit Wall",
		"script": "res://game/hud/styles/pitwall/pitwall_hud.gd",
		"assets": [],
	},
	{
		"id": "blade",
		"name": "Blade",
		"name_en": "Blade",
		"script": "res://game/hud/styles/blade/blade_hud.gd",
		"assets": [],
	},
	{
		"id": "f1like",
		"name": "F1",
		"name_en": "F1",
		"script": "res://game/hud/styles/f1like/f1like_hud.gd",
		"assets": [],
	},
	{
		"id": "racingline",
		"name": "Racing Line",
		"name_en": "Racing Line",
		"script": "res://game/hud/styles/racingline/racingline_hud.gd",
		"assets": [],
	},
	{
		"id": "classic",
		"name": "经典",
		"script": "res://game/hud/styles/classic/hud_classic.gd",
		"assets": [],
	},
]


static func styles() -> Array:
	return STYLES


static func find(id: String) -> Dictionary:
	for style in STYLES:
		if String(style["id"]) == id:
			return style
	return {}


static func script_ok(style: Dictionary) -> bool:
	var path := String(style.get("script", ""))
	return not path.is_empty() and ResourceLoader.exists(path)


static func assets_ok(style: Dictionary) -> bool:
	for path in style.get("assets", []):
		if not FileAccess.file_exists(String(path)):
			return false
	return true


static func is_installed(style: Dictionary) -> bool:
	return script_ok(style) and assets_ok(style)


## 本次构建声明的风格列表；没有 manifest 时返回空数组。
static func build_styles() -> Array:
	var config := ConfigFile.new()
	if config.load(MANIFEST) != OK:
		return []
	var raw: Variant = config.get_value("build", "styles", "")
	if raw is PackedStringArray:
		return Array(raw)
	var text := String(raw)
	if text.is_empty():
		return []
	var result: Array = []
	for id in text.split(",", false):
		result.append(id.strip_edges())
	return result


static func build_default() -> String:
	var config := ConfigFile.new()
	if config.load(MANIFEST) != OK:
		return ""
	return String(config.get_value("build", "default", ""))


## 当前环境里真正能用的风格 id（构建声明 ∩ 资源存在）。
static func available_ids() -> Array:
	var declared := build_styles()
	var result: Array = []
	for style in STYLES:
		var id := String(style["id"])
		if not declared.is_empty() and not declared.has(id):
			continue
		if is_installed(style):
			result.append(id)
	if result.is_empty() and is_installed(find("classic")):
		result.append("classic")
	return result


static func is_available(id: String) -> bool:
	return available_ids().has(id)


static func default_id() -> String:
	var ids := available_ids()
	if ids.is_empty():
		return ""
	var declared := build_default()
	if not declared.is_empty() and ids.has(declared):
		return declared
	return String(ids[0])


## 风格显示名（zh_CN / en）。
static func display_name(id: String) -> String:
	var style := find(id)
	if style.is_empty():
		return id
	var name := String(style.get("name", id))
	if TranslationServer.get_locale().begins_with("en"):
		var english := String(style.get("name_en", ""))
		if not english.is_empty():
			return english
		if name == "经典":
			return "Classic"
	return name
