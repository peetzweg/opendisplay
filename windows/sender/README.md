# OpenDisplay sender for Windows (beta)

**Use your iPad, iPhone or Android device as a second screen for your Windows
PC.** Connect it with a USB cable or over Wi-Fi, then drag windows onto it like
onto any other monitor. Touch, scrolling and Apple Pencil work on the device.
It also drives the OpenDisplay receivers for Mac, Linux and Windows over the
network.

It works with the free **OpenDisplay** app ([opendisplay.app](https://opendisplay.app),
[App Store](https://apps.apple.com/us/app/opendisplay/id6780264891),
[Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay)).
It is a beta: see [the docs](https://opendisplay.app/docs/windows/) for what
that means, and [the sender's page](https://opendisplay.app/docs/windows/sender/)
for the full guide.

It started as [opendisplay-win](https://github.com/vhdlmike-labs/opendisplay-win)
by vhdlmike, with Android over adb and the Intel Quick Sync fix by Arif Burhan
TARHAN.

## Get started in 3 steps

### 1. Download and unzip

Download **od-sender-x86_64-pc-windows-msvc.zip** (most PCs) or
**od-sender-aarch64-pc-windows-msvc.zip** (Windows on Arm) from the
[latest OpenDisplay release](https://github.com/peetzweg/opendisplay/releases/latest)
and unzip it to a folder you keep, e.g. `Documents\OpenDisplay`.

### 2. Install the virtual screen (once)

Double-click **`OpenDisplay.exe`**, click its icon next to the clock, press
**Install Driver...** in the window and click **Yes** in the Windows prompts.
(Or right-click the icon and choose **Install virtual display driver...**;
from a command prompt: `od-sender install-driver`.) This adds an invisible
extra monitor to Windows, which the iPad then shows. Without it, Extend waits
and says why; choose **Mirror a screen** in the menu to show one of your
screens instead. On Windows on Arm skip this step: Windows refuses the driver
there, so the Arm build mirrors only.

> Windows may say *"Windows protected your PC"* because the app is not
> code-signed. Click **More info** > **Run anyway**. With Smart App Control on,
> Windows blocks unsigned apps and the beta cannot run.

### 3. Connect

1. Open the **OpenDisplay** app on the iPad/iPhone.
2. Plug in the USB cable. For Wi-Fi, stay on the same network as the PC and
   press **Connect** next to the device in the window (once).
3. Start **`OpenDisplay.exe`** if it is not running yet.

After a few seconds the iPad becomes your second screen, and Windows shows a
notification. Arrange it left or right of your monitor in **Settings > System >
Display**, like any monitor; Windows remembers where you put it.

For USB to an iPhone or iPad, Windows needs Apple's device support, which
comes with the **Apple Devices** app from the Microsoft Store (or iTunes). For
USB to Android, turn on USB debugging on the device and install Google's
[Android SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
(adb, not included). Wi-Fi needs nothing extra.

## The tray icon

OpenDisplay runs quietly in the background. You'll find its icon next to the
clock (it may be hidden under the **^** arrow; drag it onto the taskbar to keep it visible).

It is the Mac app's menu bar symbol, white on a dark taskbar and dark on a
light one:

| Icon | Meaning |
|---|---|
| ![](docs/images/state-waiting.png) outline | Waiting for a device. Open the OpenDisplay app on it. |
| ![](docs/images/state-active.png) filled | Connected: a device is your second screen. |
| ![](docs/images/state-warning.png) amber | Something needs attention. Hover over the icon to see why. |

Hover over the icon to see what it's doing, e.g. *"iPad over USB: second screen 2224x1668"*.

## The window

Click the icon to open the window. It lists your devices, one row each,
like the Mac app:

![OpenDisplay window](docs/images/window.png)

- **A device on a USB cable connects by itself** when you plug it in.
  **Disconnect** stops it until you connect it or plug it in again.
- **A device on Wi-Fi connects when you press Connect**, and from then on
  whenever it is around. With its cable plugged in, the cable is used.
- **Several devices at once:** each gets a screen of its own. The first time
  a second device connects, press **Add Screen...** (one administrator
  prompt) to give it one. Four screens is the most.
- **Size** changes how large things look on that device, with the Mac app's
  choices. The picture stays as sharp as the device allows. If the driver
  lacks the size, the window says so and offers **Add Size...**.

![Display size choices](docs/images/display-size.png)

- **The sun** opens a brightness slider for an iPhone or iPad, when the app
  on it supports it. The level is kept for that device and set again each
  time it connects. The device gets its own level back when you leave the
  app, lock it or disconnect.

![Brightness slider](docs/images/brightness.png)

- **Arrange Displays...** opens Windows' display settings. Where you put a
  device's screen is remembered for the next time it connects.

The window is light or dark with Windows (Settings > Personalization >
Colors > Choose your mode), and changes with it.

Closing the window leaves OpenDisplay running next to the clock.

## The menu

Right-click the icon for the menu:

![OpenDisplay menu](docs/images/tray-menu.png)

| Menu item | What it does |
|---|---|
| *(first line)* | What OpenDisplay is doing right now. |
| **Extend: use as a second screen** | The iPad is an extra monitor. *(Recommended.)* |
| **Devices...** | Opens the window. |
| **Mirror a screen** > Main screen / *(your other screens)* | The iPad shows a copy of that screen, as it is (it is not resized). Pick a specific screen if you have several. A screen turned in Windows (Landscape flipped, Portrait) is shown upright. |
| **Screens at their real size (softer picture)** | Windows arranges screens by their pixels, so an iPad at 200% takes the room of a screen twice its size, and the pointer crosses over at places that do not match your desk. With this on, a device's screen has the pixels it looks like (810x1080 for an iPad of 1620x2160) and the device enlarges the picture: the screens fit together as they stand, at the price of sharpness. |
| **Receiver** | The devices seen on Wi-Fi, checked while they are connected (the same as Connect in the window). |
| **Connection** > Automatic | Uses the USB cable when plugged in (fastest), otherwise Wi-Fi. |
| **Connection** > USB cable only / Wi-Fi only | Only use that connection. |
| **Battery saver** > Off | Smoothest picture, up to 60 frames per second. |
| **Battery saver** > On | 30 frames per second and less work for the graphics chip: noticeably longer laptop battery life, the picture stays sharp. |
| **Battery saver** > Automatic | On while the laptop runs on battery (or Windows' energy saver is on), off when plugged in. |
| **Start with Windows** | Start OpenDisplay automatically when you sign in, in the notification area without its window. |
| **Write log file** / **Open log file** | Keep a log for troubleshooting. |
| **Install virtual display driver...** | Only shown if step 2 is missing. |
| **Add a virtual screen for another device...** | Only shown while a device waits for a screen of its own, and fewer than four are set up. |
| **Quit OpenDisplay** | Stop. The extra screen disappears and its windows move back to your main screen. |

![Battery saver options](docs/images/tray-battery.png)

## Everyday use

- **Leave it running.** When the iPad locks, the app is closed or the cable is
  pulled, OpenDisplay waits and reconnects by itself (over Wi-Fi to a receiver
  you picked).
- **Touch** moves the mouse: tap to click, drag to drag. **Two fingers** scroll.
  **Apple Pencil** works as a pen, with pressure and tilt.
- **Text too small or too big?** Press **Size** next to the device in the
  window. OpenDisplay starts at 200% for Retina screens.

## If something doesn't work

| Problem | Try this |
|---|---|
| Icon stays grey | Open the OpenDisplay app on the device and keep it in front. For Wi-Fi: same network, and on the iPad allow *Settings > Privacy & Security > Local Network > OpenDisplay*. When Windows asks whether OpenDisplay may use the network, allow it. |
| Icon is amber and the iPad mirrors | Run `od-sender install-driver` again. It also repairs the virtual screen if it got stuck. |
| The iPad disconnects every second or two | Another computer or a second copy of OpenDisplay is connected to the same iPad. Only one can use it at a time. |
| USB not found | Install the **Apple Devices** app (Microsoft Store), unlock the iPad, and tap *Trust* if it asks. |
| Anything else | Turn on **Write log file** in the menu, reproduce the problem, then **Open log file** and include it, with the output of `od-sender doctor`, in a [Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml). |

**Uninstall:** quit OpenDisplay, run `od-sender uninstall-driver`, then delete
the folder.

**Privacy and security:** everything stays between your PC and your device.
There is no account and no cloud. The picture is sent unencrypted (like all
OpenDisplay apps today), so use the cable or a network you trust.

---

## For developers

od-sender speaks the OpenDisplay wire protocol (`PROTOCOL.md`, pv 3)
through the upstream sans-I/O crates, so the stock receiver apps need no changes.

### Architecture overview

**Tray app:** `OpenDisplay.exe` (`src/bin/OpenDisplay/`, GUI subsystem) runs
the sender in the background with a notification-area icon showing the state
(outline waiting, filled streaming, amber problem). Its window
(`window.rs`) lists the devices; `devices.rs` holds the rules for them, as
plain functions with tests: one row per physical device, one run per device
that is streamed to, the cable before the network. Each run is a thread in
`app::run`, as the CLI's one run is. Its menu covers Extend/Mirror,
connection (auto/USB/Wi-Fi), start with Windows, an optional log file,
driver install, and Quit, which detaches the virtual monitors first.
Settings live in `%APPDATA%\OpenDisplay\settings.json`, the places of the
virtual screens in `screens.json` next to it (`src/layout.rs`).

**Several devices:** each run takes a virtual monitor of its own
(`monitor::Claims`), and each monitor is a driver device of its own
(`od-sender install-driver --screens <n>`): the driver composes two monitors
of one device at about 7 frames per second (measured, RTX 3060). Windows
puts a virtual monitor back to the driver's first mode when another one
changes, so a run states the modes of all of them in one change.

**Brightness:** `src/brightness.rs` (PROTOCOL.md 6.9), after the Mac
sender's rules: the slider shows the receiver's level and at once a level
picked here; only a pick here becomes the level that is sent again on each
new connection; levels are sent at most 15 times a second, the last one
always. Nothing is sent to a receiver whose `hello` does not offer it.

**Display size:** `src/size.rs`. The virtual monitor keeps the plan's pixels
and its Windows scaling changes; with "real size" it has the plan's points
at 100%. A size the driver's mode table lacks is added on this PC with
`od-sender install-driver --modes <w>x<h>,...` (kept in
`C:\VirtualDisplayDriver\opendisplay.modes`): the window's **Add Size...**,
or by itself only right after the user picked a size (`devices::missing_sizes`). Both executables share
the library (`src/lib.rs`), and a named mutex allows only one sender per
session. The exes embed `assets/opendisplay.rc`: icons from
`tools/icon/export.py` (the app icon) and `packaging/make_icons.ps1` (the tray: the Mac app's menu bar symbol), version info, and a manifest requesting Common
Controls v6 (needed for `LoadIconMetric`) and PerMonitorV2. `build.rs`
compiles it with `embed-resource` (rc.exe on Windows, llvm-rc under
`cargo xwin`).

**Console:** `od-sender.exe`:

Double-click `od-sender.exe`: with no command it runs quietly. It waits
for the receiver, streams to it, reconnects as needed, and stops when its
console window is closed, taking the virtual monitor down first. Pass
`--log [filter]` for a console log or `--log-file <path>` for a file;
without them a run prints only why it waits, if it cannot stream.

The release zip (built by `.github/workflows/windows-release.yml`) contains
the two exes, the signed virtual display driver and a plain-text README
(`packaging/README.txt`). `od-sender install-driver`
elevates itself and creates the `Root\MttVDD` device via SetupAPI, with no
devcon needed.

```
od-sender list                      # receivers on Wi-Fi + USB, local monitors
od-sender doctor                    # driver, modes, firewall, USB services, GPU encoders
od-sender run                       # the device on the USB cable
od-sender run --to iPad             # by part of its Bonjour name, or its whole id
od-sender run --to wifi             # the only receiver on the network
od-sender run --to 192.168.1.50     # by address, over Wi-Fi only
od-sender run --to usb              # over the cable (needs Apple Mobile Device Service)
```

A plain `run` uses only the cable. Wi-Fi needs a receiver you name with
`--to` (or pick in the tray). A named receiver that is also cabled uses the
cable: lower latency (about 3 ms vs 6 ms round trip) and a higher bitrate
ceiling. It is checked on every (re)dial, so pulling the cable continues over
Wi-Fi. A USB device whose `hello` id doesn't match is skipped.

Only one sender can drive a receiver: it always switches to the newest
connection. Two senders running at once take the device from each other
every second or two, and the log then warns about it.

Open OpenDisplay on the device first. Touch drives the mouse, two-finger
scroll drives the wheel, and Apple Pencil is injected as a Windows pen with
pressure and tilt. `Ctrl+C` stops. By default the sender exits when the app is
closed; `--stay` keeps waiting for it to come back.

#### Extended desktop vs. mirror

Windows only creates a monitor for a real display, so to *extend* the desktop
you need a virtual display driver. Without one, `od-sender run` waits and says
why; it never mirrors in its place. Mirror with `--display primary` (the
default on Windows on Arm), or `--display auto` to mirror whenever the virtual
monitor cannot be used.

One-time setup (admin), tested with the signed MTT
[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) 25.7.23:

1. Put `MttVDD.inf`, `MttVDD.dll` and `mttvdd.cat` (the "Driver Only" zip)
   in a `driver` folder next to `od-sender.exe`.
2. `od-sender install-driver` (asks for admin rights) copies them to
   `C:\VirtualDisplayDriver`, writes `vdd_settings.xml` there and creates
   the `Root\MttVDD` device; run it again after an update to refresh the
   modes. `uninstall-driver` removes the device. The modes are the desktop
   sizes the sender plans for every receiver in `src/modes.rs` (iPad, iPhone,
   Android, Mac, common monitors), in both orientations. For another size,
   add a `<resolution>` to `vdd_settings.xml`; `run` logs the plan as
   `plan: ...`.

After that, plain `od-sender run` (`--display virtual`) does the rest on every connection:

- attaches the virtual monitor to the desktop (Win+P "Extend") if it is off or duplicated
- switches it to the receiver's desktop size (e.g. 2224x1668)
- sets its Windows scaling to the receiver's scale (200% for a Retina iPad)
- takes it off the desktop again when the session ends, so no windows are
  stranded on an invisible screen; Windows moves them back next time. A
  monitor that was on the desktop already (`virtual-display on`) stays.

The monitor stays where you arranged it in Settings > Display.

`--display DISPLAYn` streams a specific monitor as it is. Add `--resize true`
to switch it to the receiver's size for the session.
`--display primary` mirrors the main screen.

Windows' own "Duplicate these displays" setting is not how you mirror with
OpenDisplay: Extend turns it off for the virtual screen on every connection
(a fresh driver install starts out duplicated, and that has to become an extra
screen). To show one of your screens on the iPad, use **Mirror a screen** in the
tray menu, or `--display DISPLAYn` (`od-sender monitors` lists the names).

#### Command-line options

| Option | Meaning |
|---|---|
| `--scale mac\|passthrough\|<n>` | desktop size policy, as in the Linux sender (default `mac`: a 2x desktop for Retina panels) |
| `--max-fps <n>` | cap the frame rate below the receiver's panel rate |
| `--bitrate <Mbit/s>` | override the bitrate (default from resolution: 6–40 Mbit/s on Wi-Fi, 8–80 on USB) |
| `--software-encoder` | use Microsoft's CPU H.264 encoder instead of the GPU |
| `--log debug` | verbose logs; receiver telemetry is logged as `PHONE-STATS` |
| `--battery-saver` | 30 fps cap, 40% lower bitrate, fastest encoder preset, slower cursor polling |
| `--for <seconds>` | stop after a while (scripted tests) |

`od-sender probe --display primary --out probe.h264` captures and encodes
60 frames to a file without a receiver, to check the capture and encoder, and
checks every frame against the wire rules a receiver relies on (PROTOCOL.md
§5.1: 4-byte start codes, SPS and PPS in front of every keyframe, none on
other frames, a keyframe first); it fails if any frame breaks them.

### How it works

| Layer | Implementation |
|---|---|
| Protocol | the sans-I/O crates `opendisplay-proto` + `opendisplay-session` in `linux/crates/` (path dependencies): framing, demux, `hello`/`welcome`, ping/pong, liveness, `kf`, cursor sequencing |
| Desktop/stream sizing | `opendisplay_session::desktop`, shared with the Linux sender (panel facts, H.264 L5.2 limits, `videoCaps`, 300 ms rotation debounce) |
| Discovery | mDNS `_opensidecar._tcp` (`mdns-sd`); USB via usbmuxd on `127.0.0.1:27015` (Apple Mobile Device Service) |
| Capture | DXGI Desktop Duplication (pointer excluded, sent as `cursor`/`cursorImg`) |
| Encode | D3D11 video processor (scale, BGRA→NV12, BT.709 limited) → Media Foundation H.264 hardware MFT (async, D3D11), Microsoft software MFT as fallback; High profile, low-latency, no B-frames, IDR only on demand, SPS/PPS on every IDR, 4-byte start codes |
| Flow control | at most 2 encoded frames queued; a slow link lowers the capture rate instead of dropping encoded frames |
| Virtual monitor | any IddCx virtual display driver; attach via `SetDisplayConfig` with its path added to the active ones (else `ChangeDisplaySettingsEx`), mode via `ChangeDisplaySettingsEx`, scaling via the (undocumented) DisplayConfig DPI-scale info that Settings uses, detach on session end |
| Input | `SetCursorPos` + `SendInput` (touch, wheel), `InjectSyntheticPointerInput` `PT_PEN` (Pencil) |
| Battery saver | `desktop.max_fps` capped at 30, bitrate x0.6, `CODECAPI_AVEncCommonQualityVsSpeed` 0, cursor polled every 16 ms; the tray's Automatic mode follows `GetSystemPowerStatus` (on battery or energy saver) and `WM_POWERBROADCAST` |

### Building

From `windows/`, the Cargo workspace it shares with the receiver:

```
cargo build --release -p od-windows-sender   # on Windows with the MSVC toolchain
cargo xwin build --release -p od-windows-sender --target x86_64-pc-windows-msvc   # from macOS or Linux
cargo test -p od-windows-sender               # on Windows
```

The results are `OpenDisplay.exe` and `od-sender.exe` in
`windows/target/release/` (or `windows/target/<target>/release/`).

### Known limitations

- The UDP cursor side channel (§6.3) has not been acknowledged by the iPad in
  testing, so cursor positions fall back to TCP, as the spec requires. Over
  Wi-Fi the pointer can then lag behind large frames.
- No HEVC yet (`videoCaps` HEVC is ignored; H.264 is always offered by receivers).
- The bundled virtual display driver (MTT VDD 25.7.23) silently creates no monitor beyond ~85 modes, so
  `src/modes.rs` keeps the list at most 84 (one per desktop size at 60 Hz), and a
  unit test checks it.
- Per-monitor scaling uses an undocumented Windows interface. If a future
  Windows changes it, a warning is logged and the monitor keeps its scaling.
- The link is unencrypted, as with all OpenDisplay senders at pv 3. Use trusted networks.

### License

GPL-3.0-only, like OpenDisplay, from which the protocol crates and `latest.rs` come.
