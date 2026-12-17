#!/usr/bin/env bash
# End-to-end smoke test of od-sender's niri backend on a headless niri with
# virtual outputs (niri PR #3800). Nothing touches the caller's session: its
# own XDG_RUNTIME_DIR, XDG_CONFIG_HOME, XDG_STATE_HOME and XDG_CACHE_HOME.
#
#   linux/testbench/niri-smoke.sh <od-sender> [<logdir>]
#
# NIRI_BIN points at a niri built with PR #3800 (default: niri).
# OD_RECEIVER=<od-receiver> enables the streaming step; without it the
# backend, capture and crash/clean steps still run.
#
# 1. `od-sender doctor --backend niri` picks the backend and sees the IPC.
# 2. `dev smoke --backend niri`: create, size (2732x2048 @120, scale 2),
#    capture, encode and remove the output.
# 3. `run` into `od-receiver --sink none`: the hello's 2732x2048 @120 scale 2
#    becomes the output mode, the receiver sees that stream, and the output is
#    gone when the sender exits.
# 4. Crash: `kill -9` a sender; its output stays, and `od-sender clean`
#    removes it.
set -euo pipefail

sender="$(realpath "${1:?usage: $0 <od-sender> [<logdir>]}")"
logdir="$(realpath -m "${2:-niri-smoke-logs}")"
niri_bin="$(command -v "${NIRI_BIN:-niri}")"
mkdir -p "$logdir"

# Short path: Wayland and niri IPC socket paths are limited to 108 bytes.
runtime="$(mktemp -d /tmp/od-niri.XXXXXX)"
chmod 700 "$runtime"
export XDG_RUNTIME_DIR="$runtime"
export XDG_CONFIG_HOME="$runtime/config"
export XDG_STATE_HOME="$runtime/state"
export XDG_CACHE_HOME="$runtime/cache"
unset WAYLAND_DISPLAY NIRI_SOCKET SWAYSOCK HYPRLAND_INSTANCE_SIGNATURE DISPLAY \
  DBUS_SESSION_BUS_ADDRESS
# No system bus: nothing here may reach logind, BlueZ or NetworkManager on
# the host. niri runs headless with no seat and no input devices.
export DBUS_SYSTEM_BUS_ADDRESS="unix:path=$runtime/no-system-bus"
export NIRI_BACKEND=headless
export LANG="${LANG:-C.UTF-8}"

cat > "$runtime/config.kdl" <<'EOF'
input {
    keyboard {
        xkb { layout "us" }
    }
}
EOF

niri_pid=
cleanup() {
  if [ -n "$niri_pid" ]; then
    kill "$niri_pid" 2>/dev/null || true
    wait "$niri_pid" 2>/dev/null || true
  fi
  rm -rf "$runtime"
}
trap cleanup EXIT

"$niri_bin" -c "$runtime/config.kdl" > "$logdir/niri.log" 2>&1 &
niri_pid=$!
for _ in $(seq 100); do
  sock="$(find "$runtime" -maxdepth 1 -name 'niri.*.sock' -print -quit)"
  wl="$(find "$runtime" -maxdepth 1 -type s -name 'wayland-[0-9]*' -print -quit)"
  [ -n "$sock" ] && [ -n "$wl" ] && break
  sleep 0.1
done
[ -n "${sock:-}" ] && [ -n "${wl:-}" ] || { echo "niri did not start"; cat "$logdir/niri.log"; exit 1; }
export NIRI_SOCKET="$sock" WAYLAND_DISPLAY="$(basename "$wl")"

niri() { "$niri_bin" msg "$@"; }
niri -j outputs | jq -r 'keys[]' | sed 's/^/output /'
outputs() { niri -j outputs | jq -r 'keys[]' | sort; }

echo "--- doctor"
"$sender" doctor --backend niri > "$logdir/doctor.log" 2>&1 ||
  { cat "$logdir/doctor.log"; echo "doctor exited non-zero"; exit 1; }
grep -q "=> niri" "$logdir/doctor.log" || { cat "$logdir/doctor.log"; echo "doctor did not pick niri"; exit 1; }

echo "--- dev smoke (niri, auto-down keeps HEADLESS-1 in place while held)"
before="$(niri -j outputs | jq -r '."HEADLESS-1".logical | "\(.x),\(.y)"')"
"$sender" dev smoke --backend niri --size 2732x2048 --hz 120 --scale 2 \
  --position auto-down --frames 3 --hold 5 --timeout 30 > "$logdir/smoke-down.log" 2>&1 &
