<div align="center">

<img src="public/logo.png" width="128" alt="OpenDisplay app icon" />

# OpenDisplay

**Turn your spare devices into second monitors for your Mac — free, open source, no subscription.**

iPhone, iPad, spare Macs, and Android; there's a Linux sender and receiver too. A self-hosted
alternative to Apple Sidecar, Duet Display, and Luna Display: true extended
display (not just mirroring), Retina-sharp, over USB or WiFi, with touch and
scroll input.

[Website](https://peetzweg.github.io/opendisplay/) · [Quick start](#quick-start) · [How it works](#how-it-works) · [FAQ](#faq) · [Contributing](#contributing)

<br />

<a href="https://ko-fi.com/peetzweg">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/support_me_on_kofi_beige.png" />
    <img src="assets/support_me_on_kofi_dark.png" width="256px" alt="Support me on Ko-fi" />
  </picture>
</a>

</div>

---

## Why OpenDisplay exists

Turning an iPhone or iPad into an external display for a Mac is a solved
problem — but every existing option has a catch:

- **Apple Sidecar** is free but requires both devices on the *same Apple ID*,
  doesn't support iPhones at all, and only works on supported hardware pairs.
- **Duet Display** moved to a subscription.
- **Luna Display** requires a hardware dongle.

OpenDisplay is the missing option: a **free, open-source, no-account,
no-dongle** way to use the iOS device you already own as a true second
display. If you were about to write your own — don't! Contribute here
instead; the hard parts (virtual display creation, low-latency H.264
pipeline, USB transport, input injection) are already working.

## Features

- 🖥️ **True display extension** — macOS treats the device as a real second
  monitor (drag windows to it, arrange it in System Settings), not a mirror.
  Mirroring is also available as a mode.
- 🔌 **USB-wired for lowest latency** — streams over the Lightning/USB-C
  cable via macOS's built-in `usbmuxd`; plug in and go, no network, no
  WiFi jitter, no helper tools.
- 📶 **WiFi with zero config** — the iPhone advertises itself via Bonjour;
  pick it from a dropdown on the Mac.
- 🔍 **Retina / HiDPI** — the virtual display matches the device panel
  pixel-for-pixel (@2x), so text is sharp.
- 👆 **Touch input built in** — your iPhone becomes a touchscreen for macOS:
  **tap to click**, **drag to drag**, and **two-finger scroll** that feels
  like a trackpad. (Apple Pencil support is on the roadmap.)
- 🔄 **Portrait or landscape** — rotate the device and the virtual display
  rebuilds itself as a vertical monitor at native resolution.
- ⚡ **Low-latency pipeline** — hardware H.264 or HEVC encode (VideoToolbox,
  real-time mode, no B-frames), TCP_NODELAY, frame-drop backpressure with
  keyframe recovery, decode-and-render via `AVSampleBufferDisplayLayer`.
- 💻 **A spare Mac as a display** — install the small *OpenDisplay
  Receiver* app (macOS 12+) on an old Mac and any other Mac extends onto it
  over WiFi or a Thunderbolt/Ethernet cable, at native Retina resolution.
  Over a cable, one mouse and keyboard work on both: push the pointer out of
  the OpenDisplay window to use the spare Mac itself.
- 🔒 **Self-hosted & private** — your screen never touches anyone's server.
  Two small apps, one TCP connection, that's it.

## Comparison

OpenDisplay is open source, so you can audit exactly what runs on your Mac
and build it yourself.

| | OpenDisplay | Apple Sidecar | Duet Display | Luna Display |
|---|---|---|---|---|
| Price | **Free, open source** | Free | Subscription | $$$ + dongle |
| iPhone as display | ✅ | ❌ (iPad only) | ✅ | ❌ (iPad only) |
| Mac as display | ✅ | ❌ | ✅ | ✅ |
| Different Apple IDs | ✅ | ❌ | ✅ | ✅ |
| No account / sign-up | ✅ | Apple ID | ❌ | ? |
| Wired (USB) | ✅ | ✅ | ✅ | ✅ |
| Open source | ✅ | ❌ | ❌ | ❌ |

### A spare Mac as the display

For a Mac receiver, the closest Apple feature is AirPlay to Mac, not Sidecar.
Luna and Duet both have Mac-to-Mac modes. A few newer apps target only this
use case, mostly a 5K iMac next to an Apple silicon laptop.

| | OpenDisplay | [AirPlay to Mac](https://support.apple.com/guide/mac-help/use-airplay-to-stream-to-a-mac-mchl15c9e4b5/mac) | [Luna Display](https://astropad.com/product/lunadisplay/) | [Duet Air](https://www.duetdisplay.com/) | [TargetBridge](https://github.com/swellweb/targetBridge) | [Sharp](https://github.com/amineross/sharp) | [RetinaRelay](https://www.retinarelay.com/) |
|---|---|---|---|---|---|---|---|
| Price | **Free, open source** (GPLv3) | Free | $89.99 + dongle | Subscription | Free, open source (MIT) | Free, open source (GPLv3) | $49 one-time |
| Receiving Mac | macOS 12+ | iMac 2019+, MacBook 2018+ | macOS 10.13+ | macOS 10.14.6+ | macOS 11+ | macOS 10.15+ | iMac 2012+, macOS 10.15+ |
| Intel Mac as sender | ✅ | 2018+ | ✅ | ✅ | ❌ (Apple silicon only) | ✅ | ✅ |
| Wi-Fi | ✅ | ✅ | ✅ | ✅ | Experimental | ❌ | Fallback |
| Cable | ✅ Thunderbolt, USB-C, Ethernet | ✅ USB | ✅ | ? | ✅ Thunderbolt | ✅ Ethernet only | ✅ Thunderbolt, USB 3, Ethernet |
| Native 5K on a 5K iMac | ✅ ~30 fps | ? | ✅ | ? | ✅ 48 fps (60 experimental) | Experimental (1440p default) | ✅ 60 fps |
| Different Apple IDs, no account | ✅ | Same Apple ID for full quality | ✅ | ❌ (account) | ✅ | ✅ | ✅ |
| Several receiving Macs | ✅ | ? | ? | ✅ | ✅ | ? | ? |
| Keyboard and mouse at the receiving Mac | ❌ ([planned](https://github.com/peetzweg/opendisplay/issues/16)) | ❌ | ✅ | ✅ | ✅ | ? | ? |
| Audio | ❌ | ✅ | ? | ? | ✅ | ✅ | ✅ |
| Shut down the receiving Mac from the sender | ✅ over a cable | ? | ? | ? | ? | ? | ? |
| Use the receiving Mac itself with the sender's mouse and keyboard | ✅ over a cable | ? | ? | ? | ? | ? | ? |
| iPhone and iPad as displays too | ✅ | ❌ | iPad only | ✅ | ❌ | ❌ | ❌ |

? means the project does not document it. Figures come from each project's own site or README
as of October 2026. Also in this space: [MacDisplay](https://macdisplay.it)
(paid), [Phoenix Display](https://fablab503-collab.github.io/PhoenixDisplay/)
(new; the App Store version mirrors only), and Apple's Target Display Mode,
which only works on non-Retina iMacs from 2009 to 2014.

## FAQ

**Why do I see the purple screen-recording indicator in the menu bar?**
That's a macOS privacy indicator shown for *any* app that captures the
screen — Duet, Luna, OBS, and Zoom trigger it too. Apple Sidecar doesn't,
only because it's implemented inside the OS rather than on public capture
APIs. It cannot (and shouldn't) be hidden by an app; it's how macOS tells
you a capture is running.

**Why don't I get notifications while a device is connected?**
For the same reason: macOS treats any app that captures the screen as
*sharing* it, and by default hides notifications while the screen is shared.
Luna Display and DisplayLink run into the same thing, and no app can opt
out. To keep notifications, turn on System Settings → Notifications →
**Allow notifications when mirroring or sharing the display**. That setting
covers real screen sharing too, such as in a video call.

**The Mac app doesn't show my iPhone in the Connection menu (WiFi).**
Both sides need **Local Network** permission, and both fail *silently*
without it: check Privacy & Security → Local Network on the Mac **and** on
the iPhone, make sure both are on the same WiFi network, and keep the
iPhone app open in the foreground. USB mode is unaffected.

**What USB cable or version do I need?** Your cable **must support data** — a
charge-only USB cable will **not** work. Look for a cable described as a
*data*, *sync*, or *charging and data-transfer* cable. A data-capable USB 2.0
cable is enough; USB 3, Thunderbolt, and video Alt Mode are not required.
OpenDisplay streams video over a TCP connection through macOS's built-in
`usbmuxd`, not as a USB video device. Its highest-quality preset uses 18 Mb/s,
well below USB 2.0's 480 Mb/s high-speed link rate, so USB 2.0 has ample
bandwidth for the stream. USB 1.x is not supported or tested. For best
reliability, use a known-good data/sync cable, unlock the device, accept the
**Trust This Computer** prompt if it appears, and avoid unreliable hubs or
adapters.

**Does it support iPad?** The receiver app is universal (iPhone + iPad);
iPad is the same codebase. iPad-specific polish (Pencil, pressure) is on the
roadmap.

**Can another Mac be the display?** Yes. Install **OpenDisplay Receiver**
(a separate, small app from the same release) on the spare Mac. It only needs
**macOS 12 Monterey** or newer, so Macs from around 2015 onward qualify even
though the sending Mac needs macOS 14. The receiver shows up on the sending Mac
like a phone does and becomes a real extended Retina display. Over WiFi it works out of the box. For a cable, connect the two
Macs with a **Thunderbolt or USB4 cable** (macOS creates a *Thunderbolt Bridge*
network between them), with an **Ethernet** cable or adapters, or — on recent
macOS on both Macs — a plain **USB-C data cable** (macOS runs a small network
link over it; approve the *allow accessory to connect* prompt on each Mac,
which appears depending on which Mac is plugged into which). The sender moves
the session onto the cable automatically, even one plugged in mid-session, and
the device row says *Cable*. Older Macs with a Mini DisplayPort-shaped
Thunderbolt 1 or 2 port work with a Thunderbolt 3 to 2 adapter and a
Thunderbolt 2 cable.
Input from the receiving Mac's keyboard and mouse is a follow-up
([#147](https://github.com/peetzweg/opendisplay/issues/147)).

**Can I use the spare Mac itself with the same mouse and keyboard?** Yes,
over a direct cable between the two Macs. In OpenDisplay Receiver, turn on
**Shared mouse and keyboard** and allow it under *Privacy & Security >
Accessibility*; OpenDisplay on the sending Mac needs the same permission. Then
push the pointer against an edge of the OpenDisplay window for a moment: the
spare Mac's own cursor carries on from there, and your mouse and keyboard work
on that Mac until you move back into the window. In full screen, push against
the top edge and its menu bar slides in. The push is short at the sides and
a little longer at the top and bottom, where your own menu bar and Dock are,
so the pointer does not slip over when you only aim at the edge.
**Control-Option-Command-Escape** takes the mouse and keyboard back at any
time. No Apple ID is involved.

It is off by default and does not work over WiFi yet: forwarded keystrokes are
full control of the other Mac and sessions are not authenticated until pairing
([#16](https://github.com/peetzweg/opendisplay/issues/16)) exists. "Direct
cable" is judged by the link having no router on it, so leave the switch off
on a Mac that is plugged into a network you do not control. While a password
field (or Terminal's *Secure Keyboard Entry*) has the keyboard on your Mac, the
pointer stays on your Mac. Media keys and trackpad gestures always act on your
Mac.

**Which settings give the best picture?** Out of the box OpenDisplay already
picks the sharpest setup it can, so you rarely need to change anything. The
defaults are: sender on **Best**, receiver at its **Default** display
setting, and video filling the receiver's screen (fullscreen). If you want to
tune it, four things matter.

*1. The connection.* A cable gives steadier latency than WiFi, but it does not
need to be fast: the stream uses at most 18 Mb/s.

- iPhone or iPad: any USB data cable (see the USB question above).
- Mac receiver: a Thunderbolt or USB4 cable, Ethernet, or a USB-C data cable
  (see *Can another Mac be the display?*). The picture is the same over any of
  them; a Thunderbolt cable is not sharper than a USB-C data cable.
- WiFi works well for documents and slower motion. Expect a little more
  latency and the occasional hitch when the network is busy. 5 GHz or 6 GHz
  and a nearby access point help. If motion stutters, try **Fast**.
- On WiFi, set AirDrop on the sending Mac to **Contacts Only** or **No One**
  (Control Center, AirDrop). With **Everyone**, the Mac's WiFi pauses for about
  75 ms twice a second to look for nearby devices, and the picture hitches each
  time. In our measurements this one setting removed almost all WiFi hitches.

*2. The sender's quality setting.* **Best** sends the full resolution.
**Balanced** and **Fast** send fewer pixels: the image is softer, but encoding
is faster, so motion is smoother and latency lower. The desktop's size stays
the same.

*3. Display size,* per device, in the sender's device list (the arrows
button next to Disconnect): **Larger Text**, **Default**, **More Space** or
**Native (1x)**. Each choice shows the exact desktop size it gives, like
macOS's own Displays settings. More Space and Native look a little softer
when the receiver cannot show that many pixels 1:1. The choice is remembered
per device across reconnects, cable or WiFi, and rotation. Changing the
virtual display's resolution in System Settings does not stick (OpenDisplay
puts its own size back); use Display size instead.

*4. The receiving Mac's display setting* (Larger Text … More Space). In
Extend mode this sets the default size of the extended desktop, which OpenDisplay
renders at Retina scale and sends 1:1, up to the largest stream the codec
allows:

- **HEVC**: up to 5120×2880. It is used when the sending Mac has Apple
  silicon and the receiving Mac decodes HEVC in hardware (Apple silicon, and
  most Intel Macs from 2017 on).
- **H.264**: up to 4096×2304, used otherwise. On a 5K iMac that means a
  2048×1152-point desktop even at Default.
- **Non-Retina panels** (a 2013 iMac at 2560×1440, a 1080p display): the
  desktop is the panel's own size at 1x and goes out 1:1 at 60 fps with
  either codec, exactly like that Mac's own desktop.

**More Space** gives the extended desktop that much room too, but beyond
those caps the picture is no longer 1:1: it is scaled once on the sender, so
text is a little softer. Settings toward **Larger Text** send fewer pixels
and are smoother.

Measured with an M5 Pro MacBook Pro sending to a 2017 5K iMac over a cable
(HEVC, moving content; latency is capture to display):

| iMac display setting | Sender | Desktop | Video sent | Motion | Latency |
| --- | --- | --- | --- | ---: | ---: |
| Default | Best | 2560×1440 | 5120×2880, 1:1 | ~30 fps | ~30 ms |
| Default | Balanced | 2560×1440 | 3840×2160 | ~32 fps | ~20 ms |
| Default | Fast | 2560×1440 | 2560×1440 | ~58 fps | ~12 ms |
| 2048×1152 | Best | 2048×1152 | 4096×2304, 1:1 | ~31 fps | ~20 ms |
| 1600×900 | Best | 1600×900 | 3200×1800, 1:1 | ~55 fps | ~15 ms |
| 3200×1800 | Best | 3200×1800 | 5120×2880, scaled | ~29 fps | ~33 ms |

So on that pair:

- **Reading, writing and code**: Default + Best. It is the sharpest and gives
  the full desktop. Motion is limited to about 30 fps by the sender's encoder.
- **Sharp and smooth**: one or two steps toward Larger Text (1600×900 on a 5K
  iMac) + Best. Text stays crisp and larger, at close to 60 fps.
- **Video and fast animation**: Default + Fast, which is softer but smooth.
- **2048×1152 no longer helps with HEVC**: it runs at the same rate as
  Default with less room.

Other pairs behave the same way with different numbers. A newer or larger
Apple silicon chip encodes faster; an M1 Pro manages about 23 fps at 5K.
Receivers with a 4K-or-smaller panel get their full resolution 1:1 with
either codec and run faster. If the receiver shows the video in a window
instead of fullscreen, the picture is scaled once more and looks softer. In
Mirror mode, the sending Mac's display sets the resolution, so the receiver's
display setting has little effect. Measurements and the tools behind them:
[research/hevc-m5-2026-09-29](research/hevc-m5-2026-09-29/README.md),
[tools/quality](tools/quality/README.md).

**Why H.264 and HEVC, and not AV1?** Both have fast hardware encode and
decode, and the latency is excellent. At the same resolution they run at the
same frame rate on Apple silicon, but HEVC is sharper right after a window
change and holds detail much better on a slow link. It is also the only way to
send a 5K panel 1:1. So OpenDisplay uses HEVC whenever both Macs support it in
hardware and falls back to H.264 everywhere else, with nothing to configure.
iPhones and iPads with an A9 chip or later decode HEVC too. Colour detail is
the same with both, because both send colour at a quarter of the resolution
(4:2:0); fuller colour is tracked in
[#322](https://github.com/peetzweg/opendisplay/issues/322).

**Is my screen content sent anywhere?** No. One direct TCP connection
between your Mac and your device, over your cable or your LAN. No servers,
no accounts, no analytics. Full details — including what the apps store
locally and the current WiFi-encryption caveat — on the
[privacy page](https://peetzweg.github.io/opendisplay/privacy.html).

**What's the license? Can I fork it or use it commercially?**
[GPL-3.0](LICENSE). Use, study, and adapt it freely — commercially too. If
you distribute a modified version it must stay open source under the same
license with the original attribution intact, so improvements flow back
instead of into closed forks. (Releases up to v0.4.x were MIT-licensed and
remain available under those terms.)

**Will it break on a macOS update?** Possibly — `CGVirtualDisplay` is
private API. The same risk applies to every virtual-display product.
The capture/streaming pipeline itself uses only public APIs.

**Audio?** Out of scope for now.

## Linux sender

The OpenDisplay Linux sender (`od-sender`) extends a Linux desktop onto any
OpenDisplay receiver (iPhone, iPad, Android, or a spare Mac) by creating a
virtual display sized for it. It is tested on **Omarchy / Hyprland 0.56
on Apple silicon (Asahi)**; x86_64 is expected to work. **Sway 1.10+, KDE
Plasma 6.8+ and GNOME 48+** should work but are less tested (experimental),
and so are **X11 desktops** (Linux Mint, Kubuntu, Xfce, Plasma 5 and others on
Xorg, through a free HDMI or DisplayPort socket) and a **USB cable** to an
iPhone or iPad (through usbmuxd). Video is CPU-encoded for now (VA-API
planned), and the stream is not encrypted, so use a network you trust.

Install it from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest) (Linux ships in every OpenDisplay release, same version as the Mac and iOS apps):
the x86_64/aarch64 tarball with its `install.sh` works on any distribution,
and on Arch / Omarchy you can instead build the package from this repository
with `makepkg -si`
([linux/README.md#install](linux/README.md#install)). Then, with the
OpenDisplay app open on the receiver:

```sh
od-sender doctor              # what it will use on this desktop
od-sender run --to iPhone     # or just `od-sender run` with one receiver on the network
od-sender run --usb           # an iPhone or iPad on a USB cable
```

Setup, the supported matrix, desktop notes, troubleshooting and how to report
a problem are in [linux/README.md](linux/README.md).

### Linux receiver

`od-receiver` turns a Linux machine's screen into the display, for a Mac or
a Linux desktop. It is tested windowed on Asahi Linux / Hyprland (aarch64),
at 24 ms end to end; other desktops are expected to work, Wayland or X11
(Linux Mint Xfce or Cinnamon, for example). Install it from
the same release as a Flatpak bundle (any distribution) or, on Arch /
Omarchy, build its package from this repository with `makepkg -si`; see
[linux/README.md#linux-receiver](linux/README.md#linux-receiver).
Reports go to [#284](https://github.com/peetzweg/opendisplay/issues/284).

## Windows sender (beta)

The OpenDisplay Windows sender extends a Windows 10 or 11 PC's desktop onto
any OpenDisplay receiver (iPhone, iPad, Android, or a Mac, Linux or Windows
computer) over Wi-Fi, or a USB cable to an iPhone, iPad or Android device.
A signed virtual display driver, included, gives Windows the extra monitor.
It is a **beta**: it builds on the community sender testers already ran, and
the current code has had little use on real PCs yet. Download
`od-sender-x86_64-pc-windows-msvc.zip` (or `-aarch64-` for Windows on Arm)
from the [latest release](https://github.com/peetzweg/opendisplay/releases/latest)
(Windows ships in every release, same version as the other apps), unzip it,
run `OpenDisplay.exe` and install the driver from its tray menu. The exes are
not signed yet: SmartScreen needs **More info > Run anyway**, and Smart App
Control blocks them. USB to an iPhone or iPad needs Apple Devices; USB to
Android needs Google's platform-tools (adb, not included). The stream is not
encrypted, so use a network you trust. Install, usage and troubleshooting:
[opendisplay.app/docs/windows/sender](https://opendisplay.app/docs/windows/sender/);
build and architecture: [windows/sender/README.md](windows/sender/README.md).
The sender started as [vhdlmike's opendisplay-win](https://github.com/vhdlmike-labs/opendisplay-win).

### Windows receiver (beta)

`od-receiver.exe` turns a Windows 10 or 11 PC's screen into the display, for
a Mac, a Linux desktop or another Windows PC. It is a **beta**: testers ran an
earlier version, and the current code has had little use on real PCs yet.
Download `od-receiver-x86_64-pc-windows-msvc.zip` (or `-aarch64-` for Windows
on Arm) from the same release, unzip it and run `od-receiver.exe`. The exe is
not signed yet, so the same SmartScreen and Smart App Control notes apply.
Allow it through Windows Firewall on private networks (TCP 9000, UDP 9001).
Install, configuration, limits and troubleshooting:
[opendisplay.app/docs/windows/receiver](https://opendisplay.app/docs/windows/receiver/);
build and architecture: [windows/receiver/README.md](windows/receiver/README.md).

## Third-party projects

OpenDisplay's own apps cover the Mac, Linux and Windows senders and receivers for
iPhone, iPad, Mac, Android, Linux and Windows. Fans have also built their own clients
against the same protocol ([PROTOCOL.md](PROTOCOL.md)), for example for
de-Googled Android phones, iPads too old for the official app, or other
Linux senders. Requirements, install steps and comparisons are in the docs:
[opendisplay.app/docs/third-party](https://opendisplay.app/docs/third-party/).

**Older iOS receivers** ([docs](https://opendisplay.app/docs/third-party/older-ios/))
* [Francesco149/opendisplay (iOSLegacy)](https://github.com/Francesco149/opendisplay/tree/ios12-legacy-receiver/iOSLegacy) - the official receiver's code in a UIKit shell for iOS 12.2+ (iPad Air, iPad mini 2/3, iPhone 5s/6), built and installed yourself
* [cuongpham1/ipad-iphone-second-monitor-ios12-free](https://github.com/cuongpham1/ipad-iphone-second-monitor-ios12-free) - iOS 12 client for iPads and iPhones that cannot run the official app, prebuilt `.ipa`

**Linux senders** ([docs](https://opendisplay.app/docs/third-party/linux/))
* [cray2015/opendisplay-x11](https://github.com/cray2015/opendisplay-x11) - extend an X11 desktop onto an iPad over a USB cable; needs a free HDMI or DP++ port
* [tixwho/opendisplay-linux](https://github.com/tixwho/opendisplay-linux) - drive an iPhone or iPad from a Wayland desktop (KDE Plasma, Hyprland)

**Android receivers** ([docs](https://opendisplay.app/docs/third-party/android/))
* [gprot42/android-opendisplay](https://github.com/gprot42/android-opendisplay) - GrapheneOS receiver for de-Googled Pixel phones and tablets, Android 8.0+
* [josepacelli/opendisplay-android](https://github.com/josepacelli/opendisplay-android) - Android receiver, Android 8.0+, works with an unmodified Mac app

These are fan-made projects, not official builds. They are not affiliated
with OpenDisplay and are not maintained, reviewed, or supported by us, so
please report issues with them in their own repositories. Listing them here
also says nothing about our own plans: an official OpenDisplay app may still
ship for any of these platforms later.

### Optional native Screen Mirroring sender (experimental)

An opt-in [native Screen Mirroring helper](tools/native-screen-mirroring/README.md)
lets macOS Control Center drive the existing iPhone receiver without the Mac
sender app. It uses a separate UxPlay/Node bridge and is video-only. The bundled
installer discovers the phone automatically on the same Wi-Fi. See its review launcher, build
requirements and limitations before testing. The standard apps do not require
this helper or its dependencies.

If using this helper alongside an iPad through Apple Sidecar, **connect the iPad
first, then the iPhone**. On the tested Mac, the reverse order is blocked with
"Sidecar is not available while AirPlay Screen is active." See the helper's
[connection-order and recovery instructions](tools/native-screen-mirroring/README.md#using-an-ipad-and-iphone-together).

## How it works

```
MAC (sender)                                      iPHONE / iPAD (receiver)
CGVirtualDisplay  ← macOS believes a monitor is attached
   → ScreenCaptureKit (capture the virtual display)
   → VideoToolbox H.264 or HEVC (hardware, real-time)
   → TCP  [4-byte length][Annex B frame]  ═══════→  NWListener :9000
                                                      → AVSampleBufferDisplayLayer
   ← JSON control messages (hello, touch, scroll) ═══
   → CGEvent injection (click / drag / scroll)
```

The **phone listens and the Mac connects** — that ordering is what makes the
exact same code work over USB (via the `usbmuxd` daemon built into every
macOS install) and WiFi. An iPhone or iPad announces its panel pixels; a Mac
receiver announces the backing size of its current scaled display mode. The
sender creates an @2x `CGVirtualDisplay` with the corresponding logical working
area, negotiates a codec-safe stream raster, and streams the pixels back.

Everything that crosses the socket — framing, discovery, the video format,
every control message — is specified in [PROTOCOL.md](PROTOCOL.md). How the
protocol evolves across releases is covered in
[COMPATIBILITY.md](COMPATIBILITY.md).

`CGVirtualDisplay` is a **private CoreGraphics API** (the same one used by
BetterDisplay and DeskPad) — which is why the Mac sender ships as a direct
download instead of through the Mac App Store. The iPhone/iPad and Android
receivers are available in their respective app stores.

## Install

You need **two apps**: the Mac sender (captures and sends) and a receiver on
your iPhone, iPad or Android device (receives and displays). To use a
**second Mac** as the display, install `OpenDisplay Receiver` on it instead.

### Homebrew (Mac)

```sh
brew install --cask opendisplay           # the sender
brew install --cask opendisplay-receiver  # a Mac that should be the display
```

Both apps keep updating themselves via Sparkle after a Homebrew install.

### Prebuilt downloads (Mac)

Grab `OpenDisplay.dmg` from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest).
The app is signed with a Developer ID certificate and notarized by Apple, so it
opens with a plain double-click on macOS 14+ — no Gatekeeper warning. Open the
`.dmg` and drag the app to Applications.

For a Mac that should *be* the display, grab `OpenDisplayReceiver.dmg` from
the same release instead. It runs on macOS 12+ and is signed and notarized
the same way; both apps update themselves via Sparkle.

### iPhone app

Needs **iOS / iPadOS 15 or newer**. That reaches the 16.7.x line (iPad 5,
iPad Pro 1st gen, iPhone 8, iPhone X) and the 15.8.x line, where Apple left
the iPad Air 2, the iPad mini 4, the iPhone 6s, 7 and the first SE. If your
iPad can't be updated past 15.8, it can still be a second display
([#72](https://github.com/peetzweg/opendisplay/issues/72)). Apple Pencil
hover needs iPadOS 16.4 and a hover-capable iPad and Pencil pairing (see
[Apple's list](https://support.apple.com/guide/ipad/ipadc55b6c7a/ipados));
everything else works the same on every supported version.

- **App Store** (recommended): install the released app from the
  [App Store](https://apps.apple.com/us/app/opendisplay/id6780264891).
- **TestFlight** (early builds): join the public beta at
  [testflight.apple.com/join/3NYaY11c](https://testflight.apple.com/join/3NYaY11c).
- **Build from source**: open the project in Xcode, select your free Apple ID
  under Signing, hit Run. Takes ~2 minutes.

### Android app

Install the receiver on your phone or tablet, then open OpenDisplay on your computer.

- [Download the APK](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay-Android.apk) for Android 5.0 and later.
- [Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay) supports Android 7.0 and later. [Beta enrollment](Android/README.md#install) is optional.
- On Android 8.0 and later, use [Obtainium](https://github.com/ImranR98/Obtainium) to check GitHub for updates. Tap the badge on our [Android download card](https://opendisplay.app/#dl-android) or add `https://github.com/peetzweg/opendisplay` in Obtainium.

<a href="https://opendisplay.app/#dl-android"><img src="public/obtainium-badge.png" width="187" height="72" alt="Get it on Obtainium" /></a>

GitHub and Obtainium use the same signed APK. Google Play uses a different signing key.
Switching between Play and the GitHub APK requires uninstalling first, which clears local settings.

The [signing certificate](Android/README.md#verification-and-update-channels) for the GitHub APK has SHA-256
`194831ed7736f36d8b4b2655435956e6e0f246ed75648077ace7c7f64f97e9dd`.

## Quick start (from source)

### Prerequisites

```sh
brew install xcodegen   # project generation
```

Maintainers preparing a release should use the compatibility and publishing
checks in [RELEASING.md](RELEASING.md).

Xcode 15+ and a free or paid Apple developer account (to sideload the iOS
app onto your device).

### Build

```sh
git clone https://github.com/peetzweg/opendisplay.git
cd opendisplay
echo "DEVELOPMENT_TEAM=YOURTEAMID" > .env   # your Apple team ID, for signing
./generate.sh                               # runs xcodegen with your .env
xcodebuild -project OpenSidecar.xcodeproj -scheme OpenSidecarMac \
  -configuration Debug -derivedDataPath build build
xcodebuild -project OpenSidecar.xcodeproj -scheme OpenSidecariOS \
  -configuration Debug -destination 'generic/platform=iOS' \
  -derivedDataPath build -allowProvisioningUpdates build
```

(Or open `OpenSidecar.xcodeproj` in Xcode and hit Run on each target. Your
team ID is shown at [developer.apple.com/account](https://developer.apple.com/account)
under Membership, or just pick your team in Xcode's Signing pane.)

### Run (USB — recommended)

1. Install + open **OpenDisplay** on the iPhone (it listens on port 9000).
2. On the Mac, run `./run.sh` (or just open the app) — it talks to macOS's
   built-in `usbmuxd` directly and auto-connects over the cable. No tunnel
   tools needed.
3. Grant **Screen Recording** (for capture) and **Accessibility** (for touch)
   when macOS asks — one time each.
4. Drag a window onto your new display. Done.

### Run (WiFi)

Open the iPhone app, then pick **"iPhone (WiFi)"** from the Connection menu
in the Mac app. Discovery is automatic via Bonjour. USB has lower latency;
WiFi has no cable.

### Permissions checklist

macOS and iOS gate several things this app needs — most prompt on first use,
but some **fail silently** if denied or missed. The Mac app shows a live
permission status panel; the iPhone app has a settings screen (shake the
phone, or tap Settings & Help when idle).

| Where | Permission | Needed for | If missing |
|---|---|---|---|
| Mac | Screen Recording | capturing the display | black screen on the phone |
| Mac | Accessibility | touch/scroll input | taps do nothing |
| Mac | **Local Network** | WiFi discovery | no device in the Connection menu |
| iPhone | **Local Network** | WiFi discovery | Mac can't find the phone |

All live under **Privacy & Security** in System Settings (Mac) / Settings
(iPhone). The Local Network ones are only needed for WiFi mode — USB works
without them. If the prompt never appeared, toggle the entry manually or
force-quit and reopen the app.

### Getting the logs for a bug report

Both apps keep a local log of connection events. Nothing is uploaded anywhere;
the logs only leave a device when you share them.

- **Mac:** click **Logs** in the app panel. Finder opens with
  `~/Library/Logs/OpenDisplay` selected.
- **iPhone/iPad:** shake the device (or tap **Settings & Help** when idle), then
  open **Connection log**. Share hands the file to Mail, Messages or Files; copy
  puts the text on the clipboard for pasting straight into an issue.

The phone log is the half usually missing from a WiFi report: whether the
receiver ever announced itself, whether its listener restarted, whether the
decoder was failing. Attach both if you can.

## Roadmap

Tracked as [roadmap issues](https://github.com/peetzweg/opendisplay/issues?q=is%3Aissue+is%3Aopen+label%3Aroadmap) — pick one up if you'd like to contribute!

**Connectivity & distribution**
- [#16](https://github.com/peetzweg/opendisplay/issues/16) Encrypted WiFi transport with pairing code
- [ ] App Store release of the iOS app + notarized Mac downloads

**Input**
- [#4](https://github.com/peetzweg/opendisplay/issues/4) Apple Pencil with pressure and tilt
- [#5](https://github.com/peetzweg/opendisplay/issues/5) Right-click and multi-touch gestures
- [#6](https://github.com/peetzweg/opendisplay/issues/6) Hardware keyboard passthrough
- [#7](https://github.com/peetzweg/opendisplay/issues/7) On-screen modifier key sidebar

**Display & media**
- [#9](https://github.com/peetzweg/opendisplay/issues/9) Resolution & quality settings
- [#10](https://github.com/peetzweg/opendisplay/issues/10) HEVC encoding
- [#12](https://github.com/peetzweg/opendisplay/issues/12) Audio forwarding

**Experience**
- [#11](https://github.com/peetzweg/opendisplay/issues/11) Menu bar app mode with auto-connect
- [#13](https://github.com/peetzweg/opendisplay/issues/13) Battery & lifecycle awareness

**Exploratory**
- [#14](https://github.com/peetzweg/opendisplay/issues/14) Remote access beyond the local network
- [#15](https://github.com/peetzweg/opendisplay/issues/15) Additional client platforms

Done: prebuilt releases, built-in USB connectivity (no helper tools), WiFi via Bonjour, portrait mode, touch + two-finger scroll, performance overlay, iPad support, multiple devices at once ([#8](https://github.com/peetzweg/opendisplay/issues/8) — every connected device becomes its own extended display), a Mac as the display ([#17](https://github.com/peetzweg/opendisplay/issues/17), WiFi or Thunderbolt/Ethernet cable).

## Auto-update (macOS app)

The macOS app updates itself with [Sparkle](https://sparkle-project.org) —
an open-source framework, **not** a hosted service. Update checks hit only
our own infrastructure:

- The app reads an **appcast** feed hosted on the landing-page site:
  `https://opendisplay.app/appcast.xml` (`SUFeedURL` in `project.yml`).
- The release workflow (`.github/workflows/release.yml`, `build-mac` job)
  runs Sparkle's `generate_appcast` against the notarized `OpenDisplay.dmg`,
  signs it with the EdDSA key, commits the result to `public/appcast.xml`,
  and dispatches the Pages deploy — so the published feed points download
  links at the GitHub Release assets.
- Sparkle verifies both the EdDSA signature and Apple's notarization before
  installing. The app checks automatically in the background
  (`SUEnableAutomaticChecks`) and offers a manual **"Check for Updates…"**
  button next to **Quit** in the menu-bar window.

### Maintainer prerequisites (before auto-update goes live)

Auto-update is **scaffolded but inert** until the signing keys are in place.
The private signing key is **never** committed — it lives only as a CI
secret. To switch it on:

1. **Generate the key pair.** Run Sparkle's `generate_keys` once (it ships
   in the Sparkle SPM artifact bundle and in the release tarball at
   `bin/generate_keys`). It prints a **public** key and stores the
   **private** key in your login keychain.
2. **Public key →** paste it into `SUPublicEDKey` in `project.yml` (replace
   the `REPLACE_WITH_SUPUBLICEDKEY_FROM_generate_keys` placeholder), then
   re-run `xcodegen generate` and commit.
3. **Private key →** add it as the `SPARKLE_PRIVATE_KEY` GitHub Actions
   secret (export it with `generate_keys -x private_key.pem` if needed). The
   appcast step in `release.yml` no-ops gracefully while this secret is
   absent, so releases keep working until you're ready.
4. The **first appcast publishes on the next release** after both keys are
   set. Confirm `https://opendisplay.app/appcast.xml` resolves, then **test
   the full update flow on a real signed/notarized build** (check → download
   → verify → relaunch) — this can't be validated in CI.

## Contributing

Issues and PRs are very welcome — especially for the roadmap items above.

OpenDisplay is a production app that people rely on every day, so please read
[CONTRIBUTING.md](CONTRIBUTING.md) first: it explains the bar every change is
held to (no regressions for existing setups, mixed versions, every platform a
change touches, tests and hardware numbers).
The codebase is intentionally small: ~4 Swift files per platform, with
[Sparkle](https://sparkle-project.org) (SPM) as the macOS app's only
runtime dependency, for auto-update. The [How it works](#how-it-works)
section above is the architecture doc; see `Mac/CGVirtualDisplayPrivate.h`
for the private API surface.

Releases are automated with
[release-please](https://github.com/googleapis/release-please): use
[Conventional Commits](https://www.conventionalcommits.org) (`feat:`,
`fix:`, `docs:`, …) and a release PR with a generated changelog appears
automatically — merging it tags the release and attaches prebuilt
artifacts.

## License

[GPL-3.0](LICENSE) — Copyright (c) 2026 Philip Poloczek.

Free to use, study, and adapt. If you distribute a modified version it
must remain open source under the same license, with the original
attribution intact — improvements flow back to everyone instead of into
closed forks. (Versions up to v0.4.x were MIT-licensed; those releases
remain available under MIT.)

The "Get it on Obtainium" badge (`public/obtainium-badge.png`) is from
[Obtainium](https://github.com/ImranR98/Obtainium) (GPL-3.0).

---

*Keywords: iPhone second monitor Mac, iPad external display, free Sidecar
alternative, Duet Display alternative, open source screen extension macOS,
use iPhone as extra screen, virtual display Mac, USB second display.*
