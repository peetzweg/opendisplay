# OpenDisplay at 120 Hz (local fork)

Branch `hz120` of peetzweg/opendisplay, uncommitted. Upstream 1.30.3 streams at
a fixed 60 fps; this fork streams at the receiver panel's rate, up to 120.

## What changed

- **Mac** (`Mac/StreamConfiguration.swift`, `Mac/VirtualDisplay.swift`, `Mac/MacSender.swift`)
  - Stream rate: the receiver panel's rate, up to 120. A receiver that does not report one stays at 60.
  - Virtual display: created at that rate, so macOS lists it at 120.00 Hz.
  - ScreenCaptureKit: captures at twice that rate.
  - Encoder, at every rate: three frames in flight, and low-latency rate control off. With upstream's
    one frame and low-latency on, this Mac could not hold even 60 fps.
- **iPad** (`iOS/OpenSidecarPhoneApp.swift`)
  - HEVC: offered up to the panel's rate instead of 60.
  - Panel rate: upstream PR #531 (`iOS/PanelRateHold.swift`) holds the panel at 120 Hz while the picture moves.
  - Logging: a probe logs the rate iOS grants the panel.
  - Install: own name and bundle ID ("OpenDisplay 120"), so it installs next to the App Store app.

## Touch and Apple Pencil

**Touch** is upstream PR #420, applied as a diff (Android parts and the
actions button left out), plus rotate:

- One-finger drag scrolls, with trackpad phases and momentum. Hold still
  ~0.5 s, then drag, to select or move windows. Turn it off with iPad app →
  Settings → Touch → **One-finger drag scrolls**, and one finger moves and
  drags the pointer instead.
- Tap clicks; double tap double-clicks.
- Hold and lift, or a two-finger tap, right-clicks.
- Pinch zooms, as the trackpad magnify gesture.
- Two-finger rotate is the trackpad rotate gesture (new). It ignores the
  first 10° of turn, so a pinch doesn't rotate.
- PR #420's floating Mac actions button (Mission Control, App Exposé, …) was
  removed from the iPad app on request; the Mac still handles `gesture` messages.

**Apple Pencil** (pressure, tilt and hover were already there):

- **Squeeze switches modes** (Apple Pencil Pro, new). "Pencil: Scroll" or
  "Pencil: Draw" shows for a moment on the iPad.
  - Scroll mode: the Pencil follows the finger rules. Drag scrolls with
    momentum, tap clicks, hold still then drag selects, and resting fingers
    are ignored.
  - Draw mode: the Pencil is a tablet pen with pressure and tilt.
  - A touch keeps the mode it started in. iPad app → Settings → Apple Pencil →
    **Start in Scroll mode** picks the mode at connect (default: Draw).
- **Double-tap toggles the eraser** (new). Mac apps see the pen turned over to
  its eraser end, through tablet proximity. A pink "Eraser" label shows on the
  iPad while it is active. A flip never happens mid-stroke.
- Two-finger scroll, pinch, rotate and two-finger tap now count fingers only,
  so a palm beside the Pencil can't start one.
- Barrel roll from Apple Pencil Pro is sent as tablet rotation, 0–360° (new).
- Pressure now spans the Pencil's whole range. It used to saturate at about a
  quarter of it, because `force` was clamped at 1.0 out of ~4.17.

The wire additions are additive at pv 3: `rotate`, and `tool` on pencil and
proximity messages. A Mac without them never receives them (`welcome.input`).
See PROTOCOL.md.

**Testing** (`tools/hz120/input-e2e/`, failure modes and plan in `PLAN.md`):

- **`run-e2e.sh`** pretends to be the iPad, sends 12 scripted steps through the
  real Mac app, and checks the `NSEvent`s a window on that display receives.
  On 2026-12-02 all 12 passed (`runs/20261202-120032/report.txt`).
  - Step 12 was added after the hand test found negative barrel roll
    arriving as ~1020°. It failed on the unfixed app
    (`runs/20261202-115923`) and passes on the fixed one.
  - Don't touch the Mac's mouse during a run: the pointer handoff moves the
    pointer back, and gestures then land elsewhere.
- **`run-hand-test.sh`** puts the same recorder on the iPad's display with a
  checklist. Press Esc when done.
  - On 2026-12-02 (`runs/20261202-115407-hand`) it recorded taps, a
    double-click, right-click, scroll with momentum, pinch, rotate, Pencil
    hover, pressure up to 0.79, tilt up to 0.67, barrel roll, and the eraser
    toggling both ways.
  - The user confirmed both right-click methods and pointer-drag mode by hand.
- **Pencil Scroll mode** is iPad-side only; the Mac receives ordinary `touch`
  and `scroll` messages, which steps 1–4 cover. The user confirmed it by hand
  on 2026-12-02: scrolling, coasting, tap, hold-to-select, palm ignored, and
  switching back to Draw. The iPad's log of the switches is in
  `runs/20261202-121200-pencil-scroll-hand/`: one switch per squeeze, and the
  double-tap separate.

**Not tested:** Pencil palm rejection specifically, the actions button's
system actions, and pinch or rotate inside real apps. The recorder only shows
that macOS delivered the gesture events.

## Real touch in Chrome (touch passthrough)

On their own, Mac apps only ever get mouse, scroll and trackpad-gesture
events from the iPad. A web page's mobile gesture code (touch events) never
runs, which is what the staging 3D viewer showed. Passthrough fixes that in
Chrome:

1. **Start the browser.** Start Chrome with
   `tools/hz120/touch-passthrough/chrome-touch.sh [url]`. It is a separate
   "OpenDisplay Touch" profile with the DevTools port on 127.0.0.1:9222
   (Chrome 136+ refuses the port on your normal profile). While it runs, any
   program on this Mac can drive that profile, so keep personal accounts out
   of it.
2. **Put the tab on the iPad.** Move the window onto the iPad's display.
   **Reload the tab once** after the Mac app connects, so the page sees a
   touch device.
3. **Touch it.** On the iPad, a gesture whose first finger lands on that tab
   goes to the page as real, trusted touch events: every finger, as on a
   tablet. Anywhere else, touch works as before. The Pencil keeps its own
   modes.

How it works: `Mac/ChromeTouchBridge.swift`, plus the `touchRegions` and
`touches` wire messages (PROTOCOL.md, `touch-passthrough/PLAN.md`). To turn it
off: `defaults write com.peetzweg.opensidecar.mac.debug touchPassthrough
-bool false`.

**Tested:**

- **Scripted** (`touch-passthrough/run-passthrough-e2e.sh`): 8 steps, all
  passing through the real Mac app on 2026-12-02
  (`runs/20261202-123658/report.txt`).
  - Taps and the 4 corners land within 0.1 CSS px; the display sits at
    negative x.
  - Drag, pinch and pan pass, and so does one finger lifting while the other
    keeps moving.
  - Hold and cancel pass.
- **Negative run** (`--legacy`): the same gestures with the bridge off fail
  every touch check, because the page sees only a mouse
  (`runs/20261202-123809-legacy`).
- **By hand:** on the staging 3D viewer it behaved like mobile (drag, pinch,
  pan, tap, double tap and hold), including at 125% zoom
  (`runs/20261202-131242-staging-hand`).

**Limits (v1):**

- Chrome only; Safari and Ladybird can't take injected touches.
- Only the frontmost debug-Chrome window's visible tab is covered.
- The viewport is assumed to sit at the window's bottom-left. DevTools docked
  bottom or left, or a left side panel, would offset touches.
- Not tried: a window covering part of Chrome (the code excludes those
  areas).

## Behaving like a plugged-in monitor

A true cable monitor isn't possible: the iPad's USB-C port can't take video
in. macOS already treats the iPad as an ordinary external display: its own
ID, arrangement, menu bar, Dock, Spaces, 120 Hz and resolution modes. On
2026-12-02 three gaps were closed or measured:

- **Opens at login.** Run `tools/hz120/login-item.sh on`, or `off` or
  `status`. It uses macOS's own login items, so it shows in System Settings →
  General → Login Items; the app then reconnects when the iPad app opens.
  The iPad side still needs OpenDisplay 120 open: iOS can't launch an app
  when a cable is plugged in. Guided Access can keep it pinned.
