---
title: Install and update OpenDisplay on Android
nav: Android
description: Use Obtainium to get updates from GitHub, download the APK yourself or install the receiver from Google Play.
order: 17
updated: 2026-12-18
---

## Choose how to install

| Install from | Requires | How to update |
|---|---|---|
| [Obtainium](#install-with-obtainium) | Android 8.0+ | Obtainium checks GitHub for new releases. |
| [Direct APK](https://github.com/peetzweg/opendisplay/releases/latest/download/OpenDisplay-Android.apk) | Android 5.0+ | Download and open the newer APK, or let Obtainium update it. |
| [Google Play](https://play.google.com/store/apps/details?id=com.peetzweg.opendisplay) | Android 7.0+ | Update through Google Play. |

**Already using Google Play?** Play signs OpenDisplay with a different key.
To switch between Play and GitHub, you must uninstall OpenDisplay first.
This clears the receiver's settings. If you already installed the GitHub APK,
you can add it to Obtainium and keep your settings.

## Install with Obtainium

1. On your Android phone or tablet, install [Obtainium from GitHub](https://github.com/ImranR98/Obtainium/releases/latest).
2. Open the [Android download card](/#dl-android) on that device. Tap the
   **Get it on Obtainium** badge and confirm the import in Obtainium.
3. Select **OpenDisplay** in Obtainium. If the latest version shows as
   **Unknown**, pull down to refresh. Check that the selected file is
   `OpenDisplay-Android.apk` from `peetzweg/opendisplay`.
4. Tap **Install** or **Update**. If Android asks, allow installs from
   Obtainium, return to the app and confirm the installation.
5. Refresh the OpenDisplay entry. **Installed / Latest** means you're up to date.

If the badge doesn't open Obtainium, tap **Add** in Obtainium and paste this
repository URL into the source field.

```text
https://github.com/peetzweg/opendisplay
```

The badge sets the APK filter to `^OpenDisplay-Android\.apk$`. You can use
the same filter when adding the repository manually. Leave **Fall back to
older releases** enabled. A new tag can appear on GitHub while the APK is
still building. Obtainium will keep showing the previous release until the
new APK is ready.

## Check the signing certificate

If you see **Signing certificate mismatch**, cancel the update and check
where you installed the app. A Play installation is one possible cause.
The direct APK and Obtainium use the same GitHub release. Check that the
signing certificate for `com.peetzweg.opendisplay` has this SHA-256 fingerprint.

```text
19:48:31:ED:77:36:F3:6D:8B:4B:26:55:43:59:56:E6:E0:F2:46:ED:75:64:80:77:AC:E7:C7:F6:4F:97:E9:DD
```

Compare it with the certificate shown in Obtainium or AppVerifier. On a
computer with Android SDK Build Tools, run
`apksigner verify --print-certs OpenDisplay-Android.apk`. The certificate
digest is the same sequence of digits without the separators.

## Connect to your computer

Open the receiver and keep it in the foreground. On the same trusted Wi-Fi
network, select the device in the OpenDisplay sender on your
[Mac](/docs/mac/connect/), [Windows PC](/docs/windows/sender/) or
[Linux computer](/docs/linux/usage/).
