---
title: Linux desktop notes
nav: Desktops
description: How the OpenDisplay Linux sender works on Hyprland, Sway, KDE Plasma, GNOME and X11, what each desktop needs, how Apple Pencil pressure and tilt work, and how to stream an existing output on other compositors.
order: 4
updated: 2026-12-11
---

`od-sender` detects your desktop and creates the virtual display with that
desktop's own interfaces; `--backend` overrides the choice. `od-sender doctor`
shows what it detected and which protocols it found.

| Desktop | Status | Virtual display |
|---|---|---|
| Hyprland 0.55+ | Tested on 0.56 (Omarchy, Asahi) | Created and removed by the sender |
| Sway 1.10+ | Experimental, verified headless only | Created and removed by the sender |
| KDE Plasma 6.8+ | Experimental, verified headless only | Created by the sender, removed by KWin |
| GNOME 48+ | Experimental, verified headless only | Created by the sender, removed by Mutter |
| X11 (any desktop on Xorg) | Experimental, tried on KDE Plasma 5.27 | A free video connector turned on by the sender |
| niri, COSMIC, river, labwc, Wayfire… | Existing outputs only | You create it, `--output <name>` |

## Hyprland

Hyprland 0.55 or newer; tested on 0.56 on Omarchy. On Omarchy, move a window
to the virtual display with Super+Shift+Right (or drag it), and
`--workspace 8` shows workspace 8 on the receiver instead.

The cursor is painted into the video on Hyprland, because its cursor-capture
interface cannot deliver the cursor image yet. It moves with video latency;
`--cursor off` leaves it out.

### Hyprland permissions

Omarchy does not enable Hyprland's permission system by default, and then
nothing needs configuring. If you turned on `ecosystem:enforce_permissions`,
Hyprland does not refuse an unapproved screen capture: it hands the client
black frames with a "permission denied" caption, so **the receiver shows a
black display**. Either allow the capture in the dialog Hyprland shows, or add
a rule for `od-sender` to `~/.config/hypr/hyprland.lua`:

```lua
hl.permission("/usr/bin/od-sender", "screencopy", "allow")
```

The first argument is a regex for the binary's path; use your own path for a
source build or the tarball (for example `".*/od-sender"`). Hyprland reads
permission rules only at startup, so restart Hyprland after adding it. Touch
and scroll go through the virtual pointer protocol, which Hyprland does not
gate. Run `od-sender doctor` to see whether permissions are enforced on your
session.

### Start on login without systemd

