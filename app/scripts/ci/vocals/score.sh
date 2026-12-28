#!/bin/bash
# Another program plays the test song while the vocal remover also listens to a
# microphone. The virtual sound card makes that hear what is played, as with
# loudspeakers, and a recording of the voice is added to it as the singer. For
# GitHub's throwaway Macs only.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "Only for GitHub's Macs." >&2; exit 1; }
cd "$(dirname "$0")/../../.."
out=$1 model=$2
helper=src-tauri/resources/mac/lytra-vocals
command -v /tmp/record > /dev/null || . scripts/ci/vocals/setup-mac.sh
cargo build -q --release --locked -p lytra-score --example score
/tmp/py/bin/python scripts/ci/vocals/song.py singer "$out"
length=$(afinfo "$out/mix.wav" | awk '/estimated duration/ {print int($3) + 1}')

try() { # <name> <singer>
    rm -f /tmp/hold; mkfifo /tmp/hold; exec 3<> /tmp/hold
    local log="$out/score-$1.log"
    LYTRA_VOCALS_ANY_SPEED=1 LYTRA_SINGER=$2 "$helper" "$model" < /tmp/hold > "$log" 2>&1 & local pid=$!
    echo "score on" >&3
    for _ in $(seq 200); do grep -qE '"(microphone|noMicrophone|failed)"' "$log" && break; sleep 1; done
    local delay; delay=$(sed -nE 's/.*"delayMs":([0-9]+).*/\1/p' "$log" | head -1)
    afplay "$out/mix.wav"
    sleep $((delay / 1000 + 3))
    kill $pid; exec 3>&-
    echo "== $1"; grep -v '"at"' "$log" || true
    /tmp/py/bin/python scripts/ci/vocals/song.py unpack "$out" "$log"
    target/release/examples/score "$out/voice.f32" "$out/played.f32" "$out/sound.f32" | tee "$out/score-$1.txt"
}
try singer "$out/singer.f32"
try nobody /dev/null
score=$(sed -nE 's/.*score: ([0-9]+).*/\1/p' "$out/score-singer.txt")
[ "${score:-0}" -ge 60 ] || { echo "FAIL: the singer should score well"; exit 1; }
grep -q None "$out/score-nobody.txt" || { echo "FAIL: only the speakers were heard, so there should be no score"; exit 1; }