smoke_pid=$!
checked=
for _ in $(seq 100); do
  if grep -q "smoke: holding" "$logdir/smoke-down.log"; then
    held="$(niri -j outputs | jq -r '."od-smoke".logical | "\(.x),\(.y)"')"
    holding="$(niri -j outputs | jq -r '."HEADLESS-1".logical | "\(.x),\(.y)"')"
    [ "$held" = "0,1080" ] || { cat "$logdir/smoke-down.log"; echo "auto-down output not at 0,1080 while held: $held"; kill "$smoke_pid" 2>/dev/null || true; exit 1; }
    [ "$before" = "$holding" ] || { cat "$logdir/smoke-down.log"; echo "HEADLESS-1 moved from $before to $holding while held"; kill "$smoke_pid" 2>/dev/null || true; exit 1; }
    checked=1
    break
  fi
  kill -0 "$smoke_pid" 2>/dev/null || break
  sleep 0.05
done
wait "$smoke_pid"
cat "$logdir/smoke-down.log"
[ -n "$checked" ] || { echo "never observed the held auto-down output"; exit 1; }
grep -q "at 0,1080" "$logdir/smoke-down.log" || { echo "auto-down output not at 0,1080"; exit 1; }
after="$(niri -j outputs | jq -r '."HEADLESS-1".logical | "\(.x),\(.y)"')"
[ "$before" = "$after" ] || { echo "HEADLESS-1 moved from $before to $after"; exit 1; }

echo "--- dev smoke (niri)"
"$sender" dev smoke --backend niri --size 2732x2048 --hz 120 --scale 2 \
  --frames "${MIN_FRAMES:-30}" --timeout 30 2>&1 | tee "$logdir/smoke.log"
grep -q "smoke ok" "$logdir/smoke.log" || { echo "dev smoke did not pass"; exit 1; }
grep -q "2732x2048 @120 scale 2" "$logdir/smoke.log" ||
  { echo "output not 2732x2048 @120 scale 2"; exit 1; }
[ "$(outputs)" = "HEADLESS-1" ] || { echo "dev smoke left an output behind"; exit 1; }

if [ -n "${OD_RECEIVER:-}" ]; then
  port=$((20000 + RANDOM % 10000))
  "$OD_RECEIVER" --listen "127.0.0.1:$port" --sink none --no-mdns \
    --width 2732 --height 2048 --scale 2 --refresh 120 --stats-every 1 \
    > "$logdir/receiver.log" 2>&1 &
  receiver_pid=$!
  trap 'kill "$receiver_pid" 2>/dev/null || true; cleanup' EXIT
  for _ in $(seq 50); do
    ss -ltn 2>/dev/null | grep -q ":$port " && break
    sleep 0.1
  done
  ss -ltn 2>/dev/null | grep -q ":$port " ||
    { cat "$logdir/receiver.log"; echo "receiver did not listen on $port"; exit 1; }

  echo "--- run --backend niri -> od-receiver --sink none"
  "$sender" run --to "127.0.0.1:$port" --backend niri --duration 4 > "$logdir/run.log" 2>&1 ||
    { cat "$logdir/run.log"; echo "od-sender run failed"; exit 1; }
  cat "$logdir/run.log"
  grep -q "virtual display od-[0-9a-f]* = 2732x2048 @120 scale 2 at 1920,0" "$logdir/run.log" ||
    { echo "output not 2732x2048 @120 scale 2 right of HEADLESS-1"; exit 1; }
  grep -q "streamConfig h264 2732x2048" "$logdir/receiver.log" ||
    { echo "receiver saw no 2732x2048 streamConfig"; exit 1; }
  [ "$(outputs)" = "HEADLESS-1" ] || { echo "the output outlived its sender"; exit 1; }

  echo "--- crash and clean"
  "$sender" run --to "127.0.0.1:$port" --backend niri --duration 30 > "$logdir/crash.log" 2>&1 &
  run_pid=$!
  made=
  for _ in $(seq 100); do
    made="$(sed -n 's/.*virtual display \(od-[0-9a-f]*\) = .*/\1/p' "$logdir/crash.log" | head -1)"
    [ -n "$made" ] && break
    sleep 0.1
  done
  [ -n "$made" ] || { cat "$logdir/crash.log"; echo "the sender made no output"; exit 1; }
  kill -9 "$run_pid"
  wait "$run_pid" 2>/dev/null || true
  outputs | grep -qx "$made" || { echo "$made vanished with its sender; cannot test clean"; exit 1; }
  "$sender" clean --backend niri 2>&1 | tee "$logdir/clean.log"
  grep -q "$made" "$logdir/clean.log" || { echo "clean did not remove $made"; exit 1; }
  [ "$(outputs)" = "HEADLESS-1" ] || { echo "outputs left after clean: $(outputs)"; exit 1; }
else
  echo "--- OD_RECEIVER not set: skipping the streaming and crash steps"
fi

echo "niri smoke passed"
