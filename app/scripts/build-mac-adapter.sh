#!/bin/bash
# Builds mediaremote-adapter (BSD-3-Clause) as a universal binary and puts the
# script, the framework and its licence into src-tauri/resources/mac/.
# Run on a Mac with git, cmake and the Xcode Command Line Tools. Those are only
# needed here: the built app needs no developer tools.
set -euo pipefail

REPO=https://github.com/ungive/mediaremote-adapter.git
COMMIT=ca788dc4375c50433e64c7891a8002eda2018a3d # v0.9.1

if [ "$(uname -s)" != Darwin ]; then
    echo "The Mac adapter can only be built on macOS." >&2
    exit 1
fi

app_dir=$(cd "$(dirname "$0")/.." && pwd)
dest="$app_dir/src-tauri/resources/mac"
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

git init --quiet "$work/source"
git -C "$work/source" fetch --quiet --depth 1 "$REPO" "$COMMIT"
git -C "$work/source" checkout --quiet --detach FETCH_HEAD

# Also pass on when the position was right. Chrome repeats old positions, which
# macOS stamps with the current time, but says here how old they are.
python3 - "$work/source/src/adapter/now_playing.m" <<'EOF'
import sys
path = sys.argv[1]
source = open(path).read()
mark = "        setValue(kMRATimestampEpochMicros, ^id {"
assert source.count(mark) == 1
open(path, "w").write(source.replace(mark, """        setValue(@"playbackDateEpochMicros", ^id {
          id date = information[@"kMRMediaRemoteNowPlayingInfoCurrentPlaybackDate"];
          if (date != nil && [date isKindOfClass:[NSDate class]]) {
              return @(floor([date timeIntervalSince1970] * 1000 * 1000));
          }
          return nil;
        });
        if (getenv("LYTRA_PROBE")) fprintf(stderr, "KEYS %s\\n", [[[information allKeys] componentsJoinedByString:@" "] UTF8String]);
""" + mark))
EOF

cmake -S "$work/source" -B "$work/build" \
    -DCMAKE_BUILD_TYPE=Release \
    "-DCMAKE_OSX_ARCHITECTURES=x86_64;arm64"
cmake --build "$work/build" --config Release --target MediaRemoteAdapter

framework="$work/build/MediaRemoteAdapter.framework"
lipo "$framework/MediaRemoteAdapter" -verify_arch x86_64 arm64

mkdir -p "$dest"
rm -rf "$dest/MediaRemoteAdapter.framework"
# -R keeps the framework's symbolic links, which its signature depends on.
cp -R "$framework" "$dest/"
cp "$work/source/bin/mediaremote-adapter.pl" "$work/source/LICENSE" "$dest/"

echo "Built mediaremote-adapter $COMMIT into $dest"
