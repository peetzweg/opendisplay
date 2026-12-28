#!/usr/bin/env bash
# od-receiver in an X11 session: Xvfb with Mesa's software GL, GDK on its X11
# backend, od-fake-sender streaming into the window. No GPU, own
# XDG_RUNTIME_DIR, no system bus.
#
#   linux/testbench/x11-receiver-smoke.sh <od-receiver> <od-fake-sender> <clip.h264> [<logdir>]
#
# Needs Xvfb, Mesa (EGL/GLX) and a GStreamer H.264 decoder (gst-libav).
# Checks, for the GL path and for --no-gl: the stream reaches the sink at a
# sustained rate. The GL run must also really take the GL path: an X11
# session once showed nothing at all because gtk4paintablesink was built
# without an X11 GL backend while the receiver still sent it GL memory.
set -euo pipefail

usage="usage: $0 <od-receiver> <od-fake-sender> <clip.h264> [<logdir>]"
receiver="$(realpath "${1:?$usage}")"
fake="$(realpath "${2:?$usage}")"
clip="$(realpath "${3:?$usage}")"
logdir="$(realpath -m "${4:-x11-receiver-smoke-logs}")"
mkdir -p "$logdir"

runtime="$(mktemp -d /tmp/od-x11.XXXXXX)"
chmod 700 "$runtime"
export XDG_RUNTIME_DIR="$runtime" XDG_STATE_HOME="$runtime/state"
unset WAYLAND_DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE DBUS_SESSION_BUS_ADDRESS \
  QT_QPA_PLATFORM QT_QPA_PLATFORMTHEME GDK_SCALE
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$runtime/no-system-bus"
export GDK_BACKEND=x11 LIBGL_ALWAYS_SOFTWARE=1
export LANG="${LANG:-C.UTF-8}" GIO_USE_VFS=local GVFS_DISABLE_FUSE=1 NO_AT_BRIDGE=1 GTK_A11Y=none

pids=()
cleanup() {
  for ((i = ${#pids[@]} - 1; i >= 0; i--)); do
    kill "${pids[i]}" 2>/dev/null || true
    wait "${pids[i]}" 2>/dev/null || true
  done
  rm -rf "$runtime" 2>/dev/null || true
}
trap cleanup EXIT

display=":$((100 + RANDOM % 400))"
Xvfb "$display" -screen 0 1920x1080x24 -nolisten tcp > "$logdir/xvfb.log" 2>&1 &
pids+=($!)
export DISPLAY="$display"
# Our Xvfb must be the one answering: a stale socket of another server with
# the same number would pass a plain socket check.
for _ in $(seq 50); do
  [ -S "/tmp/.X11-unix/X${display#:}" ] && break
  sleep 0.1
done
kill -0 "${pids[0]}" 2>/dev/null && [ -S "/tmp/.X11-unix/X${display#:}" ] ||
  { cat "$logdir/xvfb.log"; echo "Xvfb did not start"; exit 1; }

# run <label> [receiver args...]: one receiver, one 4 s stream; prints the
# best renderFps on stdout (diagnostics go to stderr, so they reach the CI
# log) and leaves the log in $logdir/<label>.log.
run() {
  local label="$1"
  shift
  local log="$logdir/$label.log" port=$((20000 + RANDOM % 10000))
  RUST_LOG=info "$receiver" --windowed --listen "127.0.0.1:$port" --no-mdns --stats-every 1 "$@" \
    > "$log" 2>&1 &
  local rx=$!
  local up=
  for _ in $(seq 100); do
    grep -q "listening on" "$log" && { up=1; break; }
    kill -0 "$rx" 2>/dev/null || break
    sleep 0.1
  done
  [ -n "$up" ] || { cat "$log"; echo "$label: receiver did not come up"; } >&2
  [ -n "$up" ] || exit 1
  "$fake" --connect "127.0.0.1:$port" --clip "$clip" --fps 60 --duration 4 --no-reconnect \
    > "$logdir/$label-fake-sender.log" 2>&1 || true
  kill -INT "$rx" 2>/dev/null || true
  wait "$rx" 2>/dev/null || true
  grep -o '"renderFps":[0-9.]*' "$log" | cut -d: -f2 | sort -n | tail -1
}

check() {
  local label="$1" best="${2:-0}"
  echo "$label: best renderFps $best"
  awk -v f="$best" 'BEGIN { exit !(f >= 15) }' || {
    grep -E "WARN|ERROR" "$logdir/$label.log" | sed 's/\x1b\[[0-9;]*m//g' | tail -20
    echo "$label: renderFps $best < 15"
    exit 1
  }
}

echo "--- GL path"
best="$(run gl)"
check gl "$best"
grep -q "glsinkbin" "$logdir/gl.log" || {
  grep -iE "GL context|gtk4paintablesink" "$logdir/gl.log" | sed 's/\x1b\[[0-9;]*m//g'
  echo "gl: the receiver fell back to CPU conversion; GL on X11 is broken"
  exit 1
}

echo "--- CPU path (--no-gl)"
best="$(run cpu --no-gl)"
check cpu "$best"
grep -q "glsinkbin" "$logdir/cpu.log" && { echo "cpu: --no-gl still built a GL pipeline"; exit 1; }

echo "x11 receiver smoke passed"
