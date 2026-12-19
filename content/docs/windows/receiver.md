---
title: Windows receiver (beta)
nav: Receiver
description: Install and run od-receiver.exe, the OpenDisplay receiver for Windows (beta), get past SmartScreen, open the firewall, configure monitor, port and decoder, and fix common problems.
order: 2
updated: 2026-12-16
---

`od-receiver.exe` makes a Windows 10 or 11 PC the display for the OpenDisplay
Mac app or the Linux or Windows sender. It is a **beta**; see
[what that means](/docs/windows/#it-is-a-beta).

## Install

Download the zip for your PC from the
[latest release](https://github.com/peetzweg/opendisplay/releases/latest):

| PC | File |
|---|---|
| Most PCs (Intel or AMD, x64) | [`od-receiver-x86_64-pc-windows-msvc.zip`](https://github.com/peetzweg/opendisplay/releases/latest/download/od-receiver-x86_64-pc-windows-msvc.zip) |
| Windows on Arm (Snapdragon) | [`od-receiver-aarch64-pc-windows-msvc.zip`](https://github.com/peetzweg/opendisplay/releases/latest/download/od-receiver-aarch64-pc-windows-msvc.zip) |

Check the [requirements](/docs/windows/#requirements) first.

Each zip has a `.sha256` file next to it on the release page. Unzip it
anywhere, for example into your user folder, and run `od-receiver.exe`. There
is no installer: the folder is the app.

The exe is **not signed** yet, so Windows warns before the first start:

- **SmartScreen** says "Windows protected your PC". Click **More info**, then
  **Run anyway**.
- **Smart App Control**, if it is on, blocks unsigned apps and offers no
  exception for one app. The beta cannot run on such a PC until the releases
  are signed.

## First run

The receiver opens a borderless window over the primary monitor and puts an
icon in the notification area. While no video is on screen, the window shows
the connection status, the decoder in use and the name to pick in the sender.

When the receiver first listens, Windows Firewall may ask whether to allow it.
Allow it on **private** networks; see [Windows Firewall](#windows-firewall)
for what it needs.

Then, on the sending computer:

- **Mac:** pick the PC by that name in the OpenDisplay app.
- **Linux:** `od-sender run --to "<name>"`, or `od-sender run` if it is the
  only receiver on the network.
- **Windows:** click **Connect** next to the PC in the OpenDisplay window
  (or pick it under **Receiver** in the tray menu), or run
  `od-sender run --to "<name>"` (`--to wifi` when it is the only receiver on
  the network).

The picture fills the monitor, and the mouse, touch and pen on the PC work on
the sender's desktop. The Linux sender ignores pen input for now.

- **Quit:** the tray icon's **Quit od-receiver**, or **Alt+F4**.
- **F2** shows a timing overlay: network, decode and present times, dropped
  frames and the decoder path.
- **Locking Windows** tells the sender the display is going to sleep and
  takes the receiver off the network until you unlock.

## Windows Firewall

| Port | Needed for |
|---|---|
| TCP 9000 | The connection. Without it nothing connects. |
| UDP 9001 | The cursor. Without it the sender sends the cursor over TCP. |
| UDP 5353 (mDNS) | Finding the PC. Windows' built-in mDNS rule normally allows it on private networks. |

If you dismissed the prompt, Windows may have added rules that block
`od-receiver.exe`, and a block rule wins over any allow rule. Open an elevated
Command Prompt, change to the receiver's folder and run:

```
netsh advfirewall firewall delete rule name=all dir=in program="%CD%\od-receiver.exe"
netsh advfirewall firewall add rule name="od-receiver TCP" dir=in action=allow program="%CD%\od-receiver.exe" protocol=TCP localport=9000 profile=private
netsh advfirewall firewall add rule name="od-receiver UDP" dir=in action=allow program="%CD%\od-receiver.exe" protocol=UDP localport=9001 profile=private
```

The first line removes every inbound rule for that exe, blocking ones
included. The rules name the exe by its path, so run them again if you move
the folder.

Check that your network is set to **Private** in Settings > Network &
internet. The receiver never changes firewall settings itself.

## Configuration

The first start writes `%APPDATA%\od-receiver\config.json` with the defaults.
Edit it with the receiver closed and save it as UTF-8 without a byte order
mark:

```json
{
  "port": 9000,
  "name": null,
  "maxEncodeWide": 4096,
  "maxEncodeHigh": 2304,
  "monitor": null,
  "decoder": null
}
```

| Key | Meaning |
|---|---|
| `port` | TCP port; the cursor uses `port + 1`. Change the firewall rules with it. |
| `name` | The name senders show. `null` is the computer name. |
| `maxEncodeWide`, `maxEncodeHigh` | The largest stream the receiver asks for while decoding on a GPU. Lower it if a GPU cannot keep up. |
| `monitor` | `null` for the primary monitor, a number from the `monitor N:` lines at the top of the log, or a device name such as `"\\\\.\\DISPLAY2"`. |
| `decoder` | For diagnosis: `"software"` forces software decoding, and part of an adapter name from the log (for example `"intel"`) decodes on that GPU only. `null` tries them all. |

Missing keys take their defaults; an unknown key is an error, shown when the
receiver starts.

## Start on login

Press **Win+R**, type `shell:startup` and put a shortcut to `od-receiver.exe`
in the folder that opens.

## Update and uninstall

There is no auto-update. To update, quit the receiver, replace the folder with
the new zip's contents and start it again; the settings stay.

To uninstall, quit it and delete the folder, then `%APPDATA%\od-receiver`
(settings) and `%LOCALAPPDATA%\od-receiver` (id and log), and any firewall
rules you added.

## Limits

- One monitor per receiver, fullscreen only; there is no windowed mode.
- H.264 only, at most 60 fps.
- No encryption or pairing yet: anyone on the network who can reach the port
  can stream to the screen and receive its input.
- One receiver runs per data folder (`%LOCALAPPDATA%\od-receiver`); a second
  start shows an error. A second monitor needs a second instance with its own
  `APPDATA` and `LOCALAPPDATA`, which is untested on the current code.
- While decoding in software, the receiver asks for at most 1920x1080.

## Troubleshooting

The log is `%LOCALAPPDATA%\od-receiver\od-receiver.log`, written anew on each
start; the run before is kept beside it as `od-receiver.old.log`. Its first line names the version; it also lists the monitors, the
graphics adapters and every decoder path it tried. A startup error (bad
config, port in use, no way to decode) is also shown in a message box.

- **The sender does not list the PC.** The network must be Private and the
  firewall must allow the receiver (see above). Both devices must be on the
  same network, and the PC must not be locked.
- **It lists the PC but cannot connect.** The firewall blocks TCP 9000, or
  the rule is for another port than `port`.
- **"port in use" at startup.** Another app holds the port: change `port`, and
  the firewall rules with it.
- **"od-receiver is already running".** Look for its tray icon; it may be
  hidden in the notification area overflow.
- **Black screen or no picture, or "no way to decode".** On Windows N, install
  the Media Feature Pack. Otherwise the log says which decoder paths failed;
  try `"decoder": "software"` to tell a GPU problem from anything else.
- **Laggy picture on an NVIDIA GPU.** At this light load the driver may clock
  the GPU down. In NVIDIA Control Panel > Manage 3D settings > Program
  Settings, set **Power management mode** for `od-receiver.exe` to **Prefer
  maximum performance**.

If none of this helps, file a
[Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml) with the log.

## Reporting a problem

Use the [Windows beta report](https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml) form. It asks for:

- the receiver version (the first line of the log, or the tray icon's
  tooltip), Windows version and edition, x64 or Arm64;
- the graphics adapters;
- the sender (Mac app, Linux or Windows sender) and its version, and Wi-Fi or Ethernet;
- what you did and what happened, with the log attached (it also names the
  decoder path; attach `od-receiver.old.log` too if you started the receiver
  again since).

Reports that it works, with the same details, help just as much.
