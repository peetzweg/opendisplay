---
title: Troubleshooting the Mac app
nav: Troubleshooting
description: Fix common problems with the OpenDisplay Mac app and OpenDisplay Receiver (no device in the list, no picture, taps that do nothing, hitches on WiFi, a display in the wrong place, no notifications) and collect logs for a bug report.
order: 6
updated: 2026-12-15
---

## Start with the panel

The panel of the Mac app shows most problems directly:

- **Permissions** at the bottom: every row should have a green checkmark. A
  red cross or an orange question mark comes with an explanation and the
  buttons to fix it; see [Permissions](/docs/mac/install/#permissions).
- **Devices**: each row's second line says how the device is connected and
  what it is doing, and a red dot means it failed. **Retry** starts a failed
  connection over.

## Common problems

| What you see | What to check |
|---|---|
| *No devices found* in the list | The device has its OpenDisplay receiver app ([which one](/docs/mac/connect/)), open and in the foreground. For WiFi, both are on the same network and Local Network is allowed on the Mac and on the device. For a cable, see the next rows. |
| A WiFi device does not appear | Local Network: *System Settings > Privacy & Security > Local Network* on the Mac and *Settings > Privacy & Security > Local Network* on an iPhone or iPad. Both prompts can be missed silently. An iPhone, iPad or Android device on a cable needs neither; a spare Mac needs it on the Mac even over a cable. |
| An iPhone or iPad on a cable does not appear | The cable carries data (a charge-only cable does not work), the device is unlocked and trusts this Mac, and the OpenDisplay app is open on it. Avoid hubs and adapters you are not sure about. |
| The device shows no picture | Screen Recording is granted for OpenDisplay. |
| Taps and scrolls on the device do nothing | Accessibility is granted for OpenDisplay. |
| An Android device on a cable does not appear | The device is in its default USB mode or file transfer (not PTP, MIDI or tethering), and you ticked **Always** on the USB accessory prompt. With USB debugging on, run `adb kill-server` on the Mac. See [Android](/docs/third-party/android/#over-a-usb-cable). |
| A spare Mac does not move onto the cable | The cable is one of those listed under [Connect](/docs/mac/receiver/#connect), and with a USB-C cable you approved the *allow accessory to connect* prompt on both Macs. |
| The picture hitches on WiFi | Set AirDrop on the sending Mac to *Contacts Only* or *No One*. Try **Fast** quality, or a cable. See [Which settings to use](/docs/mac/display-size/#which-settings-to-use). |
| Text looks soft | Quality is **Best**, Display size is **Default**, and the picture is full screen on the device. See [Why some sizes look softer](/docs/mac/display-size/#why-some-sizes-look-softer). |
| The resolution set in System Settings goes back | OpenDisplay sets the size of its displays itself. Use [Display size](/docs/mac/display-size/) instead. |
| The display is on the wrong side of the screen | Drag it in *System Settings > Displays* (**Arrange Displays…** in the panel). OpenDisplay remembers the spot per device. |
| A purple recording indicator in the menu bar | Normal: macOS shows it for every app that captures the screen. |
| No notifications while a device is connected | macOS hides them while the screen is shared. Turn on *System Settings > Notifications > Allow notifications when mirroring or sharing the display*. |
| The device locked and its display vanished | On purpose: the display comes back when the device is unlocked. |
| The Mac app's icon is gone | **Show app in** is set to *Background only*. Open OpenDisplay again from Spotlight or Finder to show its window. |

## Logs for a bug report

Both Mac apps keep a local log of connection events. Nothing is uploaded; a
log leaves the Mac only when you share it.

- **OpenDisplay:** click **Logs** at the bottom of the panel. Finder opens
  with the log files in `~/Library/Logs/OpenDisplay` selected.
- **OpenDisplay Receiver:** click **Logs** at the bottom of its window. Its
  logs are in `~/Library/Logs/OpenDisplay Receiver`.
- **iPhone or iPad:** shake the device, or tap *Settings & Help* while it is
  idle, then open *Connection log*.

Attach the logs from both sides to a
[GitHub issue](https://github.com/peetzweg/opendisplay/issues), with the
macOS version, the Mac model and the device.
