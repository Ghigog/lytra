extends Control

## MainOverlay is the primary UI controller. It manages the transparent borderless
## window, handles drag-to-move window interaction, and handles scroll-sync of lyrics.

# UI Elements created dynamically
#var panel: Panel
@onready var panel: Panel = $Panel
#var title_label: Label
@onready var title_label: Label = $margin/h_box/track_vbox/title_hbox/title_label
#var subtitle_label: Label
@onready var subtitle_label: Label = $margin/h_box/track_vbox/title_hbox/sub_margin/subtitle_label
#var lyrics_container: VBoxContainer
@onready var lyrics_container: VBoxContainer = $margin/h_box/scroll_container/lyrics_container
#var scroll_container: ScrollContainer
@onready var scroll_container: ScrollContainer = $margin/h_box/scroll_container
@onready var drag_handle: Panel = $drag_handle

# Lyric display tracking
var lyrics_list: Array[Dictionary] = []
var active_line_index: int = -1
var song_time: float = 0.0
var song_duration: float = 0.0
var is_playing: bool = false

# Drag to move variables
var dragging: bool = false
var drag_position: Vector2i = Vector2i()

# --- Click-through overlay handling ---
# The window is fully mouse-passthrough by default (so it never blocks clicks on
# whatever is behind it, e.g. a game). The only thing that ever stays "live" is a
# small handle bubble in a corner:
#   - click + drag the handle -> move the window
#   - plain click on the handle -> toggle resize mode, which makes the window's
#     edges live too so they can be dragged to resize
#   - right-click the handle -> cycle it to the next corner
enum Corner { TOP_LEFT, TOP_RIGHT, BOTTOM_RIGHT, BOTTOM_LEFT }
# Stored as plain int (not the Corner enum type) - using the enum itself as a
# type hint for vars/params/return values trips a GDScript 4.7 type-checker bug
# ("Cannot return a value of type X.Corner as Corner"). The enum is still used
# for its named constants everywhere below.
var handle_corner: int = Corner.TOP_LEFT
var resize_enabled: bool = false

# Handle hit-region equals the edge-grab thickness so the handle always sits
# fully inside the resize frame ring with no gap or overlap math needed.
const EDGE_GRAB_SIZE: float = 18.0
const HANDLE_VISUAL_INSET: float = 3.0
const HANDLE_VISUAL_SIZE: float = 12.0
const DRAG_CLICK_THRESHOLD: float = 4.0 # px of movement before a handle press counts as a drag

var _handle_press_candidate: bool = false
var _handle_press_global: Vector2i = Vector2i()
var _handle_moved: bool = false

# Tracks the last value applied to WINDOW_FLAG_MOUSE_PASSTHROUGH so _update_passthrough()
# only calls into the OS when the desired state actually changes.
var _passthrough_enabled: bool = false

const IDLE_TITLE_TEXT: String = "Click the corner dot to allow resizing of windows. Click and drag to move the window. Right click to swap dot position"
const STARTUP_HINT_DURATION: float = 4.0 # Seconds the idle instructions stay up on launch, even if media is already playing

# While true, incoming track/lyrics updates are recorded but not shown, so the instructions
# stay visible for a guaranteed window on launch. _latest_* mirrors whatever the real state
# is so we can "catch up" the UI in one shot once the grace period ends.
var _startup_grace_active: bool = true
var _latest_track_title: String = ""
var _latest_track_artist: String = ""
var _latest_track_album: String = ""
var _latest_lyrics_data: Dictionary = {}

func _ready() -> void:
	# Ensure window background is transparent (GL Compatibility renderer supports this)
	#get_window().transparent_bg = true
	
	# Force the rendering clear color to fully transparent so no dark backdrop leaks through
	#RenderingServer.set_default_clear_color(Color(0, 0, 0, 0))
	
	# Programmatic UI setup
	#_build_ui_layout()
	
	# Connect to core signal bus
	GlobalSignals.track_changed.connect(_on_track_changed)
	GlobalSignals.lyrics_fetched.connect(_on_lyrics_fetched)
	GlobalSignals.playback_position_updated.connect(_on_playback_position_updated)

	_show_idle_state()
	get_tree().create_timer(STARTUP_HINT_DURATION).timeout.connect(_on_startup_grace_ended)

	# Defer so the window has its final size before we position the handle
	call_deferred("_update_handle_position")

