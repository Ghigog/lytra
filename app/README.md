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

## Working on it

```sh
npm ci                                  # once
cargo test --workspace && npm test      # tests, without network access
npm run check:ui                        # the interface in Chromium; needs Playwright
scripts/build-mac-adapter.sh            # on a Mac, once, before building
npx tauri build                         # the app, in target/release/bundle
```

Open `ui/index.html` from a local web server to see the interface with sample data; `ui/demo.js` lists the options. Starting the
app with `--sample` plays a built-in, invented song with word-by-word timing. The tray or menu bar menu can do this too.

The `Lytra app` workflow builds the app on Mac and Windows, opens it and checks that it is transparent, stays on top (on a Mac
also over a full-screen app), lets clicks through, moves, resizes and sees a playing song. The scripts are in `scripts/ci`.

## Staying still between Mac desktops

`src-tauri/src/mac_space.rs` gives the window a space of its own and takes it off the desktops, so it does not blink when the user
swipes between them. Keep both steps, and the level of 99, when changing the window: `scripts/ci/swipe.swift` films a switch and
fails if Lytra is missing from any frame. This uses private macOS functions, like the transparent window.

## Known limits

- The Mac app is not signed with an Apple developer account, so macOS warns about downloaded copies.
- If a future macOS stops the Mac helper from seeing songs without an error, Lytra shows "nothing playing" and does not switch to
  asking Spotify and Music.
- Word timing works in the interface, but the lyrics lookup only fills in line timing so far.
- Linux shows the window but has no song detection yet.
