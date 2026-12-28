#!/bin/bash
# Another program plays the test song while the vocal remover runs, and a
# virtual sound card records what would come out of the speakers. For GitHub's
# throwaway Macs only: it installs a sound driver and grants permissions.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "Only for GitHub's Macs." >&2; exit 1; }
cd "$(dirname "$0")/../../.."
rm -f /tmp/hold
out=$1 model=$2
helper=src-tauri/resources/mac/lytra-vocals

. scripts/ci/vocals/setup-mac.sh
length=$(afinfo "$out/mix.wav" | awk '/estimated duration/ {print int($3) + 1}')

echo "== Without the vocal remover"
/tmp/record BlackHole $((length + 3)) "$out/live-off.wav" & sleep 1
afplay "$out/mix.wav"; wait
/tmp/py/bin/python scripts/ci/vocals/song.py measure "$out" "$out/live-off.wav"

echo "== With it"
mkfifo /tmp/hold; exec 3<> /tmp/hold
LYTRA_VOCALS_ANY_SPEED=1 "$helper" "$model" < /tmp/hold > "$out/helper.log" 2>&1 & helper_pid=$!
for _ in $(seq 200); do grep -qE '"(on|failed)"' "$out/helper.log" && break; sleep 1; done
cat "$out/helper.log"
grep -q '"on"' "$out/helper.log"
delay=$(sed -nE 's/.*"delayMs":([0-9]+).*/\1/p' "$out/helper.log" | head -1)
/tmp/record BlackHole $((length + delay / 1000 + 5)) "$out/live-on.wav" & recorder=$!
sleep 1
afplay "$out/mix.wav"
wait $recorder
ps -o cputime,rss -p $helper_pid || true
kill $helper_pid; exec 3>&-
echo "-- helper said:"; cat "$out/helper.log"
/tmp/py/bin/python scripts/ci/vocals/song.py check "$out" "$out/live-on.wav"
