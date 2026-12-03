#!/bin/zsh
# Where does the iPad's share of capture→glass time go?
# Runs measure.sh once per variant, relaunching OpenDisplay 120 on the iPad
# with that variant's launch arguments first, so every report holds both the
# Mac's PHONE-STATS and the iPad's "present timing" breakdown.
#
#   tools/hz120/overhead-probe.sh [seconds-per-run]
#
# The iPad's display step (decoded → glass) for the Metal layer as shipped
# (10-bit extended range, for P3), an 8-bit layer, and two drawables instead
# of three, with the normal test pattern.
#
# Do NOT load the link with incompressible content (full-screen TV static) at
# high encoder bitrates: on this Mac (M4 Pro, macOS 27.2) that kernel-panicked
# the machine three times, a DART fault in the hardware video encoder
# ("dart-ave1 ... PTE invalid exception on write"), 2026-12-02. The static
# test was removed for that reason (tools/hz120/README.md).
#
# Reports land in tools/hz120/results/ as usual; the iPad app is relaunched
# without arguments at the end.
set -e
cd "$(dirname "$0")/../.."
SECS=${1:-30}
DEVICE=$(xcrun devicectl list devices 2>/dev/null | grep iPad | grep physical \
  | grep -oE '[0-9A-F]{8}-[0-9A-F]{16}' | head -1)
[[ -n "$DEVICE" ]] || { echo "No iPad found"; exit 1; }
BUNDLE=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" \
  build/Build/Products/Debug-iphoneos/OpenSidecariOS.app/Info.plist)

ipad() {   # relaunch the iPad app with the given launch arguments
  xcrun devicectl device process launch --device $DEVICE --terminate-existing $BUNDLE -- "$@" >/dev/null
  sleep 3
}
trap 'ipad' EXIT

run() {   # label, iPad args (one string), Mac knobs...
  local label=$1 args=$2; shift 2
  echo "\n######## $label  (iPad: ${args:-none}; Mac: ${*:-defaults})"
  ipad ${=args}
  tools/hz120/measure.sh "$label" $SECS "$@" | grep -E "^median|^ +USB|present timing|metal layer|panel rate|encoder ready|report:"
}

run present-10bit-3  ""
run present-8bit-3   "-metal8bit YES"
run present-10bit-2  "-metalDrawables 2"