- **Real physical size.** The iPad announces its panel size in its hello, and
  macOS now lists the display as 233 × 160 mm instead of a fixed 208 × 96.
  The size is only used where macOS accepts it: landscape, at least 166 mm
  wide, 160 cm² and 147 ppi (see `VirtualCanvasSizing`). Portrait and phones
  keep the fixed sizes.
- **P3 colour: on by default, through the Metal renderer** (the default since
  2026-12-02; iPad app → Settings → Display → **Metal renderer (P3 colour)**
  turns it off). On a P3 iPad the app announces `p3Video`, and the Mac makes
  the display, capture and stream Display P3. The Metal layer shows
  it like iPad Safari does: P3 red, green and blue, sRGB colours and greys all
  within 1–2 levels of the iPad's own rendering
  (`tools/hz120/colour/results/20261202-p3-metal-verdict/`).

  | Patch | iPad native (Safari) | OpenDisplay, Metal P3 |
  |---|---|---|
  | P3 red | 255, 42, 23 | 255, 42, 24 |
  | P3 green | 109, 255, 65 | 109, 255, 65 |
  | P3 blue | 0, 0, 255 | 1, 0, 255 |
  | sRGB red | 234, 51, 35 | 235, 50, 34 |
  | greys | exact | within 2 |

  - **How the Metal layer gets wide colour.** It draws into a `bgr10_xr`
    (extended-range sRGB) layer with `wantsExtendedDynamicRangeContent` on,
    and the shader converts P3 to extended sRGB.
  - **What did not work.** iOS ignored the layer's Display P3 colour-space tag
    on 8-bit and float layers, and clamped extended values without the
    opt-in, so P3 red showed as sRGB red.
  - **Performance at 120 Hz over USB, back to back** (`results/`
    `metal-p3-120` and `videolayer-120`):
    - Metal with P3: 111 fps, e2e 12 ms median, capture-to-glass 25–30 ms
      median.
    - Video layer: 109.5 fps, 11 ms.
    - The panel ran at 120 Hz in both.
  - **Video layer stays sRGB.** It treats an untagged stream as sRGB and
    clips a tagged one, so with the Metal renderer off the iPad asks for
    nothing and keeps the exact sRGB stream.
  - **Switching renderer mid-session.** The iPad drops the session and the Mac
    rebuilds the display with the new colours on reconnect.

  `tools/hz120/colour/run-colour-check.sh` draws known greys and colours on
  the iPad's display, screenshots the iPad with `devicectl` and compares the
  pixels. `native-reference.html`, opened in iPad Safari, gives the iPad's
  own rendering to compare against. The video-layer measurements that led
  here:

  | Variant | Greys | Everyday sRGB colours | P3 colours |
  |---|---|---|---|
  | **Default: generic display, untagged stream** | **exact (±1)** | **exact (±1)** | clipped to sRGB |
  | P3 display, untagged | exact | duller (sRGB red shows as 234, 51, 33) | clipped |
  | P3 display, P3 primaries tag | exact | — | clipped (234, 51, 35) |
  | P3 display, P3 + sRGB-curve tags | midtones lifted by up to 11 (washed out) | — | clipped |

  Dev settings for re-measuring: `p3Display` forces a P3 display for any P3
  receiver, and `p3Tags` (none, primaries or full) sets the stream tags.

## Everyday use

- **Mac app**: `./run.sh` starts the Debug build ("OpenDisplay Dev", in
  `build/Build/Products/Debug/`). It is not in /Applications and does not start
  at login. Sparkle update checks are off for it; do not accept an update in
  it, which would replace it with stock 60 fps OpenDisplay.
- **iPad app**: open **OpenDisplay 120**, not the App Store OpenDisplay (that
  one still asks for 60).
- **Every 7 days** (free Apple ID signing expires): with the iPad unlocked and
  plugged in, run `tools/hz120/install-ipad.sh`.
- **60 fps instead of 120**:
  `defaults write com.peetzweg.opensidecar.mac.debug maxFps -int 60`, then
  restart the Mac app. It holds a full 60 fps with the new encoder settings.
  `defaults delete … maxFps` undoes it.
- **After a Mac change**: `xcodebuild -project OpenSidecar.xcodeproj -scheme
  OpenSidecarMac -configuration Debug -derivedDataPath build build`, then `./run.sh`.

## Sound and brightness on the iPad

**Sound.** Install the "iPad (OpenDisplay)" audio device once
(`tools/audio-driver/install.sh`, admin password; see its README). Then choose
it as the Mac's output.
- **What happens:** whatever plays to it goes to the iPad over its own
  connection (PROTOCOL.md 6.8).
- **Volume:** the Mac's volume keys and slider set the level, with macOS's
  own overlay. The iPad's volume buttons set the iPad's level on top.
- **When it runs:** OpenDisplay reads the device only while another app plays
  to it (macOS 14.2+ per-process state), so it costs nothing when quiet.
- **Permission:** the first time, macOS asks for "microphone" permission,
  because reading the device's loopback counts as audio input.

**Brightness.** With the pointer on the iPad's display, the Mac's brightness
keys change the iPad's brightness, in steps of 1/16, or 1/64 with
Option+Shift. Elsewhere the keys work as always. Changes made on the iPad
(Control Center) are reported back.

**What doesn't work:**
- **macOS's own brightness slider** (Control Center, System Settings →
  Displays) can't control the iPad. macOS reports the virtual display as not
  adjustable (`DisplayServicesCanChangeBrightness` false; reading it fails
  with 1000), and `CGVirtualDisplay` has no brightness or HDR property to
  declare.
- **The overlay's level stays empty.** macOS's brightness overlay appears on
  the iPad's display, because on macOS 26 and later apps can show it but not
  fill in the level (MonitorControl has the same limitation).

