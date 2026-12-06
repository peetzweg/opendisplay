#!/bin/zsh
# Builds the OpenDisplay audio HAL plug-in into <repo>/build-audio-driver/OpenDisplayAudio.driver
# (ad-hoc signed). Does not install anything.
set -euo pipefail

HERE="${0:A:h}"
REPO="${HERE:h:h}"
OUT="$REPO/build-audio-driver"
BUNDLE="$OUT/OpenDisplayAudio.driver"

rm -rf "$BUNDLE"
mkdir -p "$BUNDLE/Contents/MacOS"

xcrun clang -bundle -O2 -Wall -Wextra \
    -mmacosx-version-min=14.0 -arch arm64 -arch x86_64 \
    -framework CoreAudio -framework CoreFoundation \
    -o "$BUNDLE/Contents/MacOS/OpenDisplayAudio" \
    "$HERE/OpenDisplayAudio.c"

cp "$HERE/Info.plist" "$BUNDLE/Contents/Info.plist"
codesign --force --sign - --timestamp=none "$BUNDLE"

echo "Built $BUNDLE"
