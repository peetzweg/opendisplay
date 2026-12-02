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

**Touch** is upstream PR #420, applied as a diff (Android parts left out), plus
rotate:

- One-finger drag scrolls, with trackpad phases and momentum. Hold still
  ~0.5 s, then drag, to select or move windows. Turn it off with iPad app →
  Settings → Touch → **One-finger drag scrolls**, and one finger moves and
  drags the pointer instead.
- Tap clicks; double tap double-clicks.
- Hold and lift, or a two-finger tap, right-clicks.
- Pinch zooms, as the trackpad magnify gesture.
- Two-finger rotate is the trackpad rotate gesture (new). It ignores the
  first 10° of turn, so a pinch doesn't rotate.
- A floating Mac actions button opens Mission Control, App Exposé and the like.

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
- `results/early-slow-period/` and `results/traffic-only/` hold runs that are not
  comparable with these; each folder has a note.

**Not tested:**

- Mirror mode.
- Rotation during a stream.
- The Mac receiver app as a receiver.
- Low Power Mode or Limit Frame Rate on the iPad.
- Turning off Universal Control, Handoff or AirPlay Receiver to keep AWDL quiet.