**Tested 2026-12-03** (Wi-Fi session, iPad Pro 11" M5, macOS 27.2):
- **The driver loaded** with its ad-hoc signature: `system_profiler` lists
  "iPad (OpenDisplay)", 2 in / 2 out, 48 kHz, Virtual.
- **Sound played on the iPad.** The Mac sent about 200 blocks a second (real
  time) with none dropped.
- **First glitches, three causes:**
  1. **Network bursts.** About 20 underruns and trims per 5 s while the
     Wi-Fi spiked (video `e2e95` reached 0.4–0.6 s). Fixed: the jitter buffer
     is now 80/160 ms on Wi-Fi and stays 40/80 ms on the cable.
  2. **Uncounted clicks.** The render callback played silence whenever it
     couldn't take the buffer's lock at once. Fixed: blocks are converted
     outside the lock, and the callback waits for a short copy.
  3. **A 40 ms rebuffer after each underrun.** This lengthened every
     dropout.
- **After the fixes:** 0 underruns and 0 trims per window, about 80 ms
  queued, and 0 short silent gaps in the Mac's loopback read. The new
  `short silent gaps` counter is in the Mac's 5 s `audio:` line.
- **Brightness keys:** on the iPad's display they stepped it 0.94 → 0.89 →
  0.84. Each press was logged on the Mac (`brightness keys: down at (x,y) on
  iPad display N`) and applied on the iPad
  (`brightness: set 0.89 from the Mac`).

## Wi-Fi

USB is the way to get 120 Hz. Wi-Fi has the frame rate but not the latency.

The main problem is the Mac's radio, not the app. AWDL is Apple's peer-to-peer
Wi-Fi, used by AirDrop, Universal Control, Sidecar, Handoff and AirPlay. While it
is active, the radio leaves the router's channel about twice a second, for up
to ~90 ms each time.

| Measured 2026-12-02 (ping to the router, 100 × 0.1 s) | p95 | max |
|---|---|---|
| AirDrop "Everyone" | 54 ms | 86 ms |
| AirDrop "Contacts Only", OpenDisplay quit, Xcode open | 172 ms | 378 ms |
| … Xcode quit | 20–89 ms | 90–125 ms |
| AWDL off (`sudo ifconfig awdl0 down`) | 4.3 ms | 5.3 ms |

- macOS turned AWDL back on by itself within ~36 s.
- AirDrop was switched from Everyone to Contacts Only on 2026-12-02 for this.
  Revert in Control Center → AirDrop.
- With AWDL off, the Wi-Fi stream's 95th-percentile latency fell from ~90 ms to
  ~60 ms, and the median from 26 to 15 ms. That is still above USB (14–25 ms), so
  something besides AWDL remains. Not yet found.

## Measuring

`tools/hz120/measure.sh <label> [seconds] [key=value ...]` restarts the Mac app
with the given dev settings and shows a moving test pattern. It then writes
`tools/hz120/results/<time>-<label>.txt`, which records:

- the stream the Mac chose;
- the rate macOS lists for the display;
- what the iPad received;
- the iPad panel's refresh rate.

It always puts everything back to normal afterwards, even when a run fails.
Keep the iPad still in one orientation while it runs.

Results on 2026-12-02 (iPad Pro 11" M5, MacBook Pro M4 Pro, Best quality,
landscape, patched iPad app):

| Run | Link | fps received | e2e p50 / p95 | iPad panel |
|---|---|---|---|---|
| `e2e-patched-ipad` (10:57) | USB | 117.5 | 12.5 / 14–25 ms | 120.0 Hz |
| `current-defaults-120` (11:04) | USB | 106 | 18 ms / – | 120.0 Hz |
| `stock-encoder-120` (11:05): upstream encoder settings | USB | 44.5 | 21 ms / – | 120.0 Hz |
| `baseline-60` (11:05): everything as upstream | USB | 35 | 22.5 ms / – | 120.0 Hz |
| `wifi-airdrop-contacts-120` (11:15) | Wi-Fi, AWDL on | 96 | 26 / 90–98 ms | 120.0 Hz |
| `wifi-awdl-down-120` (11:27): AWDL came back mid-run | Wi-Fi | 97 | 26 / 82–95 ms (one 209) | 120.0 Hz |
| Live log, AWDL down for 36 s (11:29) | Wi-Fi | 95 | 15 / 58–66 ms (one 188 as AWDL returned) | – |
| `wifi-airdrop-contacts-60` (11:16): upstream encoder settings | Wi-Fi, AWDL on | 34 | 27 / ~86 ms | 120.0 Hz |
| `wifi-60-defaults` (11:32): current build, `maxFps=60` | Wi-Fi, AWDL on | 60 | 22.5 / – | 120.0 Hz |

- "fps received" counts frames arriving at the iPad, not frames shown.
- "e2e" is capture on the Mac to display on the iPad.
- Encode time drifted between 9 and 20 ms across the session, which moves rows
  taken at different times.

**Warning: never stream incompressible content at high bitrates.** Full-screen
TV static at an encoder bitrate of 500 Mbps or more kernel-panicked this Mac
three times on 2026-12-02 (M4 Pro, macOS 27.2). Every panic was the same DART
fault in the hardware video encoder: `dart-ave1 … PTE invalid exception on
write`. The static test pattern was removed; `results/usb-static-panic/` keeps
those runs and a note. `measure.sh` now passes its settings as launch arguments
instead of saving them. That matters because OpenDisplay Dev opens at login: a
saved test setting survived one panic and restarted the stream that caused it.

The fix:
- `VideoEncoder.maximumBitrate` (72 Mbps) caps every bitrate the encoder gets.
  The app can no longer ask for what crashed the Mac.
- Each `PHONE-STATS` line ends with the window's largest coded frame
  (`maxFrame=…KB (…% of raw)`). Normal use, 229 windows over 26 minutes on
  2026-12-02: median 126 KB, largest 758 KB (12.8% of raw).

**`DataRateLimits` is not a per-frame cap.** This Mac's hardware HEVC encoder
accepts `kVTCompressionPropertyKey_DataRateLimits` and reads it back, but it
doesn't hold a single frame under it. With [64 KB, 1/120 s] set and read back,
normal desktop use still produced frames of 77, 106, 156 and 218 KB. Some came
after idle and some at 30–58 fps. Nothing was skipped. The results are
consistent with a rate limit (64 KB per 1/120 s is about 63 Mbps, above the
18 Mbps average), so the cap was removed. Reports:
`results/20261202-152222-cap-test1-64k.txt` (test pattern; its frames never
reached the cap) and `results/20261202-152425-cap-test2-desktop-64k.txt`. No
setting found so far bounds a single frame, and noisy content right after idle
is unmeasured.

**`.frameDropped` can't tell a skip from a failure.** On macOS 27.2, an H.264
session above its level's pixel rate (#271) answers every frame with no error,
no frame and `.frameDropped` set. A frame skipped to meet a limit gets the same
answer. So "no frame" has to keep counting toward the 30-in-a-row give-up. If a
size limit ever makes the encoder skip frames, tell the two apart some other
way, for example by whether the session has ever produced a frame, and check
the rule against `testASessionThatDropsEveryFrameSilently…`.

### Where the time goes (USB 3 cable, 2026-12-02)

`tools/hz120/overhead-probe.sh` runs `measure.sh` with the normal test pattern
for three iPad display settings. The iPad app (Metal renderer) logs a
`present timing` breakdown every 5 s.

Capture to glass was 35 ms p50 at about 115 fps (`present-10bit-3`, 14:31). It
breaks down like this:

- **Capture to sent (Mac, HEVC):** 15.5 ms, falling to 9–10 ms at about 105 fps.
  At full rate, frames queue behind the encoder.
- **USB transfer:** about 2.5 ms for normal 5 KB frames. The link is 10 Gb/s.
  With static it carried 490 Mbps, but that was the encoder's setting, not a
  measured ceiling.
- **iPad decode:** 1 ms.
- **iPad display, handoff to glass:** 15–16.6 ms p50, which is two 120 Hz
  refreshes in iPadOS's compositor. The queue hop and the wait for a drawable
  were under 1 ms.

The display variants compared like this:

| Variant | Handoff to glass p50 | Capture to glass p50 |
|---|---|---|
| 10-bit extended range, 3 drawables (as shipped, P3) | 15–16.6 ms | 35 ms |
| 8-bit layer (`-metal8bit YES`) | 16.6 ms | 39 ms |
| 2 drawables (`-metalDrawables 2`) | 16.7 ms, plus a 16.6 ms drawable wait | 61.5 ms |

The 10-bit P3 layer costs no latency. Two drawables are far worse.

In a standalone test on this Mac, hardware ProRes encoded a 2420×1668 frame in
about 3 ms, against 15 ms for HEVC with the app's settings. ProRes frames were
0.35–2.5 MB instead of about 6 KB. That test was not run inside the app.

### Pencil to glass

`tools/hz120/pencil-probe.sh [synthetic|real] [seconds] [mac-key=value ...]`
times how long a Pencil sample takes to reach the iPad's glass, through the
Mac and back. The contract is in `Shared/PencilProbe.swift`.

- **What runs.** The Mac (`-pencilProbe YES`) covers the iPad display with a
  white canvas (`Mac/PencilProbeWindow.swift`). The canvas draws each stroke
  and a barcode of the newest sample's id across the middle of the screen. The
  iPad (`-pencilProbe synthetic` or `real`) tags every Pencil sample it sends.
  The Mac puts the tag in the injected event's `eventSourceUserData`.
- **What's measured.** The iPad reads the barcode from every decoded frame
  (`Shared/PencilProbeTracker.swift`). When the frame reaches the glass, every
  sample up to the id shown is credited with *sent → on glass*. Samples whose
  own frame was skipped are credited to the next frame shown, so they still
  count. Both ends of the headline number are on the iPad's clock.
- **What's excluded.** The Pencil's own digitiser and UIKit's delivery before
  the app gets the sample. Apple doesn't expose either. `penCap50` (sent → Mac
  encoder submit) uses the ping clock offset, so treat it as approximate.
- **Synthetic mode** draws circles at 240 samples a second
  (`iOS/PencilProbeGenerator.swift`). The iPad generates only while it can read
  the canvas's barcode on the stream. The Mac drops synthetic samples unless
  its canvas is on screen, so neither end can draw into a real app.
