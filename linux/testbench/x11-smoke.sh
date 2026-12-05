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
#    receiver must get the stream at a sustained rate; at --duration the
#    display goes and the screen shrinks back.
# 3. SIGTERM: the display goes and the screen shrinks back.
# 4. Two senders at once land on two connectors and both clean up.
# 5. kill -9 leaves the display; doctor lists it, clean removes it.
# 6. --output streams an existing output and creates nothing.
#
# The dummy driver marks a DUMMY connector connected once it has been lit,
# and it stays so: od-sender takes only disconnected connectors, so every
# placement here lands on a new one (DUMMY1, DUMMY2, ...). Not a sender bug;
# a headless dummy Xorg has about 15 placements per start.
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
run_pid=
receiver_pid=
cleanup() {
  for p in "$run_pid" "$receiver_pid"; do
    [ -n "$p" ] || continue
    kill "$p" 2>/dev/null || true
    wait "$p" 2>/dev/null || true
  done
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
grep -q "^  => x11 ($DISPLAY)" "$logdir/doctor.log" || { cat "$logdir/doctor.log"; echo "doctor did not pick X11"; exit 1; }
grep -q "free connectors: DUMMY1," "$logdir/doctor.log" || { cat "$logdir/doctor.log"; echo "doctor lists no free connector"; exit 1; }

# Damage source: a terminal printing up to 100 lines a second (bash printf,
# one forked sleep per line), well above the capture rate it is measured by.
xterm -geometry 60x20+0+0 -e bash -c 'while :; do printf "%(%T)T %s\n" -1 "$RANDOM"; sleep 0.01; done' &
pids+=($!)
xterm_win=
for _ in $(seq 100); do
  xterm_win="$(xdotool search --class xterm 2> /dev/null | head -1 || true)"
  [ -n "$xterm_win" ] && break
  sleep 0.1
done
[ -n "$xterm_win" ] || { echo "no xterm window"; exit 1; }

port=$((20000 + RANDOM % 10000))
start_receiver() { # start_receiver <case>: logs to receiver-<case>.log
  "$receiver" --listen "127.0.0.1:$port" --sink none --no-mdns \
    --width 1024 --height 768 --scale 2 --refresh 60 --stats-every 1 \
    > "$logdir/receiver-$1.log" 2>&1 &
  receiver_pid=$!
  sleep 0.5
}
stop_receiver() {
  kill -INT "$receiver_pid" 2>/dev/null
  wait "$receiver_pid" 2>/dev/null || true
  receiver_pid=
}
# The display is gone, the screen is back and no od-* mode is left.
# grep -q reads from a string, never a pipe: it exits at the first match,
# the writer dies of SIGPIPE, and under pipefail the pipeline fails.
gone() { # gone <output> <when>
  local xr
  xr="$(xrandr)"
  grep -qx "$1" <<< "$(active)" && { echo "$1 still on $2"; exit 1; }
  [ "$(screen_size)" = "$base_size" ] || { echo "screen $(screen_size) $2, not back to $base_size"; exit 1; }
  grep -q " od-" <<< "$xr" && { echo "$xr"; echo "an od-* mode was left behind $2"; exit 1; }
  return 0
}
new_output() { # new_output <outputs on before>: the one that came on
  for _ in $(seq 100); do
    local o
    o="$(comm -13 <(echo "$1" | sort) <(active | sort))"
    [ -n "$o" ] && { echo "$o"; return; }
    sleep 0.1
  done
}

echo "--- run --backend x11 -> od-receiver --sink none"
start_receiver run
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
run_pid=
stop_receiver
grep -q "streamConfig h264" "$logdir/receiver-run.log" || { echo "receiver saw no streamConfig"; exit 1; }
best="$(grep -o '"fps":[0-9.]*' "$logdir/receiver-run.log" | cut -d: -f2 | sort -n | tail -1)" ||
  { echo "FAIL: the receiver reported no fps"; exit 1; }
echo "receiver: best fps ${best:-0}"
awk -v f="${best:-0}" 'BEGIN { exit !(f >= 15) }' || { echo "receiver fps ${best:-0} < 15"; exit 1; }
gone "$made" "after the sender exited"
first="$made"

echo "--- SIGTERM"
start_receiver term
before="$(active)"
"$sender" run --to "127.0.0.1:$port" --backend x11 > "$logdir/term.log" 2>&1 &
run_pid=$!
made="$(new_output "$before")"
[ -n "$made" ] || { cat "$logdir/term.log"; echo "the sender turned on no output"; exit 1; }
# The dummy driver keeps a lit connector connected (see the top).
[ "$made" != "$first" ] || { echo "$first was taken again; the dummy driver no longer marks it connected, update this check"; exit 1; }
sleep 1
kill -TERM "$run_pid"
wait "$run_pid" || { cat "$logdir/term.log"; echo "od-sender did not exit cleanly on SIGTERM"; exit 1; }
run_pid=
stop_receiver
grep -q "streamConfig h264" "$logdir/receiver-term.log" || { echo "receiver saw no stream before SIGTERM"; exit 1; }
gone "$made" "after SIGTERM"

# Started together, each must take its own idle connector; neither may
# switch the other's CRTC to its mode (the other would log a restore).
echo "--- two senders at once"
port2=$((port + 1))
XDG_STATE_HOME="$runtime/state2" "$receiver" --listen "127.0.0.1:$port2" --sink none --no-mdns \
  --width 1024 --height 768 --scale 2 --refresh 60 > "$logdir/receiver-pair2.log" 2>&1 &
rx2=$!
pids+=($rx2)
start_receiver pair1
before="$(active)"
"$sender" run --to "127.0.0.1:$port" --backend x11 > "$logdir/pair1.log" 2>&1 &
s1=$!
"$sender" run --to "127.0.0.1:$port2" --backend x11 > "$logdir/pair2.log" 2>&1 &
s2=$!
pids+=($s1 $s2)
pair=
for _ in $(seq 100); do
  pair="$(comm -13 <(echo "$before" | sort) <(active | sort))"
  [ "$(grep -c . <<< "$pair")" -ge 2 ] && break
  sleep 0.1
done
[ "$(grep -c . <<< "$pair")" = 2 ] ||
  { cat "$logdir/pair1.log" "$logdir/pair2.log"; echo "two senders did not get two outputs: $pair"; exit 1; }
sleep 1
grep -hE "restoring|display .* lost" "$logdir/pair1.log" "$logdir/pair2.log" &&
  { echo "one sender took the other's display"; exit 1; }
kill -TERM "$s1" "$s2"
wait "$s1" || { cat "$logdir/pair1.log"; echo "sender 1 did not exit cleanly"; exit 1; }
wait "$s2" || { cat "$logdir/pair2.log"; echo "sender 2 did not exit cleanly"; exit 1; }
stop_receiver
kill -INT "$rx2" 2> /dev/null
wait "$rx2" 2> /dev/null || true
for o in $pair; do gone "$o" "after both senders exited"; done

echo "--- crash and clean"
start_receiver crash
before="$(active)"
"$sender" run --to "127.0.0.1:$port" --backend x11 --duration 30 > "$logdir/crash.log" 2>&1 &
run_pid=$!
made="$(new_output "$before")"
[ -n "$made" ] || { cat "$logdir/crash.log"; echo "the sender turned on no output"; exit 1; }
sleep 1
kill -9 "$run_pid"
wait "$run_pid" 2> /dev/null || true
run_pid=
stop_receiver
grep -qx "$made" <<< "$(active)" || { echo "$made vanished with the sender"; exit 1; }
"$sender" doctor > "$logdir/doctor-after-crash.log" 2>&1 || true
grep -q "left on by earlier senders: od-[0-9a-f]* on $made" "$logdir/doctor-after-crash.log" ||
  { cat "$logdir/doctor-after-crash.log"; echo "doctor does not list the leftover"; exit 1; }
"$sender" clean --backend x11 2>&1 | tee "$logdir/clean.log"
gone "$made" "after clean"

echo "--- --output DUMMY0 (existing output, nothing created)"
start_receiver adopt
before="$(active)"
xdotool windowmove "$xterm_win" 0 0
"$sender" run --to "127.0.0.1:$port" --backend x11 --output DUMMY0 --duration 4 \
  > "$logdir/adopt.log" 2>&1 || { cat "$logdir/adopt.log"; echo "adopt run failed"; exit 1; }
stop_receiver
[ "$(active | sort)" = "$(echo "$before" | sort)" ] || { echo "--output changed the outputs"; exit 1; }
grep -q "streamConfig h264" "$logdir/receiver-adopt.log" ||
  { echo "receiver saw no stream from the existing output"; exit 1; }

echo "x11 smoke passed"
