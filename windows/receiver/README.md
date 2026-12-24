# od-receiver: OpenDisplay receiver for Windows

A native Windows receiver for the [OpenDisplay](https://github.com/peetzweg/opendisplay)
wire protocol (`pv` 3, [PROTOCOL.md](../../PROTOCOL.md)). A sender (the Mac app, or the Linux
sender) can use it to extend its desktop onto a Windows PC's screen. Rust on
Win32/D3D11/Media Foundation, licensed GPL-3.0-only like the rest of the repository.

## Scope and requirements

- Windows 10 1703 or later, or Windows 11, x64 or arm64. CI builds and tests both on native
  runners. arm64 has run in a Windows 11 virtual machine (software decoding), not yet on a
  physical Arm PC.
- Direct3D 11 feature level 11.0, also for software decoding: the window is a D3D11 swap chain.
- Windows N editions need the
  [Media Feature Pack](https://support.microsoft.com/en-us/windows/media-feature-pack-for-windows-n-8622b390-4ce6-43c9-9b42-549e5328e407)
  for Media Foundation. Without it the receiver cannot decode, and it may not start at all
  (untested).
- One receiver per data folder. Starting a second one with the same `%LOCALAPPDATA%` shows an
  error and exits. To drive a second monitor, start another instance with its own `APPDATA` and
  `LOCALAPPDATA` (config, id, log) and give it its own `name`, `port` and `monitor`, plus
  firewall rules for that port and `port + 1`. A field tester ran two monitors this way on the
  original branch; it is not retested since.
- H.264 only, at most 60 fps (the receiver sends no `videoCaps`). No windowed mode.
- Trusted networks only. At `pv` 3 the protocol has no encryption and no authentication
  (PROTOCOL.md §1): anyone on the LAN who can reach the port can stream to the screen and
  receive its input. Open the firewall on private networks only.

## Architecture

- **Shared crates.** Framing, control messages and the video frame layout come from
  `linux/crates/opendisplay-proto`; liveness, ping, clock offset, keyframe recovery and cursor
  sequencing from `opendisplay-session` (`ReceiverSession`). The Linux receiver uses the same
  crates, so the wire behaviour exists once.
- **Session owner** (`src/owner.rs`). One thread runs a single-threaded tokio loop that owns
  the listener, the live connection, connections waiting to prove themselves (§1), the UDP
  cursor socket, the keyframe deadline and the `ReceiverSession`. The window and the render
  thread only post commands to it; nothing else writes to a socket. Every sender gets a new
  generation, and frames, cursor, sprites and input of an older one are dropped.
- **Decode and present** (`src/video.rs`, `src/mf.rs`, `src/present.rs`). One thread decodes
  every frame and presents only the newest, through a flip-model swap chain with a frame
  latency of one. Decoder paths are tried in this order (`src/path.rs`), each with its own
  device:
  1. The Microsoft H.264 decoder on the GPU of the adapter that drives the receiver's monitor.
     The shader samples the decoder's surfaces directly. If the driver does not allow that,
     each picture is copied on the GPU into one reusable texture.
  2. The same on each other hardware adapter, in DXGI order (hybrid laptops).
  3. The same decoder in software, each picture uploaded to the first adapter. While on this
     path, `hello` announces at most 1920×1080. That limit is a conservative guess, not a
     measurement.

  A path is left for the next one when it cannot be set up, or when frames keep failing to
  decode (three failures without a decoded P-frame in between). When no path is left, the
  sender gets no video or input on that connection and the idle screen says why. The log names
  the adapters with their LUIDs and each failed path. The path in use lasts until the receiver
  restarts; the idle screen and the F2 overlay show it.
- **Portable vs Windows-only.** `owner`, `net`, `cursor`, `contact`, `config`, `path`, `nv12`
  and `stats` build and test on any OS. `mf`, `present`, `video`, `window` and
  `monitor` are Win32 and build on Windows only.

## Build and test

```
cargo test --workspace          # any OS, from windows/: unit tests and loopback session tests
cargo run --bin od-receiver     # Windows, from windows/ or windows/receiver/
```

On macOS or Linux, `cargo test` (in `windows/` or `windows/receiver/`) runs the portable layer. That includes loopback tests that drive
the real session owner over real sockets with `linux/testdata/clip-320x180-30.h264`: newcomer
parking, generations, lock, quit, keyframe pacing and the UDP cursor channel. The Win32 code
is only type-checked there:

```
cargo clippy --locked --workspace --target x86_64-pc-windows-msvc --all-targets -- -D warnings
cargo clippy --locked --workspace --target aarch64-pc-windows-msvc --all-targets -- -D warnings
```

CI (`.github/workflows/windows.yml`) runs format, clippy for x64 and arm64, `cargo test` and a
release build on `windows-latest`, and `cargo test` on Ubuntu. The zip workflow
(`windows-release.yml`) runs the tests again on x64 and arm64 runners before it packages.

## Running

The receiver opens a borderless window covering the configured monitor and puts an icon in the
notification area. While no video is on screen it shows an idle screen with the connection
status, the decoder path and how to pick this PC in the sender.

- **Quit:** the tray icon's **Quit od-receiver**, or **Alt+F4**. The receiver withdraws its
  Bonjour record, sends `closing` (given 500 ms) and waits up to 500 ms for the sender to hang up.
- **F2** toggles the timing overlay: net, decode, present and end-to-end times, queue, drops,
  the decoder path, ping RTT, and the sender's own health from its `ping`.
- **Locking Windows** sends `sleeping` to the live sender, closes the listener and the UDP port,
  and withdraws the Bonjour record. Unlocking listens and advertises again.
- **When video fails for good** (the graphics device is lost, the swap chain keeps failing), the
  window hides, the receiver goes off the network, says `closing` to the sender, removes its
  tray icon and quits with a message box that says why. It can be started again right away.
- **`updateRequired`** from the sender: a message box, and no video or input on that
  connection.
- **stats:** every 5 s the receiver sends `stats` to the sender.

The per-install id is stored in `%LOCALAPPDATA%\od-receiver\id`. Release builds have no console
window and log to `%LOCALAPPDATA%\od-receiver\od-receiver.log`, at most 16 MiB per run; each
start keeps the previous run's log as `od-receiver.old.log`. Debug builds log to the console. A fatal startup error (bad config, port in use, no way to decode) is
also shown in a message box, and nothing is advertised.

The logo is OpenDisplay's app icon. `tools/icon/export.py` renders `assets/logo.png` (idle
screen) and `assets/logo.ico` (window and tray icon) from `tools/icon/icon.svg`, with every
other app's icon.

### Config

`%APPDATA%\od-receiver\config.json` is created with defaults on first run. Save it as UTF-8
without a byte order mark.

```json
{
  "port": 9000,
  "name": null,
  "maxEncodeWide": 4096,
  "maxEncodeHigh": 2304,
  "monitor": null,
  "decoder": null
}
```

- `port` is the TCP port. The UDP cursor channel uses `port + 1`.
- `name` is the Bonjour name. `null` means the computer name.
- `maxEncodeWide` / `maxEncodeHigh` is the largest stream announced in `hello` while decoding on
  a GPU (swapped for a portrait monitor). 4096×2304 is only measured on an RTX 3060; lower it
  if a GPU cannot keep up.
- `monitor` is `null` for the primary monitor, an index from the `monitor N: ...` lines at the
  top of the log, or a device name such as `"\\\\.\\DISPLAY2"` (JSON for `\\.\DISPLAY2`). If it
  is not connected, the primary monitor is used.
- `decoder` is for diagnosis: `"software"` forces the software path, and text from an adapter
  name in the log (for example `"intel"`) decodes on that adapter only. `null` tries every path.

Missing keys take their defaults. Unknown keys (typos) are an error.

### Windows Firewall

- **TCP 9000** (`port`): required. Without it nothing connects.
- **UDP 9001** (`port + 1`): optional, for the cursor. Without it the sender falls back to
  sending the cursor over TCP.
- **mDNS, UDP 5353:** how the sender finds the receiver. Windows' built-in mDNS rule normally
  allows it on private networks.

When the receiver first listens, Windows may ask whether to allow it; accepting creates the
rules. Dismissing it may create rules that block the exe, and a block rule overrides any allow
rule. To replace them by hand from an elevated prompt in the receiver's folder (private
networks only):

