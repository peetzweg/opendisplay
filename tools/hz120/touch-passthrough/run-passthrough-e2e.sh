#!/bin/zsh
# Touch-passthrough E2E: fake receiver (drive_touch.py) + test Chrome on the receiver's
# virtual display + check_touch.py. Restores the normal OpenDisplay session on exit.
#
#   ./run-passthrough-e2e.sh            positive run (expects every check to PASS)
#   ./run-passthrough-e2e.sh --legacy   negative run: chromeDebugPort -> closed port, the
#                                       driver sends legacy `touch`; the checker must FAIL
set -u
HERE=${0:A:h}
REPO=${HERE:h:h:h}
BUNDLE=com.peetzweg.opensidecar.mac.debug
APPNAME="OpenDisplay Dev"
CHROME="/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"
TESTPORT=9333        # test Chrome's DevTools port (the Mac bridge's chromeDebugPort)
LEGACY=0; [[ ${1:-} == --legacy ]] && LEGACY=1
SUFFIX=""; (( LEGACY )) && SUFFIX="-legacy"
RUN="$HERE/runs/$(date +%Y%m%d-%H%M%S)$SUFFIX"
DRV=""; SRV=""; CHR=""; RC=1; DONE_CLEANUP=0

restart_app() {
  osascript -e "tell application \"$APPNAME\" to quit" >/dev/null 2>&1
  local i
  for i in {1..50}; do pgrep -x "$APPNAME" >/dev/null || break; sleep 0.3; done
  pgrep -x "$APPNAME" >/dev/null && { pkill -x "$APPNAME"; sleep 1; }
  (cd "$REPO" && ./run.sh)
}

cleanup() {
  (( DONE_CLEANUP )) && return
  DONE_CLEANUP=1
  [[ -n $CHR ]] && kill -0 $CHR 2>/dev/null && kill $CHR 2>/dev/null
  pkill -f -- "--user-data-dir=$RUN/chrome-profile" 2>/dev/null
  # Chrome takes a few seconds to let go of its port; wait, so a run right
  # after this one doesn't find 9333 busy.
  for _ in {1..40}; do
    curl -s --max-time 0.3 "http://127.0.0.1:9333/json/version" >/dev/null || break
    sleep 0.25
  done
  [[ -n $SRV ]] && kill -0 $SRV 2>/dev/null && kill $SRV 2>/dev/null
  [[ -n $DRV ]] && kill -0 $DRV 2>/dev/null && kill $DRV 2>/dev/null
  defaults delete $BUNDLE host >/dev/null 2>&1
  defaults delete $BUNDLE port >/dev/null 2>&1
  defaults delete $BUNDLE chromeDebugPort >/dev/null 2>&1
  echo "cleanup: restoring the normal OpenDisplay session"
  restart_app
}
trap 'cleanup; exit $RC' EXIT
trap 'RC=130; exit 130' INT
trap 'RC=143; exit 143' TERM

free_port() {  # free_port <preferred>
  python3 -I -c '
import socket, sys
for p in (int(sys.argv[1]), 0):
    s = socket.socket()
    try:
        s.bind(("127.0.0.1", p)); print(s.getsockname()[1]); break
    except OSError:
        pass
' "$1"
}

[[ -x $CHROME ]] || { echo "ERROR: $CHROME not found"; RC=2; exit 2; }
mkdir -p "$RUN"
swiftc -O -o "$RUN/display-bounds" "$HERE/display-bounds.swift" 2>"$RUN/swiftc.log" \
  || { echo "ERROR: display-bounds build failed"; cat "$RUN/swiftc.log"; RC=2; exit 2; }
# 9333 must be free, or we would attach to someone else's Chrome.
python3 -I -c 'import socket,sys; s=socket.socket(); s.bind(("127.0.0.1",9333))' 2>/dev/null \
  || { echo "ERROR: 127.0.0.1:$TESTPORT is already in use"; RC=2; exit 2; }

SERVEPORT=$(free_port 19200)
PORT=$(free_port 19101)
echo "run dir: $RUN  serve: $SERVEPORT  receiver port: $PORT"

python3 -I "$HERE/serve.py" --port $SERVEPORT >"$RUN/serve.log" 2>&1 &
SRV=$!
MODE=touches; (( LEGACY )) && MODE=legacy
python3 -I "$HERE/drive_touch.py" --port $PORT --out "$RUN" --mode $MODE --wait-ready "$RUN/chrome-ready" \
  >"$RUN/drive.log" 2>&1 &
DRV=$!
sleep 1
kill -0 $SRV 2>/dev/null || { echo "ERROR: serve.py died"; cat "$RUN/serve.log"; RC=2; exit 2; }
kill -0 $DRV 2>/dev/null || { echo "ERROR: drive_touch.py died"; cat "$RUN/drive.log"; RC=2; exit 2; }

DBGPORT=$TESTPORT; (( LEGACY )) && DBGPORT=9334
defaults write $BUNDLE host -string 127.0.0.1
defaults write $BUNDLE port -string $PORT
defaults write $BUNDLE chromeDebugPort -int $DBGPORT
restart_app

# A manual host:port session names its display after the target.
DNAME="OpenDisplay — Manual (127.0.0.1:$PORT)"
BOUNDS=""
for i in {1..180}; do
  kill -0 $DRV 2>/dev/null || { echo "ERROR: drive_touch.py exited early"; cat "$RUN/drive.log"; RC=2; exit 2; }
  BOUNDS=$("$RUN/display-bounds" "$DNAME" 2>/dev/null) && [[ -n $BOUNDS ]] && break
  BOUNDS=""; sleep 0.5
done
[[ -n $BOUNDS ]] || { echo "ERROR: display '$DNAME' never appeared"; "$RUN/display-bounds" --list; RC=2; exit 2; }
read DX DY DW DH <<<"$BOUNDS"
echo "display '$DNAME': x=$DX y=$DY w=$DW h=$DH"
echo "$BOUNDS" >"$RUN/display-bounds.txt"

"$CHROME" --remote-debugging-port=$TESTPORT --remote-debugging-address=127.0.0.1 \
  --user-data-dir="$RUN/chrome-profile" --no-first-run --no-default-browser-check \
  --window-position=$((DX + 20)),$((DY + 20)) --window-size=$((DW - 40)),$((DH - 40)) \
  "http://127.0.0.1:$SERVEPORT/touch-test.html" >"$RUN/chrome.log" 2>&1 &
CHR=$!
for i in {1..60}; do
  curl -s "http://127.0.0.1:$TESTPORT/json/list" | grep -q touch-test.html && break
  sleep 0.5
done
curl -s "http://127.0.0.1:$TESTPORT/json/list" | grep -q touch-test.html \
  || { echo "ERROR: test Chrome did not open touch-test.html on :$TESTPORT"; RC=2; exit 2; }
sleep 2
touch "$RUN/chrome-ready"      # drive_touch.py starts its regions wait now

wait $DRV
DRC=$?
echo "driver exit: $DRC"
sleep 1

python3 -I "$HERE/check_touch.py" "$RUN" --port $TESTPORT
CRC=$?
echo "artifacts: $RUN (sent.jsonl regions.jsonl pagelog.json report.txt drive.log)"
if (( LEGACY )); then
  # Negative run: the checker failing is the expected, healthy outcome.
  if (( CRC != 0 )); then echo "NEGATIVE RUN OK: checker FAILED on legacy input, as it must"; RC=0
  else echo "NEGATIVE RUN BROKEN: checker PASSED on legacy input"; RC=1; fi
else
  RC=$CRC
  (( DRC != 0 && RC == 0 )) && RC=1
fi
exit $RC