The [login unit](/docs/linux/usage/#start-on-login) starts with
`graphical-session.target`, as on Omarchy. On a Hyprland started without that
target, add this to your Hyprland config instead:

```text
exec-once = od-sender run --to iPhone --wait
```

## Sway

Sway 1.10 or newer, **experimental**. `od-sender` creates a headless output
with `swaymsg create_output`, sizes and places it through the
output-management protocol, and removes it on exit; `od-sender clean` removes
one left by a crash. `--workspace` works like on Hyprland.

## KDE Plasma

KDE Plasma 6.8 or newer, **experimental**, lets `od-sender` create a virtual
display and move the pointer with no dialog.

**Plasma 6.7 and older** grant that only to a program named by an installed
desktop entry: KWin compares the running binary with the entry's `Exec=`
path. So on 6.7 and older:

1. Install with the [Arch package or the tarball's
   `install.sh`](/docs/linux/install/) (both install `od-sender.desktop`
   pointing at the installed binary). A binary run from elsewhere (a source
   build in `target/`) is refused.
2. Log out and in, so KWin sees the entry.
3. `od-sender doctor` should list `zkde_screencast_unstable_v1` and
   `org_kde_kwin_fake_input`.

This follows KWin 6.7's source and has not been tried on a real 6.7 desktop.

Scale and position are set like on the other desktops. Plasma does not allow
displays at negative coordinates, so `--position auto-left` or `auto-up` puts
the virtual display at the top left and shifts your other screens right or
down; they move back when it goes away. KWin 6.8 also moves them back by
itself if the sender crashes; on older Plasma run `od-sender clean`, or
rearrange them in System Settings → Display.

`--workspace` is ignored on KDE Plasma, with a warning.

### SteamOS (Desktop Mode)

Untested. The root filesystem is read-only, so use the tarball's
`./install.sh` (into `~/.local/bin`), log out and in, and check
`od-sender doctor`. Gaming Mode is not supported.

## GNOME

GNOME 48 or newer (Mutter 48), **experimental**: verified in CI on a headless
Mutter 48 (Debian 13) and the current Mutter (Arch). An earlier build was
reported working on a Debian 13 desktop with GNOME 48, but sized the virtual
display 1280x720 there; the fix for that is only verified headless so far, so
please report whether it holds on yours.
Older GNOME is untested.

`od-sender` uses Mutter's own screen-cast and remote-desktop interfaces, so
there is no sharing dialog. To set the scale and position it applies a
temporary display configuration that keeps all your other monitors exactly as
they are, and GNOME restores your layout when the virtual display goes away.
GNOME rounds the scale to one it supports (an iPhone's 3 becomes 2).

`--workspace` is ignored on GNOME, with a warning. Not available from a
Flatpak.

## X11

Any desktop running on Xorg (KDE Plasma 5, Cinnamon, Xfce, MATE, GNOME on
Xorg, i3, …). `od-sender` picks the X11 backend when `XDG_SESSION_TYPE=x11`, or when
there is a local X display and no sign of a Wayland session (`startx`);
`--backend x11` forces it. A `WAYLAND_DISPLAY` whose socket exists means Wayland, and a
forwarded display (`ssh -X`, `DISPLAY=localhost:10.0`) is never picked on its
own: capture needs MIT-SHM on a local X server, so even forced it is refused
there.

X11 cannot create a monitor out of nothing, so `od-sender` borrows an unused
video connector: an HDMI or DisplayPort socket with nothing plugged in, and a
display controller (CRTC) that no monitor is using. It gives that connector a
mode named after the receiver (`od-xxxxxx`) and turns it on with RandR, so it
behaves like a real monitor for your window manager and panels. `od-sender
doctor` lists the connectors it can use. It has been tried on Intel Iris Xe
(modesetting driver); other Intel and AMD GPUs on the modesetting or amdgpu
driver are expected to work but untested. The proprietary NVIDIA driver
usually does not allow it, and a machine with every connector in use has none
to spare.

- **Size**: X11 has no per-display scale, so the display is made in logical
  pixels (an iPhone at 3x gets 390x844) and the receiver scales it up. Use
  `--scale 2` or `--scale 1.5` for more room at a smaller size.
- **Display settings**: KDE's display settings do not list the virtual
  display (other desktops' may not either), because the connector still
  reports nothing plugged in. It works as a monitor all the same; `xrandr`
  shows it, and moving it there (`xrandr --output <name> --pos x,y`) is
  followed while streaming.
- **Position**: an X11 screen starts at 0,0, so the display goes right of or
  below the desktop (`auto-right`, `auto-down`, or `x,y` with both >= 0);
  `auto-left` and `auto-up` are refused.
- **The borrowed socket**: if a real monitor is plugged into it while
  streaming, `od-sender` moves the virtual display to another free connector
  (or ends the session when there is none). This is untested on real
  hardware; stopping `od-sender` first is safer.
- **Capture** reads the display's part of the screen with MIT-SHM, only when
  something in it changed (XDamage), so an idle display costs almost nothing.
  The cursor goes over the side channel, or is drawn into the video with
  `--cursor video`.
- **Scrolling** is sent as mouse-wheel clicks, since X11 has no smooth
  scrolling for injected input.
- `--output <name>` streams an output that is already on (a second monitor,
  or one you set up with `xrandr`) instead of creating one.
- After a crash the connector stays on; `od-sender clean` turns it off, and
  the next `run` for the same receiver reuses it.
- **Headless Xorg with the dummy driver** (`xf86-video-dummy`, as in CI): a
  DUMMY connector reports itself connected once it has been lit, and stays
  so, so `od-sender` will not take it again. Each placement uses up one of
  DUMMY1..15: about 15 per Xorg start.

## Apple Pencil

The iPad app sends pressure, tilt, hover and palm rejection: fingers are
ignored while the pen is down. The sender creates a uinput tablet named
**OpenDisplay Pen**, so drawing apps receive real tablet-tool events. Touch
and scroll keep using the virtual pointer protocol.

`/dev/uinput` must be writable. The Arch package and `sudo ./install.sh
--system` install the rule; for a user install:

```sh
sudo install -Dm644 70-opendisplay-uinput.rules /etc/udev/rules.d/
sudo udevadm control --reload
sudo udevadm trigger --subsystem-match=misc --sysname-match=uinput
```

or `sudo usermod -aG input "$USER"` and log in again. `od-sender doctor`
reports the permission. The pen is aimed at the streamed display through your
desktop layout automatically; this is tested on niri, while Hyprland and Sway
are expected to map absolute tablets the same way but were not run with a
Pencil. The map is fixed when the session starts, so reconnect after moving
displays. If niri's config pins tablets globally
(`input { tablet { map-to-output "od-xxxxxx" } }`), remove or redirect that
rule.

Under Wayland the drawing app must be a Wayland client. On this setup Krita
started under XWayland and the pen acted like a mouse; starting it with
`QT_QPA_PLATFORM=wayland`, e.g. `QT_QPA_PLATFORM=wayland krita`, fixed it.
Check `libqxcb.so` in `/proc/<pid>/maps` for any app that ignores pressure or
tilt, and use Krita's Tablet Tester to check for `Stylus
press`/`move`/`release`, pressure and tilt.

On X11 the same device is delivered through XInput2 and should appear in
`xinput list`; `od-sender doctor` checks `/dev/uinput`. The X11 mapping has
unit tests; a real Xorg session test is still needed.

KDE Plasma and GNOME backends do not map pencil events yet.

**Pencil buttons and pinch-to-zoom are not supported yet.** The app has no
`UIPencilInteraction`, so the Pencil 2 double-tap and Pencil Pro squeeze
never reach the host (the first Pencil has neither), and barrel roll is
always sent as `rotation: 0`. Pinch is not in the app or the protocol:
two fingers are a scroll pan and `touch` is single-point. Both need an iPad
app and protocol change.

## Other compositors: stream an existing output

On niri, COSMIC, river, labwc, Wayfire and similar, `od-sender` cannot create
the virtual display itself. Create an output with your compositor's own tools,
then stream it:

```sh
od-sender run --output <name> --to iPhone
```

This works if the compositor offers the screen-capture and virtual-pointer
protocols that `od-sender doctor` lists. It is unchecked per compositor;
reports are welcome in [#299](https://github.com/peetzweg/opendisplay/issues/299).
