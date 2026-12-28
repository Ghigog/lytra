# Lytra (Rust and Tauri)

The replacement for the Godot app in the repository root. See PRD 0. Godot ignores this folder.

| Folder | What it does |
| --- | --- |
| `crates/core` | Lyrics lookup, name cleanup, timing. No platform code. |
| `crates/song-source` | Song detection. The only place with platform-specific detection code. |
| `src-tauri` | The app: the floating window, tray menu, and wiring. |
| `ui` | The interface. Plain HTML, CSS and JavaScript with no build step. It only displays what Rust sends. |

## How the parts talk

Song source to app: `lytra_song_source::start(config, sink) -> SourceHandle`. `config` says where
the bundled Mac helper is. `sink` is `impl Fn(SourceEvent) + Send + Sync + 'static`, called whenever something changes and at
least every 2 seconds while a song plays. Dropping the handle stops detection.

App to interface, as Tauri events. Payloads are the JSON form of the types in `crates/core/src/types.rs`:

| Event | Payload |
| --- | --- |
| `song` | `SourceEvent` |
| `lyrics` | `LyricsState` |
| `overlay` | `{ "corner": "topLeft" \| "topRight" \| "bottomRight" \| "bottomLeft", "resizing": bool }` |
| `sample` | `true` or `false`: show the built-in sample song |

Interface to app, as Tauri commands:

| Command | Arguments | Does |
| --- | --- | --- |
| `snapshot` | none | Returns `{ song, lyrics, overlay, sample }`. Call once after listening to events. |
| `start_drag` | none | Moves the window with the pointer |
| `toggle_resizing` | none | Turns edge resizing on or off |
| `next_corner` | none | Moves the handle to the next corner, clockwise |
| `resize_begin` | `edge`: `n`, `ne`, `e`, `se`, `s`, `sw`, `w`, `nw` | Starts a resize |
| `resize_by` | `dx`, `dy`: logical pixels since `resize_begin` | Resizes |
| `resize_end` | none | Finishes a resize |

The handle's hit area is 28 × 28 logical pixels in its corner. While resizing is on, the outer 14 logical pixels of the window
are clickable. Everything else lets clicks through to the app underneath.
