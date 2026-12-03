#!/bin/zsh
# USB link test: can the cable carry ProRes-sized frames (0.35, 1 and 2.5 MB)
# at 120 a second, and how long does each take to arrive?
#
# NO VIDEO ENCODER IS INVOLVED. This Mac kernel-panicked three times from a
# hardware-encoder workload; this test sends filler bytes only, through the
# same connection and framing as video (Shared/LinkTest.swift). Still: run it
# only with the iPad app open and the iPad display left still.
#
# Restarts "OpenDisplay Dev" with `-linkTest YES` (a launch argument, never
# `defaults write`, so nothing is left behind if the Mac crashes), waits for a
# session, lets the Mac run the paced and burst phases, then writes the
# `link test:` lines to tools/hz120/results/<timestamp>-link-test<label>.txt.
# The app is restarted with no launch arguments after.
#
#   tools/hz120/link-test.sh [label-suffix]
#   tools/hz120/link-test.sh -recv1024   # file name ...-link-test-recv1024.txt
#   IPAD_ARGS="-recvChunkKB 1024" tools/hz120/link-test.sh recv1024
#
# FRAMES_DIR: send real ProRes frames instead of filler, and have the iPad time
# their decode. The directory is what tools/hz120/prores-bench.sh wrote
# (frames.json plus the frame files); nothing is encoded during this test.
#   FRAMES_DIR=build-prores/frames tools/hz120/link-test.sh prores
#
# IPAD_ARGS: launch arguments for the iPad app, which is relaunched with them
# first and without them at the end (e.g. its receive size, -recvChunkKB).
set -e
cd "$(dirname "$0")/../.."
SUFFIX=${1:+-${1#-}}
LOG="$HOME/Library/Logs/OpenDisplay Dev/opendisplay.log"
OUT_DIR=tools/hz120/results; mkdir -p "$OUT_DIR"
OUT="$OUT_DIR/$(date +%Y%m%d-%H%M%S)-link-test$SUFFIX.txt"

# Back to everyday use however the run ends (failure, Ctrl-C, a closed pipe):
# app restarted with no launch arguments, so no link test.
ipad() {   # relaunch the iPad app with the given launch arguments
  local device bundle
  device=$(xcrun devicectl list devices 2>/dev/null | grep iPad | grep physical \
    | grep -oE '[0-9A-F]{8}-[0-9A-F]{16}' | head -1)
  bundle=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" \
    build/Build/Products/Debug-iphoneos/OpenSidecariOS.app/Info.plist 2>/dev/null)
  [[ -n $device && -n $bundle ]] || { echo "no iPad or iPad app build; IPAD_ARGS not applied"; return; }
  xcrun devicectl device process launch --device $device --terminate-existing $bundle -- "$@" >/dev/null
  sleep 3
}
restore() {
  trap - EXIT INT TERM PIPE HUP
  osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
  for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
  [[ -n ${IPAD_ARGS:-} ]] && ipad
  ./run.sh >/dev/null 2>&1 || true
}
trap restore EXIT INT TERM PIPE HUP

# The installed OpenDisplay would compete for the same iPad.
osascript -e 'quit app "OpenDisplay"' >/dev/null 2>&1 || true
osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
[[ -n ${IPAD_ARGS:-} ]] && ipad ${=IPAD_ARGS}
FRAMES_ARGS=()
if [[ -n ${FRAMES_DIR:-} ]]; then
  [[ -f $FRAMES_DIR/frames.json ]] || { echo "no frames.json in $FRAMES_DIR"; exit 1; }
  # Copied out of ~/Documents first: macOS's privacy rules can stop the app
  # reading the repo's folder (or ask the user on screen mid-run). The frames
  # are synthetic test pictures from prores-bench.sh, nothing personal.
  FRAMES_ABS=/private/tmp/opendisplay-link-frames
  rm -rf $FRAMES_ABS && mkdir -p $FRAMES_ABS && cp "$FRAMES_DIR"/frames.json "$FRAMES_DIR"/*.prores $FRAMES_ABS/
  FRAMES_ARGS=(-linkTestFrames "$FRAMES_ABS")
fi
START_LINE=$(( $(wc -l < "$LOG" 2>/dev/null || echo 0) + 1 ))
./run.sh -linkTest YES -lowLatencyPencil NO $FRAMES_ARGS >/dev/null

run_lines() { tail -n +$START_LINE "$LOG"; }

for _ in {1..120}; do   # a Wi-Fi reconnect can take a minute
  run_lines | grep -q "capture started" && break
  sleep 1
done
run_lines | grep -q "capture started" || { echo "no capture started — is the iPad app open?"; exit 1; }

WAIT=120; [[ -n ${FRAMES_DIR:-} ]] && WAIT=180
for _ in {1..$WAIT}; do
  run_lines | grep -qE "link test: (done|aborted)" && break
  sleep 1
done
run_lines | grep -qE "link test: (done|aborted)" || echo "link test did not finish within $WAIT s; reporting what there is"

{
  echo "link test${SUFFIX:+ ($SUFFIX)}   iPad: ${IPAD_ARGS:-defaults}   frames: ${FRAMES_ABS:-filler}   at: $(date)"
  echo "fork: $(git rev-parse --short HEAD) + working tree"
  echo
  echo "== session"
  run_lines | grep -E "phone hello|stream selected|capture started" | tail -5
  echo
  echo "== link test"
  run_lines | grep "link test:"
} | tee "$OUT"
echo "\nreport: $OUT"
# restore() runs on exit.
