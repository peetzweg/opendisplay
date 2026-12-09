# "iPad (OpenDisplay)" audio device

A small Core Audio driver (an AudioServerPlugIn) that adds a Mac output
device named **iPad (OpenDisplay)**. You select it the way you'd select an
AirPlay speaker. Whatever plays to it is looped back to OpenDisplay, which
sends it to the iPad over its own connection (PROTOCOL.md 6.8). The iPad
plays it through its speakers or headphones.

- **Volume and mute are native.** The device has its own volume and mute
  controls. The Mac's volume keys, the menu-bar slider and System Settings
  set them, and macOS shows its usual volume overlay. They're applied to the
  sound before it leaves the Mac, so they set what the iPad plays. The iPad's
  own volume buttons set its output level on top.
- **Format:** 48 kHz, stereo, 32-bit float. OpenDisplay sends it as 16-bit
  PCM, about 1.5 Mbit/s.
- **No input:** the loopback side can't be chosen as a default input, and the
  device never plays system alert sounds.

## Install

Run it yourself, because it needs your admin password:

```bash
tools/audio-driver/install.sh
```

It builds the driver if needed (`build-audio-driver/OpenDisplayAudio.driver`,
ad-hoc signed) and copies it to `/Library/Audio/Plug-Ins/HAL/`. Then it
restarts Core Audio: **all Mac sound pauses for a few seconds and resumes on
its own**. It checks that macOS sees the device at the end.

Then choose **iPad (OpenDisplay)** in System Settings → Sound → Output, or
Option-click the volume icon in the menu bar. The first time OpenDisplay
reads the device, macOS asks for "microphone" permission, because reading a
loopback counts as audio input. OpenDisplay never uses the microphone.

## Uninstall

```bash
tools/audio-driver/uninstall.sh
```

It removes the driver and restarts Core Audio the same way.

## If sound stops

A misbehaving audio driver can stall all sound on the Mac until Core Audio
restarts. To get sound back:

1. Switch the output back to the Mac's speakers.
2. If that doesn't help, run `sudo killall coreaudiod`. It relaunches itself.
3. If it keeps happening, run `uninstall.sh` and file what
   `log show --last 5m --predicate 'process == "coreaudiod"'` shows.

## How it works

`OpenDisplayAudio.c` follows the structure of Apple's NullAudio sample.

- **One device** with one output stream, one input stream (the loopback), an
  output volume control (-64 to 0 dB, 0 = silence) and a mute control.
- **The clock** is host-time based with a 16,384-frame zero-timestamp period.
- **The loopback:**
  - `WriteMix` writes each output buffer into a 65,536-frame ring at its
    sample time, after applying volume and mute.
  - `ReadInput` reads the same sample times back, and anything not yet
    written reads as silence.
- **The IO path** allocates nothing, takes no locks and doesn't log.

Build only (no install): `tools/audio-driver/build.sh`.
