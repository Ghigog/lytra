# Sourced: installs a virtual sound card, makes it the output at 48 kHz as on
# most Macs, and allows recording. Expects $out and $helper.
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
