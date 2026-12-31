#!/bin/bash
# Plays on for longer than a song with vocal removal on, or makes it stall, and
# checks that the sound never stays away. For GitHub's throwaway Macs only.
# SKIP_AT=<seconds> skips once, as when the person goes to another song.
#   long.sh <folder> <model> <seconds> [<stall>] [<deaf>]    see Stall and Deaf in Live.swift
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "Only for GitHub's Macs." >&2; exit 1; }
cd "$(dirname "$0")/../../.."
rm -f /tmp/hold
out=$1 model=$2 seconds=$3 stall=${4:-} deaf=${5:-}
helper=src-tauri/resources/mac/lytra-vocals
command -v /tmp/record > /dev/null || . scripts/ci/vocals/setup-mac.sh

mkfifo /tmp/hold; exec 3<> /tmp/hold
LYTRA_VOCALS_DEAF=$deaf LYTRA_VOCALS_ANY_SPEED=1 LYTRA_VOCALS_STALL=$stall LYTRA_VOCALS_TRACE=1 "$helper" "$model" < /tmp/hold > "$out/long.log" 2>&1 & helper_pid=$!
for _ in $(seq 100); do grep -qE '"(on|failed)"' "$out/long.log" && break; sleep 1; done
(while :; do afplay "$out/mix.wav"; done) & player=$!
sleep 12 # longer than the delay
[ -z "${SKIP_AT:-}" ] || (sleep "$SKIP_AT"; echo "skip 0" >&3) &
/tmp/record BlackHole "$seconds" "$out/long.wav"
kill $player; pkill afplay || true
kill $helper_pid 2>/dev/null && echo "helper: still running" || echo "helper: had ended"
exec 3>&-
echo "-- helper said:"; grep -v trace "$out/long.log" || true
echo "-- quiet moments, by stage:"; grep trace "$out/long.log" | grep -E '"(in|out|level)":"0\.0(0|10)' | head -60 || true
echo "-- last levels:"; grep trace "$out/long.log" | tail -4
/tmp/py/bin/python scripts/ci/vocals/song.py steady "$out/long.wav"