```
netsh advfirewall firewall delete rule name=all dir=in program="%CD%\od-receiver.exe"
netsh advfirewall firewall add rule name="od-receiver TCP" dir=in action=allow program="%CD%\od-receiver.exe" protocol=TCP localport=9000 profile=private
netsh advfirewall firewall add rule name="od-receiver UDP" dir=in action=allow program="%CD%\od-receiver.exe" protocol=UDP localport=9001 profile=private
```

The receiver never changes firewall settings itself.

## Testing without a Mac

Generate an H.264 Annex B stream (no B-frames, SPS/PPS on every IDR):

```
ffmpeg -f lavfi -i testsrc2=size=1920x1080:rate=60 -t 10 -c:v libx264 -preset ultrafast -tune zerolatency -bf 0 -pix_fmt yuv420p -x264-params repeat-headers=1:keyint=120 -f h264 testdata/test-1080p60.h264
```

Then, with the receiver running:

```
cargo run --bin fake-sender -- testdata/test-1080p60.h264 auto 60
```

`auto` finds the receiver over Bonjour; `host:port` dials directly. The fake sender sends one
access unit per wire frame with the telemetry prefix, answers `ping`, and jumps to the next IDR
on `kf`. A fourth argument starts at that access unit (a non-IDR simulates joining mid-GOP).
`--no-welcome` makes the receiver treat it as pv 1. `--cursor` (before the file) also sends a
`cursorImg` and circles the cursor at 120 Hz over UDP, with reordered and stale datagrams and a
switch to a new UDP flow after 4 s, and prints each `cursorAck`.

