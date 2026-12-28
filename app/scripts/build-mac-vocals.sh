#!/bin/bash
# Builds the vocal remover from vocals/ as a universal binary into
# src-tauri/resources/mac/. Run on a Mac with the Xcode Command Line Tools.
set -euo pipefail
cd "$(dirname "$0")/.."

dest=src-tauri/resources/mac
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir -p "$dest"
for arch in arm64 x86_64; do
    swiftc -O -swift-version 5 -target "$arch-apple-macos14.2" vocals/*.swift -o "$work/$arch"
done
lipo -create "$work/arm64" "$work/x86_64" -output "$dest/lytra-vocals"
codesign --force --sign - "$dest/lytra-vocals"
echo "Built $dest/lytra-vocals"