func _notification(what: int) -> void:
	# Re-anchor the panel whenever the OS reports a window size change.
	# This ensures the glass background always fills the window after the user resizes it.
	if what == NOTIFICATION_WM_SIZE_CHANGED and panel != null:
		panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		_update_handle_position()
		_update_passthrough()

func _process(delta: float) -> void:
	# Local timeline interpolation (Client-side prediction for ultra-smoothness)
	if is_playing and lyrics_list.size() > 0:
		song_time = min(song_time + delta, song_duration)
		_update_lyrics_scroller()

	_update_passthrough()

#func _build_ui_layout() -> void:
	## 1. Glass Background Panel
	## Prefer the scene-defined child Panel so the user can edit it directly in the editor.
	## If no Panel child exists (e.g. first run without the tscn), create one as a fallback.
	#if has_node("Panel"):
		#panel = get_node("Panel") as Panel
		## Ensure it covers the full window (already set in tscn, belt-and-suspenders here)
		#panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		## NOTE: Shader params are intentionally NOT overridden here — respect whatever
		## the user has set on the ShaderMaterial in the Godot editor.
	#else:
		## Fallback: programmatically create the glass panel if scene child is missing
		#panel = Panel.new()
		#panel.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
		#
		#var glass_style = load("res://assets/shaders/base_stylebox.tres") as StyleBox
		#panel.add_theme_stylebox_override("panel", glass_style)
		#
		#var shader_material = ShaderMaterial.new()
		#shader_material.shader = load("res://assets/shaders/glass_panel.gdshader")
		#shader_material.set_shader_parameter("brightness", 0.1)
		#shader_material.set_shader_parameter("chromatic_shift_amount", 0.2)
		#shader_material.set_shader_parameter("bend_amount", 0.4)
		#shader_material.set_shader_parameter("blur_amount", 2.5)
		#shader_material.set_shader_parameter("grain_amount", 0.05)
		#shader_material.set_shader_parameter("curve_light_blend", 0.5)
		#shader_material.set_shader_parameter("rim_light_blend", 0.8)
		#shader_material.set_shader_parameter("shadow_color", Color(0, 0, 0, 1))
		#panel.material = shader_material
		#
		#add_child(panel)
	#
	## 2. Main Content Margin layout (Sibling to glass panel, free from border constraints)
	#var margin = MarginContainer.new()
	#margin.set_anchors_and_offsets_preset(Control.PRESET_FULL_RECT)
	#margin.add_theme_constant_override("margin_left", 32)
	#margin.add_theme_constant_override("margin_top", 8)
	#margin.add_theme_constant_override("margin_right", 32)
	#margin.add_theme_constant_override("margin_bottom", 8)
	#add_child(margin)
	#
	## 3. Horizontal Splitter (Left: Track Info, Right: Lyrics Scroller)
	#var h_box = HBoxContainer.new()
	#h_box.add_theme_constant_override("separation", 20)
	#margin.add_child(h_box)
	#
	## Left Side: Track metadata
	#var track_vbox = VBoxContainer.new()
	#track_vbox.custom_minimum_size = Vector2(200, 0)
	#track_vbox.alignment = BoxContainer.ALIGNMENT_CENTER
	#track_vbox.size_flags_vertical = Control.SIZE_SHRINK_CENTER
	#h_box.add_child(track_vbox)
	#
	## Create a crisp Segoe UI SystemFont stack (Phase 4 requirement)
	#var sys_font = SystemFont.new()
	#sys_font.font_names = PackedStringArray(["Segoe UI", "Trebuchet MS", "Arial"])
	#
	#var title_hbox = HBoxContainer.new()
	#title_hbox.alignment = BoxContainer.ALIGNMENT_BEGIN
	#title_hbox.add_theme_constant_override("separation", 12)
	#track_vbox.add_child(title_hbox)
	#
	## Title Label
	#title_label = Label.new()
	#title_label.text = "Waiting for Media..."
	#title_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	#title_label.add_theme_font_override("font", sys_font)
	#title_label.add_theme_font_size_override("font_size", 24)
	#title_label.add_theme_color_override("font_shadow_color", Color(0, 0.5, 0.8, 0.5))
	#title_label.add_theme_constant_override("shadow_offset_x", 1)
	#title_label.add_theme_constant_override("shadow_offset_y", 1)
	#title_hbox.add_child(title_label)
	#
	## Subtitle Label
	#subtitle_label = Label.new()
	#subtitle_label.text = ""
	#subtitle_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	#subtitle_label.size_flags_vertical = Control.SIZE_SHRINK_END # Align with bottom of title
	#subtitle_label.add_theme_font_override("font", sys_font)
	#subtitle_label.add_theme_font_size_override("font_size", 12)
	#subtitle_label.add_theme_color_override("font_color", Color(0.8, 0.9, 1.0, 0.8))
	#
	## Subtitle Margin trick for better baseline alignment with the 24px title font
	#var sub_margin = MarginContainer.new()
	#sub_margin.add_theme_constant_override("margin_bottom", 6)
	#sub_margin.add_child(subtitle_label)
	#title_hbox.add_child(sub_margin)
	#
	## Right Side: Lyrics Scroller
	#scroll_container = ScrollContainer.new()
	#scroll_container.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	#scroll_container.size_flags_vertical = Control.SIZE_EXPAND_FILL
	#scroll_container.custom_minimum_size = Vector2(250, 0)
	#scroll_container.horizontal_scroll_mode = ScrollContainer.SCROLL_MODE_DISABLED
	#scroll_container.vertical_scroll_mode = ScrollContainer.SCROLL_MODE_SHOW_NEVER
	#h_box.add_child(scroll_container)
	#
	#lyrics_container = VBoxContainer.new()
	#lyrics_container.size_flags_horizontal = Control.SIZE_EXPAND_FILL
	#lyrics_container.add_theme_constant_override("separation", 8)
	#scroll_container.add_child(lyrics_container)

