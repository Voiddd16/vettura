extends Node
## autoload `HudManager`：按设置选择 HUD 风格，并负责实例化/切换。
##
## 设置项 `[ui] hud_style`（空 = 跟随构建默认）。只列出**本次构建包含**且资源
## 存在的风格；请求不可用的风格时静默回退到默认，不让玩家进到一半黑屏。

signal style_changed(id: String)

const Registry := preload("res://game/hud/hud_registry.gd")


func available_ids() -> Array:
	return Registry.available_ids()


func styles() -> Array:
	var result: Array = []
	for id in available_ids():
		result.append({"id": id, "name": Registry.display_name(id)})
	return result


## 当前生效的风格 id（已考虑回退）。
##
## 环境变量 `VETTURA_HUD_STYLE` 可以临时覆盖设置：录制/截图脚本不必改玩家的
## user://settings.cfg。值不可用时退回设置。
func current_id() -> String:
	var override := OS.get_environment("VETTURA_HUD_STYLE").strip_edges()
	if not override.is_empty() and Registry.is_available(override):
		return override
	var wanted := String(GameSettings.get_value("ui", "hud_style", ""))
	if not wanted.is_empty() and Registry.is_available(wanted):
		return wanted
	return Registry.default_id()


func set_style(id: String) -> bool:
	if not Registry.is_available(id):
		Log.ui_warn("[hud] 风格不可用：%s（可用：%s）" % [id, available_ids()])
		return false
	GameSettings.set_value("ui", "hud_style", id)
	GameSettings.save()
	style_changed.emit(id)
	return true


func next_id() -> String:
	var ids := available_ids()
	if ids.size() <= 1:
		return current_id()
	var index := ids.find(current_id())
	return String(ids[(index + 1) % ids.size()])


func cycle() -> String:
	var id := next_id()
	if set_style(id):
		return id
	return current_id()


## 实例化一个风格；不可用时回退默认，再不行返回 null。
func create_hud(id: String = "") -> Control:
	var target := id if not id.is_empty() else current_id()
	if not Registry.is_available(target):
		target = Registry.default_id()
	if target.is_empty():
		Log.ui_error("[hud] 没有任何可用 HUD 风格")
		return null
	var info := Registry.find(target)
	var script := load(String(info.get("script", ""))) as Script
	if script == null:
		Log.ui_error("[hud] 风格脚本加载失败：%s" % target)
		return null
	var node := script.new() as Control
	if node == null:
		Log.ui_error("[hud] 风格根节点不是 Control：%s" % target)
		return null
	node.name = "Hud_" + target
	node.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	node.set_meta("hud_style", target)
	return node
