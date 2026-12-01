#!/usr/bin/env bash
# The X11 backend on a headless Xorg with the dummy driver: its DUMMY1..15
# connectors are disconnected and each has a free CRTC, like the HDMI/DP
# sockets of a laptop. No GPU, own XDG_RUNTIME_DIR, no system bus.
#
#   linux/testbench/x11-smoke.sh <od-sender> <od-receiver> [<logdir>]
#
# <od-receiver> runs with --sink none (built with or without GStreamer).
# Needs Xorg with xf86-video-dummy, xrandr, xdotool and xterm.
#
# 1. doctor picks X11 and lists the free connectors.
# 2. run: a virtual display appears on a free connector, sized from the
#    receiver's hello; a redrawing terminal moved onto it gives damage; the
#    receiver must get the stream at a sustained rate; SIGTERM removes the
#    display and shrinks the screen back.
# 3. kill -9 leaves the display; doctor lists it, clean removes it.
# 4. --output streams an existing output and creates nothing.
set -euo pipefail

usage="usage: $0 <od-sender> <od-receiver> [<logdir>]"
sender="$(realpath "${1:?$usage}")"
receiver="$(realpath "${2:?$usage}")"
logdir="$(realpath -m "${3:-x11-smoke-logs}")"
mkdir -p "$logdir"

runtime="$(mktemp -d /tmp/od-x11s.XXXXXX)"
chmod 700 "$runtime"
export XDG_RUNTIME_DIR="$runtime" XDG_STATE_HOME="$runtime/state"
unset WAYLAND_DISPLAY SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE DBUS_SESSION_BUS_ADDRESS \
  XDG_CURRENT_DESKTOP KDE_FULL_SESSION
export XDG_SESSION_TYPE=x11
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$runtime/no-system-bus"
export LANG="${LANG:-C.UTF-8}"