## Handles the drag-handle bubble (move / toggle resize mode / cycle corner) and,
## when resize mode is on, OS-native borderless resizing from any edge or corner.
## Everywhere else the window is mouse-passthrough, so these events only ever
## arrive when the cursor is over the handle or (while resize is enabled) the
## thin edge frame - see _update_passthrough().
func _input(event: InputEvent) -> void:
	if event is InputEventMouseButton:
		var mouse_pos = get_local_mouse_position()
		var on_handle = _get_handle_hit_rect().has_point(mouse_pos)

		if event.button_index == MOUSE_BUTTON_LEFT:
			if event.pressed:
				if on_handle:
					_handle_press_candidate = true
					_handle_moved = false
					_handle_press_global = DisplayServer.mouse_get_position()
					get_viewport().set_input_as_handled()
				elif resize_enabled:
					var edge = _get_resize_edge(mouse_pos)
					if edge != -1:
						DisplayServer.window_start_resize(edge, get_window().get_window_id())
						get_viewport().set_input_as_handled()
			else:
				if _handle_press_candidate and not _handle_moved:
					# Plain click (no drag) on the handle -> toggle resize mode
					resize_enabled = not resize_enabled
					_update_passthrough()
				_handle_press_candidate = false
				dragging = false

		elif event.button_index == MOUSE_BUTTON_RIGHT and event.pressed:
			if on_handle:
				handle_corner = _next_corner(handle_corner)
				_update_handle_position()
				_update_passthrough()
				get_viewport().set_input_as_handled()

	elif event is InputEventMouseMotion:
		if _handle_press_candidate:
			var current_global: Vector2i = DisplayServer.mouse_get_position()
			if not _handle_moved and Vector2(current_global).distance_to(Vector2(_handle_press_global)) > DRAG_CLICK_THRESHOLD:
				_handle_moved = true
				dragging = true
				drag_position = _handle_press_global - DisplayServer.window_get_position()
			if dragging:
				DisplayServer.window_set_position(DisplayServer.mouse_get_position() - drag_position)
		elif not dragging:
			# Update mouse cursor shape based on hover: move cursor over the handle,
			# resize cursors over the edge frame (only reachable when resize_enabled).
			var mouse_pos = get_local_mouse_position()
			if _get_handle_hit_rect().has_point(mouse_pos):
				mouse_default_cursor_shape = Control.CURSOR_MOVE
			elif resize_enabled:
				mouse_default_cursor_shape = _cursor_for_edge(_get_resize_edge(mouse_pos))
			else:
				mouse_default_cursor_shape = Control.CURSOR_ARROW

