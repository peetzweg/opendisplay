# GNOME 48 virtual monitor startup (v1.30.2 investigation)

## Evidence and diagnosis

The checkout was clean at `v1.30.2`. The original error is at
`linux/crates/od-sender/src/backend/gnome/mutter.rs:345` in that tag.

Original ordering:

1. Read DisplayConfig connectors (baseline).
2. Create RemoteDesktop session; read its string SessionId.
3. Create ScreenCast session with remote-desktop-session-id.
4. RecordVirtual with cursor-mode (u), is-platform (b), modes (aa{sv}).
5. Subscribe to PipeWireStreamAdded **before** starting RemoteDesktop.
6. Receive PipeWire node ID; poll GetCurrentState 20 times, 50 ms apart.
7. Only after monitor detection and arrangement, start the PipeWire consumer
   in GnomeDisplay::start_capture.

Mutter 48.7 creates the virtual monitor in
`meta_screen_cast_virtual_stream_src_notify_params_updated` ->
`ensure_virtual_monitor` -> `create_virtual_monitor`. Its width, height and
refresh rate come from the negotiated SPA video format. Consequently step 6
cannot complete on this path until step 7 has happened. Node announcement
means the PipeWire node exists, not that a monitor exists. A longer monitor
wait alone cannot fix this dependency cycle.

Primary sources (version pinned):

- https://github.com/GNOME/mutter/blob/48.7/src/backends/meta-screen-cast-virtual-stream-src.c#L535-L613
- https://github.com/GNOME/mutter/blob/48.7/data/dbus-interfaces/org.gnome.Mutter.ScreenCast.xml

GNOME 48's XML supports the linked sessions, RecordVirtual, cursor-mode,
is-platform and PipeWireStreamAdded used here. It has no `modes` property;
that hint cannot create a fixed-size monitor on 48. The supplied trace shows
RecordVirtual accepting the request. The private API promises no cross-version
compatibility; its Version property is not a sufficient modes-capability test.

The detector compares connector names with the baseline; it does **not**
require a `Meta-` prefix, a particular vendor/product, or a stream Parameters
`output-name` (the XML only guarantees that key for monitor streams).
Placement needs a mode with `is-current=true`; if no logical monitor matches,
existing placement code defaults to (0,0), scale 1. No MonitorsChanged signal is
used, so missing that signal is not the direct cause. After an error, Drop
stops RemoteDesktop and removes its monitor; observing only eDP-1 after exit
cannot distinguish failure to create from cleanup after creation.

A concurrent hotplug can still make connector-difference attribution ambiguous.
This patch does not claim to solve stream-to-connector attribution generally.
(Superseded, see the follow-up below: the detector now compares the whole
monitor id, connector, vendor, product and serial.)

## Change

Connect the consumer immediately after PipeWireStreamAdded, before polling
DisplayConfig. Retain that same consumer through arrangement and delivery;
start/stop_capture attach/detach the frame sink. This avoids a second negotiation
when delivery starts. Retain only the latest frame received before delivery
starts (or while delivery is stopped), then send it when the sink is attached.
This lets a static desktop produce its first image without another redraw.
Preserve early stream errors and release capture before stopping the Mutter
session on close/reconfigure/error.

Use a 5-second monitor deadline after connecting, with diagnostics containing
node, state serial, baseline/new connectors, modes and logical monitors.
Check all new connectors for a current mode (an inactive first connector must
not hide an active subsequent connector).

## Validation and real-session procedure

Do not install over ~/.local/bin/od-sender. From the repository root:

```sh
cargo fmt --manifest-path linux/Cargo.toml --all -- --check
git diff --check
cargo build --manifest-path linux/Cargo.toml --locked -p od-sender --target-dir build/gnome-48-fix
cargo test --manifest-path linux/Cargo.toml --locked -p od-sender --target-dir build/gnome-48-fix
```

Build/test require the existing project's native development dependencies
(including PipeWire, FFmpeg and libclang). The first attempts stopped at
missing libpipewire-0.3.pc. A subsequent build succeeded using Debian development
packages downloaded and extracted into `build/gnome-deps/root`, with local
pkg-config paths and libclang headers. No system packages were installed or
changed. `build/gnome-deps/env.sh` contains the local build environment.

The complete default-feature sender build passed. Output:
`build/gnome-48-fix/debug/od-sender` (`od-sender 1.30.2`). Runtime library
resolution, `--version` and `run --help` passed without the build environment.
The original ~/.local/bin/od-sender SHA-256 remained
`c0686fe3d01bccc6be01119f7de55a69cdd0645bf1afa6bcb9f35c09d62bd2ac`.

All **160 sender tests passed** using a writable private XDG_RUNTIME_DIR.
This includes four delivery tests covering a static frame before start,
latest-frame retention and ordering, restart after paused delivery, and an
early stream error clearing the pending frame.
Initial tests using /run/user/1000 failed because the sandbox makes that path
read-only. Reproduce the successful run from the repository root:

```sh
source build/gnome-deps/env.sh
mkdir -p build/gnome-48-fix/test-runtime
chmod 700 build/gnome-48-fix/test-runtime
XDG_RUNTIME_DIR="$PWD/build/gnome-48-fix/test-runtime" \
  cargo test --offline --manifest-path linux/Cargo.toml --locked -p od-sender \
  --target-dir build/gnome-48-fix
```

