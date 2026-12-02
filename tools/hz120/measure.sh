#!/bin/zsh
# End-to-end frame-rate measurement for the 120 Hz fork.
#
# Restarts "OpenDisplay Dev" with the given settings, waits for a session to
# the iPad, lets the animated test pattern run, then writes a report of what
# the iPad actually received (PHONE-STATS), what macOS reports for the virtual
# display, and the refresh rate the iPad's panel ran at. The receiver app must
# be open on the iPad. Settings are reset and the app restarted afterwards.
#
#   tools/hz120/measure.sh <label> [seconds] [defaults key=value ...]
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
KNOBS=(maxPendingEncodes bitrate maxFps lowlatency ignoreReceiverRateCap)

# Back to everyday use however the run ends (failure, Ctrl-C, a closed pipe):
# no knobs, no test pattern, app restarted.
restore() {
  trap - EXIT INT TERM PIPE HUP
  for key in $KNOBS; do defaults delete $DOMAIN $key 2>/dev/null || true; done
  defaults write $DOMAIN testPattern -bool false
  osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
  for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
  ./run.sh >/dev/null 2>&1 || true
}
trap restore EXIT INT TERM PIPE HUP

# Knobs reset to defaults unless this run sets them.
for key in $KNOBS; do defaults delete $DOMAIN $key 2>/dev/null || true; done
defaults write $DOMAIN testPattern -bool true
defaults write $DOMAIN SUEnableAutomaticChecks -bool false
for kv in "$@"; do
  k=${kv%%=*}; v=${kv#*=}
  case $v in true|false) defaults write $DOMAIN "$k" -bool "$v";; <->) defaults write $DOMAIN "$k" -int "$v";; *) defaults write $DOMAIN "$k" "$v";; esac
done

# The installed OpenDisplay would compete for the same iPad.
osascript -e 'quit app "OpenDisplay"' >/dev/null 2>&1 || true
osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
START_LINE=$(( $(wc -l < "$LOG" 2>/dev/null || echo 0) + 1 ))
./run.sh >/dev/null

for _ in {1..120}; do   # a Wi-Fi reconnect can take a minute
  tail -n +$START_LINE "$LOG" | grep -q "capture started" && break
  sleep 1
done
tail -n +$START_LINE "$LOG" | grep -q "capture started" || { echo "no capture started — is the iPad app open?"; exit 1; }
sleep 5   # let the encoder and the panel settle
SAMPLE_FROM=$(( $(wc -l < "$LOG") + 1 ))
SAMPLE_START=$(date +%H:%M:%S)
sleep "$SECONDS_TO_SAMPLE"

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
    awk -v from="[$SAMPLE_START" '$1 >= from' $tmp/phone.log | grep -E "panel rate|stream configuration" \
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
  tail -n +$START_LINE "$LOG" | grep -E "phone hello|virtual display created|stream selected|encoder ready|capture started" | tail -5
  echo
  echo "== macOS display list"
  system_profiler SPDisplaysDataType 2>/dev/null | grep -A3 "OpenDisplay" | sed 's/^ *//'
  echo
  echo "== stats (one row per ~5 s report from the iPad)"
  tail -n +$SAMPLE_FROM "$LOG" | grep "PHONE-STATS" | python3 -I "$PWD/tools/hz120/summarize.py"
  echo
  echo "== iPad panel (receiver log, sample window only)"
  ipad_panel_rate
} | tee "$OUT"
echo "\nreport: $OUT"
# restore() runs on exit.
