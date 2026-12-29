# Experimental native touch on a USB iPad

This is an opt-in build for [OpenDisplay #554](https://github.com/peetzweg/opendisplay/issues/554).
The standard build has no Screen Sharing dependency. Use a separate derived
data directory for each variant. Do not run two senders against the same iPad.

## Build

Use Xcode 27.2 or later with the macOS SDK, XcodeGen and Git. From the repository root run

```sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
UNIVERSAL=1 TouchBridge/build.sh
xcodegen generate --spec project-touch.yml
xcodebuild -project OpenSidecar.xcodeproj -scheme OpenSidecarMac \
  -configuration Debug -destination 'platform=macOS' -derivedDataPath build \
  CODE_SIGN_STYLE=Manual CODE_SIGN_IDENTITY=- build
./run.sh
```

The first step downloads pinned source into `build/NativeTouch`. For a
host-only build omit `UNIVERSAL=1` and build only the active architecture.
The optional project checks architectures and signs the embedded helper
before Xcode signs the app. Re-run the first step after helper edits.
For the ordinary project, run `./generate.sh` and build in a clean directory.

For two contacts, build the OpenSidecariOS scheme from the same branch,
choose a development team and use your own unique bundle ID on a test device.
An older iPad receiver can send one direct contact and legacy scrolling.

## Operation and trust

Choose Extend, enable the experimental toggle, and connect one trusted iPad
over USB. The Mac must run macOS 27.3 or later. Turn on Screen Sharing only
if appropriate for your network, restrict access, and allow requests for
control. This is a system-wide service, which may accept requests from other
machines. Approve only the expected local OpenDisplay Touch request.
Disabling the toggle restarts streams and leaves the macOS sharing settings
unchanged. Restore your previous sharing settings after testing.

The helper opens an encrypted standard Screen Sharing session to the local
Mac. It requests consent, never supplies account credentials and asks for
neither audio nor clipboard. The session can receive desktop frames and
needs control privileges. After the initial layout the helper stops automatic
desktop updates and requests one pixel every five seconds to keep the
control channel responsive. Only contact snapshots cross the private stdin
pipe. The helper validates the exact secondary display ID, pixel dimensions,
layout generation, contact transitions and coordinates before sending input.
No virtual HID entitlement or separate driver is used.

[Screen Sharing can drop touches after the Mac pointer moves](https://github.com/TuringSoftware/Marionette/blob/46c05fa68e665b038f155c40d884f731fa794669/Docs/protocol/apple-screen-sharing.md#L770-L775).
With Accessibility granted, the experimental sender handles a short single-finger
tap begun within 2.5 seconds of mouse movement as one local click on release.
This moves the pointer to the iPad. Only the updated receiver's contact snapshots
use this path. The sender never retries a forwarded tap. Drags and multi-touch
stay on the native path and may still be suppressed during that interval.
Without Accessibility, taps stay native too.

A rejected request or unavailable touch support leaves pointer input available
if Accessibility permission is granted. Reconnect to retry. Rotating an
iPad during an active touch session retires the old mapping. Expect a new
control request after a short delay. If capture recovery waits for the Mac
to unlock, an established touch session also needs fresh approval on resume.
Other layout changes may end the session.
Wi-Fi, Android, mirror mode and other platforms
keep their existing input. The Mac sends no touch offer in these cases.

## Provenance

The helper uses a subset of [Marionette](https://github.com/TuringSoftware/Marionette/tree/46c05fa68e665b038f155c40d884f731fa794669/Packages),
copyright 2026 Turing Software, LLC, under Apache-2.0. See its
[protocol notes](https://github.com/TuringSoftware/Marionette/blob/46c05fa68e665b038f155c40d884f731fa794669/Docs/protocol/apple-screen-sharing.md#touches-0x26).
The protocol is undocumented and may change. The staging script replaces
the transport manifest to omit SSH and adds a backend extension to disable
pointer nudges and stop redundant desktop updates. It copies upstream notices, Apache-2.0, libsrtp and BigInt
licenses into Contents/Resources/TouchBridgeNotices.
