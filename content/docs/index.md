---
title: OpenDisplay documentation
nav: Docs
description: How to set up and use OpenDisplay, the free, open-source way to turn a spare iPhone, iPad, Mac, Android device, Linux machine or Windows PC into a second monitor.
order: 0
updated: 2026-12-18
---

## What OpenDisplay is

OpenDisplay turns a device you already own into a real extended display: your
computer gains a new monitor, and you drag windows onto it like onto any other
screen. It is a free, open-source alternative to Apple Sidecar, Duet Display
and Luna Display, licensed under GPL-3.0. There is no account, no server and
no telemetry: one direct connection between the two devices.

It always takes **two apps**:

- a **sender** on the computer whose desktop gets extended. It creates a
  virtual display, captures it, encodes it as H.264 and streams it;
- a **receiver** on the device that shows the display. It decodes the stream
  and sends taps and scrolls back as pointer input.

All senders and receivers speak the same
[protocol](https://github.com/peetzweg/opendisplay/blob/main/PROTOCOL.md), so
any receiver works with any sender.

## Platforms

| | Sender | Receiver |
|---|---|---|
| **macOS** | [Mac app](/docs/mac/install/), macOS 14+ | [OpenDisplay Receiver](/docs/mac/receiver/), macOS 12+ |
| **iPhone and iPad** | | [App Store](https://apps.apple.com/app/id6780264891), iOS / iPadOS 15+ |
| **Android** | | [APK](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay-Android.apk) (5.0+), [Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay) (7.0+) or [Obtainium](/docs/android/#install-with-obtainium) (8.0+) |
| **Linux** | [Linux sender](/docs/linux/) | [Linux receiver](/docs/linux/receiver/) |
| **Windows** | [Windows sender](/docs/windows/sender/) (beta), Windows 10+ | [Windows receiver](/docs/windows/receiver/) (beta), Windows 10+ |

Install the sender on the computer and a receiver on every device that
should show its display. Each sender works with each receiver in the table,
over WiFi and, where both ends support it, a cable. One feature needs a
particular pair: [one mouse and keyboard for two Macs](/docs/mac/mac-to-mac/)
works only between the Mac app and OpenDisplay Receiver.

For Android, see [how to install and update the receiver](/docs/android/).
The [home page](/) has download links and the FAQ for iPhone and iPad.

## Mac

For the Mac app and OpenDisplay Receiver, start with the
[Mac overview](/docs/mac/), then:

- [Install the Mac app](/docs/mac/install/), from the download or Homebrew,
  and grant its permissions
- [Connect a device](/docs/mac/connect/) over a cable or WiFi, extend or
  mirror, arrange and stop
- [Change the resolution and display size](/docs/mac/display-size/) per
  device, and the quality
- [Use a spare Mac as the display](/docs/mac/receiver/)
- [One mouse and keyboard for two Macs](/docs/mac/mac-to-mac/)
- [Troubleshooting](/docs/mac/troubleshooting/)

## Linux

For the Linux sender and receiver, start with the
[Linux overview](/docs/linux/), which lists the tested and experimental
desktops, then:

- [Install the sender](/docs/linux/install/)
- [Use it](/docs/linux/usage/): first run, picking a receiver, several devices,
  workspaces, start on login
- [Configure it](/docs/linux/configuration/) with `sender.toml`
- [Notes per desktop](/docs/linux/desktops/): Hyprland, Sway, KDE Plasma, GNOME
- [Use a Linux machine as the display](/docs/linux/receiver/)
- [Troubleshooting](/docs/linux/troubleshooting/)

## Windows

The Windows apps (beta) run on Windows 10 and 11. The sender extends a PC's
desktop onto an iPhone, iPad, Android device or another computer; the
receiver makes a PC the display for the Mac app or a Linux or Windows sender:

- [What the Windows beta means and what it needs](/docs/windows/)
- [Install and use the sender](/docs/windows/sender/), with its virtual
  display driver
- [Install, configure and troubleshoot the receiver](/docs/windows/receiver/)

## Third-party apps

Community projects use the same protocol. The [third-party apps guide](/docs/third-party/)
compares clients for older iOS devices and alternative Linux and Android setups.

- [Older iPhones and iPads (iOS 12)](/docs/third-party/older-ios/)
- [Linux senders](/docs/third-party/linux/), including a packaged X11 app
- [Android receivers](/docs/third-party/android/), including GrapheneOS

## Help and feedback

Questions, bugs and reports that something works go to
[GitHub issues](https://github.com/peetzweg/opendisplay/issues). The source,
including these pages, is on
[GitHub](https://github.com/peetzweg/opendisplay).
