---
title: Windows sender (beta)
nav: Sender
description: Install and run the OpenDisplay sender for Windows (beta), install its virtual display driver, connect one or several devices over Wi-Fi or USB from its window, change each device's display size, use the tray menu and od-sender, and fix common problems.
order: 1
updated: 2026-12-16
---

The Windows sender extends a Windows 10 or 11 PC's desktop onto OpenDisplay
receivers, like onto extra monitors. It can extend onto several devices at
once, each as a screen of its own. It is a **beta**; see
[what that means](/docs/windows/#it-is-a-beta).

The PC needs a graphics card or integrated graphics with its driver
installed: the sender captures and converts the picture on the GPU
(Direct3D 11 video), even when it encodes on the CPU. A virtual machine with
only Windows' basic display adapter cannot stream: the sender tries twice,
then stops and says why.

## Install

Download the zip for your PC from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest):

| PC | File |
|---|---|
| Most PCs (Intel or AMD, x64) | [`od-sender-x86_64-pc-windows-msvc.zip`](https://github.com/peetzweg/opendisplay/releases/latest/download/od-sender-x86_64-pc-windows-msvc.zip) |
| Windows on Arm (Snapdragon), mirror only | [`od-sender-aarch64-pc-windows-msvc.zip`](https://github.com/peetzweg/opendisplay/releases/latest/download/od-sender-aarch64-pc-windows-msvc.zip) |

On Windows on Arm the sender mirrors a screen but cannot extend the desktop:
Windows on Arm currently refuses the virtual display driver's signature, so
that zip has no driver, no Extend and no display size. The Arm build is
untested on real hardware.

Each zip has a `.sha256` file next to it on the release page. Unzip it to a
folder you keep, for example in your Documents folder. There is no
installer: the folder is the app. It holds two programs, which share their
settings and never run at the same time:

- `OpenDisplay.exe`, the app for everyday use, with a window and an icon in
  the notification area;
- `od-sender.exe`, the same sender on the command line, for setup,
  diagnosis and scripts.

Keep the `driver` folder (x64 only) next to them. The exes are **not signed** yet, so
Windows warns before the first start:

- **SmartScreen** says "Windows protected your PC". Click **More info**, then
  **Run anyway**.
- **Smart App Control**, if it is on, blocks unsigned apps and offers no
  exception for one app. The beta cannot run on such a PC until the releases
  are signed.

## The virtual display driver

Windows only extends the desktop onto a monitor it can see, so the sender
needs a virtual display driver. The zip contains the signed
[Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)
by MikeTheTech (version 25.7.23, MIT licence). Without it **Extend** waits and
says why; it never streams another screen in its place. Choose **Mirror** to
show one of your screens without the driver.

Install it once: start `OpenDisplay.exe`, click its icon in the
notification area and press **Install Driver...** in the window (or
right-click the icon and choose **Install virtual display driver...**), or
run `od-sender install-driver` in a command prompt in the folder. Confirm the
administrator prompt and Windows' question whether to install the device
software. The installer:

- copies the driver to `C:\VirtualDisplayDriver` and writes the display sizes
  the receivers need to `vdd_settings.xml` there (a differing earlier file is
  kept as `vdd_settings.xml.bak`, and the files are put back if the driver
  cannot be installed);
- creates one virtual screen, enough for one device;
- adds the [firewall rule](#windows-firewall).

Each device you extend onto at the same time needs a virtual screen of its
own, up to four. The app offers to add one when a second device connects;
see [Several devices](#several-devices). On the command line,
`od-sender install-driver --screens <n>` sets up `n` screens (1 to 4).
Screens are only ever added; `od-sender uninstall-driver` removes them all.

If a later step fails (marking the driver as OpenDisplay's, or the firewall
rule), the driver stays installed: run `od-sender install-driver` again. If
it then stops because the device is not marked as OpenDisplay's, run
`od-sender install-driver --adopt` to take it over.

OpenDisplay changes only the virtual display devices it installed. If
another app already installed the same driver, the installer stops and
leaves it alone; run `od-sender install-driver --adopt` to hand it over.
A repair stops the same way while another app's device of this driver sits
next to OpenDisplay's, since both share the driver and its settings. Other
apps' virtual displays, such as Parsec's, are never used, resized or
removed.

Run `od-sender install-driver` again after updating the sender, or when the
virtual monitor stops working: it repairs the devices and refreshes the
sizes.

## Windows Firewall

The sender connects out to the receiver, but finding it on Wi-Fi needs
incoming Bonjour (mDNS) replies. The driver installer adds an inbound rule
named **OpenDisplay sender** for both exes in this folder, for mDNS (UDP
5353) on private and domain networks only. Without that rule, allow
OpenDisplay when Windows asks. On Windows on Arm, where there is no driver
to install, allow it when Windows asks; `od-sender doctor` prints the
commands that add the rule from an administrator terminal.

Check that your network is set to **Private** in Settings > Network &
internet: the rule does not cover Public networks, where the sender may find
nothing.

## USB

A cable has lower latency than Wi-Fi. By default a device on the cable is
streamed to over the cable, and a device you connected on Wi-Fi uses its
cable whenever it is plugged in.

- **iPhone and iPad** need Apple's device support: install the **Apple
  Devices** app from the Microsoft Store (or iTunes). Unlock the device and tap **Trust** when it
  asks. On Windows on Arm, USB to an iPhone or iPad is untested.
- **Android** needs **USB debugging** turned on in the device's developer
  options, and Google's
  [Android SDK Platform-Tools](https://developer.android.com/tools/releases/platform-tools)
  (adb), which the zip does not include. The sender finds `adb.exe` on the
  `PATH`, in the Android SDK, from `winget install Google.PlatformTools`, or
  in a `platform-tools` folder next to `od-sender.exe`. Allow USB debugging
  on the device when it asks.

Wi-Fi needs neither.

## First run

1. Open the OpenDisplay app on the receiver, in the foreground. On Wi-Fi it
   must be on the same network as the PC.
2. Start `OpenDisplay.exe`. Its window opens, and its icon appears in the
   notification area (it may be hidden under the **^** arrow).
3. Over USB, plugging the device in is enough. On Wi-Fi, find the device in
   the window and click **Connect**: the sender only ever streams to a
   receiver you chose, and remembers it for next time.
4. Within a few seconds the receiver shows a new screen, and Windows shows a
   notification.

Click **Arrange Displays...** in the window to place the screen left or
right of your monitor in Windows' display settings, like any monitor.
OpenDisplay remembers where you put it and puts it back there the next time
the device connects. On the receiver, touch moves the mouse (tap to click,
drag to drag), two fingers scroll, and Apple Pencil works as a pen with
pressure and tilt. If text is too small or too big, click **Size** next to
the device; see [Display size](#display-size).

Leave it running. When the receiver locks or the cable is pulled, the sender
waits and reconnects, over Wi-Fi to a receiver you connected; after 10
seconds without it, its screen goes away and its windows move back to your
other screens. When you close the app on the receiver, the sender stops
connecting to it. It connects again when it sees the app back on the
network, or when the device on the cable is plugged in again; **Connect
again** in the tray menu connects at once.

While Windows is locked or shows an administrator prompt, the receivers get
a black picture and touch does nothing. If the sender cannot make that black
picture, it disconnects instead, and reconnects after you unlock.

### Receivers

The sender drives the OpenDisplay receivers on iPhone, iPad and Android, over
Wi-Fi or USB, and the receivers for Mac, Linux and Windows over the network.
It streams only to devices on the USB cable and to receivers you connected.
It recognises a receiver by its identity, not its address, so it never
streams to another device that took over the address.

## The window

The window opens when you start `OpenDisplay.exe`, when you start it again
while it runs, and when you click its icon in the notification area. It
opens in the bottom right corner of the screen, above the taskbar. Closing it
leaves OpenDisplay running in the notification area; **Quit** stops it.

The window lists your devices under **Devices**, one row each, whether a
device is on the cable, on Wi-Fi or both. The line under its name says how it
is reached (**USB**, **Wi-Fi**, or **USB · Wi-Fi**) and what it is doing, for
example *Extending, 2224x1668*. The dot is green while the picture streams,
orange while the device waits or reconnects, red when it failed, and grey
while it is not connected. A device you connected that is not around says
*Not found*.

| Control | What it does |
|---|---|
| **Connect** | Connects a device that is listed but not connected. A device on Wi-Fi connects from then on whenever it is around. |
| **Disconnect** | Ends this device's session and removes its screen. A device on the cable stays off until you click **Connect** or plug it in again. |
| **Size** | Opens the display size choices for this device. Shown while it extends the desktop. |
| Sun | Opens a brightness slider for an iPhone or iPad, when the app on it supports it. The level is kept for that device and set again each time it connects. The device gets its own level back when you leave the app, lock it or disconnect. |
| **Disconnect All** | At the top: ends every session. |
| **Install Driver...** | Shown while Extend is chosen and the virtual display driver is not installed. See [The virtual display driver](#the-virtual-display-driver). Not on Windows on Arm. |
| **Add Screen...** | Shown while a device waits for a virtual screen of its own, unless all four are in use. |
| **Add Size...** | Shown while a screen runs at another size than its device needs, because the driver lacks that size. See [Sizes the driver lacks](#sizes-the-driver-lacks). |
| **Mode**: **Extend** or **Mirror** | Extend makes each device an extra monitor. Mirror shows a copy of the main screen, or of the screen picked under **Mirror a screen** in the tray menu, as it is. Extend is not available on Windows on Arm. |
| **Display layout**: **Arrange Displays...** | Opens Windows' display settings, to place the screens. |
| **Logs** | Turns on the log file and opens its folder. |
| **Quit** | Stops OpenDisplay. The extra screens go away and their windows move back to your other screens. |

The line at the bottom says how many devices are connected, or *Idle*.

## Several devices

Connect as many devices as you like, up to four in Extend mode. Each one gets
a virtual screen of its own and a connection of its own, so one device
dropping out does not affect the others.

The driver install sets up one virtual screen. The first time a second
device connects in Extend mode, its row says *Waiting for a virtual screen*
and the window says *Each device needs a virtual screen of its own.* Click
**Add Screen...** and confirm the administrator prompt; the device then
connects by itself. The tray menu offers the same as **Add a virtual screen
for another device...**. Four screens is the most: with all four in use the
button is gone, and a fifth device waits until you disconnect another.

Each device keeps its own screen, so it comes back in the place you
arranged it, whichever device connects first. That place is given back to
a screen of the same size, with the same other monitors on the desktop.

## Display size

Click **Size** next to a device to change how large things look on it. The
choices are the Mac app's:

| Choice | Looks |
|---|---|
| **Larger Text** | Everything bigger |
| **Default** | The device's own size, as sharp as it allows (200% for a Retina iPad) |
| **More Space** | Everything smaller, more room for windows |
| **Native (1x)** | One pixel per pixel of the device, at 100%: the most room, the smallest text |

Each choice shows the desktop it gives as *Looks like width × height*, and a
choice that gives the same as Default says *(same as Default)*. The screen
changes as soon as you pick one, and the choice is remembered for that
device. The [Mac docs](/docs/mac/display-size/) explain the four sizes in
more detail.

On Windows the screen keeps the device's pixels and its Windows scaling
changes instead, so the picture stays 1:1 and sharp. Windows scales in
steps (100%, 125%, 150% and so on, never below 100%), so a size looks as
close to the Mac app's as those steps allow. OpenDisplay sets the scaling
each time the device connects: change it with **Size**, not with **Scale**
in Windows' display settings.

### Screens at their real size

Windows arranges screens by their pixels, so an iPad at 200% takes the room
of a screen twice its size next to your monitor, and the pointer crosses over
at places that do not match your desk. **Screens at their real size (softer
picture)** in the tray menu changes that, for all devices. It is off by
default. With it on, a device's screen has the pixels it looks like at 100%
(810x1080 for an iPad of 1620x2160) and the device enlarges the picture:
the screens fit together as they stand, but the picture is softer.

### Sizes the driver lacks

The driver offers the sizes of the devices this version knows. A device of
another size, a size you picked, or real size may need one it lacks. The
screen then runs at the nearest size, and the window says so, for example
*Tablet runs at 1920x1200, not 2112x1320.* Click **Add Size...** to add it:
it asks for administrator rights and restarts the virtual screens, so every
device reconnects. Right after you pick a size or turn on real size,
OpenDisplay asks by itself, once; otherwise only the button does.

## The tray icon and menu

The icon is the Mac app's menu bar symbol, white on a dark taskbar and dark
on a light one. It is an outline while the sender waits for a device, filled
once a picture is on its way, and amber when something needs attention (for
example Extend without the driver). Hover over it for details.

A left click opens the window. Right-click the icon for the menu:

| Item | What it does |
|---|---|
| *(first line)* | What the sender is doing now. |
| **Connect again** | Shown after a receiver's app was closed, or the sender stopped on an error. |
| **Add a virtual screen for another device...** | Shown while a device waits for a screen of its own, unless all four are in use. |
| **Devices...** | Opens the window. |
| **Extend: use as a second screen** | Each device is an extra monitor. Needs the driver; not available on Windows on Arm. |
| **Mirror a screen** | **Mirror the main screen**, or another screen you pick: the devices show a copy of it, as it is. The first line names the screen being sent. |
| **Screens at their real size (softer picture)** | See [above](#screens-at-their-real-size). Not on Windows on Arm. |
| **Connection** | **Automatic (USB, else Wi-Fi)**, **USB cable only** or **Wi-Fi only** (needs a receiver you connected). |
| **Receiver** | The receivers seen on Wi-Fi, checked while they are connected; the same as **Connect** in the window. Pick a checked one to let it go, or **Forget** them. |
| **Battery saver** | **Off** (up to 60 fps), **On** (30 fps, less GPU and battery use) or **Automatic** (on while the laptop runs on battery). |
| **Start with Windows** | Start OpenDisplay when you sign in, in the notification area without its window. |
| **Write log file** / **Open log file** | Keep a log for troubleshooting. |
| **Install virtual display driver...** | Shown while the driver is missing. |
| **Quit OpenDisplay** | Stop. The extra screens go away and their windows move back to your other screens. |

Settings are stored in `%APPDATA%\OpenDisplay\settings.json`, and where
you put the screens in `screens.json` next to it. Only `OpenDisplay.exe`
reads them; `od-sender` takes its own options.

## Command line

`od-sender.exe` without a command runs the sender in its console window until
you close it. Quit `OpenDisplay.exe` first: only one sender runs at a time,
and `od-sender` does not read the app's settings. It drives one receiver at a
time, at the Default display size. The commands:

| Command | What it does |
|---|---|
| `od-sender run` | Stream to the device on the USB cable. |
| `od-sender run --to <receiver>` | Pick one: part of its Bonjour name, or its whole id (either way it is then recognised by its id wherever it shows up), `ip[:port]`, `wifi` (the only receiver on the network), `usb` (any cabled device) or `adb` (Android over USB). |
| `od-sender list` | Receivers on Wi-Fi and USB, and this PC's monitors. |
| `od-sender monitors` | Monitors and their modes. |
| `od-sender doctor` | Check the driver, its sizes, the firewall rule, USB support and the GPUs' video encoders. |
| `od-sender install-driver`, `uninstall-driver` | Install or repair the driver and the firewall rule, or remove them. `--adopt` takes over a copy another app installed. `--screens <n>` sets up `n` virtual screens (1 to 4). |
| `od-sender probe` | Capture and encode 60 frames to `probe.h264` without a receiver, and check them against the rules receivers rely on. |
| `od-sender virtual-display on`, `off` | Switch OpenDisplay's virtual monitor on or off without a receiver. |

Useful options for `run`:

| Option | Meaning |
|---|---|
| `--display <what>` | `virtual` (the default: extend, and wait while the driver is missing; `primary` on Windows on Arm), `primary`, a monitor such as `DISPLAY2` from `od-sender monitors`, or `auto` (extend when OpenDisplay's driver is installed, else mirror the main screen). |
| `--wait` | Keep looking until a receiver appears. |
| `--stay` | Keep waiting when the receiver's app is closed, instead of exiting. |
| `--max-fps <n>` | Cap the frame rate. |
| `--battery-saver` | 30 fps, lower bitrate, fastest encoder settings. |
| `--software-encoder` | Encode on the CPU instead of the GPU's encoder (30 fps at most). Capture still needs the GPU. |
| `--log [filter]`, `--log-file <path>` | Log to the console, or to a file. |

`od-sender help run` lists them all.

## Update and uninstall

There is no auto-update. To update, quit the sender, replace the folder's
contents with the new zip's, start it again and run `od-sender
install-driver` once to refresh the driver's sizes. The settings stay.

To uninstall, quit the sender, run `od-sender uninstall-driver` (it removes
the firewall rule, and the devices and driver if OpenDisplay installed them),
then delete the folder, `%APPDATA%\OpenDisplay` (settings) and
`%LOCALAPPDATA%\OpenDisplay` (log). Leave `C:\VirtualDisplayDriver`: other
apps may use it. Turn off **Start with Windows** first if
you used it.

## Limits

- Up to four devices at once in Extend mode, one virtual screen each.
  `od-sender` drives one.
- H.264 only. The virtual monitor runs at 60 Hz at most; mirroring a faster
  monitor can stream faster to a receiver that takes it.
- The virtual monitor offers the sizes of the receivers this version knows. A
  receiver of another size gets a scaled desktop until you add its size with
  **Add Size...**; `od-sender doctor` says whether one of the built-in sizes
  is missing from the driver's settings.
- A graphics driver is required (see the top of this page).
- No encryption or pairing yet: anyone on the network sees what the stream
  carries, so use a network you trust.

## Troubleshooting

Start with `od-sender doctor` in a command prompt in the sender's folder. The
log is `%LOCALAPPDATA%\OpenDisplay\opendisplay.log` once **Logs** in the
window or **Write log file** in the menu turned it on; or quit
`OpenDisplay.exe` and run `od-sender run --wait --stay --log` for a live log
in the console.

- **The device is not listed, or the icon stays an outline.** Open
  OpenDisplay on the receiver, in the foreground. On an iPhone or iPad, allow
  it under Settings > Privacy & Security > Local Network. The PC's network
  must be Private and the firewall rule present (`doctor` says). Or connect
  directly: `od-sender run --to 192.168.1.50` (the receiver's address).
- **The device's line says "Failed: ... in every session; stopped"** (the
  menu says "Error: ..."). The picture could not be captured or encoded
  twice in a row, so the sender stopped rather than reconnect the receiver
  every few seconds. Usually
  there is no graphics driver; `doctor` lists the GPUs. Choose **Connect
  again** in the tray menu once it is fixed; `od-sender run` exits with the
  same error.
- **Extend does not start, the icon is amber.** The device's line in the
  window, and the first line of the menu, say why. The driver is missing or
  stuck: run `od-sender install-driver` again. If another app installed it,
  OpenDisplay leaves it alone (see
  [the driver](#the-virtual-display-driver)). `od-sender virtual-display on
  --log` tests the virtual monitor without a receiver.
- **A second device says "Waiting for a virtual screen".** Click **Add
  Screen...** in the window; see [Several devices](#several-devices).
- **USB is not found.** For an iPhone or iPad install Apple Devices and trust
  the PC on the device; the window says so when it is missing. For Android
  turn on USB debugging and install Platform-Tools. `doctor` shows what it
  finds.
- **The receiver disconnects every few seconds.** Another sender (another PC,
  a Mac, or OpenDisplay under a second Windows user) is connected to the same
  receiver. Only one can drive it; the sender backs off after a few tries.
- **Disconnects about every 15 seconds on a laptop with two GPUs**, or the log
  says the screen renders on the other GPU: run `od-sender install-driver`
  again. It asks the driver to render on the power-saving GPU, which may
  help.
- **The receiver shows only wallpaper after you chose "Duplicate" in Windows.**
  The sender turns duplication off for its screens. Use **Mirror** in the
  window or **Mirror a screen** in the tray menu instead.

If none of this helps, file a
[Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml) with the
`doctor` output and the log.

## Reporting a problem

Use the [Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml) form. It asks for:

- the output of `od-sender doctor` (its first line is the version);
- the log, with **Write log file** on while the problem happens;
- Windows version, x64 or Arm64, and the receiver and how it was connected
  (Wi-Fi or USB);
- what you did and what happened.

Reports that it works, with the same details, help just as much.

## Credits

The Windows sender started as
[opendisplay-win](https://github.com/vhdlmike-labs/opendisplay-win) by
vhdlmike, who wrote most of it. Arif Burhan TARHAN added Android over adb and
the fix for Android freezing on Intel Quick Sync. The pause while Windows is
locked follows martinhoess's opendisplay-win and Michael Sciscenti's work in
it, and `od-sender doctor` follows ayufan's diagnostics in
[#134](https://github.com/peetzweg/opendisplay/pull/134).