`decode-bench` feeds files through the receiver's decode pipeline. `--software` uses the
software path, which is how to check whether a CPU sustains a stream size:

```
cargo run --release --bin decode-bench -- --fps 60 testdata/test-1080p60.h264
cargo run --release --bin decode-bench -- --throughput testdata/test-2304p60.h264
cargo run --release --bin decode-bench -- --software --throughput testdata/test-1080p60.h264
cargo run --release --bin decode-bench -- --dump 100 frame.nv12 testdata/test-1080p60.h264
```

## Measurements

The numbers below were measured by the original author on the code as first submitted
(PR head `23cbfcb`), before it moved to the shared crates and the session owner. Nothing below
has been re-measured since. The adapter fallback, the GPU copy and the software path are
unmeasured. A field report on a hybrid laptop (Intel UHD 620 and NVIDIA MX250, Windows 11),
where the MX250 refused hardware decode, is what the adapter fallback is for; it has not been
re-run on this code.

Machine: RTX 3060 (driver 610.62), i7-12700, Windows 10 19045, release build, primary monitor
1920×1080 at 165 Hz.

### Decode

Microsoft H.264 decoder MFT in low-latency mode with D3D11 output. "GPU complete" is measured by
waiting on a D3D11 event query after each frame (bench only).

| Stream | Pacing | Decoder CPU p50 / p95 | Submit → GPU complete p50 / p95 |
|---|---|---|---|
| 1080p | 60 fps | 0.22 / 0.40 ms | 0.85–0.94 / 1.7–2.6 ms |
| 1080p | 144 fps | 0.18 / 0.43 ms | 0.41 / 0.86 ms |
| 3840×2160 | 60 fps | 0.25 / 0.48 ms | 0.47 / 0.83 ms |
| 4096×2304 | 60 fps | 0.25 / 0.43 ms | 0.53 / 0.75 ms |

- Every access unit produced its picture within the same `ProcessInput`/`ProcessOutput` call,
  so the MFT added no frames of reordering delay.
- Sustained rate without pacing: 632 fps at 1080p, 212 fps at 3840×2160, 191 fps at 4096×2304.
- Fed faster than real time, the MFT throttled itself: about 10 frames, then a ~14 ms stall in
  line with the 15.6 ms timer tick. With live pacing this did not happen, so the receiver leaves
  the timer resolution alone.
- The first frame after connect or a resolution change cost 18–25 ms (decoder creation
  1.5–5 ms, the rest the first IDR).
- Decoded output was bit-exact with ffmpeg's software decoder (frame 100 of the 1080p test
  stream).

### Presentation

fake-sender over loopback at 60 fps, 1080p, overlay off.

