#!/bin/zsh
# Turn "open at login" for OpenDisplay Dev on or off, so the iPad becomes a
# display as soon as you log in, like a monitor. Uses macOS's own login items
# (System Settings → General → Login Items), applied when the app starts.
#
#   tools/hz120/login-item.sh on | off | status
set -e
cd "$(dirname "$0")/../.."
DOMAIN=com.peetzweg.opensidecar.mac.debug
LOG="$HOME/Library/Logs/OpenDisplay Dev/opendisplay.log"
case ${1:-status} in
  on|off)
    defaults write $DOMAIN openAtLogin -bool $([[ $1 == on ]] && echo true || echo false)
    osascript -e 'quit app "OpenDisplay Dev"' >/dev/null 2>&1 || true
    for _ in {1..20}; do pgrep -f "OpenDisplay Dev.app/Contents/MacOS" >/dev/null || break; sleep 0.5; done
    START=$(( $(wc -l < "$LOG" 2>/dev/null || echo 0) + 1 ))
    ./run.sh >/dev/null
    for _ in {1..20}; do tail -n +$START "$LOG" | grep -q "open at login:" && break; sleep 0.5; done
    tail -n +$START "$LOG" | grep "open at login:" | tail -1
    ;;
  status)
    echo "setting: $(defaults read $DOMAIN openAtLogin 2>/dev/null || echo 'not set')"
    grep "open at login:" "$LOG" 2>/dev/null | tail -1
    ;;
  *) echo "usage: $0 on | off | status"; exit 64 ;;
esac
