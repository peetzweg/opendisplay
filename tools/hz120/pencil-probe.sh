#!/bin/zsh
# Pencil-to-glass latency: how long a Pencil sample takes to show up on the
# iPad's glass, through the Mac and back (Shared/PencilProbe.swift).
#
#   tools/hz120/pencil-probe.sh [synthetic|real] [seconds] [mac-key=value ...]
#   tools/hz120/pencil-probe.sh                       # synthetic strokes, 30 s
#   tools/hz120/pencil-probe.sh real 30               # you draw on the iPad
#   tools/hz120/pencil-probe.sh synthetic 30 maxPendingEncodes=2
#   IPAD_ARGS="-metalPresent displaylink" tools/hz120/pencil-probe.sh synthetic 60
#
# IPAD_ARGS: extra launch arguments for the iPad app (its display knobs,
# iOS/MetalVideoRenderer.swift), added to the report's label.
#
# The Mac shows a white probe canvas over the whole iPad display for the run
# (above every other window there) and draws each stroke plus a barcode of
# the newest sample's id. The iPad reads the barcode from every decoded frame
# and times each sample from the moment it sent it to the moment the first
# frame showing it reached the glass, all on the iPad's own clock.
#
# synthetic: the iPad draws circles itself, 240 samples a second, and only
#   while it can read the canvas's barcode on the stream; the Mac drops
#   synthetic samples unless its canvas is up. Neither end can draw into a
#   real app.
# real: nothing is generated; draw with the Pencil on the iPad during the
#   sample window (anywhere except the barcode row across the middle). This
#   includes your hand's samples but not UIKit's delivery delay.
#
# Content is a plain white canvas at the normal bitrate. Do NOT point this at
# incompressible content (full-screen TV static): that kernel-panicked this
# Mac three times on 2026-12-02 (tools/hz120/README.md).
#
# The report lands in tools/hz120/results/ (see the "Pencil probe" section).
# The iPad app is relaunched without arguments at the end.
set -e
cd "$(dirname "$0")/../.."
MODE=${1:-synthetic}; [[ $# -gt 0 ]] && shift
[[ $MODE == synthetic || $MODE == real ]] || { echo "mode must be synthetic or real"; exit 1; }
SECS=${1:-30}; [[ $# -gt 0 ]] && shift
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

IPAD_EXTRA=(${=IPAD_ARGS:-})
LABEL="pencil-$MODE${*:+-${(j:-:)@}}${IPAD_ARGS:+-ipad${IPAD_ARGS// /}}"
LABEL=${LABEL//=/}
echo "######## $LABEL  (iPad: -pencilProbe $MODE ${IPAD_ARGS:-}; Mac: pencilProbe testPattern=NO ${*:-})"
[[ $MODE == real ]] && echo "Draw with the Pencil on the iPad once the white canvas appears, for about $(( SECS + 10 )) s."
ipad -pencilProbe $MODE $IPAD_EXTRA
RUN_OUT=$(mktemp)
tools/hz120/measure.sh "$LABEL" $SECS pencilProbe=YES testPattern=NO "$@" | tee $RUN_OUT
REPORT=$(grep '^report:' $RUN_OUT | awk '{print $2}' | tail -1)
rm -f $RUN_OUT
# A run without probe rows measured nothing: the iPad app may have crashed or
# been reopened without its launch arguments (2026-12-02, updatelink).
if [[ -z $REPORT || ! -f $REPORT ]] || ! grep -q "== Pencil probe (iPad" $REPORT; then
  echo "INVALID RUN: no Pencil probe rows${REPORT:+ in $REPORT}. Check the iPad app is open and"
  echo "its crash logs: xcrun devicectl device info files --device $DEVICE --domain-type systemCrashLogs"
  exit 2
fi
