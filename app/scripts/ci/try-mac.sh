#!/bin/bash
# Runs the built app on a Mac and checks what a person would otherwise have to:
# that it floats over a full-screen app, lets clicks through except on the
# handle, sees a playing song, and quits without leaving its helper behind.
# Needs permission to send clicks and take screenshots, as GitHub's Macs have.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$1
mkdir -p "$out"
app=target/release/bundle/macos/Lytra.app/Contents
failed=0
check() { if "${@:2}"; then echo "ok   $1"; else echo "FAIL $1"; failed=1; fi; }

swiftc -O scripts/ci/backdrop.swift -o "$out/backdrop"
swiftc -O scripts/ci/swipe.swift -o "$out/swipe"
swiftc -O scripts/ci/publish.swift -o "$out/publish"

echo "== Song detection"
"$out/publish" & publisher=$!
sleep 3
cargo run -q --locked -p lytra-song-source --example watch -- 8 "$PWD/$app/Resources/mac" | tee "$out/watch.log"
kill $publisher
check "sees a song another app is playing" grep -q '"title":"Glasshouse Tide"' "$out/watch.log"

echo "== Window"
"$app/MacOS/lytra" --sample > "$out/app.log" 2>&1 & lytra=$!
sleep 6
screencapture -x "$out/desktop.png"
# The first recording of the screen can fail on a new Mac, which says nothing about Lytra.
swipe() {
  "$out/swipe" $lytra "$out" | tee "$out/swipe.log" && return
  if grep -q "FAIL the screen could be filmed" "$out/swipe.log"; then
    echo "Filming again"
    "$out/swipe" $lytra "$out" | tee "$out/swipe.log" && return
  fi
  failed=1
}
echo "== Switching desktops"
swipe

echo "== Clicks"
# Fills the screen in its own full-screen space, clicks through Lytra, and
# reports which clicks arrived.
"$out/backdrop" $lytra "$out" | tee "$out/backdrop.log" || failed=1

echo "== Switching desktops after moving and resizing"
swipe

echo "== CPU over 20 seconds, in seconds used"
usage() { ps -axo pid,cputime,rss,comm | grep -iE '[l]ytra|WebKit\.(WebContent|GPU|Networking)|/perl' || true; }
usage | tee "$out/cpu-before.txt"; sleep 20; echo; usage | tee "$out/cpu-after.txt"

helper=$(pgrep -f "^/usr/bin/perl .*$app/Resources/mac/mediaremote-adapter.pl" | head -1 || true)
echo "helper: ${helper:-none}"
kill -0 $lytra && check "still running" true
# As in a crash or Force Quit, where Lytra cannot clean up.
kill -9 $lytra; sleep 3
if [ -n "$helper" ]; then check "helper ends with the app" bash -c "! kill -0 $helper 2>/dev/null"; fi
cat "$out/app.log"
rm -f "$out/swipe" "$out/backdrop" "$out/publish"
exit $failed