- [PresentMon](https://github.com/GameTechDev/PresentMon) 2.6.0 over 10 s: all 597 presents
  `Hardware: Independent Flip`, `AllowsTearing=1`, `SyncInterval=0`.
- Present call (draw + `Present`, CPU): p50 0.07 ms, p95 0.13 ms; about 0.3 ms with the F2
  overlay on.
- Sender capture → `Present` returned: p50 0.8–1.2 ms, p95 1.2–1.5 ms. Network (send → socket
  read): 0.5–0.7 ms.
- `Present` → displayed (PresentMon `MsUntilDisplayed`) depended on the NVIDIA power setting:

  | Power management mode | GPU clocks while streaming | p50 | p95 |
  |---|---|---|---|
  | Default (Normal) | P8, about 250 MHz core and 405 MHz memory | 7.5 ms | 8.6 ms |
  | Prefer maximum performance | P0, 1852 MHz core and 7501 MHz memory | 1.8 ms | 1.9 ms |

  At this light load the default setting dropped the RTX 3060 to P8 after about 2 s, where the
  fullscreen NV12 → RGB draw alone took 1.7 ms. NVIDIA Control Panel → Manage 3D settings →
  Program Settings → `od-receiver.exe` → Power management mode → Prefer maximum performance
  avoids that. The receiver does not change driver settings itself.
- Rendered output was pixel-exact against a BT.709 limited-range conversion of the decoder's
  NV12.

### Cursor and input

- fake-sender `--cursor` (120 Hz cursor over UDP plus 60 fps 1080p video over TCP): one
  `cursorAck` per UDP flow; video e2e p50 0.8–1.1 ms, p95 1.3–1.6 ms (without cursor traffic:
  p50 0.7 ms, p95 1.1–1.2 ms).
- Injected input (`SendInput`, `InjectSyntheticPointerInput`): a mouse drag corner to corner
  arrived as `began` (0,0) … `ended` near (1,1); one wheel notch as `scroll dy +48`; pen tilt
  X 45° as altitude π/4, azimuth 0; pressure 512/1024 as 0.5; with a pv 1 sender the pen
  arrived as `touch`. UI event → sender socket read was within ±0.4 ms of zero on loopback,
  below the error of the clock offset.

## Behaviour where the spec leaves room

- **Frames.** The shared deframer closes the connection on a frame over 64 MiB or a
  zero-length frame.
- **Deprecated `hello.pixelsWide/High/scale`.** Sent as the monitor's physical pixels and DPI
  scale. `panel` carries the same; `panel.pointsWide/High` is omitted because Windows has no
  Mac-style "looks like" resolution.
- **Re-`hello`.** On a change of the monitor's size, position, refresh rate or DPI scale, and
  when decoding moves to or from the software path. In portrait, `maxEncodeWide/High` are
  swapped (§6.5).
- **Decode queue.** Up to 3 frames wait for the decoder (every P-frame is a reference, so a
  dropped one corrupts the picture until the next IDR). A full queue or a gap drops frames until
  the next IDR.
- **Keyframe requests.** Through the shared session's limiter (at most one per 300 ms): at
  once when the decoder loses the picture or the queue drops a frame (unless an IDR fits in
  after the drop within the same read), then every second until a picture decoded after the
  loss is on screen. After connect the first request waits 500 ms for the sender's own IDR.
  Each queued frame pushes the next request out.
- **Colour.** BT.709 limited range; the SPS VUI is not read. A BT.601 stream (for example
  ffmpeg's `testsrc2`) shows slightly shifted colours.
- **`updateRequired`.** The sender may keep streaming (§6.2); the receiver stops showing it and
  sends no input. The message is the sender's when its `target` is `"windows"`, otherwise a
  Windows-specific text.
- **Cursor datagrams.** Accepted only from the live TCP sender's IP, and only on a connection
  that was offered `cursorPort`. A connection's first UDP flow is taken and acked; a flow it
  moved away from stays ignored. A datagram without `s` is dropped (§6.3). When a sender that
  was offered the port leaves before any of its datagrams arrived, connections from its host
  are not offered the port for 5 s: a late datagram of it could not be told from theirs, as the
  wire has no session token.
- **Cursor and sprite.** Hidden and forgotten when a new sender takes over, until it sends
  `cursor` and `cursorImg`. A sprite that is empty, over 32 KiB of base64, over 1024×1024 or not
  a decodable image is rejected (no cursor until a valid one). The Windows pointer is hidden
  over the video, even while the sender's cursor is hidden, so a local mouse over the picture
  shows no pointer until it leaves it.
- **Input.** Normalized to the video, not the screen. The left mouse button and the primary
  touch contact send `touch`; the mouse and each touch pointer are tracked by id, and a contact
  that ends always sends `ended` or `cancelled`. A contact that began on the video and moves
  off it is clamped to its edge. The wheel sends `scroll` (one notch is 48
  window pixels, scaled to video pixels). A pen sends `pencil` and `proximity`, and `touch`
  instead to a sender below pv 3, decided per stroke. The Linux sender drops `pencil` for now. A press that begins in the letterbox bars
  is ignored until it ends. Input `t` is stamped when the window handles the event and omitted
  until the clock offset is known.
- **`stats` fields** (none are normative): `transport` is always `"wifi"`, as on the Linux
  receiver; `fps` frames presented per second; `mbps` video payload; `dec50` decoder CPU time;
  `ph50`/`ph95` draw + `Present`; `e2e50`/`e2e95` sender capture → `Present` once the clock
  offset is known; `rtt` the minimum ping RTT; `stalls` decoded frames replaced before they were
  shown; `kf` and `drops` since the connection started.
- **Bonjour.** Loopback addresses are not advertised, so a sender never dials its own `::1`.
  The listener is dual-stack.
