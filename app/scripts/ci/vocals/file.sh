#!/bin/bash
# Makes a song from a spoken voice and generated chords, so both parts are known
# exactly, and checks how much of each is left after removing the voice.
set -euo pipefail
cd "$(dirname "$0")/../../.."
out=$1 model=$2
mkdir -p "$out"
python3 -m venv /tmp/py && /tmp/py/bin/pip -q install numpy
say -o "$out/say.aiff" "Paper boats are drifting over the harbor tonight. Hold the lantern higher, we are almost home. \
Every window in the city is a slowly turning star. Tell me that you hear me, tell me where you are. \
Paper boats are drifting over the harbor tonight. Hold the lantern higher, we are almost home."
afconvert -f WAVE -d LEI16@44100 -c 1 "$out/say.aiff" "$out/say.wav"
/tmp/py/bin/python scripts/ci/vocals/song.py make "$out"
# GitHub's Macs are far slower than a real one.
LYTRA_VOCALS_ANY_SPEED=1 src-tauri/resources/mac/lytra-vocals "$model" "$out/mix.wav" "$out/file-result.wav"
/tmp/py/bin/python scripts/ci/vocals/song.py check "$out" "$out/file-result.wav"
