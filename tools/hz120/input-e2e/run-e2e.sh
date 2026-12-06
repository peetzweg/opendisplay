#!/bin/zsh
# Scripted touch/Pencil E2E: fake receiver (drive.py) + on-screen recorder + check.py.
# Restores the user's normal iPad session on exit (defaults deleted, app restarted).
set -u
HERE=${0:A:h}
REPO=${HERE:h:h:h}
BUNDLE=com.peetzweg.opensidecar.mac.debug
APPNAME="OpenDisplay Dev"
RUN="$HERE/runs/$(date +%Y%m%d-%H%M%S)"
DRV=""; REC=""; RC=1; DONE_CLEANUP=0

find_recorder() {
  # build-recorder.sh writes the binary to $HERE/recorder
  [[ -f $HERE/recorder && -x $HERE/recorder ]] && { print -r -- "$HERE/recorder"; return 0; }
  return 1
}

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
  [[ -n $DRV ]] && kill -0 $DRV 2>/dev/null && kill $DRV 2>/dev/null
  [[ -n $REC ]] && kill -0 $REC 2>/dev/null && kill $REC 2>/dev/null
  defaults delete $BUNDLE host >/dev/null 2>&1
  defaults delete $BUNDLE port >/dev/null 2>&1
  echo "cleanup: restoring the normal OpenDisplay session"
  restart_app
}
trap 'cleanup; exit $RC' EXIT
trap 'RC=130; exit 130' INT
trap 'RC=143; exit 143' TERM

[[ -x $HERE/build-recorder.sh ]] || { echo "ERROR: $HERE/build-recorder.sh does not exist yet (recorder not written)"; RC=2; exit 2; }
"$HERE/build-recorder.sh" || { echo "ERROR: recorder build failed"; RC=2; exit 2; }
RECBIN=$(find_recorder) || { echo "ERROR: recorder binary not found after build-recorder.sh"; RC=2; exit 2; }

mkdir -p "$RUN"
PORT=$(python3 -I -c '
import socket
for p in (19100, 0):
    s = socket.socket()
    try:
        s.bind(("127.0.0.1", p)); print(s.getsockname()[1]); break
    except OSError:
        pass
')
echo "run dir: $RUN  port: $PORT"

python3 -I "$HERE/drive.py" --port $PORT --out "$RUN" --device "E2E Receiver" --wait-ready "$RUN/ready" \
  >"$RUN/drive.log" 2>&1 &
DRV=$!
sleep 1
kill -0 $DRV 2>/dev/null || { echo "ERROR: drive.py died"; cat "$RUN/drive.log"; RC=2; exit 2; }

defaults write $BUNDLE host -string 127.0.0.1
defaults write $BUNDLE port -string $PORT
restart_app

# A manual host:port session names its display after the target, e.g.
# "OpenDisplay — Manual (127.0.0.1:19100)", not after the hello's device.
"$RECBIN" --display "127.0.0.1:$PORT" --out "$RUN" --duration 60 >"$RUN/recorder.log" 2>&1 &
REC=$!

# The recorder writes $RUN/ready itself once its window is up; drive.py waits on it.
sleep 0.5
kill -0 $REC 2>/dev/null || { echo "ERROR: recorder exited early"; cat "$RUN/recorder.log"; RC=2; exit 2; }

wait $DRV
DRC=$?
echo "driver exit: $DRC"
sleep 1
kill -TERM $REC 2>/dev/null
for i in {1..50}; do [[ -e $RUN/canvas.png ]] && break; sleep 0.2; done
wait $REC 2>/dev/null
[[ -e $RUN/canvas.png ]] || echo "WARNING: no canvas.png"

python3 -I "$HERE/check.py" "$RUN"
RC=$?
(( DRC != 0 && RC == 0 )) && RC=1
echo "artifacts: $RUN (sent.jsonl trace.jsonl canvas.png report.txt)"
exit $RC
