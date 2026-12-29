extends "res://game/hud/styles/gt7/hud_module.gd"
## 左上角：名次、参赛车数、比赛时钟、圈数。

const Gt7Theme := preload("res://game/hud/styles/gt7/gt7_theme.gd")

const BOX := 152.0
const BOX_X := 40.0
const FLASH_DURATION := 0.5

var _prev_position := 0
var _flash_at := -100.0
var _flash_seen := 0


func _process(delta: float) -> void:
	super(delta)
	if state == null or state.player == null:
		return
	var position := state.player.position
	if position > 0 and _prev_position > 0 and position < _prev_position:
		_flash_at = state.session_time
		_flash_seen = 0
	if position > 0:
		_prev_position = position


func _draw() -> void:
	if state == null or state.player == null:
		return
	var flash := 0.0
	var ring := 0.0
	var elapsed := state.session_time - _flash_at
	if elapsed >= 0.0 and elapsed <= FLASH_DURATION:
		ring = elapsed / FLASH_DURATION
		flash = 1.0 - ring

	var box_color := Color(0, 0, 0, 0.42).lerp(Color(1, 1, 1, 1), flash * 0.9)
	var box := rect(BOX_X, 0, BOX, BOX)

	# 名次框：白色描边 + 半透明底。
	var border := 5.0 * s
	draw_rect(box.grow(-border * 0.5), Color(1, 1, 1, 0.6), false, border)
	draw_rect(box, box_color, true)
	Gt7Theme.text_in(self, Gt7Theme.font(Gt7Theme.REGULAR), str(state.player.position),
			rect(BOX_X, 0, BOX, BOX), 77 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)

	if ring > 0.0:
		var offset := lerpf(2.0, 24.0, ring)
		draw_rect(box.grow(offset * s), Color(box_color, 0.55), false, 5.0 * s)

	var font_regular := Gt7Theme.font(Gt7Theme.REGULAR)
	var left := BOX_X + 185.0
	# 阴影 + 白字，模拟原 HUD 的双层描边；面板降透明度后阴影保持 0.8 以保住白字可读性。
	Gt7Theme.text_at(self, Gt7Theme.font(Gt7Theme.BOLD), "POSITION",
			Vector2(left * s + s, 10 * s + s), 38 * s, Color(0, 0, 0, 0.8))
	Gt7Theme.text_at(self, font_regular, "POSITION", Vector2(left * s, 10 * s), 38 * s, Gt7Theme.WHITE)

	var total := state.cars.size()
	Gt7Theme.text_at(self, Gt7Theme.font(Gt7Theme.BLACK), "/ %d" % total,
			Vector2((left + 5.0) * s + s, 72 * s + s), 60 * s, Color(0, 0, 0, 0.8))
	Gt7Theme.text_at(self, font_regular, "/ %d" % total,
			Vector2((left + 5.0) * s, 72 * s), 60 * s, Gt7Theme.WHITE)

	_draw_clock(Vector2(BOX_X * s, (BOX + 50.0) * s), 50.0 * s)
	var now := Time.get_time_dict_from_system()
	var clock := "%02d:%02d" % [int(now.get("hour", 0)), int(now.get("minute", 0))]
	Gt7Theme.text_at(self, Gt7Theme.font(Gt7Theme.BLACK), clock,
			Vector2((BOX_X + 53.5) * s + s, (BOX + 45.0) * s + s), 45 * s, Color(0, 0, 0, 0.8))
	Gt7Theme.text_at(self, font_regular, clock,
			Vector2((BOX_X + 53.5) * s, (BOX + 45.0) * s), 45 * s, Color(1, 1, 1, 0.9))

	var laps_x := BOX_X + 515.0
	if state.is_final_lap():
		var blink := 0.6 + 0.4 * sin(state.session_time * 8.0)
		Gt7Theme.fill(self, rect(laps_x - 20.0, 0, 228, 70), Color(0.9, 0, 0, blink), 10.0 * s)
		Gt7Theme.text_in(self, font_regular, "FINAL LAP", rect(laps_x - 20.0, 0, 228, 70),
				36 * s, Gt7Theme.WHITE, HORIZONTAL_ALIGNMENT_CENTER)
	else:
		Gt7Theme.text_at(self, Gt7Theme.font(Gt7Theme.BOLD), "LAP",
				Vector2(laps_x * s + s, 10 * s + s), 38 * s, Color(0, 0, 0, 0.8))
		Gt7Theme.text_at(self, font_regular, "LAP", Vector2(laps_x * s, 10 * s), 38 * s, Gt7Theme.WHITE)

	var lap_text := str(state.current_lap_number())
	if state.total_laps > 0:
		lap_text = "%d / %d" % [state.current_lap_number(), state.total_laps]
	Gt7Theme.text_at(self, Gt7Theme.font(Gt7Theme.BLACK), lap_text,
			Vector2(laps_x * s + s, 72 * s + s), 60 * s, Color(0, 0, 0, 0.8))
	Gt7Theme.text_at(self, font_regular, lap_text,
			Vector2(laps_x * s, 72 * s), 60 * s, Gt7Theme.WHITE)


func _draw_clock(center: Vector2, size: float) -> void:
	# 原 HUD 引用了不存在的 icons/clock.png，这里直接画一个表盘。
	draw_circle(center + Vector2(size * 0.5, size * 0.5), size * 0.46, Color(0, 0, 0, 0.36))
	draw_arc(center + Vector2(size * 0.5, size * 0.5), size * 0.44, 0.0, TAU, 32,
			Color(1, 1, 1, 0.9), maxf(1.0, size * 0.055))
	var now := Time.get_time_dict_from_system()
	var minute := float(now.get("minute", 0))
	var hour := float(now.get("hour", 0)) + minute / 60.0
	var mid := center + Vector2(size * 0.5, size * 0.5)
	draw_line(mid, mid + Vector2(sin(hour / 12.0 * TAU), -cos(hour / 12.0 * TAU)) * size * 0.24,
			Color(1, 1, 1, 0.95), maxf(1.0, size * 0.07))
	draw_line(mid, mid + Vector2(sin(minute / 60.0 * TAU), -cos(minute / 60.0 * TAU)) * size * 0.34,
			Color(1, 1, 1, 0.8), maxf(1.0, size * 0.05))