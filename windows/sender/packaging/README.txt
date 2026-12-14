OpenDisplay Sender for Windows (beta)
Version @VERSION@, @ARCH@

Use an iPhone, iPad or Android device as a second screen for this PC, over a
USB cable or Wi-Fi, with the free OpenDisplay app (https://opendisplay.app).
It also drives the OpenDisplay receivers for Mac, Linux and Windows over the
network. Touch, scrolling and Apple Pencil work on the device.

This is a beta. It has had little testing on real PCs so far, so expect rough
edges and please report what you find, working or not, with the Windows beta
report form:
https://github.com/peetzweg/opendisplay/issues/new?template=windows-beta.yml

Requirements: Windows 10 (1903 or later) or Windows 11, with a graphics
driver (the stream is captured and converted on the GPU).

Windows on Arm (aarch64): this build mirrors a screen only and has no
"driver" folder, because Windows on Arm currently refuses the virtual display
driver's signature. Skip step 3. It is untested on real Arm hardware.


Setup (once)
------------
1. Unzip this folder somewhere permanent, for example your Documents folder.
   Keep the "driver" folder next to the exes.

2. The exes are not signed yet. If SmartScreen says "Windows protected your
   PC", click "More info", then "Run anyway". If Smart App Control is on,
   Windows blocks unsigned apps and offers no exception for one app, so this
   beta cannot run on that PC.

3. Start OpenDisplay.exe, click its icon in the notification area and choose
   "Install virtual display driver...". Confirm the administrator prompt and
   the question whether to install the device software. Or, in a command
   prompt in this folder: od-sender.exe install-driver
   This adds a virtual monitor, so the device becomes an EXTRA screen
   (Extend); without it, choose a screen to mirror in the tray menu. It also
   adds the
   "OpenDisplay sender" rule to Windows Firewall, so receivers can be found
   on private networks. Your network must be set to Private.

For USB:
- iPhone or iPad: install the "Apple Devices" app (Microsoft Store) or
  iTunes. Unlock the device and tap Trust. Untested on Windows on Arm.
- Android: turn on USB debugging on the device and install Google's Android
  SDK Platform-Tools (adb), which is not included:
  https://developer.android.com/tools/releases/platform-tools
Wi-Fi needs neither.


Use
---
1. Open OpenDisplay on the device, in the foreground, and plug in the cable
   or stay on the same network as the PC.
2. Start OpenDisplay.exe. Its icon sits in the notification area (perhaps
   under the ^ arrow).
3. Over USB that is all. On Wi-Fi, click the icon and pick the device under
   Receiver: OpenDisplay only streams to a receiver you picked, and
   remembers it. Within a few seconds the device becomes a second screen.
   Arrange it in Windows Settings > System > Display.

The icon is grey while it waits, blue while it streams, and amber when
something needs attention (such as Extend without the driver: it waits and
never sends another screen instead). Hover over it for details, click it
for the menu: Extend or Mirror a screen, Receiver (pick or Forget),
Connection (Automatic, USB cable only, Wi-Fi only), Battery saver, Start
with Windows, Write log file, and Quit OpenDisplay.

Leave it running: it reconnects by itself when the device locks or the
cable is pulled, and after 10 seconds without the device the extra screen
goes away. When you close the app on the device, it connects again once it
sees the app back on the network or the cable is plugged in again, or when
you choose "Connect again" in the menu. If the screen cannot be captured
(no graphics driver), it stops and says why. While Windows is locked it
sends the device a black picture (or disconnects until you unlock, if it
cannot), and touch does nothing.

od-sender.exe is the same sender on the command line (od-sender.exe help).
Only one of the two runs at a time: quit the tray app first. od-sender.exe
does not read the tray app's settings.

The stream is not encrypted. Use it only on a network you trust.


Troubleshooting
---------------
- Check the setup (driver, display sizes, firewall rule, USB support, GPU
  encoders) and paste the output into a bug report:
      od-sender.exe doctor
- Log: tick "Write log file" in the tray menu, then "Open log file"
  (%LOCALAPPDATA%\OpenDisplay\opendisplay.log). Or quit the tray app and run
      od-sender.exe run --wait --stay --log
- Extend does not start: run od-sender.exe install-driver again; it also
  repairs the virtual monitor. Do this after every update, too. If another
  app installed the driver, OpenDisplay leaves it alone (install-driver
  --adopt hands it over).
- Nothing found on Wi-Fi: OpenDisplay open in the foreground, Local Network
  access allowed on an iPhone or iPad, the PC's network set to Private. Or
  connect directly: od-sender.exe run --to 192.168.1.50

More: https://opendisplay.app/docs/windows/sender/


Uninstall
---------
Quit OpenDisplay, run od-sender.exe uninstall-driver (removes the firewall
rule, and the virtual monitor if OpenDisplay installed it), then delete this
folder. Leave C:\VirtualDisplayDriver: other apps may use it. Settings are
in %APPDATA%\OpenDisplay.


Licenses
--------
OpenDisplay is free software under the GPL-3.0 (see LICENSE). Notices for the
Rust crates linked into the exes and for the driver:
THIRD-PARTY-LICENSES.txt. The virtual display driver is "Virtual Display
Driver" 25.7.23 by VirtualDrivers/MikeTheTech, MIT licence (x64 only,
driver\LICENSE.txt): https://github.com/VirtualDrivers/Virtual-Display-Driver

The sender started as opendisplay-win by vhdlmike, with Android over adb and
the Intel Quick Sync fix by Arif Burhan TARHAN.
