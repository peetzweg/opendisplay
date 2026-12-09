#!/bin/zsh
# Build, sign and install "OpenDisplay 120" on the iPad, then open it.
#
# A free Apple ID signs apps for 7 days; after that the app will not open
# until it is reinstalled. Run this with the iPad unlocked and plugged in.
# Signing uses the team in .env (DEVELOPMENT_TEAM=...), read by generate.sh.
#
#   tools/hz120/install-ipad.sh [device-udid]
set -e
cd "$(dirname "$0")/../.."
DEVICE=${1:-$(xcrun devicectl list devices 2>/dev/null | grep iPad | grep physical \
  | grep -oE '[0-9A-F]{8}-[0-9A-F]{16}' | head -1)}
[[ -n "$DEVICE" ]] || { echo "No iPad found: plug it in, unlock it, and pass its UDID"; exit 1; }
[[ -f .env ]] || { echo "Missing .env with DEVELOPMENT_TEAM=<team id>"; exit 1; }

./generate.sh >/dev/null
xcodebuild -project OpenSidecar.xcodeproj -scheme OpenSidecariOS -configuration Debug \
  -destination "id=$DEVICE" -derivedDataPath build \
  -allowProvisioningUpdates -allowProvisioningDeviceRegistration build > build-ios.log 2>&1 \
  || { grep -E "error:" build-ios.log | head; echo "Build failed — see build-ios.log"; exit 1; }

APP=build/Build/Products/Debug-iphoneos/OpenSidecariOS.app
BUNDLE=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" "$APP/Info.plist")
xcrun devicectl device install app --device "$DEVICE" "$APP" >/dev/null
xcrun devicectl device process launch --device "$DEVICE" --terminate-existing "$BUNDLE" >/dev/null
echo "Installed and opened $BUNDLE on $DEVICE"
