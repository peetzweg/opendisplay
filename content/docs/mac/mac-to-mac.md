---
title: One mouse and keyboard for two Macs
nav: Mac to Mac
description: With a spare Mac as your OpenDisplay display, use that Mac itself with the sending Mac's mouse and keyboard, over a direct cable and without an Apple ID. How to turn it on, how to cross over and back, and what to check when it does not work.
order: 5
updated: 2026-12-15
---

A spare Mac running **OpenDisplay Receiver** is a display for another Mac.
With **Shared mouse and keyboard** it is also still a Mac you can use: push
the pointer out of the OpenDisplay window and the mouse and keyboard of the
sending Mac work on the spare Mac itself, with its own cursor, until you move
back into the window. One desk, one mouse, one keyboard, two Macs.

It needs no Apple ID and no second connection. It works over a **direct
cable** between the two Macs and is **off by default**.

## What you need

- OpenDisplay on the sending Mac and
  [OpenDisplay Receiver](/docs/mac/receiver/#install) on the spare Mac, both
  version 1.33.0 or newer.
- A direct cable between the two Macs: Thunderbolt, USB4, Ethernet, or on
  recent macOS a USB-C data cable. The sending Mac's device row says *Cable*
  when the session is on it. See [Connect](/docs/mac/receiver/#connect) for
  the cables.
- The Accessibility permission on **both** Macs. The sending Mac needs it to
  hand over its mouse and keyboard, the spare Mac to act on them.

## Turn it on

1. On the spare Mac, open OpenDisplay Receiver and turn on **Shared mouse
   and keyboard**.
2. A row named **Accessibility** appears under the switch. Click **Grant…**
   and allow *OpenDisplay Receiver* under *System Settings > Privacy &
   Security > Accessibility*. The row turns green.
3. On the sending Mac, open OpenDisplay. Under **Permissions**, Accessibility
   must be green too. It usually is already: touch input from an iPhone or
   iPad uses the same permission.

Nothing needs a restart.

## Use it

- **With the stream in a window:** push the pointer against an edge of the
  OpenDisplay window for a moment. The spare Mac's own cursor carries on from
  that edge. Click, drag, scroll and type as if you sat at that Mac. Move
  back into the window and you are on the sending Mac's display again.
- **In full screen:** push against the top edge. The pointer lands on the top
  of the spare Mac's screen and its menu bar slides in, with the green button
  to leave full screen. Move back down into the picture to return.
- **The push:** keep pushing against the edge for a moment, the same at
  every edge. A pointer you only throw at your menu bar or Dock stays where
  it is.
- **The drop:** as the pointer nears an edge that leads to the spare Mac, a
  small drop of glass shows out of it. Pushing fills the drop, and once it
  takes in the pointer you are over. Coming back, it forms where the pointer
  lands. With the sending Mac on macOS 14 or 15, a plain white lip shows the
  push instead.
- **Always back:** **Control-Option-Command-Escape** returns the mouse and
  keyboard to the sending Mac at once.

The keyboard follows the pointer: while the pointer is on the spare Mac, so
are your keystrokes and shortcuts. Trackpad gestures follow it too: Mission
Control, the swipe between desktops, Launchpad, and pinching to zoom or
rotate act on the spare Mac, not on yours.

## Good to know

- **Cable only, for now.** Forwarded keystrokes are full control of the
  other Mac, and OpenDisplay sessions are not authenticated until pairing
  exists. Over WiFi the switch does nothing.
- **Two Macs only, for now.** The Linux and Windows apps do not carry the
  mouse and keyboard yet.
- **What counts as a direct cable** is a link with no router on it. A wired
  network without one looks the same, so leave the switch off on a Mac that
  is plugged into a network you do not control.
- **Password fields keep the keyboard.** While a password field has the
  keyboard on the sending Mac, or Terminal's *Secure Keyboard Entry* is on
  and Terminal is in front, the pointer stays on the sending Mac. Click into
  another app first.
- **Media keys** always act on the sending Mac.
- **Trackpad gestures** are confirmed with a spare Mac on macOS 13. On newer
  macOS the spare Mac may not react to them yet. Smart zoom, the swipe
  between pages and Look Up are not carried over.
- **Turning the switch off from the other Mac** asks first. With it off, the
  spare Mac needs a mouse or keyboard of its own to turn it on again.
- **The edge towards your own screens** still leads to your own screens.
  Only edges of the extended display with nothing of yours beyond them lead
  to the spare Mac.
- **Keys you are holding when you cross** stay with the sending Mac.
- **The drop is part of the picture.** The sending Mac draws it on the
  extended display, so a screenshot or recording of that display can catch
  it. With *Reduce motion* on, it grows and fades without bouncing.

## If it does not work

| What you see | What to check |
|---|---|
| The pointer stops at the edge | No drop at that edge means it does not lead out: check that the session is on the cable (*Cable* in the device row), the switch is on, and Accessibility is green on both Macs. A drop that shows but does not fill: push for a moment instead of flicking. |
| It works in a window but not in full screen | In full screen only the top edge leads out. |
| The pointer will not leave while Terminal is in front | Secure Keyboard Entry holds the keyboard. Click another app, or turn it off in Terminal's menu. |
| The mouse and keyboard seem stuck on the spare Mac | Control-Option-Command-Escape. They also come back by themselves when the spare Mac stops answering, the cable is pulled or the switch is turned off. |
| The spare Mac's cursor is gone after you came back | Move that Mac's own mouse; its cursor returns. |
| A swipe does nothing while the pointer is on the spare Mac | Gestures are kept from your own Mac while you are over there. If the spare Mac does not act on them either, it is on a macOS they are not confirmed on yet. |

## How it works

The sending Mac watches for the push at the edge, draws the drop on the
extended display so it reaches the spare Mac with the picture, and then
forwards its mouse and keyboard over the connection that already carries
the picture. The spare
Mac replays them as its own input. The messages are part of the open
[protocol](https://github.com/peetzweg/opendisplay/blob/main/PROTOCOL.md)
(section 6.8), so other receivers can implement it.

## The other way: the spare Mac's own trackpad and keyboard

The spare Mac's own trackpad, mouse and keyboard also work on the picture,
as if they were plugged into the sending Mac. Nothing to turn on beyond what
is below; both switches are in OpenDisplay Receiver's panel.

- **Pointer:** move, click, drag, right-click and scroll over the video.
  Clicks land where you see them. Works over WiFi and the cable.
- **Keyboard:** while the video window is in front and the pointer is over
  the video (anywhere in full screen), keys type on the sending Mac,
  shortcuts included. Move the pointer out of a windowed video and the
  keyboard is the spare Mac's again. **Use this Mac's keyboard on the
  stream** turns it off.
- **Command-Shift-Escape** pauses typing on the other Mac and resumes it.
  A short note at the top of the video says where typing goes.
- **Cable only by default.** Keystrokes travel unencrypted. **Also over WiFi
  (not encrypted)** allows them on WiFi too; leave it off on networks you do
  not control.
- In full screen, macOS keeps its own shortcuts such as the app switcher and
  Spotlight on the spare Mac.

The sending Mac needs Accessibility permission for this, the same as for
touch input from a phone. The messages are in
[protocol](https://github.com/peetzweg/opendisplay/blob/main/PROTOCOL.md)
section 6.9.
