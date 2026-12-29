#!/bin/bash
# Build the optional helper outside Xcode. No network access in Xcode phases.
set -euo pipefail
cd "$(dirname "$0")"
src="$PWD"
work="$src/../build/NativeTouch"
mkdir -p "$work"
cd "$work"
rev=46c05fa68e665b038f155c40d884f731fa794669
srtp=Packages/SwiftSRTP/Sources/CLibSRTP/libsrtp
if [[ ! -d source/.git ]]; then git init -q source; fi
if ! git -C source cat-file -e "$rev^{commit}" 2>/dev/null; then
    git -C source fetch --depth=1 https://github.com/TuringSoftware/Marionette.git "$rev"
fi
git -C source checkout --quiet --detach "$rev"
# This is a disposable staging directory, not a developer's checkout.
git -C source submodule update --init --depth 1 -- "$srtp"
mkdir -p Sources/TouchBridge
cp "$src/Package.swift" .
cp "$src/Bridge.swift" "$src/../Shared/TouchContact.swift" Sources/TouchBridge/
git -C source archive "$rev" Packages/{AppleScreenSharing,RemoteDesktopCore,RemoteDesktopDecode,RemoteDesktopTransport,SwiftSRTP} | tar -xf -
git -C source/"$srtp" archive HEAD | tar -xf - -C "$srtp"
cp "$src/Transport.swift" Packages/RemoteDesktopTransport/Package.swift
cp "$src/TouchOnly.swift" Packages/AppleScreenSharing/Sources/AppleScreenSharing/
export SDKROOT="$(xcrun --sdk macosx --show-sdk-path)"
args=(-c release --product TouchBridge -j 4)
if [[ "${UNIVERSAL:-0}" == 1 ]]; then args+=(--arch arm64 --arch x86_64); fi
swift build "${args[@]}"
bin=$(swift build "${args[@]}" --show-bin-path)
mkdir -p stage/Notices
cp "$bin/TouchBridge" stage/
for bundle in "$bin"/*.bundle; do ditto "$bundle" "stage/$(basename "$bundle")"; done
cp source/{LICENSE-APACHE,NOTICE} stage/Notices/
cp "$srtp/LICENSE" stage/Notices/libsrtp.txt
cp -f .build/checkouts/BigInt/LICENSE.md stage/Notices/BigInt.md