- **Real mode** generates nothing. You draw with the Pencil during the sample
  window, anywhere except the barcode row.
- **Validity.** Check these in the report:
  - the summary's `pencil probe validity` line;
  - in the Mac section, the canvas's `events N tagged M` must have N = M. That
    shows the tag survives into the app's events (the first event also logs
    "tag arrived"). The canvas sees fewer events than were injected, because
    AppKit coalesces drags. That's normal for any Mac app, and the iPad
    credits the skipped samples to the next frame;
  - `penViol`: frames where pen-to-glass came out shorter than capture-to-glass
    for the same frame, which should be 0.

**Baseline, 2026-12-02 19:22** (`results/20261202-192245-pencil-synthetic.txt`,
USB 3 cable, HEVC 18 Mbps, 120 Hz, the shipped settings):

- **Accounting:** 5684 samples sent, 5682 credited, 0 lost, 0 unreadable
  frames, 0 violations. The canvas saw 3024 events, all tagged; 7140 tagged
  events were injected.
- **Sent to glass, per sample:** p50 59 ms. In the last two windows, p95 was
  67.5 ms and the max 68–76 ms. The fastest sample took 34 ms.
- **Outliers, likely from the probe itself:** the first two windows had p95
  0.9–1.5 s and a max of 1.7 s, and the third had p95 159 ms. In the worst
  window:
  - the Mac injected 1371 tagged events in 5 s, while the generator makes
    about 964;
  - the canvas saw only 265 drags, against about 477 in the other windows.

  That fits a real Pencil hovering near the iPad during the run. Real samples
  were tagged too, and a `hover` while the pen is down makes the Mac post a
  mouse-up. The rest of the synthetic stroke then went out as plain pointer
  moves, which the canvas ignores, so those samples were credited a stroke
  later. Since then:
  - the iPad keeps real Pencil input off the wire during synthetic runs and
    counts it as `penRealDropped`;
  - the Mac logs per-window counts;
  - the summary flags a window that sent more than the generator can make.

  Not yet confirmed by a rerun.
- **Refresh grid:** every value lands on the 120 Hz refresh grid (34.2, 42.5,
  50.9, 59.2, 67.5, 75.9 ms). A median can move only in 8.33 ms steps.
  Settings are compared by `penMean` and the refresh histogram (`penBins`),
  added after this run.

**Encoder settings compared, 2026-12-02 19:32–19:35.** Synthetic, 30 s each,
with the real Pencil ignored and the per-window Mac counts:

| Run | Newest sample per frame (`penNew50`) | Per sample p50 / mean | Share of samples in 5 / 6 / 7 / 8 refreshes | `enc50` | `ph50` | Frames/s |
|---|---|---|---|---|---|---|
| Shipped settings (`193225`) | 50.9 ms | 51 / 55.6 ms | 14 / 41 / 33 / 6 % | 18 ms | 37 ms | 97 |
| `maxPendingEncodes=2` (`193349`) | 50.9 ms | 51 / 54.0 ms | 12 / 42 / 35 / 5 % | 15 ms | 32 ms | 96 |
| `lowlatency=YES` (`193448`) | 76 ms | 84 / 91 ms | mostly 9–12 | 47 ms | 63 ms | 57 |

- **`maxPendingEncodes=2`:** no detectable change on the glass. The encoder
  side (`ph50`) was about 5 ms faster. More captures were skipped as busy
  (median 47 per window against 6). One guess is that new input then waited
  for a later capture. `penCap50` was 14.9, 13.1 and 16.5 ms across single
  runs, which is within run-to-run noise, so that guess is unproven.
- **`lowlatency=YES`:** low-latency rate control on this Mac's HEVC encoder
  runs at about 17 ms per frame and caps the stream near 58 fps. It costs
  about 25 ms. Frames stayed tiny (largest 2 KB). Not worth keeping.
- **Neither HEVC setting helps.** The encoder's 15–18 ms is now the largest
  piece the Mac controls; ProRes is the remaining way to cut it.
- **One stall episode per run, about 20 s after launch:** each run had a 5 s
  window where the canvas received only 230–340 drags instead of about 480,
  with the same number injected. Those windows had p95 150–450 ms. The
  windows ended at 19:32:47.8, 19:34:11.3 and 19:35:09.9, which is 17–22 s
  after each run started; two runs also had an earlier, smaller one.
  - Neither the Mac log nor the iPad log has a line at those times.
  - The episodes push up `penMean` and the histogram's tail: 7.07 against
    6.77 refreshes is tail, not core.
  - Next runs sample 60–90 s to see whether it recurs. If it doesn't,
    comparisons should skip the first 25 s. If it does, log inject-to-canvas
    delay per tag on the Mac to place it.
- **Where it goes,** for the newest sample in each frame:
  - **Sent to Mac encoder submit:** about 15 ms (`penCap50`, approximate). It
    covers:
    - USB input;
    - the injected event;
    - AppKit and the canvas drawing;
    - macOS compositing;
    - ScreenCaptureKit.
  - **Encoder submit to glass:** 32–37 ms (`ph50`). That's:
    - encode, 15–18 ms (`enc50`);
    - USB, about 2 ms;
    - decode, 1 ms;
    - iPad display, 12–15 ms from commit to glass.
  - **Residual:** about 10 ms (the per-sample median minus the two parts above,
    which are per-frame medians). This is mostly samples waiting for the next
    frame that shows them. From the next run, `penNew50` measures the newest
    sample per frame directly.
- **ProRes on the iPad:** hardware decode is available for 422, 422 LT,
  422 Proxy and 422 HQ (`VTIsHardwareDecodeSupported`, logged by the probe).
- **Safety gate:** the generator stopped on its own when the Mac app restarted
  without the canvas ("generator paused (no readable canvas)").

### iPad display modes

The iPad renderer (`iOS/MetalVideoRenderer.swift`) can present in three ways,
picked with `-metalPresent` on the iPad:

- **`direct`** (default): draw each frame as it's decoded and present it. This
  measured 12–15 ms from commit to glass, about two 120 Hz refreshes.
- **`displaylink`** (iPadOS 17+): a `CAMetalDisplayLink` on its own thread
  draws the newest frame at each refresh. `-metalFrameLatency 1` (the default)
  or `2` sets how many refreshes ahead it renders.
- **`updatelink`** (iPadOS 18+): a `UIUpdateLink` with
  `wantsImmediatePresentation`, drawing inside the UI transaction.
  `-pencilLowLatency YES` also asks for low-latency Pencil events. The
  synthetic probe can't measure that part, because it bypasses UIKit's touch
  delivery; only a `real` run can.

The `present timing` line gives *arrival → glass*. That number is not tied to
the refresh grid, so it can show gains smaller than 8.3 ms. Run a mode with
`IPAD_ARGS="-metalPresent displaylink" tools/hz120/pencil-probe.sh synthetic 60`.

**Results, 2026-12-02 19:50–19:56** (synthetic probe, 60 s each):

| Mode | Arrival → glass p50 / p95 | Commit → glass p50 | Newest sample per frame | Per-sample mean |
|---|---|---|---|---|
| `direct` (`195013`) | 13 / 17–23 ms | 12.5–14 ms | 51 ms | 55–58 ms |
| `displaylink`, latency 1 (`195135`) | 21 / 24 ms | 16.4 ms | 59.3 ms | 61–66 ms |
| `updatelink`, immediate (`195525`) | 21.5 / 25 ms | 17.3 ms | 59.3 ms | 61–65 ms |

- **Both link modes are a refresh slower.** Each waits for its next callback
  (about 4–5 ms). Neither got commit → glass below two refreshes;
  `wantsImmediatePresentation` didn't shorten it.
- **Keep `direct`.** It is the fastest of the three. Not covered: the system
  video layer (`-metalRenderer NO`, `AVSampleBufferDisplayLayer`), which a
  comment in `StreamReceiver.swift` says reached glass faster. It has no glass
  timestamp, so neither the probe nor `present timing` can measure it yet.
