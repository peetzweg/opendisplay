---
title: A spare Mac as the display
nav: Mac receiver
description: Install OpenDisplay Receiver (macOS 12 or later) on a spare Mac so another Mac extends onto it over WiFi or a direct cable, then name it, go full screen, set its size, and know how it sleeps and shuts down.
order: 4
updated: 2026-12-14
---

**OpenDisplay Receiver** turns a spare Mac into an extra display for the
Mac running [OpenDisplay](/docs/mac/install/). It shows up on the sending
Mac like an iPad would and becomes a real extended Retina display.

It needs only **macOS 12 Monterey** or later, so Macs from around 2015 on
qualify, even though the sending Mac needs macOS 14.

## Install

Get `OpenDisplayReceiver.dmg` from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplayReceiver.dmg),
open it and drag **OpenDisplay Receiver** to Applications. Like the sender it
is universal, signed and notarized, and updates itself (**Check for
Updates…** in its window).

Or with [Homebrew](https://brew.sh):

```sh
brew install --cask opendisplay-receiver
```

Open it, and it waits for a Mac to connect. It listens on port 9000; if the
macOS firewall asks whether to accept incoming connections, allow them.

![The OpenDisplay Receiver window while a Mac is connected: This Mac as a display with a green Connected status, the Name field set to Spare Mac, and the Shared mouse and keyboard and Performance overlay switches, both off, each with its explanation](/docs/mac/receiver@2x.webp)

## Connect

On the sending Mac, open OpenDisplay. The spare Mac appears in its
**Devices** list under its name; click **Connect**. Over WiFi, both Macs need
to be on the same network.

For a cable, connect the two Macs with a **Thunderbolt or USB4** cable (macOS
sets up a Thunderbolt Bridge network between them), an **Ethernet** cable or
adapters, or, with recent macOS on both Macs, a **USB-C data cable** (approve
the *allow accessory to connect* prompt on each Mac). Older Macs with a
Thunderbolt 1 or 2 port, the one shaped like Mini DisplayPort, work with a
Thunderbolt 3 to 2 adapter and a Thunderbolt 2 cable.

- The sending Mac moves the session onto the cable by itself, even when you
  plug it in mid-session, and its device row says **Cable**.
- A spare Mac that appears on the direct cable connects by itself, unless you
  disconnected it there since OpenDisplay last started.
- Unplugging the cable ends the session.

The picture is the same over any of these cables: a Thunderbolt cable is not
sharper than a USB-C data cable. The stream uses at most 18 Mb/s.

## The window

The picture opens in a window, and goes full screen by default. Use the green
button in the window's corner to switch between full screen and a window;
the receiver remembers your choice for the next time. Full screen shows the
display at its real size; a window scales the picture and looks a little
softer.

Closed the window while the picture still streams? **Show Window** in the
receiver's panel brings it back.

## The receiver's settings

| Setting | What it does |
|---|---|
| **This Mac as a display** | *Waiting for a computer…* while it listens, *Connected* while a Mac streams to it, and the stream's size and frame rate. |
| **Name** | How this Mac appears in the other Mac's Devices list. Empty uses the computer's name. |
| **Use this Mac's mouse on the stream** | Point, click, drag, right-click and scroll on the video with this Mac's own trackpad or mouse. On by default. See [Mac to Mac](/docs/mac/mac-to-mac/#the-other-way-the-spare-macs-own-trackpad-and-keyboard). |
| **Use this Mac's keyboard on the stream** | While the video window is in front and the pointer is over the video, this Mac's keys type on the sending Mac. Command-Shift-Escape pauses and resumes that. On by default. |
| **Also over WiFi (not encrypted)** | Shown while the keyboard switch is on. Lets keystrokes go over WiFi as well as a direct cable. Off by default. |
| **Shared mouse and keyboard** | Use this Mac itself with the sending Mac's mouse and keyboard, over a direct cable. See [Mac to Mac](/docs/mac/mac-to-mac/). |
| **Performance overlay** | Frame rate, bitrate, frame timing and latency graphs at the bottom of the video window while streaming. |

**Logs** at the bottom opens the log files in Finder for a bug report, and
**Quit** ends the session: the sending Mac removes the display instead of
waiting for it.

## Size and sharpness

The desktop's default size is what the spare Mac is set to in its own
*System Settings > Displays*. On top of that, the sending Mac's
[Display size](/docs/mac/display-size/) makes it larger or smaller per
device.

A Retina Mac gets a Retina desktop, sent 1:1 up to what the video can carry:
5120 × 2880 pixels with HEVC (an Apple silicon sender and a receiver that
decodes HEVC in hardware: Apple silicon, and most Intel Macs from 2017 on),
4096 × 2304 with H.264 otherwise. A Mac without a Retina screen, such as a
2013 iMac, gets its own 2560 × 1440 desktop at 1x, sent 1:1 at 60 fps.

## Sleep and power

- While a Mac streams to it, the spare Mac stays awake, and it wakes its
  screen when a stream starts.
- When its screen goes to sleep anyway (closing the lid, for example), it
  tells the sending Mac, which removes the display and connects again once
  the screen wakes.
- Over a direct cable, the sending Mac can **shut it down**: the power
  button in its device row, after a confirmation. Apps on the spare Mac with
  unsaved changes can still stop the shutdown.

## Mouse and keyboard

Over a direct cable, the sending Mac's mouse and keyboard can also work on
the spare Mac itself: push the pointer against an edge of the OpenDisplay
window for a moment (the top edge in full screen) and you are on the spare
Mac's own desktop. See
[One mouse and keyboard for two Macs](/docs/mac/mac-to-mac/).

The spare Mac's own mouse and keyboard act on the spare Mac only; they do not
control the sending Mac.
