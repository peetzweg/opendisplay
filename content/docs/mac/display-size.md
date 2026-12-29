---
title: Resolution and display size
nav: Display size
description: Change the resolution of each device's display from the OpenDisplay Mac app with Display size (Larger Text, Default, More Space, Native), pick Best, Balanced or Fast quality, and see which settings give the sharpest or smoothest picture.
order: 3
updated: 2026-12-14
---

Two settings shape the picture, and they do different things:

- **Display size**, per device, sets how big the desktop on that device is:
  larger text, or more room for windows.
- **Quality**, for all devices, sets how much detail goes over the
  connection: the sharpest picture, or lower latency.

## Change a device's display size

In [Extend mode](/docs/mac/connect/#extend-or-mirror), every connected
device has a button with two diagonal arrows in its row, next to
**Disconnect**. Click it to open **Display size**:

![The Display size popover with four choices, each with the desktop size it gives on a spare Mac with a 3024 × 1900 pixel screen: Larger Text, looks like 1210 × 760; Default, selected, looks like 1512 × 950; More Space, looks like 1890 × 1188; Native (1x), looks like 3024 × 1900](/docs/mac/display-size@2x.webp)

Each choice shows the desktop it gives on that device, as *Looks like
width × height* in points, the way macOS labels its own display sizes. The
display changes size as soon as you pick one.

| Choice | Desktop | Good for |
|---|---|---|
| **Larger Text** | 80% of Default each way: everything bigger | Reading from a distance, a small device |
| **Default** | The device's own size at Retina sharpness | Most uses |
| **More Space** | 125% of Default each way: everything smaller | More windows side by side |
| **Native (1x)** | One point per pixel of the device, at 1x | The most room, with the smallest text |

What *Default* is depends on the device:

- **iPhone, iPad and Android:** half the panel's pixels at 2x, so it looks
  as sharp as the device's own apps. A device without a high-density screen
  gets its own pixels at 1x.
- **A spare Mac:** what that Mac is set to in its own *System Settings >
  Displays*. Change it there to change the default; Display size on the
  sending Mac then works from that.

A choice that gives the same desktop as Default says *(same as Default)*.

**The choice is remembered per device**, over the cable and WiFi, in
portrait and landscape, and across reconnects and restarts. The size scales
with the orientation: turn an iPad and its Default desktop turns with it.

On the sending Mac, Display size is the only place to change the resolution. Setting a
resolution for an OpenDisplay display in *System Settings > Displays* does not
stick, because OpenDisplay puts its own size back.

### Why some sizes look softer

The sharpest picture is one the device shows 1:1, one pixel sent for every
pixel on its screen. **More Space** and **Native (1x)** can ask for a desktop
with more pixels than the device has, or than the video can carry; the Mac
then scales the picture down once before sending it, and text is a little
softer. **Larger Text** sends fewer pixels and is also the smoothest.

Two limits come from macOS and the video codec:

- macOS runs a Retina (2x) display only when its short side is at least 526
  points. On a small iPhone the desktop is raised to that and scaled down to
  the phone's screen. If macOS refuses a Retina size anyway, OpenDisplay runs
  the Native (1x) desktop instead.
- A receiving Mac takes video up to 5120 × 2880 pixels with HEVC and
  4096 × 2304 with H.264. A Default desktop that would need more is made a little smaller so
  that it is still sent 1:1.

## Quality

**Quality** in the panel applies to every device:

| Quality | Pixels sent | Bitrate | What the panel says |
|---|---|---|---|
| **Best**, the default | All of them | 18 Mb/s | Highest safe detail for this sender and display. |
| **Balanced** | 75% each way | 10 Mb/s | Lower capture resolution for less latency and bandwidth. |
| **Fast** | 50% each way | 6 Mb/s | Lowest latency and bandwidth, with a softer image. Good for WiFi. |

Quality does not change the size of the desktop, only how much of its detail
is sent: Balanced and Fast are softer, but encoding is faster, so motion is
smoother and latency lower. Changing it restarts every connection.

## Frame rate and codec

There is no frame rate setting. The stream runs at up to 60 frames per
second, and lower when the device or the Mac's video encoder cannot keep up
with a very large picture.

There is no codec setting either. OpenDisplay sends HEVC when the sending
Mac has Apple silicon and the device can decode HEVC, and H.264
otherwise.

**Experimental iPad exception**. In the iPad receiver, enable **Up to
120 fps over USB** or **Up to 120 fps over WiFi** in Settings & Help.
The two switches are independent. Reconnect to an updated Apple silicon Mac. A 120 Hz screen, hardware decoding
and a compatible H.264 stream at the selected size are required. The Mac
keeps the existing bitrate target, so moving detail may be softer. A
mirrored desktop is also limited by its source. Use the performance
overlay to check reception during motion. Disable the option and reconnect
to restore the default codec policy.

## Which settings to use

The defaults are already the sharpest setup: **Best**, **Default**, and on
the device the picture fullscreen. Then:

- **Reading, writing and code:** Default and Best.
- **Video and fast animation:** Fast, or one step towards Larger Text, which
  sends fewer pixels and runs smoother.
- **Hitches on WiFi:** set AirDrop on the sending Mac to *Contacts Only* or
  *No One* (Control Center, AirDrop). With *Everyone*, the Mac's WiFi pauses
  for about 75 ms twice a second to look for nearby devices, and the picture
  hitches each time. A cable avoids WiFi altogether.

A big spare Mac is the most demanding receiver. Measured with an M5 Pro
MacBook Pro sending to a 2017 5K iMac over a cable, with HEVC:

| iMac display setting | Quality | Desktop | Video sent | Motion |
|---|---|---|---|---:|
| Default | Best | 2560×1440 | 5120×2880, 1:1 | about 30 fps |
| Default | Fast | 2560×1440 | 2560×1440 | about 58 fps |
| 1600×900 | Best | 1600×900 | 3200×1800, 1:1 | about 55 fps |

So on a 5K iMac, Default with Best is the sharpest, and one or two steps
towards Larger Text keeps text crisp at close to 60 fps. The
[README](https://github.com/peetzweg/opendisplay#faq) has the full table and
how it was measured.
