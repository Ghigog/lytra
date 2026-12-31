#!/bin/bash
# Turns on vocal removal in the built Mac app, and checks that it starts, ends
# with the app and is credited. How well it works is for the vocals workflow.
set -euo pipefail
cd "$(dirname "$0")/../.."
out=$1
mkdir -p "$out"
app=target/release/bundle/macos/Lytra.app/Contents
failed=0
check() { if "${@:2}"; then echo "ok   $1"; else echo "FAIL $1"; failed=1; fi; }

check "credits the pitch model" grep -q "SwiftF0" "$app/Resources/CREDITS.txt"
check "credits the vocal model" grep -q "Hybrid Transformer Demucs by Meta" "$app/Resources/CREDITS.txt"
LYTRA_VOCALS_ANY_SPEED=1 "$app/MacOS/lytra" --karaoke > "$out/vocals.log" 2>&1 & lytra=$!
for _ in $(seq 180); do grep -qE '^vocals: (On|Failed)' "$out/vocals.log" && break; sleep 1; done
grep '^vocals:' "$out/vocals.log" | grep -v Downloading || true
check "vocal removal turns on" grep -q '^vocals: On' "$out/vocals.log"
for _ in $(seq 20); do grep -q '^singing:' "$out/vocals.log" && break; sleep 1; done
grep '^singing:' "$out/vocals.log" | head -3 || true
check "scoring finds a microphone or says why not" grep -qE '^singing: (Listening with|Allow|No microphone)' "$out/vocals.log"
kill -9 $lytra; sleep 2
check "the vocal remover ends with the app" bash -c "! pgrep -x lytra-vocals"
exit $failed
