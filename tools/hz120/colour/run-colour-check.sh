#!/bin/zsh
# Measure what the iPad actually shows for known colours, per stream variant.
#
#   tools/hz120/colour/run-colour-check.sh [variant ...]
#   variants: default (no dev knobs: generic display, untagged stream),
#             none (P3 display, untagged), primaries (P3, primaries + matrix
#             tags), full (P3, + sRGB curve tag)
#
# For each variant: restart the Mac app with the dev knobs, wait for the iPad
# session, show pattern.swift on the iPad's display, screenshot the iPad with
# devicectl and compare raw values (sample.swift). OpenDisplay 120 must be open
# and unlocked on the iPad. Settings are restored and the app restarted at the end.
set -u
cd "$(dirname "$0")"
REPO=${PWD:h:h:h}
DOMAIN=com.peetzweg.opensidecar.mac.debug
LOG="$HOME/Library/Logs/OpenDisplay Dev/opendisplay.log"
DEVICE=$(xcrun devicectl list devices 2>/dev/null | grep iPad | grep physical | grep -oE '[0-9A-F]{8}-[0-9A-F]{16}' | head -1)
OUT="results/$(date +%Y%m%d-%H%M%S)"; mkdir -p "$OUT"
BIN="$OUT/bin"; mkdir -p "$BIN"
swiftc -O -o "$BIN/pattern" pattern.swift && swiftc -O -o "$BIN/sample" sample.swift || exit 2

restart() {
  osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1
  for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
  local start=$(( $(wc -l < "$LOG") + 1 ))
  (cd "$REPO" && ./run.sh >/dev/null)
  for _ in {1..60}; do tail -n +$start "$LOG" | grep -q "capture started" && return 0; sleep 1; done
  echo "no iPad session — is OpenDisplay 120 open and unlocked?"; return 1
}
cleanup() {
  defaults delete $DOMAIN p3Tags 2>/dev/null; defaults delete $DOMAIN p3Display 2>/dev/null
  restart >/dev/null
}
trap cleanup EXIT INT TERM

if (( $# )); then variants=("$@"); else variants=(default none primaries full); fi
for v in $variants; do
  defaults delete $DOMAIN p3Tags 2>/dev/null; defaults delete $DOMAIN p3Display 2>/dev/null
  case $v in
    none|primaries|full) defaults write $DOMAIN p3Display -bool true; defaults write $DOMAIN p3Tags $v ;;
    default) ;;   # whatever the build does with no dev knobs set
    *) echo "unknown variant $v"; continue ;;
  esac
  restart || continue
  sleep 2
  "$BIN/pattern" iPad 10 "$OUT/layout.json" &
  sleep 4
  xcrun devicectl device capture screenshot --device "$DEVICE" --destination "$OUT/$v.png" >/dev/null 2>&1
  wait
  { echo "== $v ($(grep -E 'display identity|stream colour' "$LOG" | tail -2 | sed 's/^\[[^]]*\] //' | tr '\n' ' '))"
    "$BIN/sample" "$OUT/$v.png" "$OUT/layout.json"; echo; } | tee -a "$OUT/report.txt"
done
echo "report: $OUT/report.txt"