- **Start-up crash, fixed.** The first `updatelink` build crashed at start
  (`EXC_BREAKPOINT`: "UIUpdateLink without associated phase actions can't
  request continuous updates"). The action has to be added before
  `requiresContinuousUpdates` is set. The run after the fix is the one in the
  table. The crashed run's report, which holds no `updatelink` data, is in
  `results/updatelink-crash/` with a note.
- **The stall is a one-off after launch.** In every 60 s run the canvas had
  one 5 s window with about 320 drags instead of about 480, roughly 20 s after
  launch, and it didn't recur.

### USB link test (for ProRes)

`tools/hz120/link-test.sh` sends ProRes-sized frames of filler bytes (0.35, 1
and 2.5 MB) through the app's real connection, framing and receive path, and
times each one until the iPad acknowledges it. No encoder is involved. The
contract is in `Shared/LinkTest.swift`.

For each size it runs two phases:
- **Paced:** 240 frames at 120 a second. It reports send-to-ack p50, p95 and
  max, an approximate one-way time, and how far it fell behind.
- **Burst:** 60 frames back to back. This gives the ceiling in MB/s.

The iPad reads at most 256 KB per receive call today. `-recvChunkKB N` on the
iPad changes that, to test whether bigger reads help.

**Results, 2026-12-02 19:56–19:57** (`195644-link-test-recv256`,
`195713-link-test-recv1024`):

| Frame size | Paced 120/s, send → ack p50 / p95 | Kept up? | Burst ceiling |
|---|---|---|---|
| 0.35 MB | 4.8 / 7.5 ms (6.0 / 9.9 with 1 MB reads) | yes, backlog 2–3 | 168–178 MB/s |
| 1 MB | 5.3 / 7.2 ms (5.1 / 7.7) | yes, backlog 2 | 189–191 MB/s |
| 2.5 MB | 265–270 ms, 50–64 of 240 skipped | no, backlog hit the cap | 200–211 MB/s |

- **The path tops out at about 190–210 MB/s (1.5–1.7 Gbps)** on the 10 Gb/s
  link.
- **The Mac's socket is the slow part.** It took 4.4–4.6 ms to accept each
  1 MB frame, and 1 MB reads on the iPad changed nothing. The limit is likely
  the usbmux path on the Mac (an inference: no profile was taken).
- **What this means for ProRes:**
  - At 120 fps, 0.35 MB and 1 MB frames were shown to keep up. About 1.5 MB is
    the arithmetic limit from the ceiling, but it wasn't measured.
  - A 1 MB frame takes about 5 ms to arrive, against about 2 ms for a few-KB
    HEVC frame.
  - The largest frames in the earlier standalone ProRes test (2.5 MB; profile
    not recorded) don't fit at 120 fps. So ProRes would need a smaller profile
    (Proxy or LT), or a fall-back to HEVC when frames are large.

### ProRes checks before any in-app ProRes

The gain is at most about one refresh. HEVC costs 15–18 ms to encode, about
2 ms of USB and 1 ms of decode. ProRes is about 3 ms to encode, about 5 ms to
send 1 MB, plus an iPad decode that hasn't been measured yet. Two checks come
first, and neither uses the Mac's video-encoder hardware:

1. **Frame size per profile** (`tools/hz120/prores-bench.sh`).
   - **Picture:** a rendered 2420x1668 desktop-like picture with dense text, a
     sidebar, a code block and a smooth photo-like area. It has no noise.
   - **Encoder:** VideoToolbox's software ProRes encoder, chosen by ID
     (`com.apple.videotoolbox.videoencoder.prores-422proxy`, `-422lt`,
     `-422`). The bench exits before encoding if
     `UsingHardwareAcceleratedVideoEncoder` doesn't read back false.
   - **Output:** frame sizes and MB/s at 120 fps, PNG crops of text, code and
     the photo-like area per profile (to judge sharpness by eye), and the
     frames for check 2.
2. **Delivery plus iPad decode** (`FRAMES_DIR=build-prores/frames
   tools/hz120/link-test.sh prores`). The link test sends those real frames at
   120/s. The iPad decodes each one with its hardware decoder, both into the
   renderer's `420v` and into the decoder's own format, and returns the decode
   time in its ack. Nothing is encoded during this run. To pass, transfer plus
   decode should stay under about 8 ms at a profile whose text looks
   acceptable.

The Mac's ProRes hardware is a separate device from the HEVC encoder that
faulted: `AppleProResHW` with `dart-apr0`, against `AppleAVE2` with
`dart-ave1` (read-only `ioreg` check, 2026-12-02). That doesn't prove the
ProRes driver is free of bugs. Encoding in-app with the ProRes hardware would
still need its own explicit go-ahead.

**Results, 2026-12-02 20:18–20:20**

**Check 1, frame size** (`results/20261202-201807-prores-bench/`):

| Profile | Frame size (8 frames) | At 120 fps | Software encode per frame |
|---|---|---|---|
| Proxy | 381 KB | 46 MB/s (365 Mbps) | ~3 ms after the first frame (first 40–160 ms) |
| LT | 819 KB | 98 MB/s (786 Mbps) | 2.7–2.9 ms |
| 422 | 1081 KB | 130 MB/s (1037 Mbps) | 2.9–3.1 ms |

- **Encoder proof.** The planned safety rule was to require the read-back
  `UsingHardwareAcceleratedVideoEncoder == false`. It changed after the first
  attempt: the software encoder doesn't implement that read-back (Apple's
  header: "assumed false by default"), so that attempt stopped before
  encoding anything. The bench therefore also checked IOKit and found no new client on
  `AppleProResHW` or `AppleAVE2Driver` at three points: after the sessions
  were made, after frame 0, and after the last frame. That check does see
  real clients: it lists the streaming app's HEVC client, which belongs to
  `VTEncoderXPCService`, not to the app. It was never shown catching an
  `AppleProResHW` client, because that would have meant using the hardware.
- **Sharpness, measured by pixel difference** against the source crop. The
  crops were decoded with the software decoder and the same IOKit check. A
  scaled-down look at the images made Proxy seem identical; the numbers say
  otherwise:

  | Crop | Proxy | LT | 422 |
  |---|---|---|---|
  | Black text | 27.6 dB, 9.2% of pixels off by >16 (max 107) | 53.7 dB, 0% (max 5) | 61.2 dB, 0% (max 2) |
  | Coloured code | 29.8 dB, 9.5% | 35.6 dB, 2.7% | 35.7 dB, 2.7% |
  | Photo-like | 41.3 dB, 0.4% | 52.4 dB, 0% | 53.7 dB, 0% |

  - **Proxy visibly softens text.** LT is close to lossless on black text.
  - **Coloured text** is about equal in LT and 422. The cause is likely chroma
    subsampling, which HEVC's 4:2:0 also has. That is an inference: HEVC
    wasn't measured the same way.
  - **So LT, not Proxy,** is the candidate.
- **Encode time is CPU time,** most likely spread over several cores. CPU load
  at 120 fps wasn't measured.

**Check 2, delivery plus iPad decode**
(`results/20261202-201849-link-test-prores.txt`), 240 frames per profile at
120/s, no skips, no decode errors:

| Profile | Send → ack p50 / p95 / max | iPad decode → `420v` p50 / p95 | Native p50 |
|---|---|---|---|
| Proxy | 7.2 / 14.2 / 38.4 ms | 2.4 / 2.7 ms | 1.0 ms |
| LT | 9.1 / 11.2 / 27.3 ms | 2.0 / 2.2 ms | 0.7 ms |
| 422 | 7.6 / 16.0 / 25.2 ms | 1.6 / 2.2 ms | 0.6 ms |

- **Send → ack** includes both decodes, which run before the ack.
- **Delivery alone** is therefore about send → ack minus 3 ms: roughly 4–6 ms.
- **Proxy passes the 8 ms bar at the median only.** Delivery of about 4 ms plus
  a 2.4 ms decode is about 6.5 ms. Its p95 send → ack was 14 ms.
