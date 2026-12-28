---
title: Install the Mac app
nav: Install
description: Install OpenDisplay, the Mac sender, from the DMG or with Homebrew, find it in the menu bar, Dock or neither, grant Screen Recording, Accessibility and Local Network, and keep it up to date.
order: 1
updated: 2026-12-15
---

The Mac app, **OpenDisplay**, needs macOS 14 Sonoma or later. It is a
universal app: the same download runs natively on Apple silicon and on Intel
Macs.

## Download

Get `OpenDisplay.dmg` from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay.dmg),
open it and drag **OpenDisplay** to Applications. The app is signed with a
Developer ID and notarized by Apple, so it opens with a normal double-click.

Or install it with [Homebrew](https://brew.sh):

```sh
brew install --cask opendisplay
```

It is not in the Mac App Store: it creates its displays with a macOS
interface that App Store apps may not use.

This is the sending half. The device that shows the display needs a
receiver app of its own; [Connect a device](/docs/mac/connect/) says which
one. To make a spare **Mac** the display, install
[OpenDisplay Receiver](/docs/mac/receiver/) on that Mac.

## Where the app lives

By default OpenDisplay sits in the **menu bar**. Its icon, two devices side
by side, is filled while a device is connected. Click it to open the panel
with the device list and the settings.

Use **Language** (语言) above Permissions to follow macOS or switch the
sender panel between English and Simplified Chinese during a session.
The choice stays on this Mac. Live status messages, some tooltips, system
dialogs and the receiver keep their own language.

**Show app in** in the panel moves it:

| Show app in | What you get |
|---|---|
| Menu bar | The menu bar icon opens the panel. The default. |
| Dock | A Dock icon and a regular window named OpenDisplay. |
| Background only | No menu bar or Dock icon. Streaming keeps running. Open the app again from Spotlight or Finder to show its window. |

![The OpenDisplay panel's settings: Mode set to Extend, Quality set to Best with its explanation, Show app in, Display layout with an Arrange Displays button, and three Permissions rows with green checkmarks for Screen Recording, Accessibility and Local Network](/docs/mac/sender-settings@2x.webp)

## Permissions

macOS asks for up to three permissions (Local Network only on macOS 15 and
later). The **Permissions** section at the bottom
of the panel shows each one with a green checkmark when it is granted.

| Permission | What it is for | Without it |
|---|---|---|
| Screen Recording | Capturing the display | The device shows no picture |
| Accessibility | Touch input from the device, and sharing this Mac's mouse and keyboard with a [receiving Mac](/docs/mac/mac-to-mac/) | Taps on the device do nothing |
| Local Network | Finding devices over WiFi, and spare Macs on any connection | No WiFi device or spare Mac appears in the list. An iPhone, iPad or Android device on a cable works without it |

For Screen Recording or Accessibility, when it is missing, the row has two
buttons:

- **Grant…** asks macOS for it. If you dismissed the macOS dialog once
  already, this adds OpenDisplay to the list in System Settings instead; turn
  the switch on there.
- **Open Settings** opens the matching page under *System Settings > Privacy
  & Security*.

The Local Network row has only **Open Settings**. macOS has no way to ask
whether Local Network is allowed, so that row shows an orange question mark
until the first WiFi device turns up, and a red cross with *Off for
OpenDisplay on this Mac* once macOS has blocked the search. The device needs
the Local Network permission too: on an iPhone or iPad it is under
*Settings > Privacy & Security > Local Network*.

While OpenDisplay captures a display, macOS shows its purple screen-recording
indicator in the menu bar. It does that for every app that records the
screen.

## Updates

OpenDisplay checks for updates by itself and offers each new version.
**Check for Updates…** at the bottom of the panel checks right away. This
also works after a Homebrew install.

## Uninstall

Click **Quit** at the bottom of the panel and move OpenDisplay from
Applications to the Trash, or run `brew uninstall --cask opendisplay`.
