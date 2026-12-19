---
title: OpenDisplay on Windows
nav: Windows
description: The OpenDisplay Windows sender and receiver (beta) for Windows 10 and 11. The sender extends a PC's desktop onto an iPhone, iPad, Android device or another computer; the receiver makes a PC the display. What they do, what beta means, and how to start.
order: 15
updated: 2026-12-16
---

OpenDisplay has two Windows apps, one for each direction. Both ship in every
OpenDisplay release, with the same version number as the other apps, as zips
for x64 and Arm64 without an installer.

## What the Windows sender does

The [Windows sender](/docs/windows/sender/) extends a Windows PC's desktop
onto OpenDisplay receivers: an iPhone, iPad or Android device running the
OpenDisplay app, or a Mac, Linux or Windows computer running a receiver. With
its virtual display driver, Windows gets an extra monitor that you arrange
and drag windows onto like any other, one for each device, up to four at
once, each with its own display size; without it, it can mirror a screen you
choose. It connects over Wi-Fi to a receiver you connect, or a USB cable to
an iPhone, iPad or Android device. On Windows on Arm it mirrors only. Touch,
scrolling and Apple Pencil on the receiver work on the PC.

It is an app with a window like the Mac app's and an icon in the
notification area, `OpenDisplay.exe`, with `od-sender.exe` as its
command-line twin, and encodes H.264 on the GPU through Media Foundation.

## What the Windows receiver does

The [Windows receiver](/docs/windows/receiver/), `od-receiver.exe`, turns a
Windows PC's screen into an OpenDisplay display: a Mac running the
OpenDisplay app, or a Linux or Windows computer running the OpenDisplay
sender, extends its desktop onto the PC like onto a second monitor. The PC
shows the picture fullscreen on one monitor, draws the sender's cursor, and
sends mouse, touch and pen input back (the Linux sender ignores pen input for
now).

It is a small tray app, decoding H.264 on the GPU through Media Foundation,
with a software fallback.

> **The stream is not encrypted.** Use it on a network you trust, and open
> the firewall on private networks only.

## It is a beta

Both apps started as community contributions (the receiver as
[#416](https://github.com/peetzweg/opendisplay/pull/416)) and have been
reworked onto the code the Linux apps share. Testers ran the original
versions on their PCs. The current code is built and tested in CI on x64 and
Arm64 Windows and has run in an Arm64 virtual machine, but has had little use
on real PCs since. So:

- expect rough edges, and tell us about them with the
  [Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml);
- there is no installer and no auto-update yet, and the exes are **not
  signed** yet, so Windows warns before the first start;
- settings, menu items and command-line flags may still change between
  releases.

A report that it works on your PC is as useful as a bug report. For the
sender, include the output of `od-sender doctor` and a log; see
[Reporting a problem](/docs/windows/sender/#reporting-a-problem) for the
sender and [for the receiver](/docs/windows/receiver/#reporting-a-problem).

## Requirements

- Windows 10 or 11, x64 or Arm64. Arm64 builds have run only in a virtual
  machine so far, not on a real Windows on Arm PC.
- A graphics driver with Direct3D 11. Both apps need it even when they encode
  or decode in software (a virtual machine with only the basic display
  adapter cannot stream).
- **Sender:** Windows 10 version 1903 or later. For USB, Apple Devices (for
  an iPhone or iPad) or Android SDK Platform-Tools (for Android); see
  [USB](/docs/windows/sender/#usb).
- **Receiver:** Windows 10 version 1703 or later, and Direct3D 11 feature
  level 11.0. Windows N editions need the
  [Media Feature Pack](https://support.microsoft.com/en-us/windows/media-feature-pack-for-windows-n-8622b390-4ce6-43c9-9b42-549e5328e407).
- The other side: the OpenDisplay app on an iPhone, iPad
  ([App Store](https://apps.apple.com/us/app/opendisplay/id6780264891)) or
  Android device
  ([Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay), [Obtainium or the direct APK](/docs/android/)),
  or the [OpenDisplay Mac apps](https://github.com/peetzweg/opendisplay/releases/latest)
  or [Linux apps](/docs/linux/), in a current version.

## Get started

**To extend this PC onto another device:**

1. [Download the sender](/docs/windows/sender/#install) from the latest
   release and unzip it.
2. Start `OpenDisplay.exe` and
   [install the virtual display driver](/docs/windows/sender/#the-virtual-display-driver)
   from its tray menu (right-click the icon).
3. Open OpenDisplay on the receiver, and plug it in, or click the icon and
   then **Connect** next to it in the window. It becomes a second screen
   within a few seconds.

**To use this PC as the display:**

1. [Download and start the receiver](/docs/windows/receiver/#install) from
   the latest release.
2. Allow it through Windows Firewall on private networks when Windows asks.
3. Pick the PC in the sender. The receiver's screen tells you its name.