- **LT** (busy picture, 819 KB) is about 6 ms of delivery plus a 2 ms decode,
  so about 8 ms, right at the bar. Its p95 send → ack was 11 ms.
- **Decoded format:** the iPad's ProRes decoder natively outputs `sv22`
  (logged by `link test decoder:`). That's 4:2:2, likely 10-bit; the exact
  format is unconfirmed. Converting to the renderer's `420v` costs about 1–1.5
  ms of the decode.

**HEVC on the text canvas, 60 s**
(`results/20261202-201921-pencil-synthetic-pencilProbeBackgroundtext.txt`).
This is the baseline to compare against:

- **Overall:** newest sample per frame 50.9 ms, per-sample mean 54.8 ms,
  `enc50` 15 ms, `ph50` 34 ms. This is the same as on the white canvas. The
  largest frame was the 1005 KB first keyframe.
- **The Mac side, on its own clock** (`pencil probe mac:`, steady windows):

  | Step | p50 |
  |---|---|
  | Inject → canvas event | 2–6.5 ms |
  | Inject → ScreenCaptureKit callback | 13–18 ms |

  The difference between those two medians, about 10–12 ms, is roughly macOS
  compositing and capture after the app has drawn. They are separate
  medians, not a per-tag measurement.
- **SCK `displayTime`:** inject → `displayTime` came out 18–22 ms, *later*
  than the callback. It is probably the refresh the composite is shown on, not
  when capture happened. Don't use it until that is confirmed.

**H.264 instead of HEVC, 60 s on the text canvas**
(`results/20261202-202816-…-failHEVCSessionYES.txt`, `-failHEVCSession YES`):

| Measure | H.264 | HEVC |
|---|---|---|
| Stream rate | 60 fps (the app's own cap at this size) | 120 fps |
| `enc50` | 18 ms | 15 ms |
| Newest sample per frame | 51 ms | 51 ms |
| Per-sample mean | 61.2 ms | 54.8 ms |
| Largest frame | 717 KB (first keyframe) | 1005 KB |

H.264 encodes no faster, and halving the frame rate adds waiting. It's ruled
out.

**Sustained software ProRes, 5 s per run at 120/s from `420v`**
(`results/20261202-203340-prores-bench/`, `prores-bench.sh --sustained 5`):

| Picture / profile | Frames | Encode latency p50 / p95 | Size | CPU (encoder service) |
|---|---|---|---|---|
| busy / Proxy | 590 of 600 (10 skipped at warm-up, max 123 ms) | 3.1 / 6.1 ms | 378 KB | 2.3 cores |
| busy / LT | 600 | 3.6 / 4.1 ms | 820 KB | 2.7 cores |
| busy / 422 | 600 | 3.5 / 4.3 ms | 1101 KB | 3.0 cores |
| plain / Proxy | 600 | 3.2 / 6.0 ms | 80 KB | 1.9 cores |
| plain / LT | 600 | 3.2 / 6.7 ms | 132 KB | 2.0 cores |
| plain / 422 | 600 | 3.0 / 6.6 ms | 166 KB | 2.0 cores |

- **The software encoder keeps up at 120/s,** at about 3–3.5 ms per frame
  once warm.
- **One warm-up stall:** the first of the six runs skipped 10 frames, and its
  slowest frame took 123 ms. That fits the encoder service starting up, but
  it is an inference. Behaviour after an idle gap wasn't tested.
- **It runs in `VTEncoderXPCService`, not the app,** and costs about 2–3 CPU
  cores while frames change. These were 5 s runs with nothing else
  competing, and whether they ran on performance or efficiency cores is
  unknown.
- **Nothing should run while the screen is still.** That follows from capture
  only producing a frame when something changes; it wasn't measured.
- **The CPU figure also counts the streaming app's own encoder service,**
  which was running alongside with the desktop still. Its share wasn't
  measured separately.
- **Frame size follows the content.** A plain page is 80 KB in Proxy and a
  busy one 378 KB, so frames are small for most of a drawing session.
- **The IOKit check found no new media-engine client** at any checkpoint.

**What ProRes would buy.**
- HEVC per frame: about 15 ms encode, about 2 ms delivery and 1 ms decode,
  so about 18 ms.
- ProRes LT per frame: about 3.5 ms encode (software), about 6 ms delivery
  for a busy 820 KB frame (less for plainer content: 132 KB on a plain page),
  and 2 ms decode, so about 9–11.5 ms.
- That is up to about one 120 Hz refresh saved: the newest sample would go
  from about 51 ms to about 42–45 ms at best. Proxy would be a little faster,
  but it softens text. This is a projection from three
  separate measurements, none of them in the app. The 3 ms is the software
  encoder on BGRA input over 8 frames, with nothing else running. The other
  big parts don't change:
  - Mac compositing and capture, about 15 ms;
  - the iPad display, about 13 ms.

The probe is ready for a ProRes stream:
- the barcode reader also handles 10-bit 4:2:0 and 4:2:2, `2vuy` and BGRA;
- `-pencilProbeBackground text` gives the canvas a busy, static text
  background, so a codec that resends whole frames isn't flattered by a white
  canvas;
- the Mac logs `pencil probe mac:` lines, splitting its side into inject → app,
  inject → displayed and inject → captured, all on the Mac's clock.

### In-app ProRes (experimental, Debug builds only)

The contract is `Shared/ProResStream.swift`.

- **The Mac** encodes with `Mac/ProResEncoder.swift`. It only does so when
  launched with `-proresEncoder hw` or `-proresEncoder sw`, *and* when the iPad
  announced `proresLT`. The iPad announces it only on the Metal path, when its
  hardware decodes ProRes LT. `-proresProfile lt|proxy|422` picks the profile;
  LT is the default.
- **`hw`** uses the ProRes engine (`appleproreshw.422lt`). It refuses unless
  `UsingHardwareAcceleratedVideoEncoder` reads back true.
- **`sw`** uses the software encoder, proven by IOKit: no new `AppleProResHW`
  client may appear after prepare or after the first frame.
- **Guards:**
  - frames over 1.2 MB are dropped and counted, and three in a row switch
    back to HEVC rather than freeze the picture;
  - any failure (creation, proof, encode error) switches the session back to
    HEVC for good, starting with a fresh keyframe.
- **The iPad** decodes ProRes into `420v` with its hardware decoder, then
  goes through the same probe, stats and renderer calls as HEVC.
- **Logs:** the Mac logs a `prores:` line every 5 s with frames, encode
  p50/p95, size, drops and errors. `measure.sh` now also reports the CPU used
  by the app and by VideoToolbox's encoder and decoder services over the
  sample window.

Run it, after the user's go-ahead for each encoder:
`tools/hz120/pencil-probe.sh synthetic 60 pencilProbeBackground=text proresEncoder=hw`.
Compare it with the HEVC text-canvas run (`201921`).

**Pass bar,** set before the run:
- `ph50` falls by most of a refresh, from 34 toward 26 ms;
- the refresh histogram shifts one bin to the left.

**Also report:**
- the CPU cost;
- `net↓`;
- the worst sample after each 0.5 s pause between strokes.

**Results, 2026-12-02 20:52–20:55** (synthetic probe, text canvas, 60 s each,
single runs):

| Run | Newest sample per frame | Per-sample mean | `ph50` capture → glass | `e2e50` submit → decoded | `enc50` | Frames/s | iPad drawable wait p50 | CPU (app / encoder service) |
|---|---|---|---|---|---|---|---|---|
| HEVC (`201921`) | 50.9 ms | 54.8 ms | 34 ms | 19 ms | 15 ms | 95 | ~0.1 ms | (not sampled yet) |
| ProRes LT `hw` (`205218`) | 51 ms | 53.3 ms | 32 ms | 11 ms | 3 ms | 116 | 2–4 ms (p95 8.4) | 0.42 / 0.03 cores |
| ProRes LT `sw` (`205415`) | **42.6 ms** | **48.5 ms** | **29 ms** | 9 ms | 2 ms | 88 | 0–8 ms | 0.25 / 1.23 cores |

- **Hardware ProRes worked in the app,** with no crash and no errors. It
  encoded in about 3 ms (p95 3.4 ms) at 816–829 KB a frame, carrying about
  790 Mbps with no network drops.
- **The share of samples in 5 / 6 / 7 / 8 refreshes:**
  - HEVC: 7 / 40 / 42 / 8 %;
  - `hw`: 19 / 44 / 29 / 3 %;
  - `sw`: 27 / 30 / 20 / 13 %.

  Both ProRes runs moved left; `sw` reached one full refresh on its newest
  sample.
- **ProRes saved about 8–10 ms up to the decoded frame** (`e2e50` 19 → 9–11
  ms). On the iPad, much of that was given back:
  - frames waited for a free drawable (2–4 ms, p95 8.4, in `hw` at 116 fps);
  - commit → glass was pinned at two refreshes (16.5–16.8 ms).

  Both point to iPadOS's display queue, which holds about two frames, so a
  frame that arrives sooner mostly waits longer. The `hw` run fed it more
  frames a second than `sw` or HEVC. Single runs, so the `hw`/`sw` gap may be
  frame rate and phase rather than the encoder.
- **The renderer takes the frame first, then waits for a drawable,** so it
  draws a frame that was already stale by the time the wait ended. Taking
  the drawable first and then the newest frame should hand that wait back.
  Not tried yet.
- **The first `hw` attempt** (`results/prores-no-video-view/`, with a note)
  showed nothing on the iPad. ProRes frames carry no parameter sets, so the
  iPad never learned the stream size and never created its video view. Fixed:
  ProRes frames now publish the size.
- **The `sw` run had one stall window** (pen95 384 ms) and a median of 3
  network drops per window.

**With the renderer fix, 2026-12-02 21:00–21:03** (the iPad now takes the
newest frame *after* the drawable wait; `-metalLatestAfterWait NO` restores
the old order). Text canvas, 60 s each:

| Run | Newest sample per frame | Per-sample mean | `ph50` | `e2e50` | 5 / 6 / 7 / 8 refreshes | Drawable wait p50 | CPU (app / encoder service) |
|---|---|---|---|---|---|---|---|
| HEVC (`210009`) | 50.9 ms | 56.5 ms | 33 ms | 18 ms | 8 / 38 / 41 / 10 % | 0 ms | 0.39 / 0.08 cores |
| ProRes LT `hw` (`210124`) | **42.6–42.7 ms** after 0:20 (51 before) | **46.9–48.1 ms** after 0:20 | 27–28 ms | 10 ms | 34 / 47 / 13 / 1 % | ~5 ms until 0:20, then 0–1 ms | 0.35 / **0.02** cores |
| ProRes LT `sw` (`210240`) | **42.6 ms** | **47.8 ms** | 27 ms | 10 ms | 45 / 43 / 3 / 1 % | 0–0.6 ms | 0.21 / 1.27 cores |

- **ProRes now beats HEVC by a full refresh** for the newest sample (42.6
  against 50.9 ms) and by about 8 ms on the per-sample mean. Hardware ProRes
  does it at almost no CPU; the software encoder needs about 1.3 cores.
- **HEVC didn't change with the fix.** Its frames never waited for a
  drawable.
- **A standing display queue.** For the first 20 s of the `hw` run every
  frame waited about 5 ms for a drawable, and the newest sample took 51 ms.
  - Then something on the Mac's iPad display covered the barcode for about
    3 s: 316 unreadable frames on the iPad, 318 in the Mac's own capture
    read.
  - The generator paused itself (`generator paused (no readable canvas)`,
    the safety gate working) and resumed.
  - The pause drained the queue: drawable wait 0–1 ms and 42.6 ms for the
    rest of the run.

  At a steady 120 frames/s into a display that takes two refreshes, a
  one-frame queue can form and stay. The fix only helps when frames arrive
  during the wait. Capping the stream a little below 120 fps would let the
  queue drain; that is untested.
- **The unreadable window inflated** that run's worst window (pen95 2959 ms)
  and is not a codec effect.

**Capping the stream below 120 fps, hardware ProRes LT, 2026-12-02 21:07–21:09.**
`maxFps` sets the stream rate *and* the virtual display's refresh rate, so the
Mac side drew at 110 or 100 Hz. The iPad panel stayed at 120 Hz.

| Cap | Newest sample per frame | Per-sample mean | `ph50` | `e2e50` | 4 / 5 / 6 / 7 refreshes | Drawable wait p50 | Arrival → glass p50 |
|---|---|---|---|---|---|---|---|
| none (`210124`) | 51, then 42.6 ms | ~47 ms (after 0:20) | 27–28 ms | 10 ms | — | ~5, then 0–1 ms | 21, then 16–17 ms |
| **110** (`210732`) | **42.6 ms in every window** | **45.8 ms** | **24 ms** | 11 ms | 13 / 43 / 35 / 5 % | **0 ms** | **~13 ms** |
| 100 (`210848`) | 42.6 ms | 46.0 ms | 26.5 ms | 12 ms | 12 / 41 / 36 / 7 % | 0 ms | ~13.5 ms |

- **A 110 fps cap removes the standing queue.** There was no drawable wait at
  any point, and 42.6 ms held from the start.
- **100 fps is no better than 110** and adds Mac-side compositing time.
- **CPU:** the app used 0.42 cores and the encoder service 0.03.
- **Single runs, each with one higher window:** pen95 193 ms at 110 fps and
  109 ms at 100 fps, both early in the run.

**Best measured so far: hardware ProRes LT at 110 fps, with the renderer fix.**

| Measure | This setup | HEVC at 120 fps |
|---|---|---|
| Newest sample per frame | 42.6 ms | 50.9 ms |
| Per-sample mean | 45.8 ms | 54.8–56.5 ms |
| Capture → glass | 24 ms | 33–34 ms |

That is one refresh saved for the newest sample and about 9–10 ms on average.

**What remains:**
- the Mac's input, compositing and capture: 15–18 ms;
- the iPad's display, two refreshes: about 13 ms from arrival;
- the next frame interval;
- the iPad's own touch delivery, which this probe doesn't time.

### Everyday setting: Low-latency Pencil

This is a Mac setting, Debug and Release: "Low-latency Pencil (ProRes over
USB)", stored under the defaults key `lowLatencyPencil`. **It is on by
default** (registered at launch, never saved), so a saved choice, the crash
guard and `-lowLatencyPencil NO` all override it. Changing it restarts the
sessions. Pencil prediction on the iPad stays off by default.

