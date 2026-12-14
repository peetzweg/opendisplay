---
title: Windows sender (beta)
nav: Sender
description: Install and run the OpenDisplay sender for Windows (beta), install its virtual display driver, connect over Wi-Fi or USB, use the tray menu and od-sender, and fix common problems.
order: 1
updated: 2026-12-13
---

The Windows sender extends a Windows 10 or 11 PC's desktop onto an
OpenDisplay receiver, like onto a second monitor. It is a **beta**; see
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
that zip has no driver and no Extend. The Arm build is untested on real
hardware.

Each zip has a `.sha256` file next to it on the release page. Unzip it to a
folder you keep, for example in your Documents folder. There is no
installer: the folder is the app. It holds two programs, which share their
settings and never run at the same time:

- `OpenDisplay.exe`, the tray app for everyday use;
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
says why; it never streams another screen in its place. Choose **Mirror a
screen** to show one of your screens without the driver.

Install it once: start `OpenDisplay.exe`, click its icon in the notification
area and choose **Install virtual display driver...**, or run
`od-sender install-driver` in a command prompt in the folder. Confirm the
administrator prompt and Windows' question whether to install the device
software. The installer:

- copies the driver to `C:\VirtualDisplayDriver` and writes the display sizes
  the receivers need to `vdd_settings.xml` there (a differing earlier file is
  kept as `vdd_settings.xml.bak`, and the files are put back if the driver
  cannot be installed);
- creates the virtual display device;
- adds the [firewall rule](#windows-firewall).

If a later step fails (marking the driver as OpenDisplay's, or the firewall
rule), the driver stays installed: run `od-sender install-driver` again. If
it then stops because the device is not marked as OpenDisplay's, run
`od-sender install-driver --adopt` to take it over.

OpenDisplay changes only the virtual display device it installed. If
another app already installed the same driver, the installer stops and
leaves it alone; run `od-sender install-driver --adopt` to hand it over.
A repair stops the same way while another app's device of this driver sits
next to OpenDisplay's, since both share the driver and its settings.
Extend waits while the driver shows more than one monitor, since it cannot
tell which is its own. Other apps' virtual displays, such as Parsec's, are
never used, resized or removed.

Run `od-sender install-driver` again after updating the sender, or when the
virtual monitor stops working: it repairs the device and refreshes the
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

A cable has lower latency than Wi-Fi. By default the sender uses the cable
whenever a receiver is plugged in, and otherwise Wi-Fi to the receiver you
picked under **Receiver**.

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
2. Start `OpenDisplay.exe`. Its icon appears in the notification area; it may
   be hidden under the **^** arrow.
3. Over USB, plugging the device in is enough. On Wi-Fi, click the icon and
   pick the receiver under **Receiver**: the sender only ever streams to a
   receiver you chose, and remembers it for next time.
4. Within a few seconds the receiver shows a new screen, and Windows shows a
   notification.

Arrange the screen left or right of your monitor in Settings > System >
Display, like any monitor; Windows remembers where you put it. On the
receiver, touch moves the mouse (tap to click, drag to drag), two fingers
scroll, and Apple Pencil works as a pen with pressure and tilt. If text is too
small or too big, change **Scale** for that screen in the same settings.

The icon shows the state: grey while it waits for a receiver, blue once the
picture is on its way, amber when something needs attention (for example
Extend without the driver). Hover over it for details.

Leave it running. When the receiver locks or the cable is pulled, the sender
waits and reconnects, over Wi-Fi to a receiver you chose; after 10 seconds
without it, the extra screen goes away and its windows move back to your
other screens. When you close the app on the receiver, the sender stops
connecting to it. It connects again when it sees the app back on the
network, or when the device on the cable is plugged in again; **Connect
again** in the menu connects at once.

While Windows is locked or shows an administrator prompt, the receiver gets
a black picture and touch does nothing. If the sender cannot make that black
picture, it disconnects instead, and reconnects after you unlock.

### Receivers

The sender drives the OpenDisplay receivers on iPhone, iPad and Android, over
Wi-Fi or USB, and the receivers for Mac, Linux and Windows over the network.
It drives one receiver at a time: the one you picked under **Receiver**, on
Wi-Fi or on the cable. It recognises that receiver by its identity, not its
address, so it never streams to another device that took over the address.
Use **Forget** to pick another. With no receiver picked, the sender uses only
a device on the USB cable.

## The tray menu

Click the icon, left or right, for the menu:

| Item | What it does |
|---|---|
| *(first line)* | What the sender is doing now. |
| **Connect again** | Shown after the receiver's app was closed, or the sender stopped on an error. |
| **Extend: use as a second screen** | The receiver is an extra monitor. Needs the driver; not available on Windows on Arm. |
| **Mirror a screen** | The receiver shows a copy of the main screen or another screen you pick, as it is. The first line names the screen being sent. |
| **Receiver** | The receivers seen on Wi-Fi; pick one, or **Forget** the one you picked. |
| **Connection** | **Automatic (USB, else Wi-Fi)**, **USB cable only** or **Wi-Fi only** (needs a picked receiver). |
| **Battery saver** | **Off** (up to 60 fps), **On** (30 fps, less GPU and battery use) or **Automatic** (on while the laptop runs on battery). |
| **Start with Windows** | Start the tray app when you sign in. |
| **Write log file** / **Open log file** | Keep a log for troubleshooting. |
| **Install virtual display driver...** | Shown while the driver is missing. |
| **Quit OpenDisplay** | Stop. The extra screen goes away and its windows move back to your main screen. |

Settings are stored in `%APPDATA%\OpenDisplay\settings.json`. Only the tray
app reads them; `od-sender` takes its own options.

## Command line

`od-sender.exe` without a command runs the sender in its console window until
you close it. Quit the tray app first: only one sender runs at a time, and
`od-sender` does not read the tray's settings. The commands:

| Command | What it does |
|---|---|
| `od-sender run` | Stream to the device on the USB cable. |
| `od-sender run --to <receiver>` | Pick one: part of its Bonjour name, or its whole id (either way it is then recognised by its id wherever it shows up), `ip[:port]`, `wifi` (the only receiver on the network), `usb` (any cabled device) or `adb` (Android over USB). |
| `od-sender list` | Receivers on Wi-Fi and USB, and this PC's monitors. |
| `od-sender monitors` | Monitors and their modes. |
| `od-sender doctor` | Check the driver, its sizes, the firewall rule, USB support and the GPUs' video encoders. |
| `od-sender install-driver`, `uninstall-driver` | Install or repair the driver and the firewall rule, or remove them. `--adopt` takes over a copy another app installed. |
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
the firewall rule, and the device and driver if OpenDisplay installed them),
then delete the folder, `%APPDATA%\OpenDisplay` (settings) and
`%LOCALAPPDATA%\OpenDisplay` (log). Leave `C:\VirtualDisplayDriver`: other
apps may use it. Turn off **Start with Windows** first if
you used it.

