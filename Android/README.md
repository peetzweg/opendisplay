# OpenDisplay receiver for Android

Turns an Android phone or tablet into an extra display for the OpenDisplay
Mac sender. It speaks the same wire protocol as the iPhone/iPad receiver
([PROTOCOL.md](../PROTOCOL.md), pv 3), so the Mac app needs no changes.

Supports Android 5.0 (API 21) and later, so old tablets can be second screens
too. Newer platform features (decoder low-latency mode, display cutouts,
immersive insets) are used when present.

## What works

- Discovery over Wi-Fi: advertises `_opensidecar._tcp` with the TXT `id`/`pv`
  keys, so the device shows up in the Mac app's list.
- Video: H.264 always, HEVC when the device has a hardware HEVC decoder.
  MediaCodec decodes straight to a SurfaceView. Stream changes (rotation,
  quality) rebuild the decoder from the new parameter sets, and lost decode
  state asks the sender for a keyframe.
- Smoother on 120 Hz screens (Android 11 and later): while a stream is shown
  and its picture moves, the app asks the panel for twice the stream rate,
  or the next whole multiple of it the panel has, never more than 120 Hz.
  For a 60 fps stream that is 120 Hz, so nearly every frame gets a refresh
  of its own. A panel with no such rate (60 Hz only, or 60/90 Hz) is left
  alone. Half a second without motion takes the request back, so a still
  desktop lets the panel idle as before; a lone frame (the clock, a
  keystroke) neither brings it back nor keeps it. A focused text field is
  not still: macOS fades its caret, about 47 frames a second arrive, and
  the panel runs at 120 Hz as it does without the request. It is a request:
  Battery Saver and a switched-off Smooth Display keep the panel at 60 Hz.
- The panel (`hello.panel`) is the window in its current orientation at the
  real density, so rotating the device re-shapes the Mac's virtual display.
- Cursor: the Mac pointer is drawn over the video from `cursor`/`cursorImg`,
  over TCP or the UDP side channel (port 9001) on Wi-Fi.
- Input: tap to click, hold or drag to drag, two-finger pan to scroll, using
  the same rules as the iOS receiver (a press waits 120 ms or 10 dp of
  movement before it becomes a mouse-down, so a scroll never clicks).
- Liveness and telemetry: 2 s pings with clock sync, a 5 s watchdog, and
  `stats` every 5 s (shows up as `PHONE-STATS` in the Mac log).
- Locking the phone or leaving the app sends `sleeping`; quitting sends
  `closing`. A sender that goes to sleep blanks the screen.

- Settings and help work like the iOS app: the idle screen's "Settings &
  Help" button, or shake the device anytime (the stream keeps running).
  Status, the name the Mac lists, the performance overlay, a shareable
  connection log, how to connect, and links. First launch shows the same
  "One more app to go" onboarding until the first connection.

- Stylus (S Pen, USI and other active pens): `pencil` down/move/up with
  pressure, tilt and azimuth, `hover` and `proximity` while in range, and
  fingers ignored while the pen is down. Senders below pv 3 get the pen as
  `touch`. Covered by unit tests; not yet tried with real pen hardware.

Not yet: sender-side ADB discovery.

## Install

### Google Play (Android 7.0+)

Install the released app from [Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay).
The Play release requires Android 7.0 or later; beta enrollment is optional.

