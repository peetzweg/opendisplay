#!/bin/zsh
# Open Google Chrome in a separate "OpenDisplay Touch" profile with the
# DevTools port on 127.0.0.1, so OpenDisplay can send real touch events into
# its tabs. Chrome 136+ only allows the debugging port with a non-default
# profile, so this never touches your normal Chrome profile.
#
# While it runs, any process on this Mac can drive this profile through the
# port: keep personal accounts out of it.
#
#   tools/hz120/touch-passthrough/chrome-touch.sh [url ...]
set -e
PORT=${OD_CHROME_PORT:-9222}
PROFILE="$HOME/Library/Application Support/OpenDisplay Touch Chrome"
APP="/Applications/Google Chrome.app"
[[ -d $APP ]] || { echo "Google Chrome not found at $APP"; exit 1; }
if curl -s --max-time 1 "http://127.0.0.1:$PORT/json/version" >/dev/null; then
  echo "A debug browser is already listening on 127.0.0.1:$PORT."
  [[ $# -gt 0 ]] && open -a "$APP" "$@"
  exit 0
fi
mkdir -p "$PROFILE"
open -na "$APP" --args \
  --remote-debugging-port=$PORT \
  --remote-debugging-address=127.0.0.1 \
  --user-data-dir="$PROFILE" \
  --no-first-run --no-default-browser-check \
  "$@"
for _ in {1..40}; do
  curl -s --max-time 1 "http://127.0.0.1:$PORT/json/version" >/dev/null && { echo "OpenDisplay Touch Chrome ready on 127.0.0.1:$PORT"; exit 0; }
  sleep 0.25
done
echo "Chrome started but the debugging port did not answer on $PORT"; exit 1
