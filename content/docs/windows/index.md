---
title: OpenDisplay on Windows
nav: Windows
description: The OpenDisplay Windows receiver (beta) turns a Windows 10 or 11 PC's screen into a display for the Mac app or the Linux sender. What it does, what beta means, and how to start.
order: 15
updated: 2026-12-13
---

## What the Windows receiver does

`od-receiver.exe` turns a Windows PC's screen into an OpenDisplay display: a
Mac running the OpenDisplay app, or a Linux desktop running `od-sender`,
extends its desktop onto the PC like onto a second monitor. The PC shows the
picture fullscreen on one monitor, draws the sender's cursor, and sends mouse,
touch and pen input back (pen input reaches the Mac only; the Linux sender
ignores it for now).

It is a small tray app without an installer, decoding H.264 on the GPU
through Media Foundation, with a software fallback. It ships in every
OpenDisplay release, with the same version number as the other apps.

> **The stream is not encrypted.** Use it on a network you trust, and open
> the firewall on private networks only.

## It is a beta

The receiver started as a community contribution
([#416](https://github.com/peetzweg/opendisplay/pull/416)) and has been
reworked onto the code the Linux receiver shares. Testers ran the original
version on their PCs. The current code is built and tested in CI on x64 and
Arm64 Windows and has run in an Arm64 virtual machine, but has had little use
on real PCs since. So:

- expect rough edges, and tell us about them with the
  [Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml);
- the zips are **not signed** yet, so Windows warns before the first start
  (see [Install](/docs/windows/receiver/#install));
- settings and behaviour may still change between releases.

A report that it works on your PC is as useful as a bug report; see
[Reporting a problem](/docs/windows/receiver/#reporting-a-problem).

## Requirements

- Windows 10 version 1703 or later, or Windows 11, x64 or Arm64. Arm64 builds
  have run only in a virtual machine so far, not on a real Windows on Arm PC.
- A graphics driver with Direct3D 11 feature level 11.0. The receiver needs it
  even when it decodes in software.
- Windows N editions need the
  [Media Feature Pack](https://support.microsoft.com/en-us/windows/media-feature-pack-for-windows-n-8622b390-4ce6-43c9-9b42-549e5328e407).
- A sender on the same network: the
  [OpenDisplay Mac app](https://github.com/peetzweg/opendisplay/releases/latest)
  or the [Linux sender](/docs/linux/), in a current version.

## Get started

1. [Download and start the receiver](/docs/windows/receiver/#install) from
   the latest release.
2. Allow it through Windows Firewall on private networks when Windows asks.
3. Pick the PC in the sender. The receiver's screen tells you its name.