pids=()
cleanup() {
  for ((i = ${#pids[@]} - 1; i >= 0; i--)); do
    kill "${pids[i]}" 2>/dev/null || true
    wait "${pids[i]}" 2>/dev/null || true
  done
  rm -rf "$runtime" 2>/dev/null || true
}
trap cleanup EXIT

cat > "$runtime/xorg.conf" <<'EOF'
Section "Device"
  Identifier "dummy"
  Driver "dummy"
  VideoRam 256000
EndSection
Section "Screen"
  Identifier "screen"
  Device "dummy"
  DefaultDepth 24
  SubSection "Display"
    Depth 24
    Virtual 8192 4096
  EndSubSection
EndSection
EOF
n=$((100 + RANDOM % 400))
Xorg ":$n" -config "$runtime/xorg.conf" -noreset -nolisten tcp \
  -logfile "$logdir/xorg.log" > "$logdir/xorg.out" 2>&1 &
pids+=($!)
export DISPLAY=":$n"
for _ in $(seq 100); do
  xrandr > /dev/null 2>&1 && break
  sleep 0.1
done
xrandr > /dev/null 2>&1 || { cat "$logdir/xorg.out" "$logdir/xorg.log"; echo "Xorg did not start"; exit 1; }
screen_size() { xrandr | sed -n 's/.*current \([0-9]*\) x \([0-9]*\),.*/\1x\2/p'; }
# Outputs that are on, by name.
active() { xrandr | awk '$2 == "connected" || $2 == "disconnected" { if ($3 ~ /^[0-9]+x[0-9]+\+/ || $4 ~ /^[0-9]+x[0-9]+\+/) print $1 }'; }
geometry_of() { xrandr | awk -v o="$1" '$1 == o { for (i = 2; i <= NF; i++) if ($i ~ /^[0-9]+x[0-9]+\+[0-9]+\+[0-9]+$/) print $i }'; }
base_size="$(screen_size)"
echo "Xorg $DISPLAY: screen $base_size, on: $(active | tr '\n' ' ')"

echo "--- doctor"
"$sender" doctor > "$logdir/doctor.log" 2>&1 || true
grep -qi "x11" "$logdir/doctor.log" || { cat "$logdir/doctor.log"; echo "doctor did not pick X11"; exit 1; }
grep -q "DUMMY1" "$logdir/doctor.log" || { cat "$logdir/doctor.log"; echo "doctor lists no free connector"; exit 1; }

# Damage source: a terminal printing the time 20 times a second.
xterm -geometry 60x20+0+0 -e 'while :; do date +%T.%N; sleep 0.05; done' &
pids+=($!)
xterm_win=
for _ in $(seq 100); do
  xterm_win="$(xdotool search --class xterm 2> /dev/null | head -1 || true)"
  [ -n "$xterm_win" ] && break
  sleep 0.1
done
[ -n "$xterm_win" ] || { echo "no xterm window"; exit 1; }

port=$((20000 + RANDOM % 10000))
receiver_pid=
start_receiver() {
  "$receiver" --listen "127.0.0.1:$port" --sink none --no-mdns \
    --width 1024 --height 768 --scale 2 --refresh 60 --stats-every 1 \
    >> "$logdir/receiver.log" 2>&1 &
  receiver_pid=$!
  sleep 0.5
}
stop_receiver() { kill -INT "$receiver_pid" 2>/dev/null; wait "$receiver_pid" 2>/dev/null || true; }
new_output() { # new_output <outputs on before>: the one that came on
  for _ in $(seq 100); do
    local o
    o="$(comm -13 <(echo "$1" | sort) <(active | sort))"
    [ -n "$o" ] && { echo "$o"; return; }
    sleep 0.1
  done
}

echo "--- run --backend x11 -> od-receiver --sink none"
start_receiver
before="$(active)"
"$sender" run --to "127.0.0.1:$port" --backend x11 --duration 6 > "$logdir/run.log" 2>&1 &
run_pid=$!
made="$(new_output "$before")"
[ -n "$made" ] || { cat "$logdir/run.log"; echo "the sender turned on no output"; exit 1; }
geo="$(geometry_of "$made")"
echo "virtual display on $made: $geo, screen $(screen_size)"
x="$(echo "$geo" | cut -d+ -f2)"
y="$(echo "$geo" | cut -d+ -f3)"
xdotool windowmove "$xterm_win" "$x" "$y"
wait "$run_pid" || { cat "$logdir/run.log"; echo "od-sender run failed"; exit 1; }
stop_receiver
grep -q "streamConfig h264" "$logdir/receiver.log" || { echo "receiver saw no streamConfig"; exit 1; }
best="$(grep -o '"fps":[0-9.]*' "$logdir/receiver.log" | cut -d: -f2 | sort -n | tail -1)"
echo "receiver: best fps ${best:-0}"
awk -v f="${best:-0}" 'BEGIN { exit !(f >= 15) }' || { echo "receiver fps ${best:-0} < 15"; exit 1; }
active | grep -qx "$made" && { echo "$made still on after the sender exited"; exit 1; }
[ "$(screen_size)" = "$base_size" ] || { echo "screen $(screen_size), not back to $base_size"; exit 1; }
xrandr | grep -q " od-" && { xrandr; echo "an od-* mode was left behind"; exit 1; }

echo "--- crash and clean"
start_receiver
before="$(active)"
"$sender" run --to "127.0.0.1:$port" --backend x11 --duration 30 > "$logdir/crash.log" 2>&1 &
run_pid=$!
made="$(new_output "$before")"
[ -n "$made" ] || { cat "$logdir/crash.log"; echo "the sender turned on no output"; exit 1; }
sleep 1
kill -9 "$run_pid"
wait "$run_pid" 2> /dev/null || true
stop_receiver
active | grep -qx "$made" || { echo "$made vanished with the sender"; exit 1; }
"$sender" doctor > "$logdir/doctor-after-crash.log" 2>&1 || true
grep -q "od-" "$logdir/doctor-after-crash.log" || { cat "$logdir/doctor-after-crash.log"; echo "doctor does not list the leftover"; exit 1; }
"$sender" clean --backend x11 2>&1 | tee "$logdir/clean.log"
active | grep -qx "$made" && { echo "$made still on after clean"; exit 1; }
[ "$(screen_size)" = "$base_size" ] || { echo "screen $(screen_size) after clean, not $base_size"; exit 1; }

echo "--- --output DUMMY0 (existing output, nothing created)"
start_receiver
before="$(active)"
xdotool windowmove "$xterm_win" 0 0
"$sender" run --to "127.0.0.1:$port" --backend x11 --output DUMMY0 --duration 4 \
  > "$logdir/adopt.log" 2>&1 || { cat "$logdir/adopt.log"; echo "adopt run failed"; exit 1; }
stop_receiver
[ "$(active | sort)" = "$(echo "$before" | sort)" ] || { echo "--output changed the outputs"; exit 1; }
grep -c "streamConfig h264" "$logdir/receiver.log" | grep -qv '^[01]$' ||
  { echo "receiver saw no stream from the existing output"; exit 1; }

echo "x11 smoke passed"
