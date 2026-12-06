@tool
extends EditorPlugin

## 注册内置资源的导出插件。只在编辑器里生效，不随游戏导出（addons/* 被排除）。

const ExportHook := preload("res://addons/vettura_bundle/export_plugin.gd")

var _hook: EditorExportPlugin


func _enter_tree() -> void:
	_hook = ExportHook.new()
	add_export_plugin(_hook)


func _exit_tree() -> void:
	if _hook != null:
		remove_export_plugin(_hook)
		# EditorExportPlugin 是 RefCounted，不能再手动 free()。
		_hook = null
