# Lytra (Rust and Tauri)

The replacement for the Godot app in the repository root. See PRD 0. Godot ignores this folder.

| Folder | What it does |
| --- | --- |
| `crates/core` | Lyrics lookup, name cleanup, timing. No platform code. |
| `crates/song-source` | Song detection. The only place with platform-specific detection code. |
| `crates/score` | Compares someone singing along with the original singer: pitch, notes, hints, score. |
| `crates/vocals` | Turns vocal removal on and off: downloads the model, runs the helper. |
| `vocals` | The helper that removes vocals from other apps' sound. Swift, Mac only. |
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
| `singing` | `{ "on": bool, "score": number or null, "hint": "spotOn" \| "nice" \| "low" \| "high" \| "offTune" \| "quiet" or null }` |
| `karaoke` | `{ "available": bool, "stage": "off" \| "downloading" \| "preparing" \| "waiting" \| "on", "percent": number, "message": string or null }` |
| `rating` | `{ "title": string, "score", "pitch", "sung": 0 to 100 }`, near the end of a song, or when it is paused after the last words. It covers the lyrics until something plays |
| `stopping` | none, when the player pauses or stops, which is heard after the delay |

Interface to app, as Tauri commands:

| Command | Arguments | Does |
| --- | --- | --- |
| `rate_song` | none | Asks for the `rating` of the song so far |
| `snapshot` | none | Returns `{ song, lyrics, overlay, singing, karaoke }`. Call once after listening to events. |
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
scripts/build-mac-vocals.sh             # on a Mac, and again after changing vocals/
npx tauri build                         # the app, in target/release/bundle
```

Open `ui/index.html` from a local web server to see the interface with sample data; `ui/demo.js` lists the options.

The `Lytra app` workflow builds the app on Mac and Windows, opens it and checks that it is transparent, stays on top (on a Mac
also over a full-screen app), lets clicks through, moves, resizes and sees a playing song. The scripts are in `scripts/ci`.

## Karaoke (prototype)

**Word timing.** LRCLIB returns it for many songs in its `lyricsfile` field. When a song has none, `core/src/lrclib.rs` looks for
another record of the same recording, and otherwise only the line is highlighted.

**Karaoke mode.** Mac only, macOS 14.2 or later. The microphone button in the window turns on both parts below, and always comes
clockwise after the handle. `--karaoke` turns it on at once. `src-tauri/src/karaoke.rs` ties them together.

**Removing the vocals.** This starts `lytra-vocals`, which takes the sound of all other apps
through a Core Audio tap that also silences the original, removes the voice with Hybrid Transformer Demucs, and plays the rest.
macOS asks for permission to record system audio.

- What you hear is late by the time it takes to collect and process a piece of sound. The helper times the model at the start and
  picks the shortest pieces the Mac can keep up with. `core/src/delay.rs` holds song events back equally, so lyrics stay in time.
- The model is downloaded once, 233 MB, to `~/Library/Application Support/com.ghigog.lytra.next/models`. Demucs' code is MIT-licensed,
  but its author says the licence of the trained weights is unclear. The menu's "Credits and licences" opens `src-tauri/CREDITS.txt`,
  which holds the attribution they ask for. Keep it.
- It affects all sound on the Mac, including calls and alerts.

The `Vocal removal` workflow plays a test song on a Mac and measures how much voice and music is left.

## Staying still between Mac desktops

`src-tauri/src/mac_space.rs` gives the window a space of its own and takes it off the desktops, so it does not blink when the user
swipes between them. Keep both steps, and the level of 99, when changing the window: `scripts/ci/swipe.swift` films a switch and
fails if Lytra is missing from any frame. This uses private macOS functions, like the transparent window.

**Scoring the singing.** The voice that is removed is the melody to follow. macOS asks for the microphone.

- `vocals/Scoring.swift` sends the app the removed voice, what is played instead, and what the microphone hears, on one timeline of
  what is *heard*, so the delay does not matter. It avoids Bluetooth microphones, which make macOS play in telephone quality.
- `crates/score` takes the played sound out of the microphone's (WebRTC's echo canceller, from `sonora`), finds both pitches
  (SwiftF0; `model/export.py` made the model file) and compares them note by note. Any octave is right, and being up to half a
  second late throughout costs nothing. A quarter of a semitone off gets full points, 1.1 semitones none.
- While it is on, the sound waits another 2 seconds, so that the melody can be shown before it is heard (`melodyAhead` in
  `vocals/main.swift`). The `melody` event carries both pitch lines, and `ui/melody.js` draws them. What is sung more than 17 semitones from the middle of the person's own
  voice (`OWN_RANGE`), or leaps away for less than 0.12 seconds, is a hiss or a click and is left out. Short consonants do not
  break the singer's line, and octaves that were mistaken for a moment are put right in both. A stretch of singing is shown in
  one octave from end to end, so that every step in it looks as large as it was. The singer's own pitch is
  first guessed about 0.1 seconds late (`soon`), and sure 0.2 seconds after that.
- The microphone's sound is made louder and used as it is wherever the voice is far above the music. Only when the speakers can be
  heard next to it does the echo canceller's result count, as it takes parts of a voice that follows the song for an echo.
- `crates/score/src/room.rs` tells a voice from the room and from music that reaches the microphone. It learns both from the
  quietest moments. It works best in a quiet room with headphones.
- The melody shows and counts only where the song has words. `core/src/parts.rs` tells that from timed lyrics. Without them it
  shows all the time. In a break of 5 seconds or more (`inBreak` in `ui/timeline.js`) the singer's voice is not drawn or counted,
  and the line for now blurs into a musical note until 2 seconds before the singing goes on.
- While the song is paused, the microphone is ignored and the pitch lines stand still.
- A semitone always has the same height, and the view moves up or down only when the melody would leave it. An arrow stands
  for a voice that is beyond it. The melody is drawn as a bar for each note (`notesOf` in `ui/melody.js`), white, and blue once sung. A bar has the shape
  that the voice gives it (`shapeOf`): flat when held, with its bends and vibrato, and thin lines for the slides between notes.
  The singer's line is green on the note or on a second voice, and orange off it.
- With timed lyrics, karaoke shows one line at a time (`phraseToShow` in `ui/timeline.js`): its notes stand still right above its
  words, a mark for now goes across, and the next line is below. A line after 4 seconds without words is counted in with three
  dots. A window lower than 145 px shows the two lines only. Without timed lyrics the notes move past the mark.
- The lyrics' own times are a hint, the voice is what counts. `follow` in `ui/main.js` moves each line, and those after it, to
  where a phrase begins within 0.7 s of it. For lines without word times, `ui/words.js` counts syllables and deals them out over
  the notes, so each word sits under its notes. This only knows when notes begin, not which word is sung, and it knows the voice
  2 seconds ahead, so the notes of a line appear as they come. It is tested on made-up notes only, not yet on real songs.
- The score is how well the sung notes matched. Singing along for less than 60% of the time that the original
  sings lowers it in proportion (`JOINED` in `rating.rs`; low, as over loud speakers a good part of a voice is not heard). A rating
  needs 15% of the song.
- `crates/score/src/harmony.rs` works out the song's key from the melody. A phrase that is sung a third above or below it, in that
  key, counts as in tune and adds 3 to the score, up to 15. These are harmonies that fit, not the ones on the record. Singing a
  whole song about three semitones off can pass for one in some phrases.
- Sound stays in memory: nothing is stored or sent anywhere.
- It has been tuned with altered recordings of singers, not yet with people.

`cargo run --release -p lytra-score --example score` scores recordings.

**Lyrics for another version.** Some LRCLIB records have the length of one version and the times of another. `core/src/lrclib.rs`
ignores times that go on after the song is over, and prefers those that last as long as the song. A video is looked up by
its whole title first, as some have times of their own. Videos may also have a scene before the music. So while vocal removal is on, `core/src/align.rs` compares when the voice is loud with every version of the
lyrics at every shift, and moves the lyrics once that is clear, often within a minute. It has nothing to go by without vocal
removal, and one shift cannot follow a song that was cut in the middle until the part before the cut is 2 minutes ago.
`crates/core/model/fit.py` made the model from real songs, and `cargo run --release -p lytra-core --example align` tries it.
`cargo run -p lytra-core --example lyrics -- <artist> <title> <seconds>` shows what the lyrics service has.

**Skipping.** Sound is heard seconds after the player plays it. When the person changes the song or jumps, `crates/core/src/delay.rs`
notices, the helper drops the sound that is still on its way, and the new song shows at once. Until it is heard, a countdown takes the place of the lyrics and says why there is a wait.
The same goes for turning vocal removal on and for going on after a pause.
A song that ends by itself is heard to the end.

**Window.** It is resized and its handle moved with the handle itself. If the handle ends up off every screen, as when a display is
unplugged, the window comes back to the main one within a few seconds. Opening Lytra again brings it back too.

**Log.** "Show log file" in the menu opens it. On the Mac it is `~/Library/Logs/com.ghigog.lytra/lytra.log`. It says what Lytra did,
which songs played, how each sung phrase was judged and how busy it was. It holds no sound.

## Known limits

- The Mac app is not signed with an Apple developer account, so macOS warns about downloaded copies.
- If a future macOS stops the Mac helper from seeing songs without an error, Lytra shows "nothing playing" and does not switch to
  asking Spotify and Music.
- Linux shows the window but has no song detection yet.