func _next_corner(corner: int) -> int:
	match corner:
		Corner.TOP_LEFT: return Corner.TOP_RIGHT
		Corner.TOP_RIGHT: return Corner.BOTTOM_RIGHT
		Corner.BOTTOM_RIGHT: return Corner.BOTTOM_LEFT
		_: return Corner.TOP_LEFT

## The handle's hit-region always sits flush in its corner (0 to EDGE_GRAB_SIZE)
## so it lines up exactly with the resize frame ring checked in _get_resize_edge(),
## with no gap or overlap to reconcile.
func _get_handle_hit_rect() -> Rect2:
	var s = size
	var hs = EDGE_GRAB_SIZE
	match handle_corner:
		Corner.TOP_LEFT: return Rect2(Vector2(0, 0), Vector2(hs, hs))
		Corner.TOP_RIGHT: return Rect2(Vector2(s.x - hs, 0), Vector2(hs, hs))
		Corner.BOTTOM_RIGHT: return Rect2(Vector2(s.x - hs, s.y - hs), Vector2(hs, hs))
		_: return Rect2(Vector2(0, s.y - hs), Vector2(hs, hs))

func _update_handle_position() -> void:
	if drag_handle == null:
		return
	var s = size
	var vs = HANDLE_VISUAL_SIZE
	var m = HANDLE_VISUAL_INSET
	var pos: Vector2
	match handle_corner:
		Corner.TOP_LEFT: pos = Vector2(m, m)
		Corner.TOP_RIGHT: pos = Vector2(s.x - vs - m, m)
		Corner.BOTTOM_RIGHT: pos = Vector2(s.x - vs - m, s.y - vs - m)
		_: pos = Vector2(m, s.y - vs - m)
	drag_handle.position = pos
	drag_handle.size = Vector2(vs, vs)
	drag_handle.modulate = Color(0.6, 1.0, 0.8, 1.0) if resize_enabled else Color(1, 1, 1, 1)

## Determines which edge/corner of the window the given window-local point is
## over, for OS-native resize dragging. Only meaningful while resize_enabled.
func _get_resize_edge(mouse_pos: Vector2) -> int:
	var s = size
	var b = EDGE_GRAB_SIZE
	var on_left = mouse_pos.x <= b
	var on_right = mouse_pos.x >= s.x - b
	var on_top = mouse_pos.y <= b
	var on_bottom = mouse_pos.y >= s.y - b

	if on_top and on_left: return DisplayServer.WINDOW_EDGE_TOP_LEFT
	if on_top and on_right: return DisplayServer.WINDOW_EDGE_TOP_RIGHT
	if on_bottom and on_left: return DisplayServer.WINDOW_EDGE_BOTTOM_LEFT
	if on_bottom and on_right: return DisplayServer.WINDOW_EDGE_BOTTOM_RIGHT
	if on_left: return DisplayServer.WINDOW_EDGE_LEFT
	if on_right: return DisplayServer.WINDOW_EDGE_RIGHT
	if on_top: return DisplayServer.WINDOW_EDGE_TOP
	if on_bottom: return DisplayServer.WINDOW_EDGE_BOTTOM
	return -1

func _cursor_for_edge(edge: int) -> Control.CursorShape:
	match edge:
		DisplayServer.WINDOW_EDGE_TOP_LEFT, DisplayServer.WINDOW_EDGE_BOTTOM_RIGHT:
			return Control.CURSOR_FDIAGSIZE
		DisplayServer.WINDOW_EDGE_TOP_RIGHT, DisplayServer.WINDOW_EDGE_BOTTOM_LEFT:
			return Control.CURSOR_BDIAGSIZE
		DisplayServer.WINDOW_EDGE_LEFT, DisplayServer.WINDOW_EDGE_RIGHT:
			return Control.CURSOR_HSIZE
		DisplayServer.WINDOW_EDGE_TOP, DisplayServer.WINDOW_EDGE_BOTTOM:
			return Control.CURSOR_VSIZE
		_:
			return Control.CURSOR_ARROW

