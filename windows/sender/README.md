# OpenDisplay for Windows

**Use your iPad or iPhone as a second screen for your Windows PC.** Connect it
with a USB cable or over Wi-Fi, then drag windows onto it like onto any other
monitor. Touch, scrolling and Apple Pencil work on the device.

It works with the free **OpenDisplay** app ([opendisplay.app](https://opendisplay.app),
[App Store](https://apps.apple.com/us/app/opendisplay/id6780264891)), which so
far only had a Mac version for the computer side. This is the Windows side.

> **Where this comes from.** This is the Windows sender of
> [vhdlmike-labs/opendisplay-win](https://github.com/vhdlmike-labs/opendisplay-win),
> written by its author and brought into the OpenDisplay repository with its
> history, on whose work everything here rests. It is not part of an
> official OpenDisplay release yet, and has no builds of its own: the
> download below is the original's. What was added on top is listed under
> [Changes since opendisplay-win 0.2.6](#changes-since-opendisplay-win-026),
> and whom it owes under [Credits](#credits).

## Get started in 3 steps

### 1. Download and unzip

Download **OpenDisplay-Windows-x.y.z.zip** from the
[latest release](https://github.com/vhdlmike-labs/opendisplay-win/releases/latest) and
unzip it to a folder you keep, e.g. `Documents\OpenDisplay`.

### 2. Install the virtual screen (once)

Double-click **`Install virtual display.cmd`** and click **Yes** in the Windows
prompts. This adds an invisible extra monitor to Windows, which the iPad then
shows. Without it, the iPad can only mirror your main screen.

> Windows may say *"Windows protected your PC"* because the app is not
> code-signed. Click **More info** > **Run anyway**.

### 3. Connect

1. Open the **OpenDisplay** app on the iPad/iPhone.
2. Plug in the USB cable, or stay on the same Wi-Fi as the PC.
3. Double-click **`OpenDisplay.exe`**.

After a few seconds the iPad becomes your second screen, and Windows shows a
notification. Arrange it left or right of your monitor in **Settings > System >
Display**, like any monitor; Windows remembers where you put it.

For USB, Windows needs Apple's device support, which comes with the
**Apple Devices** app from the Microsoft Store (or iTunes). Wi-Fi needs nothing extra.

## The tray icon

OpenDisplay runs quietly in the background. You'll find its icon next to the
clock (it may be hidden under the **^** arrow; drag it onto the taskbar to keep it visible).

![OpenDisplay icon in the taskbar](docs/images/tray-icon.png)

| Icon | Meaning |
|---|---|
| ![](docs/images/state-waiting.png) grey | Waiting for your iPad/iPhone. Open the OpenDisplay app on it. |
| ![](docs/images/state-active.png) blue | Connected: the device is your second screen. |
| ![](docs/images/state-warning.png) amber | Connected, but only mirroring the main screen, or something needs attention. Hover over the icon to see why. |

Hover over the icon to see what it's doing, e.g. *"iPad over USB: second screen 2224x1668"*.

## The menu

Click the icon to open the OpenDisplay window, laid out like the Mac app's:
one row per iPad or iPhone, with its name, how it can be reached (USB, Wi-Fi
or both) and what it is doing, and a **Connect** or **Disconnect** button.
A device that is on the cable and on Wi-Fi is one row and uses the cable; it
moves to Wi-Fi when the cable is pulled, and back. Below the devices: Extend
or Mirror, a shortcut to Windows' display arrangement, the log files, Quit.
Starting OpenDisplay again also opens the window.

![OpenDisplay window with two devices connected](docs/images/window.png)

A connected device also has a **Size** button, the Mac app's display size:
**Larger Text**, **Default**, **More Space** and **Native (1x)**, each with
the desktop it "looks like". The device's pixels stay as they are (the
picture is not scaled); what changes is the Windows scaling of its screen,
in the nearest step Windows offers. `--scale larger-text`, `more-space` and
`native` do the same for the console sender.

![Display size choices](docs/images/display-size.png)

By default a device's screen runs at the size it looks like (an iPad of
1620 x 2160 pixels as an 810 x 1080 screen, which the iPad enlarges).
Windows arranges monitors by their pixels: at full resolution the iPad
would be laid out larger than a 1440p monitor, and the pointer would cross
over at the wrong height. The price is a softer picture. For the sharp one,
untick **Screens at their real size** in the tray menu (or pick **Native
(1x)** under Size for one device). The first time a device needs a
resolution the virtual display driver does not have, Windows asks for
administrator rights once to add it.

Each device keeps its own virtual screen, and the place you give it in
**Settings > System > Display** is remembered and put back when it connects
again (Windows itself would put it to the right of everything each time).

Several devices can be connected at the same time, each as its own screen:
press **Connect** on another device, or **Connect All**. The first time,
Windows asks for administrator rights once, to add a screen per device to
the virtual display driver (`opendisplay-win set-monitors <count>` does the
same from a console).

Right-click the icon to open the menu:

![OpenDisplay menu](docs/images/tray-menu.png)

| Menu item | What it does |
|---|---|
| *(first line)* | What OpenDisplay is doing right now. |
| **Extend: use as a second screen** | The iPad is an extra monitor. *(Recommended.)* |
| **Mirror a screen** > Main screen / *(your other screens)* | The iPad shows a copy of that screen, as it is (it is not resized). Pick a specific screen if you have several. A screen turned in Windows (Landscape flipped, Portrait) is shown upright. |
| **Connection** > Automatic | Uses the USB cable when plugged in (fastest), otherwise Wi-Fi. |
| **Connection** > USB cable only / Wi-Fi only | Only use that connection. |
| **Battery saver** > Off | Smoothest picture, up to 60 frames per second. |
| **Battery saver** > On | 30 frames per second and less work for the graphics chip: noticeably longer laptop battery life, the picture stays sharp. |
| **Battery saver** > Automatic | On while the laptop runs on battery (or Windows' energy saver is on), off when plugged in. |
| **Start with Windows** | Start OpenDisplay automatically when you sign in. |
| **Write log file** / **Open log file** | Keep a log for troubleshooting. |
| **Install virtual display driver...** | Only shown if step 2 is missing. |
| **Quit OpenDisplay** | Stop. The extra screen disappears and its windows move back to your main screen. |

![Battery saver options](docs/images/tray-battery.png)

## Everyday use

- **Leave it running.** When the iPad locks, the app is closed or the cable is
  pulled, OpenDisplay waits and reconnects by itself (switching to Wi-Fi if it can).
- **Touch** moves the mouse: tap to click, drag to drag. **Two fingers** scroll.
  **Apple Pencil** works as a pen, with pressure and tilt.
- **Text too small or too big?** In Settings > System > Display, select the extra
  screen and change **Scale**. OpenDisplay starts at 200% for Retina screens.

## If something doesn't work

| Problem | Try this |
|---|---|
| Icon stays grey | Open the OpenDisplay app on the device and keep it in front. For Wi-Fi: same network, and on the iPad allow *Settings > Privacy & Security > Local Network > OpenDisplay*. When Windows asks whether OpenDisplay may use the network, allow it. |
| Icon is amber and the iPad mirrors | Run `Install virtual display.cmd` again. It also repairs the virtual screen if it got stuck. |
| The iPad disconnects every second or two | Another computer or a second copy of OpenDisplay is connected to the same iPad. Only one can use it at a time. |
| USB not found | Install the **Apple Devices** app (Microsoft Store), unlock the iPad, and tap *Trust* if it asks. |
| Anything else | Turn on **Write log file** in the menu, reproduce the problem, then **Open log file** and include it in an [issue](https://github.com/vhdlmike-labs/opendisplay-win/issues). |

**Uninstall:** quit OpenDisplay, double-click `Uninstall virtual display.cmd`,
then delete the folder.

**Privacy and security:** everything stays between your PC and your device.
There is no account and no cloud. The picture is sent unencrypted (like all
OpenDisplay apps today), so use the cable or a network you trust.

---

## For developers

opendisplay-win speaks the OpenDisplay wire protocol (`PROTOCOL.md`, pv 3)
through the upstream sans-I/O crates, so the stock receiver apps need no changes.

### Architecture overview

**Tray app:** `OpenDisplay.exe` (`src/bin/OpenDisplay.rs`, GUI subsystem) runs
the sender in the background with a notification-area icon showing the state
(grey waiting, blue streaming, amber mirroring/problem). Its menu covers
Extend/Mirror, connection (auto/USB/Wi-Fi), start with Windows, an optional
log file, driver install, and Quit, which detaches the virtual monitor first.
Settings live in `%APPDATA%\OpenDisplay\settings.json`. Both executables share
the library (`src/lib.rs`), and a named mutex allows only one sender per
session. The exes embed `assets/opendisplay.rc`: icons from
`packaging/make_icons.py`, version info, and a manifest requesting Common
Controls v6 (needed for `LoadIconMetric`) and PerMonitorV2. `build.rs`
compiles it with llvm-mingw's `windres`.

**Console:** `opendisplay-win.exe`:

Double-click `opendisplay-win.exe`: with no command it runs silently. It waits
for the receiver, streams to it, reconnects as needed, and stops when its
console window is closed, taking the virtual monitor down first. Pass
`--log [filter]` for a console log or `--log-file <path>` for a file; the
commands below are quiet without them, too.

The end-user package (`scripts/package.sh` → `dist/OpenDisplay-Windows-<version>.zip`)
contains the exe, the signed virtual display driver, `Install virtual display.cmd`
(runs `opendisplay-win install-driver`, which elevates itself and creates the
`Root\MttVDD` device via SetupAPI, with no devcon needed), and a plain-text README
(`packaging/README.txt`).

```
opendisplay-win list                      # receivers on Wi-Fi + USB, local monitors
opendisplay-win run                       # the receiver: over USB when cabled, else Wi-Fi
opendisplay-win run --to iPad             # by Bonjour name (or id fragment)
opendisplay-win run --to 192.168.1.50     # by address
opendisplay-win run --to usb              # over the cable (needs Apple Mobile Device Service)
```

When the device is both cabled and on Wi-Fi, the cable wins: lower latency
(about 3 ms vs 6 ms round trip) and a higher bitrate ceiling. It is checked on
every (re)dial, so pulling the cable continues over Wi-Fi. With a Bonjour name
(`--to iPad`), a USB device whose `hello` id doesn't match is skipped.
`--to <ip>` forces Wi-Fi and `--to usb` forces the cable.

Only one sender can drive a receiver: it always switches to the newest
connection. Two senders running at once take the device from each other
every second or two, and the log then warns about it.

Open OpenDisplay on the device first. Touch drives the mouse, two-finger
scroll drives the wheel, and Apple Pencil is injected as a Windows pen with
pressure and tilt. `Ctrl+C` stops. By default the sender exits when the app is
closed; `--stay` keeps waiting for it to come back.

#### Extended desktop vs. mirror

Windows only creates a monitor for a real display, so to *extend* the desktop
you need a virtual display driver. Without one, `opendisplay-win` mirrors the
primary monitor.

One-time setup (admin), tested with the signed MTT
[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver) 25.7.23:

1. Put `MttVDD.inf`, `MttVDD.dll`, `mttvdd.cat` (the "Driver Only" zip) and
   `vdd_settings.xml` in `C:\VirtualDisplayDriver\`. Add your device's panel
   resolution and its portrait version to `vdd_settings.xml`, e.g. 2224x1668
   and 1668x2224 for an iPad Pro 10.5". `run` logs the receiver's panel as
   `plan: panel WxH`.
2. `opendisplay-win install-driver` (asks for admin rights) copies
   `driver\*` next to the exe to `C:\VirtualDisplayDriver` and creates the
   `Root\MttVDD` device. `uninstall-driver` removes it. The package's
   `driver\vdd_settings.xml` (from `packaging/make_vdd_settings.py`) already
   lists current iPad/iPhone panels.

After that, plain `opendisplay-win run` (`--display auto`) does the rest on every connection:

- attaches the virtual monitor to the desktop (Win+P "Extend") if it is off or duplicated
- switches it to the receiver's desktop size (e.g. 2224x1668)
- sets its Windows scaling to the receiver's scale (200% for a Retina iPad)
- takes it off the desktop again when the session ends, so no windows are
  stranded on an invisible screen; Windows moves them back next time

The monitor stays where you arranged it in Settings > Display.

`--display DISPLAYn` streams a specific monitor as it is. Add `--resize true`
to switch it to the receiver's size for the session.
`--display primary` mirrors the main screen.

Windows' own "Duplicate these displays" setting is not how you mirror with
OpenDisplay: Extend turns it off for the virtual screen on every connection
(a fresh driver install starts out duplicated, and that has to become an extra
screen). To show one of your screens on the iPad, use **Mirror a screen** in the
tray menu, or `--display DISPLAYn` (`opendisplay-win monitors` lists the names).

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

`opendisplay-win probe --display primary --out probe.h264` captures and encodes
60 frames to a file without a receiver, to check the capture and encoder.

### How it works

| Layer | Implementation |
|---|---|
| Protocol | the upstream sans-I/O crates `opendisplay-proto` + `opendisplay-session` (git dependency, pinned): framing, demux, `hello`/`welcome`, ping/pong, liveness, `kf`, cursor sequencing |
| Desktop/stream sizing | `src/desktop.rs`, vendored verbatim from the Linux sender (panel facts, H.264 L5.2 limits, `videoCaps`, 300 ms rotation debounce) |
| Discovery | mDNS `_opensidecar._tcp` (`mdns-sd`); USB via usbmuxd on `127.0.0.1:27015` (Apple Mobile Device Service) |
| Capture | DXGI Desktop Duplication (pointer excluded, sent as `cursor`/`cursorImg`) |
| Encode | D3D11 video processor (scale, BGRA→NV12, BT.709 limited) → Media Foundation H.264 hardware MFT (async, D3D11), Microsoft software MFT as fallback; High profile, low-latency, no B-frames, IDR only on demand, SPS/PPS on every IDR, 4-byte start codes |
| Flow control | at most 2 encoded frames queued; a slow link lowers the capture rate instead of dropping encoded frames |
| Virtual monitor | any IddCx virtual display driver; attach via `SetDisplayConfig(SDC_TOPOLOGY_EXTEND)`, mode via `ChangeDisplaySettingsEx`, scaling via the (undocumented) DisplayConfig DPI-scale info that Settings uses, detach on session end |
| Input | `SetCursorPos` + `SendInput` (touch, wheel), `InjectSyntheticPointerInput` `PT_PEN` (Pencil) |
| Battery saver | `desktop.max_fps` capped at 30, bitrate x0.6, `CODECAPI_AVEncCommonQualityVsSpeed` 0, cursor polled every 16 ms; the tray's Automatic mode follows `GetSystemPowerStatus` (on battery or energy saver) and `WM_POWERBROADCAST` |

### Building

Cross-compiled from Linux/WSL, no Visual Studio needed:

```
rustup target add x86_64-pc-windows-gnullvm
# llvm-mingw (https://github.com/mstorsjo/llvm-mingw) on PATH, for x86_64-w64-mingw32-clang
cargo build --release      # target set in .cargo/config.toml
cargo test                 # runs the Windows test exe (works from WSL)
```

The results are static executables in `target/x86_64-pc-windows-gnullvm/release/`
(`OpenDisplay.exe`, `opendisplay-win.exe`). `scripts/package.sh` builds the
release zip in `dist/`.

### Known limitations

- The UDP cursor side channel (§6.3) has not been acknowledged by the iPad in
  testing, so cursor positions fall back to TCP, as the spec requires. Over
  Wi-Fi the pointer can then lag behind large frames.
- No HEVC yet (`videoCaps` HEVC is ignored; H.264 is always offered by receivers).
- The bundled virtual display driver (MTT VDD 25.7.23) silently creates no monitor beyond ~85 modes, so
  `packaging/make_vdd_settings.py` keeps the list at 41 (one per panel size at 60 Hz).
- Per-monitor scaling uses an undocumented Windows interface. If a future
  Windows changes it, a warning is logged and the monitor keeps its scaling.
- The link is unencrypted, as with all OpenDisplay senders at pv 3. Use trusted networks.

### License

GPL-3.0-only, like OpenDisplay, from which the protocol crates and `desktop.rs`/`latest.rs` come.

## Changes since opendisplay-win 0.2.6


- **A window like the Mac app's.** One row per iPad or iPhone with its name,
  how it is reached and what it is doing; Connect, Disconnect, Connect All;
  Extend or Mirror; display arrangement; logs.
- **Several devices at once**, each as its own screen on its own virtual
  monitor.
- **One row per device, cable first.** A device on the cable and on Wi-Fi is
  one row, uses the cable, and moves to Wi-Fi and back when it is pulled.
- **Display size per device**, as in the Mac app: Larger Text, Default, More
  Space, Native (1x).
- **Screens at their real size** (optional): the device's screen takes the
  place among the monitors that its size suggests, so the pointer crosses
  over where expected.
- **The arrangement is kept**: each device keeps its virtual monitor, and
  the place it was given in Windows' display settings.
- **Smoother**: 60 fps of a 60 fps desktop where the capture loop gave about
  45, and with two devices about 59 fps each where the virtual display
  driver gave about 7 (one driver device per monitor).
- **The pointer has the right size** on a scaled screen.
- The tray app is split into modules, with tests for the device list.

Tested on one PC: Windows 11, NVIDIA RTX 3060, an iPad and an iPad mini on
USB. Nothing else has been tried yet.

## Credits

- **[vhdlmike-labs/opendisplay-win](https://github.com/vhdlmike-labs/opendisplay-win)**:
  the Windows sender this is built on (capture, encoding, input, the
  virtual monitor handling, the tray app). GPL-3.0.
- **[OpenDisplay](https://github.com/peetzweg/opendisplay)** by peetzweg,
  this repository: the protocol, the receiver apps, and the protocol crates
  (`linux/crates`) and desktop sizing rules used here. The window and the display size choices
  follow its Mac sender. GPL-3.0.
- **[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)**
  by MikeTheTech and contributors: the bundled virtual monitor driver. MIT.
- The one-device-per-monitor workaround follows reports in the Virtual
  Display Driver issue tracker (#140, #319, #449).

Licensed GPL-3.0-only, like the work it derives from.
