#!/bin/zsh
# Hand test: recorder in --manual mode on the iPad's display; press Esc when done.
# usage: run-hand-test.sh [display name substring, default "iPad"]
set -u
HERE=${0:A:h}
RUN="$HERE/runs/$(date +%Y%m%d-%H%M%S)-hand"

[[ -x $HERE/build-recorder.sh ]] || { echo "ERROR: $HERE/build-recorder.sh does not exist yet"; exit 2; }
"$HERE/build-recorder.sh" || { echo "ERROR: recorder build failed"; exit 2; }
RECBIN="$HERE/recorder"
[[ -f $RECBIN && -x $RECBIN ]] || { echo "ERROR: recorder binary not found at $RECBIN"; exit 2; }

mkdir -p "$RUN"
echo "Recorder on display '${1:-iPad}'. Follow the checklist on screen; press Esc to finish."
"$RECBIN" --manual --display "${1:-iPad}" --out "$RUN"
python3 -I "$HERE/check.py" --manual "$RUN"
echo "artifacts: $RUN"
