#!/bin/bash
set -euo pipefail
stage="$SRCROOT/build/NativeTouch/stage"
tool="$TARGET_BUILD_DIR/$EXECUTABLE_FOLDER_PATH/TouchBridge"
resources="$TARGET_BUILD_DIR/$UNLOCALIZED_RESOURCES_FOLDER_PATH"
if [[ ! -x "$stage/TouchBridge" ]]; then
    echo 'error: Run TouchBridge/build.sh before building the native touch variant.' >&2
    exit 1
fi
# Include every architecture promised by the containing application.
for arch in $ARCHS; do xcrun lipo -verify_arch "$arch" "$stage/TouchBridge"; done
mkdir -p "$resources" "$(dirname "$tool")"
cp "$stage/TouchBridge" "$tool"
for bundle in "$stage"/*.bundle; do ditto "$bundle" "$resources/$(basename "$bundle")"; done
ditto "$stage/Notices" "$resources/TouchBridgeNotices"
if [[ "${CODE_SIGNING_ALLOWED:-YES}" != NO ]]; then
    identity="${EXPANDED_CODE_SIGN_IDENTITY:--}"
    opts=(--force --sign "$identity" --options runtime)
    if [[ "$identity" != "-" && "$CONFIGURATION" == Release ]]; then opts+=(--timestamp); fi
    codesign "${opts[@]}" "$tool"
fi
