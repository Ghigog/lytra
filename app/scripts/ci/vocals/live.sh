#!/bin/bash
# Another program plays the test song while the vocal remover runs, and a
# virtual sound card records what would come out of the speakers. For GitHub's
# throwaway Macs only: it installs a sound driver and grants permissions.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "Only for GitHub's Macs." >&2; exit 1; }
cd "$(dirname "$0")/../../.."
out=$1 model=$2
helper=src-tauri/resources/mac/lytra-vocals

brew install --cask blackhole-2ch > "$out/brew.log" 2>&1 || { tail -5 "$out/brew.log"; exit 1; }
sudo killall coreaudiod || true
sleep 5

# What a person does by clicking Allow.
db="$HOME/Library/Application Support/com.apple.TCC/TCC.db"
sqlite3 "$db" "select service, client, auth_value from access" | sort > "$out/permissions.txt"
sqlite3 "$db" "create temp table t as select * from access where service='kTCCServiceMicrophone';
  update t set service='kTCCServiceAudioCapture', auth_value=2;
  insert or replace into access select * from t; select changes();" || echo "could not grant permission"

swiftc -O scripts/ci/vocals/record.swift -o /tmp/record
/tmp/record BlackHole
length=$(afinfo "$out/mix.wav" | awk '/estimated duration/ {print int($3) + 1}')

echo "== Without the vocal remover"
/tmp/record BlackHole $((length + 3)) "$out/live-off.wav" & sleep 1
afplay "$out/mix.wav"; wait
/tmp/py/bin/python scripts/ci/vocals/song.py measure "$out" "$out/live-off.wav"

echo "== With it"
mkfifo /tmp/hold; exec 3<> /tmp/hold
"$helper" "$model" < /tmp/hold > "$out/helper.log" 2>&1 & helper_pid=$!
for _ in $(seq 120); do grep -qE '"(on|failed)"' "$out/helper.log" && break; sleep 1; done
cat "$out/helper.log"
grep -q '"on"' "$out/helper.log"
/tmp/record BlackHole $((length + 14)) "$out/live-on.wav" & recorder=$!
sleep 1
afplay "$out/mix.wav"
wait $recorder
ps -o cputime,rss -p $helper_pid || true
kill $helper_pid; exec 3>&-
echo "-- helper said:"; cat "$out/helper.log"
/tmp/py/bin/python scripts/ci/vocals/song.py check "$out" "$out/live-on.wav"