**Confirmed 2026-12-02 21:51.** OpenDisplay Dev was started normally, with no
arguments and nothing saved. It chose ProRes on its own:
- `virtual display created … 110Hz`;
- `stream selected: ProRes LT 2420x1668 @110fps`;
- status `Extending to iPad (2420×1668 · ProRes)`.

**A misleading log line.** Because the session first connects over Wi-Fi and
moves to the cable before the stream starts, the log also shows
`prores: session started off the cable; low-latency Pencil from the next
connection`, just before ProRes starts. Only the line is wrong.

**When ProRes runs.** ProRes LT on the hardware encoder runs only when all of
these hold as the session's pipeline is built:
- the setting is on;
- the session is on the USB cable;
- the iPad announced `proresLT`;
- the Mac lists the ProRes hardware encoder.

The stream and the virtual display are then capped at 110 fps. ProRes is
refused on a display that wasn't created with that cap.

**Otherwise the stream is HEVC,** and the log says why:
- `prores: setting on but not on the USB cable`;
- `prores: setting on but receiver didn't announce proresLT`;
- `prores: setting on but no ProRes hardware encoder`.

**Transport changes.**
- **Leaving the cable** switches straight to HEVC.
- **Plugging in mid-session** keeps HEVC
  (`prores: session started off the cable; low-latency Pencil from the next
  connection`), because rebuilding the display would flash the screen.

**Status.** It shows `· ProRes` while ProRes runs. The log reads `stream
selected: ProRes LT …`.

**Crash guard.**
- **The marker:** before a ProRes encoder session is created, the app writes
  `~/Library/Application Support/<bundle id>/prores-session-active` and
  flushes it with `F_FULLFSYNC`. If that write fails, there's no ProRes.
