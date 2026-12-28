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
driver's signature. Skip step 3; there is no Extend, Size or driver install
there. It is untested on real Arm hardware.


Setup (once)
------------
1. Unzip this folder somewhere permanent, for example your Documents folder.
   Keep the "driver" folder next to the exes.

2. The exes are not signed yet. If SmartScreen says "Windows protected your
   PC", click "More info", then "Run anyway". If Smart App Control is on,
   Windows blocks unsigned apps and offers no exception for one app, so this
   beta cannot run on that PC.

3. Start OpenDisplay.exe. Its window opens (later, click its icon in the
   notification area, perhaps under the ^ arrow, to open it). Press
   "Install Driver..." and confirm the administrator prompt and the question whether to install the
   device software. (Or right-click the icon and choose "Install virtual
   display driver...", or in a command prompt in this folder:
   od-sender.exe install-driver)
   This adds a virtual monitor, so the device becomes an EXTRA screen
   (Extend); without it, choose Mirror to show one of your screens. It also
   adds the "OpenDisplay sender" rule to Windows Firewall, so receivers can
   be found on private networks. Your network must be set to Private.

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
2. Start OpenDisplay.exe, and its window opens (or click its icon). It lists
   your devices, one row each.
3. A device on the cable connects by itself. A device on Wi-Fi connects when
   you press Connect next to it, and from then on whenever it is around.
   Within a few seconds the device becomes a second screen. Press "Arrange
   Displays..." to place it in Windows' display settings.

In the window:
- Connect / Disconnect: start or stop one device. Disconnect All at the top.
- Size: how large things look on that device (Larger Text, Default, More
  Space, Native). Shown while the device extends the desktop.
- Several devices at once: each needs a virtual screen of its own, up to
  four. When a device waits for one, press "Add Screen..." (an administrator
  prompt).
- "Add Size...": shown when a screen runs at another size than its device
  needs, because the driver lacks that size. It asks for administrator
  rights and restarts the virtual screens.
- "Install Driver...": shown while Extend waits for the driver.
- Extend or Mirror, Logs and Quit. Closing the window leaves OpenDisplay
  running.

Right-click the icon for the menu: Extend or Mirror a screen, Screens at
their real size, Connection (Automatic, USB cable only, Wi-Fi only),
Receiver, Battery saver, Start with Windows, Write log file, Install virtual
display driver (while it is missing) and Quit OpenDisplay.

The icon is an outline while it waits for a device, filled while a picture
streams, and amber when something needs attention (such as Extend without
the driver: it waits and never sends another screen instead). Hover over it
for details.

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
- Log: press Logs in the window, or tick "Write log file" in the tray menu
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