## Continuously toggles the whole-window WINDOW_FLAG_MOUSE_PASSTHROUGH flag based on where
## the cursor currently is, instead of carving out a passthrough region/polygon.
##
## We used to call DisplayServer.window_set_mouse_passthrough() with a small polygon (just
## the handle, or the resize frame ring). That works as pure hit-testing on macOS/Linux, but
## on Windows Godot implements it via the native SetWindowRgn() API, which doesn't just gate
## input - it clips what the window is allowed to draw. The practical effect on Windows was
## that only the handle's tiny rect ever got painted; the rest of the transparent overlay
## (which lies "outside" that region) was silently discarded by the OS. Toggling the boolean
## flag instead never clips rendering on any platform, so this fixes Windows without changing
## Mac/Linux behavior.
func _update_passthrough() -> void:
	# Never re-enable passthrough mid-interaction, or an in-progress handle press/drag would
	# stop receiving events the instant the cursor left the handle rect.
	var interactive := _handle_press_candidate or dragging
	if not interactive:
		var local_pos = Vector2(DisplayServer.mouse_get_position() - DisplayServer.window_get_position())
		interactive = _is_point_interactive(local_pos)

	var want_passthrough := not interactive
	if want_passthrough == _passthrough_enabled:
		return
	_passthrough_enabled = want_passthrough
	DisplayServer.window_set_flag(DisplayServer.WINDOW_FLAG_MOUSE_PASSTHROUGH, want_passthrough, get_window().get_window_id())

## True if the given window-local point should capture input: the handle itself, or (while
## resize mode is on) the thin edge/corner frame ring used for OS-native resizing.
func _is_point_interactive(local_pos: Vector2) -> bool:
	if _get_handle_hit_rect().has_point(local_pos):
		return true
	if resize_enabled:
		return _get_resize_edge(local_pos) != -1
	return false


func _on_track_changed(title: String, artist: String, album: String) -> void:
	_latest_track_title = title
	_latest_track_artist = artist
	_latest_track_album = album
	_latest_lyrics_data = {}
	if _startup_grace_active:
		return
	_display_track(title, artist, album)

func _display_track(title: String, artist: String, album: String) -> void:
	if title.is_empty():
		_show_idle_state()
		return

	# Restore normal title styling in case we're coming back from the idle state
	title_label.autowrap_mode = TextServer.AUTOWRAP_OFF
	title_label.add_theme_font_size_override("font_size", 24)
	title_label.remove_theme_color_override("font_color")

	title_label.text = title
	var sub_text = artist
	if album != null and not album.is_empty():
		sub_text += " - " + album
	subtitle_label.text = sub_text

	# Clear previous lyrics instantly and show a temporary searching placeholder
	lyrics_list = []
	for child in lyrics_container.get_children():
		child.queue_free()

	var loading_label = Label.new()
	loading_label.text = "Searching online for lyrics..."
	loading_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
	loading_label.add_theme_font_override("font", _get_sys_font())
	loading_label.add_theme_font_size_override("font_size", 14)
	loading_label.add_theme_color_override("font_color", Color(0.7, 0.9, 1.0, 0.6))
	lyrics_container.add_child(loading_label)

	# Reset state on song change
	song_time = 0.0
	song_duration = 0.0
	is_playing = false
	active_line_index = -1

## Idle/empty state, shown at launch and whenever no media session is detected. Doubles as
## a discoverability hint for the click-through drag handle, since the window otherwise gives
## no visual clue that it's draggable/resizable.
func _show_idle_state() -> void:
	title_label.text = IDLE_TITLE_TEXT
	title_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
	title_label.add_theme_font_size_override("font_size", 13)
	title_label.add_theme_color_override("font_color", Color(0.7, 0.9, 1.0, 0.7))
	subtitle_label.text = ""

	lyrics_list = []
	for child in lyrics_container.get_children():
		child.queue_free()

	song_time = 0.0
	song_duration = 0.0
	is_playing = false
	active_line_index = -1

## Ends the startup instructions window and reveals whatever the true state actually is by
## now - a track already in progress, or idle if nothing was found.
func _on_startup_grace_ended() -> void:
	_startup_grace_active = false
	_display_track(_latest_track_title, _latest_track_artist, _latest_track_album)
	if not _latest_track_title.is_empty() and not _latest_lyrics_data.is_empty():
		_display_lyrics(_latest_lyrics_data)

