OpenDisplay Receiver for Windows (beta)
Version @VERSION@, @ARCH@

od-receiver.exe turns this PC's screen into a display for OpenDisplay: a Mac
(the OpenDisplay app) or a Linux desktop (od-sender) extends its desktop onto
it like onto a second monitor, over the local network.

This is a beta. It has had little testing on real PCs so far, so expect rough
edges and please report what you find, working or not, with the Windows beta
report form:
https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml

Requirements: Windows 10 version 1703 or later, or Windows 11, and a graphics
driver with Direct3D 11 (feature level 11.0). Windows N editions also need the
Media Feature Pack.

Start it
- Unzip this folder anywhere and run od-receiver.exe. There is no installer.
- The exe is not signed yet. If SmartScreen says "Windows protected your PC",
  click "More info", then "Run anyway".
- If Smart App Control is on, Windows blocks unsigned apps and offers no
  exception for one app, so this beta cannot run on that PC.
- When Windows Firewall asks, allow access on private networks. The receiver
  needs TCP port 9000; UDP port 9001 carries the cursor.
- Then pick this PC in the sender. Quit with the tray icon's menu or Alt+F4.

The stream is not encrypted. Use it only on a network you trust.

Setup, configuration and troubleshooting:
https://opendisplay.app/docs/windows/

License: GPL-3.0 (see LICENSE). Notices for the Rust crates linked into
od-receiver.exe: THIRD-PARTY-LICENSES.txt.
