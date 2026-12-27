extends RefCounted
## AI 参考调校表：由 `assets/tests/ai_setup_advisor.rs` 生成——固定 110 档 AI
## 在基准赛道（Daytona roadcourse + 992 GT3 R）上对 `setup.ini` 声明的可调项
## 逐项扫描，只收录「比原厂更快且不跑宽（最大偏线 ≤ 2 m）」的组合。
##
## 这是**参考值**，不替代玩家手动调校：调校页的滑杆仍完全可拖动，玩家可以
## 先一键套用参考值再微调。物理/车模改动后应重跑 advisor 重新生成这张表，
## 不要把数值写死到逻辑里。
##
## key = `<车模目录>@<赛道目录>/<布局>`；`items` 里只放偏离原厂的值。
## 匹配条件：赛道目录 + 布局相符，且当前车的 `setup_items()` 包含全部键
## （避免把 A 车的参考套到没有这些可调项的车）。

const REFERENCES := {
	"trr_porsche_992_gt3r@daytona_2017/roadcourse": {
		"car": "Porsche 992 GT3 R",
		"note": "AI 110 档飞行圈：原厂 119.73 s → 119.61 s",
		"items": {
			"FRONT_BIAS": 64.0,
		},
	},
}

## 按当前赛道与可调项清单查找匹配的参考条目；没有匹配返回 `{}`。
static func match_items(track_root: String, layout: String, items: Array) -> Dictionary:
	if track_root.is_empty() or items.is_empty():
		return {}
	var suffix := "@" + track_root.get_file() + "/" + layout
	for entry_key in REFERENCES.keys():
		if not String(entry_key).ends_with(suffix):
			continue
		var entry: Dictionary = REFERENCES[entry_key]
		var wanted: Dictionary = entry.get("items", {})
		if wanted.is_empty():
			continue
		var complete := true
		for wanted_key in wanted.keys():
			var present := false
			for variant in items:
				var item: Dictionary = variant
				if String(item.get("key", "")) == String(wanted_key):
					present = true
					break
			if not present:
				complete = false
				break
		if complete:
			return {
				"items": wanted,
				"note": String(entry.get("note", "")),
				"car": String(entry.get("car", "")),
			}
	return {}