func _on_playback_position_updated(seconds: float, duration: float, playing: bool) -> void:
	# Reconcile local timeline with authoritative OS media timeline
	song_time = seconds
	song_duration = duration
	is_playing = playing
	print("[MainOverlay] Timeline sync: song_time=%.2f, duration=%.2f, is_playing=%s, lyrics_count=%d" % [song_time, song_duration, str(is_playing), lyrics_list.size()])
	
	if lyrics_list.size() > 0:
		_update_lyrics_scroller()

func _on_lyrics_fetched(lyrics_data: Dictionary) -> void:
	_latest_lyrics_data = lyrics_data
	if _startup_grace_active:
		return
	_display_lyrics(lyrics_data)

func _display_lyrics(lyrics_data: Dictionary) -> void:
	# Clear previous lyrics
	for child in lyrics_container.get_children():
		child.queue_free()

	if lyrics_data.get("synced", false):
		lyrics_list = lyrics_data.get("lines", [])
		
		# Instantiate labels for each lyric line
		for line in lyrics_list:
			var line_label = Label.new()
			line_label.text = line.get("text", "")
			line_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
			line_label.add_theme_font_override("font", _get_sys_font())
			line_label.add_theme_font_size_override("font_size", 14)
			line_label.add_theme_color_override("font_color", Color(0.7, 0.9, 1.0, 0.6)) # Dim inactive lines
			lyrics_container.add_child(line_label)
	else:
		# Display plain lyrics or error messages (e.g. Lyrics not found)
		lyrics_list = []
		var plain_text = lyrics_data.get("plain", "No lyrics available.")
		var plain_label = Label.new()
		plain_label.text = plain_text
		plain_label.horizontal_alignment = HORIZONTAL_ALIGNMENT_LEFT
		plain_label.autowrap_mode = TextServer.AUTOWRAP_WORD_SMART
		plain_label.add_theme_font_override("font", _get_sys_font())
		plain_label.add_theme_font_size_override("font_size", 14)
		plain_label.add_theme_color_override("font_color", Color(0.7, 0.9, 1.0, 0.8))
		lyrics_container.add_child(plain_label)

func _update_lyrics_scroller() -> void:
	if lyrics_list.size() == 0:
		return
		
	var target_index: int = -1
	
	# Find current active line based on playback time
	for i in range(lyrics_list.size()):
		if song_time >= lyrics_list[i]["time"]:
			target_index = i
		else:
			break
			
	if target_index != active_line_index and target_index != -1:
		active_line_index = target_index
		print("[MainOverlay] Lyric highlight change to index: %d ('%s')" % [active_line_index, lyrics_list[active_line_index]["text"]])
		
		# Update UI line highlighting
		var children = lyrics_container.get_children()
		for i in range(children.size()):
			var label = children[i] as Label
			if not label: continue
			
			if i == active_line_index:
				# Highlight active line in pure white with neutral blue outline
				label.add_theme_color_override("font_color", Color(1.0, 1.0, 1.0, 1.0))
				label.add_theme_font_size_override("font_size", 16)
				
				# Neutral blue outline matching the title theme for perfect white-background legibility
				label.add_theme_color_override("font_outline_color", Color(0.0, 0.5, 0.8, 0.9))
				label.add_theme_constant_override("outline_size", 2)
				
				# Smoothly center scroller to this active line
				var target_y = label.position.y - (scroll_container.size.y / 2.0) + (label.size.y / 2.0)
				var tween = create_tween().set_trans(Tween.TRANS_SINE).set_ease(Tween.EASE_OUT)
				tween.tween_property(scroll_container, "scroll_vertical", int(max(0, target_y)), 0.3)
			else:
				# Dim inactive lines
				label.add_theme_color_override("font_color", Color(0.7, 0.9, 1.0, 0.4))
				label.add_theme_font_size_override("font_size", 13)
				
				# Remove outline for inactive lyrics
				label.remove_theme_color_override("font_outline_color")
				label.remove_theme_constant_override("outline_size")

func _get_sys_font() -> SystemFont:
	var sys_font = SystemFont.new()
	sys_font.font_names = PackedStringArray(["Segoe UI", "Trebuchet MS", "Arial"])
	return sys_font