- **Cleanup:** the file is deleted when the last ProRes encoder ends cleanly,
  and when the app quits.
- **Found at launch,** the last session crashed, panicked or was killed. The
  saved setting is switched off and the main view says "Switched off after
  the last session ended unexpectedly".
- **A launch argument still wins** (`-lowLatencyPencil YES|NO`).

Test scripts pass `-lowLatencyPencil NO` unless a run asks for ProRes. That
way a saved setting can't turn an HEVC measurement into ProRes. Reports show
the real codec (`stream selected`, `prores:` lines, the iPad's `codec`
stat).

**What it exposes.** Any desktop content now reaches the ProRes hardware.
- LT never exceeded 829 KB a frame in any run.
- `prores-bench.sh --sustained` now also encodes a "detailed" picture
  (full-frame small coloured text over gradients and a grid, no noise). That
  tests whether the size ceiling holds.
- Over 1.2 MB, frames are dropped; three in a row switch back to HEVC.

**Results, 2026-12-02 21:30–21:34:**

- **Everyday mode** (`results/20261202-213036-…-lowLatencyPencilYES.txt`,
  turned on by `-lowLatencyPencil YES` only):
  - it engaged by itself: `virtual display created … 110Hz`,
    `prores: everyday mode, stream and display capped at 110 fps`,
    `stream selected: ProRes LT 2420x1668 @110fps`;
  - newest sample per frame 42.6 ms in every window, per-sample mean 45.3 ms,
    `ph50` 25 ms, drawable wait 0 ms throughout;
  - CPU: app 0.45 cores, encoder service 0.03;
  - largest frame 829 KB.
- **Crash guard,** tested with `kill -9`:
  - while ProRes ran, the marker existed (28 bytes);
  - after the kill it was still there;
  - the relaunch with no arguments logged `prores: last ProRes session
    didn't end cleanly; low-latency Pencil switched off`, deleted the marker,
    saved the setting as off, and streamed HEVC at 120 fps;
  - a clean quit (earlier the same evening) left no marker.

  The saved key was removed again afterwards, as it didn't exist before the
  test.
- **Colour** (`tools/hz120/colour/results/20261202-213234/`): ProRes and HEVC
  showed the same values within 1–2 levels on every patch. The worst grey was
  3 levels with ProRes against 2 with HEVC. P3 red and green were off by 42
  and 109 levels in *both* codecs, so that comes from this test's display
  set-up, not ProRes.
- **Frame size, CPU-only** (`results/20261202-213319-prores-bench/`, 5 s at
  120/s per picture and profile):

  | Profile | Plain | Busy | Detailed |
  |---|---|---|---|
  | Proxy | 80 KB | 378 KB | 374 KB |
  | LT | 132 KB | 820 KB | 802 KB |
  | 422 | 166 KB | 1101 KB | **1206 KB, over 1.2 MB** |

  - **LT stays near 800–830 KB** even on the densest picture. That looks like
    a per-frame ceiling for the profile, so the 1.2 MB guard shouldn't trip
    in everyday mode.
  - **Only 422 crossed 1.2 MB.** The everyday setting doesn't use it.
  - **Every run kept up at 120/s.** busy/Proxy, the first run, skipped 2 at
    warm-up.

### Pencil prediction (iPad setting)

This is an iPad setting, "Predict Pencil strokes" (`pencilPrediction`, off by
default, read live).

- **What it sends:** with each Pencil move, UIKit's last *predicted* sample,
  flagged `pred: true`.
- **What the Mac does with it:** injects it like any move. An app can't take
  ink back, so a wrong guess shows as a small overshoot.
- **The Mac's input-latency stats** leave predicted samples out.

**Measuring it** needs the probe's real mode, with you drawing on the canvas:
`IPAD_ARGS="-pencilProbePredictAlternate YES" tools/hz120/pencil-probe.sh real 60 pencilProbeBackground=text lowLatencyPencil=YES`.

- **Timing:** latency starts at each sample's own `UITouch.timestamp`, a
  predicted sample's being in the future. The real-mode numbers therefore
  include UIKit's delivery (`penDeliver50`). They don't compare directly with
  the synthetic 42.6 ms.
- **Tagging:** only pen-down samples are tagged. Hover never is, because the
  canvas ignores pointer moves.
- **On against off:** prediction alternates per stroke, so the same hand draws
  both. The summary splits `penPredOn50` from `penPredOff50`.
- **The pass condition is `predErr`.** It's the distance in points between
  each predicted position and where the Pencil really was at that time. A
  predicted timestamp shortens the latency number whether or not the guess
  was right.

**Drawing runs, 2026-12-02 21:35 and 21:38** (real Pencil, everyday ProRes,
prediction alternating per stroke; `results/20261202-213522-pencil-real-…` and
`20261202-213758-pencil-real-…`):

| Measure | Result |
|---|---|
| Pencil tip timestamp → glass, per sample (window medians) | p50 51.5 ms, mean ~50 ms |
| UIKit delivery, tip timestamp → app sends it (`penDeliver50`) | 6–9 ms (run medians 6.7 and 6.4 ms) |
| How far ahead a prediction reaches (`predAhead50`) | 8.3 ms, one 120 Hz frame |
| Prediction error: median / p95 / worst | 1.0–1.2 / 3.2–3.5 / 8–14.5 pt |
| Newest sample per frame, prediction on vs off | 51.5 vs 51.5 ms |

- **Delivery replaces the old estimate.** iPadOS takes 6–9 ms to hand a
  Pencil sample to the app (the earlier figure was a 4–8 ms guess).
- **The first two runs couldn't see prediction.** AppKit merged the
  injected drags: the canvas handled about half of them. A merged drag
  carries the newest position but not the newest event's tag, so the barcode
  named an older sample than the tip actually drawn.
- **Fixed:** `Mac/PencilProbeWindow.swift` turns mouse coalescing off while
  the canvas is up (`pencil probe canvas: mouse coalescing off`). The canvas
  then handled 961 of 961 events per 5 s.
- **Today's earlier figures were pessimistic.** The newest-sample numbers
  before 21:44 ran about one frame high, for HEVC and ProRes alike, so the
  comparisons between them stand. Everyday ProRes, synthetic, rerun with the
  fix (`results/20261202-214409-…`):

  | Measure | Before the fix | After the fix |
  |---|---|---|
  | Newest sample per frame | 42.6 ms | **34.3 ms** |
  | Per-sample mean | 45.3 ms | **40.3 ms** |
  | `ph50` | 25 ms | 25 ms |

**Third drawing run, with the fix, 2026-12-02 21:45**
(`results/20261202-214537-pencil-real-…`, everyday ProRes, prediction
alternating per stroke, window medians):

| Measure | Prediction on | Prediction off |
|---|---|---|
| Drawn tip trails the Pencil (newest sample per frame) | **39.0 ms** | 43.7 ms |
| Per-sample, tip timestamp → glass | 44.2 ms | 48.4 ms |

- **Every window with both kinds of stroke** showed less lag with prediction
  on. The gaps were 4–12 ms, from half a refresh to more than a full one.
- **Prediction reached** 8.3 ms ahead (`predAhead50`).
- **Its error:** median 1.4 pt, p95 4.3 pt, worst 10.6 pt in any window. That
  is the overshoot an app keeps.
- **iPadOS delivery** was 6.2–9.9 ms per window (median 7.0).
- **So, from the Pencil touching the glass:** the line's end appears on the
  iPad about 44 ms later without prediction and about 39 ms with it. That is
  with everyday ProRes at 110 fps, measured on the probe's canvas. Freeform's
  own drawing time will add to or subtract from this.

- `results/early-slow-period/` and `results/traffic-only/` hold runs that are not
  comparable with these; each folder has a note.

**Not tested:**

- Mirror mode.
- Rotation during a stream.
- The Mac receiver app as a receiver.
- Low Power Mode or Limit Frame Rate on the iPad.
- Turning off Universal Control, Handoff or AirPlay Receiver to keep AWDL quiet.
