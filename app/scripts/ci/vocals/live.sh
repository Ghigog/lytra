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

brew install --cask blackhole-2ch > "$out/brew.log" 2>&1 || { tail -5 "$out/brew.log"; exit 1; }
sudo killall coreaudiod || true
sleep 5

# What a person does by clicking Allow. macOS asks on behalf of the program at
# the top, so allow everything between here and there.
pid=$$ clients="/bin/bash $PWD/$helper /tmp/record"
while [ "${pid:-1}" -gt 1 ]; do
    clients="$clients $(ps -o comm= -p "$pid")"
    pid=$(ps -o ppid= -p "$pid" | tr -d ' ')
done
echo "allowing:$clients"
for db in "$HOME/Library/Application Support/com.apple.TCC/TCC.db" "/Library/Application Support/com.apple.TCC/TCC.db"; do
    for service in kTCCServiceMicrophone kTCCServiceAudioCapture; do
        for client in $clients; do
            sudo sqlite3 "$db" "insert or replace into access (service, client, client_type, auth_value, auth_reason, auth_version,
                indirect_object_identifier_type, indirect_object_identifier, flags) values
                ('$service', '$client', 1, 2, 4, 1, 0, 'UNUSED', 0)" || echo "could not allow $client"
        done
    done
    sudo sqlite3 "$db" "select service, client, auth_value from access where service in ('kTCCServiceMicrophone', 'kTCCServiceAudioCapture')"
done
sudo killall tccd || true
sleep 2

swiftc -O scripts/ci/vocals/record.swift -o /tmp/record
/tmp/record BlackHole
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