## Limits

- One receiver at a time.
- H.264 only. The virtual monitor runs at 60 Hz at most; mirroring a faster
  monitor can stream faster to a receiver that takes it.
- The virtual monitor offers the sizes of the receivers this version knows. A
  receiver of another size gets a scaled desktop; `od-sender doctor` says
  whether one of the built-in sizes is missing from the driver's settings.
- A graphics driver is required (see the top of this page).
- No encryption or pairing yet: anyone on the network sees what the stream
  carries, so use a network you trust.

## Troubleshooting

Start with `od-sender doctor` in a command prompt in the sender's folder. The
log is `%LOCALAPPDATA%\OpenDisplay\opendisplay.log` once **Write log file**
is on; or quit the tray app and run `od-sender run --wait --stay --log` for a
live log in the console.

- **The icon stays grey.** Open OpenDisplay on the receiver, in the
  foreground. On an iPhone or iPad, allow it under Settings > Privacy &
  Security > Local Network. The PC's network must be Private and the firewall
  rule present (`doctor` says). Or connect directly:
  `od-sender run --to 192.168.1.50` (the receiver's address).
- **The menu says "Error: capture/encode ... in every session".** The
  picture could not be captured or encoded twice in a row, so the sender
  stopped rather than reconnect the receiver every few seconds. Usually
  there is no graphics driver; `doctor` lists the GPUs. Choose **Connect
  again** once it is fixed; `od-sender run` exits with the same error.
- **Extend does not start, the icon is amber.** The first line of the menu
  says why. The driver is missing or stuck: run `od-sender install-driver`
  again. If another app installed it, OpenDisplay leaves it alone (see
  [the driver](#the-virtual-display-driver)). `od-sender virtual-display on
  --log` tests the virtual monitor without a receiver.
- **USB is not found.** For an iPhone or iPad install Apple Devices and trust
  the PC on the device; for Android turn on USB debugging and install
  Platform-Tools. `doctor` shows what it finds.
- **The receiver disconnects every few seconds.** Another sender (another PC,
  a Mac, or OpenDisplay under a second Windows user) is connected to the same
  receiver. Only one can drive it; the sender backs off after a few tries.
- **Disconnects about every 15 seconds on a laptop with two GPUs**, or the log
  says the screen renders on the other GPU: run `od-sender install-driver`
  again. It asks the driver to render on the power-saving GPU, which may
  help.
- **The receiver shows only wallpaper after you chose "Duplicate" in Windows.**
  The sender turns duplication off for its screen. Use **Mirror a screen** in
  the tray menu instead.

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
