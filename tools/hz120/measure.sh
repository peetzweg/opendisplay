#!/bin/zsh
# End-to-end frame-rate measurement for the 120 Hz fork.
#
# Restarts "OpenDisplay Dev" with the given settings, waits for a session to
# the iPad, lets the animated test pattern run, then writes a report of what
# the iPad actually received (PHONE-STATS), what macOS reports for the virtual
# display, and the refresh rate the iPad's panel ran at. The receiver app must
# be open on the iPad. The app is restarted without the run's settings after.
#
# Settings go to the app as launch arguments, never `defaults write`: if the
# Mac crashes mid-run, nothing is left behind for the next launch (OpenDisplay
# Dev opens at login, and a leftover test setting once restarted the run that
# crashed it).
#
#   tools/hz120/measure.sh <label> [seconds] [key=value ...]
#   tools/hz120/measure.sh slots2 40 maxPendingEncodes=2
#
# Each run writes tools/hz120/results/<timestamp>-<label>.txt.
set -e
cd "$(dirname "$0")/../.."
LABEL=${1:?label}; shift
SECONDS_TO_SAMPLE=${1:-40}; [[ $# -gt 0 ]] && shift
DOMAIN=com.peetzweg.opensidecar.mac.debug
LOG="$HOME/Library/Logs/OpenDisplay Dev/opendisplay.log"
OUT_DIR=tools/hz120/results; mkdir -p "$OUT_DIR"
OUT="$OUT_DIR/$(date +%Y%m%d-%H%M%S)-$LABEL.txt"
# Settings older versions of this script saved; cleared so none linger.
KNOBS=(maxPendingEncodes bitrate maxFps lowlatency ignoreReceiverRateCap testPattern testPatternNoise pencilProbe pencilProbeBackground linkTest linkTestFrames proresEncoder proresProfile)
# Not in KNOBS: lowLatencyPencil is the user's own saved setting, never cleared.

# Back to everyday use however the run ends (failure, Ctrl-C, a closed pipe):
# app restarted with no launch arguments, so no test settings and no pattern.
restore() {
  trap - EXIT INT TERM PIPE HUP
  for key in $KNOBS; do defaults delete $DOMAIN $key 2>/dev/null || true; done
  osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
  for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
  ./run.sh >/dev/null 2>&1 || true
}
trap restore EXIT INT TERM PIPE HUP

# This run's settings, as launch arguments (the app's argument domain).
for key in $KNOBS; do defaults delete $DOMAIN $key 2>/dev/null || true; done
defaults write $DOMAIN SUEnableAutomaticChecks -bool false
# The animated test pattern runs unless a setting names testPattern itself
# (the Pencil probe turns it off: its canvas must be the only thing moving).
ARGS=()
[[ " $* " == *" testPattern="* ]] || ARGS=(-testPattern YES)
# The everyday "Low-latency Pencil" setting switches the stream to ProRes when
# it's saved on; a run states the codec instead of inheriting it.
[[ " $* " == *" lowLatencyPencil="* ]] || ARGS+=(-lowLatencyPencil NO)
for kv in "$@"; do
  k=${kv%%=*}; v=${kv#*=}
  case $v in true) v=YES;; false) v=NO;; esac
  ARGS+=(-$k $v)
done

# The installed OpenDisplay would compete for the same iPad.
osascript -e 'quit app "OpenDisplay"' >/dev/null 2>&1 || true
osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
START_LINE=$(( $(wc -l < "$LOG" 2>/dev/null || echo 0) + 1 ))
./run.sh $ARGS >/dev/null

for _ in {1..120}; do   # a Wi-Fi reconnect can take a minute
  tail -n +$START_LINE "$LOG" | grep -q "capture started" && break
  sleep 1
done
tail -n +$START_LINE "$LOG" | grep -q "capture started" || { echo "no capture started — is the iPad app open?"; exit 1; }
sleep 5   # let the encoder and the panel settle
SAMPLE_FROM=$(( $(wc -l < "$LOG") + 1 ))
SAMPLE_START=$(date +%H:%M:%S)
# CPU cost over the sample window: the app and VideoToolbox's encoder/decoder
# services (a software ProRes encoder runs in VTEncoderXPCService).
cpu_snapshot() { ps -A -o pid=,time=,comm= | grep -E "OpenDisplay Dev|VTEncoderXPCService|VTDecoderXPCService" || true; }
CPU0=$(mktemp); CPU1=$(mktemp)
cpu_snapshot > $CPU0; CPU_T0=$(date +%s)
sleep "$SECONDS_TO_SAMPLE"
cpu_snapshot > $CPU1; CPU_T1=$(date +%s)

# The receiver's own log: OpenDisplay 120 logs the refresh rate iOS grants its
# panel while the picture moves (iOS/PanelRateHold.swift).
ipad_panel_rate() {
  local plist=build/Build/Products/Debug-iphoneos/OpenSidecariOS.app/Info.plist device bundle tmp
  device=$(xcrun devicectl list devices 2>/dev/null | grep iPad | grep physical \
    | grep -oE '[0-9A-F]{8}-[0-9A-F]{16}' | head -1)
  [[ -f $plist && -n $device ]] || { echo "skipped: OpenDisplay 120 not built, or no iPad"; return; }
  bundle=$(/usr/libexec/PlistBuddy -c "Print :CFBundleIdentifier" $plist)
  tmp=$(mktemp -d)
  if xcrun devicectl device copy from --device $device --domain-type appDataContainer \
       --domain-identifier $bundle --source Documents/opensidecar-phone.log \
       --destination $tmp/phone.log >/dev/null 2>&1; then
    awk -v from="[$SAMPLE_START" '$1 >= from' $tmp/phone.log | grep -E "panel rate|stream configuration|present timing|metal layer|pencil probe" \
      || echo "no panel-rate lines in the window (App Store iPad app open, or a still picture)"
  else
    echo "could not read the iPad log (is OpenDisplay 120 installed?)"
  fi
  rm -rf $tmp
}

{
  echo "label: $LABEL   settings: ${*:-defaults}   sampled: ${SECONDS_TO_SAMPLE}s   at: $(date)"
  echo "fork: $(git rev-parse --short HEAD) + working tree"
  echo
  echo "== session"
  tail -n +$START_LINE "$LOG" | grep -E "phone hello|virtual display created|stream selected|encoder ready|capture started|prores: (active|everyday|setting|off|session)" | tail -8
  echo
  echo "== macOS display list"
  system_profiler SPDisplaysDataType 2>/dev/null | grep -A3 "OpenDisplay" | sed 's/^ *//'
  echo
  echo "== stats (one row per ~5 s report from the iPad)"
  tail -n +$SAMPLE_FROM "$LOG" | grep "PHONE-STATS" | python3 -I "$PWD/tools/hz120/summarize.py"
  echo
  echo "== CPU during the sample window (cores = CPU seconds / wall seconds)"
  python3 -I "$PWD/tools/hz120/cpu_delta.py" $CPU0 $CPU1 $(( CPU_T1 - CPU_T0 ))
  if tail -n +$SAMPLE_FROM "$LOG" | grep -q "prores:"; then
    echo
    echo "== ProRes (Mac log, sample window)"
    tail -n +$SAMPLE_FROM "$LOG" | grep "prores:"
  fi
  echo
  echo "== iPad panel (receiver log, sample window only)"
  ipad_panel_rate
  if tail -n +$SAMPLE_FROM "$LOG" | grep -q "pencil probe"; then
    echo
    echo "== Pencil probe, Mac side (sample window): tagged events injected vs. seen by the canvas"
    tail -n +$SAMPLE_FROM "$LOG" | grep "pencil probe"
  fi
} | tee "$OUT"
echo "\nreport: $OUT"
# restore() runs on exit.
