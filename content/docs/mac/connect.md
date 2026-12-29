---
title: Connect a device to the Mac
nav: Connect
description: Connect an iPhone, iPad, Android device, PC or spare Mac to the OpenDisplay Mac app over a cable or WiFi, read the Devices list, extend or mirror, arrange the new display, and stop again.
order: 2
updated: 2026-12-15
---

The device needs its own OpenDisplay app, the receiver: the iPhone and iPad
app from the [App Store](https://apps.apple.com/app/id6780264891), the Android
app from [Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay), [Obtainium or the direct APK](/docs/android/),
[OpenDisplay Receiver](/docs/mac/receiver/#install) on a spare Mac, or the
[Linux](/docs/linux/receiver/) or [Windows](/docs/windows/receiver/)
receiver. Open it first and keep it in the foreground. The Mac app lists
every device it can reach under **Devices** in its panel.

## Over a cable

A cable gives steadier latency than WiFi. It does not need to be fast: the
stream uses at most 18 Mb/s.

- **iPhone or iPad:** plug it into the Mac with a USB cable that carries
  data (a charge-only cable does not work; USB 2.0 is plenty). Unlock it and
  accept *Trust This Computer* if it asks. The Mac connects by itself, and the
  row says **USB**.
- **A spare Mac** running [OpenDisplay Receiver](/docs/mac/receiver/):
  connect the two Macs with a Thunderbolt or USB4 cable, an Ethernet cable,
  or, with recent macOS on both Macs, a USB-C data cable (approve the
  *allow accessory to connect* prompt on each Mac). The row says **Cable**.
- **Android:** plug it into the Mac and click it in **Devices** the first
  time. Android asks to open OpenDisplay for the USB accessory: tick
  **Always**. From then on, plugging in is enough, and the row says **USB**.
  The device's USB file transfer is off while it is connected. See
  [Android](/docs/third-party/android/#over-a-usb-cable).

The Mac moves a running WiFi session onto the cable as soon as you plug it
in, without rebuilding the display. Unplugging an iPhone or iPad moves the
session back to WiFi when the device is also on the network; otherwise the
Mac retries for a few seconds and then ends it. Unplugging the cable to a
spare Mac ends that session: pulling the cable is how you stop it.

## Over WiFi

Put the device on the same network as the Mac and open the OpenDisplay app
on it. It appears in **Devices** with **WiFi** under its name. Click
**Connect**.

A device you connected over WiFi before connects again by itself when the Mac
app starts, if it is around at that moment. A device that turns up later
waits for you to click **Connect**.

WiFi needs the Local Network permission on both sides; see
[Permissions](/docs/mac/install/#permissions). If a device does not appear,
see [Troubleshooting](/docs/mac/troubleshooting/).

## The Devices list

![A connected device row in the Devices list: a green dot, the name Spare Mac, the line "Cable · Extending to Mac (3024×1900)", a button with two diagonal arrows and a Disconnect button](/docs/mac/sender-device-row@2x.webp)

Each row shows the device's name, how it is reached (**USB** or **WiFi**,
and **Cable** for a spare Mac connected over a cable) and what it is doing, for example *Extending to iPad (2732×2048)*.
The dot is green while the picture streams, orange while it starts or
reconnects, and red when it failed. The buttons on the right:

| Button | What it does |
|---|---|
| **Connect** | Connects a device that is listed but not connected. |
| **Disconnect** | Ends this device's session and removes its display. |
| Two diagonal arrows | Opens **Display size** for this device; see [Display size](/docs/mac/display-size/). Extend mode only. |
| Power symbol | Shuts down a receiver on a direct cable (a spare Mac or a Linux machine), after asking. Apps on it with unsaved changes can still stop the shutdown. |
| **Retry** | Starts a connection over that failed to start. |

**Disconnect All** at the top ends every session. The line at the bottom of
the panel says how many devices are connected, or *Idle*.

## Switching between touch and the Mac mouse

Enable **Separate local and forwarded pointer input over USB** on the
sending Mac and reconnect. This optional setting uses the existing
Accessibility permission to distinguish moves posted by OpenDisplay.
The receiver sees a fresh position when control changes hands. Both
devices still share one system cursor. Input separation is USB only, even
when mouse smoothing is enabled over WiFi.

## Several devices

Connect as many devices as you like. Each one gets its own display and its
own connection, so one device dropping out does not affect the others.

## Extend or Mirror

**Mode** at the top of the settings decides what the devices show:

- **Extend**, the default: each device becomes an extra display. Drag windows
  onto it like onto any monitor. Its size is set per device with
  [Display size](/docs/mac/display-size/).
- **Mirror**: each device shows your Mac's main display as it is. No new
  display is created, so there is no Display size; the main display's
  resolution decides the picture.

Changing the mode restarts every connection.

## Arrange the display

Each device appears in *System Settings > Displays* as its own display, named
after the device. **Arrange Displays…** next to *Display layout* opens that
page, where you drag it to the side of your screen where the device stands.

OpenDisplay remembers where you put each device's display and puts it back
there the next time the device connects, over the cable or WiFi alike.

Leave the resolution in System Settings alone: OpenDisplay sets the size of
its displays itself and puts its own size back. Use
[Display size](/docs/mac/display-size/) instead.

## Smooth mouse motion over USB and WiFi

If a mouse connected to your Mac jumps while moving quickly on an iPad,
enable **Smooth mouse motion over USB** on the Mac. To extend the same
setting to WiFi, enable **Also use mouse pacing on WiFi** and reconnect.
This optional experiment uses the existing Accessibility permission to
listen for movement. It changes only the pointer drawn on the receiver.
It can delay that pointer by up to about 24 ms while spreading out a
batch. Dragging follows the current position. Turn it off and reconnect
to return to ordinary sampling.

## Rotate

Turn an iPhone, iPad or Android device and the display rebuilds itself in the
new orientation, as a portrait or landscape monitor.

## Stop

- **Disconnect** in a device's row ends that device's session, and
  **Disconnect All** ends them all. A device on a cable then stays
  disconnected until you click **Connect**, so it does not come straight back.
  For a spare Mac this holds until OpenDisplay quits; an iPhone, iPad or
  Android device stays disconnected across restarts too.
- Stopping the recording from the macOS screen-recording indicator in the
  menu bar does the same as **Disconnect**.
- **Quit** at the bottom of the panel ends every session and quits the app.
- When the device locks, or a spare Mac's screen goes to sleep, the Mac
  removes that display, so no window or pointer is stranded on a screen
  nobody sees. It connects again once the device is unlocked or the screen
  wakes.