For early builds, join the [OpenDisplay Google Group](https://groups.google.com/g/opendisplay)
with your Google Play account, then [join the Android beta](https://play.google.com/apps/testing/com.peetzweg.opendisplay)
and install or update through Google Play, similar to TestFlight on iOS.

### Direct APK (Android 5.0+)

Download [OpenDisplay-Android.apk](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay-Android.apk).
Use this option on Android 5 and 6. To update, install a newer APK over the existing one.

### Obtainium (Android 8.0+)

Install [Obtainium](https://github.com/ImranR98/Obtainium) and tap the Obtainium badge
on the [Android download card](https://opendisplay.app/#dl-android).

<a href="https://opendisplay.app/#dl-android"><img src="../public/obtainium-badge.png" width="187" height="72" alt="Get it on Obtainium" /></a>

1. Confirm the import. For manual setup, tap **Add** in Obtainium and paste
   `https://github.com/peetzweg/opendisplay` as the source.
2. Open OpenDisplay in Obtainium and pull down to refresh if the latest version
   shows as unknown. Select **Install** or **Update** and confirm the Android prompt.
   Android may ask you to allow installs from Obtainium.
3. Check that the release shows **Installed / Latest**.

The badge selects `OpenDisplay-Android.apk` with the filter `^OpenDisplay-Android\.apk$`.
Leave **Fall back to older releases** enabled so Obtainium skips new releases
until their APK is ready.

### Verification and update channels

GitHub and Obtainium deliver the same APK for `com.peetzweg.opendisplay`.
Check the signing certificate in AppVerifier or run
`apksigner verify --print-certs OpenDisplay-Android.apk`. Its SHA-256 fingerprint is
`194831ed7736f36d8b4b2655435956e6e0f246ed75648077ace7c7f64f97e9dd`.

Google Play signs the app with a different key. If Obtainium reports **Signing
certificate mismatch**, cancel the update and check the installed source.
Switching between Play and the GitHub APK requires uninstalling first, which
clears the app's local settings.

## Build and install

Needs JDK 17 and the Android SDK (platform 36).

```sh
cd Android
./gradlew assembleDebug                 # app/build/outputs/apk/debug/app-debug.apk
./gradlew installDebug                  # onto the connected device
./gradlew testDebugUnitTest lintDebug   # JVM tests + lint (catches API > minSdk)
```

The debug build installs as `com.peetzweg.opendisplay.debug` ("OpenDisplay
Dev") next to a release build.

## Connecting

**Wi-Fi:** open the app on the Android device and pick it in the Mac app.
Both need to be on the same network.

**USB:** the Mac sender has no ADB support yet. Forward the receiver's port
and point the sender at it by hand:

```sh
adb forward tcp:9100 tcp:9000
open "OpenDisplay.app" --args -host 127.0.0.1 -port 9100
```

`adb forward` (not `reverse`) is the right direction: the sender dials the
receiver. UDP cannot cross the forward, so the cursor stays on TCP there.

## Measured on a Pixel 10a (Android 17)

Mac sender with `-testPattern YES`, HEVC 2424x1080 at 60 fps:

| Transport | fps | e2e p50 | e2e p95 | RTT |
|---|---|---|---|---|
| USB (`adb forward`) | 60 | ~19 ms | ~22 ms | 3 ms |
| Wi-Fi | 60 | ~24 ms | ~70 ms | 10-20 ms |

End-to-end is capture on the Mac to decoder output on the phone.

What the screen then shows of a 60 fps stream (frames presented per second
by SurfaceFlinger, full-screen motion, two-minute runs, phone untouched):

| Transport | Panel left at 60 Hz | Panel asked for 120 Hz |
|---|---|---|
| USB (accessory mode) | 56 | 59.7 |
| Wi-Fi | 48 | 55 |

At 120 Hz a frame also reaches the glass about 3 ms sooner (20 ms instead
of 23 ms after the decoder releases it). The price is display power while
the picture moves: 595 mW instead of 506 mW at 43 % brightness with
full-screen motion (+18 %). On a still desktop the request is withdrawn and
the display draws what it did before, 236 mW on both.

## Code map

```
protocol/  framing, demux, Annex B, H.264 SPS size, clock sync, hello,
           cursor sequence, touch gestures (pure Kotlin, unit tested)
net/       ReceiverServer (TCP 9000), CursorChannel (UDP 9001), Advertiser (NSD)
video/     VideoDecoder (MediaCodec), DecoderCaps (videoCaps), PanelRate
           (refresh rate to ask for), PanelRateHold (only while the picture
           moves), PanelRateRequest (the call per Android version),
           StreamStats
ui/        MainActivity, VideoFrame (aspect fit), CursorView, DeviceIdentity
```

`tools/android/` has a scripted ffmpeg sender and a mock receiver for
testing without a Mac.