Logs: `build/gnome-48-fix/build.log` and
`build/gnome-48-fix/test-local-runtime.log` for the initial fix;
`build/gnome-48-fix/frame-retention-build.log` and
`build/gnome-48-fix/frame-retention-test.log` for the frame-retention follow-up.

The Mutter/layout unit tests, including two new monitor-readiness tests, are
part of `cargo test -p od-sender`; they do not exercise a live D-Bus service or
PipeWire. Formatting and git diff checks passed.

In the GNOME user's terminal, start monitoring **before** the sender:

```sh
gdbus monitor --session --dest org.gnome.Mutter.DisplayConfig
```

In another terminal, first test without an iPad:

```sh
RUST_LOG=info,od_sender::backend::gnome=debug,od_sender::pipewire=debug \
  ./build/gnome-48-fix/debug/od-sender dev smoke --backend gnome \
  --size 2360x1640 --scale 1 --frames 30 --timeout 30
```

Expected: PipeWire node announcement, consumer state/format logs, a new
connector with a current 2360x1640 mode, virtual display info, then
`smoke ok: 30 frames captured`. MonitorsChanged should accompany creation and
removal. Repeat with --scale 2; inspect effective scale and size.

With the iPad receiver running:

```sh
RUST_LOG=info,od_sender::backend::gnome=debug,od_sender::pipewire=debug \
  ./build/gnome-48-fix/debug/od-sender run --backend gnome \
  --scale 1 --max-fps 30 --no-reconnect
```

Repeat with --scale 2. While connected, inspect GNOME Displays and move a
window onto the iPad: it must show a separate extended desktop, not a mirror.
Check pointer input and reconnection/reconfiguration, and check that the
virtual monitor disappears on exit. Native monitor settings must survive.

If it fails, distinguish these cases from logs while the session is alive:

- No negotiated `pipewire format`: inspect PipeWire state errors and linking
  policy; node announcement alone is insufficient.
- Negotiated format, but no new connector: inspect Mutter journal for
  `Failed to create virtual monitor with size ...`; this is creation failure.
- New connector, but no is-current mode: monitor exists but is inactive;
  inspect modes/logical monitors in the diagnostic, rather than treating it as
  absence of a monitor.
- New current mode/virtual display logged, but no iPad video: monitor creation
  succeeded; investigate subsequent capture/encode/transport separately.

The reporter confirmed that the patched sender works with an iPad receiver
over Wi-Fi on Debian 13 (Trixie), GNOME 48.7 / Wayland, PipeWire 1.4.2 and
WirePlumber 0.5.8. This is a user-reported real-device result.
That confirmation predates the frame-retention follow-up; the follow-up has
unit-test coverage but has not yet been confirmed on the iPad.

Separate results for scale 1 versus scale 2, pointer input, reconnection,
reconfiguration, and monitor/layout cleanup have not been reported; the steps
above remain the procedure for checking those cases.

## Follow-up: exact size, refresh rate and recreated monitors

The confirmed build above made a **1280x720** monitor whatever the receiver
asked for. Mutter 48's virtual stream has no specs
(`meta_screen_cast_virtual_stream_src_get_specs` returns false), so it offers
`size` as a range with its `DEFAULT_SIZE` 1280x720 as the default, and
`maxFramerate` as a range defaulting to 60. The consumer offered a size range
too (the wanted size preferred), and PipeWire settled on Mutter's default.
`create_virtual_monitor` then takes width, height **and refresh rate** from the
negotiated format (`max_framerate`).

So for GNOME the consumer now offers a fixed size and a fixed `maxFramerate`
of the requested Hz (`PwSource.exact`). KDE keeps the ranges: KWin resamples to
whatever is negotiated. Mutter 50+ sizes the monitor from `RecordVirtual`
`modes` and offers that size, and a `maxFramerate` range up to the mode's
rate, so the fixed values still intersect.

Recreating the monitor (resize, rotation) stops the old session and creates a
new one. Mutter gives the new monitor the same connector name (Meta-1) and
applies a destroy through an idle reload, so the baseline can still list the
old Meta-1. Monitors are now told apart by (connector, vendor, product,
serial): the virtual serial comes from a static counter in
`create_virtual_monitor` (`0x%.6x`, `++virtual_monitor_src_seq`) that does not
repeat within a Mutter process. Only a new monitor of the requested size
counts: one of another size belongs to someone else (another sender, a dock).
The sender logs the monitors before and the new ones once it has its own.

When Mutter refuses a size it logs `Failed to create virtual monitor with
size` and closes that stream (`meta_screen_cast_stream_src_close` in 48), so
its node goes away. The consumer's own stream need not fail with it (it may
just be left unlinked), so the sender can still wait for the timeout; the
timeout error names the size and points at `journalctl --user -b | grep -i
'virtual monitor'`.

`linux/testbench/gnome-smoke.sh` covers this in CI on headless Mutter 48
(Debian 13) and the current Mutter (Arch): exact sizes, 120 Hz and 30 Hz read
back from `GetCurrentState`, and a rotation (`dev smoke --resize`) that
recreates the monitor. Not yet confirmed on a real GNOME 48 desktop.
