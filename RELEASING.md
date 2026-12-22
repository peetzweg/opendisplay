# Release checklist

Use this checklist for every release PR. Record the decisions in the release
PR even when the answer is "not affected" or "no mobile release required."
The goal is to know which existing installations were tested and whether users
must update one app, both peers, or neither.

## What the release workflow publishes

Merging an ordinary change into `main` updates the release-please PR. Merging
the release-please PR creates the version tag and GitHub release, then the
release workflow handles these artifacts:

| App | Target | Distribution when a release is created |
| --- | --- | --- |
| macOS sender | `OpenSidecarMac` | Notarized universal DMG on GitHub Releases and its Sparkle feed |
| macOS receiver | `OpenSidecarMacReceiver` | Notarized universal DMG on GitHub Releases and its separate Sparkle feed |
| iPhone and iPad receiver | `OpenSidecariOS` | One universal build uploaded to TestFlight |
| Linux sender | `linux/crates/od-sender` | `od-sender-{x86_64,aarch64}-unknown-linux-gnu.tar.gz` (static FFmpeg) on the same GitHub release |
| Linux receiver | `linux/crates/od-receiver` | `od-receiver-{x86_64,aarch64}.flatpak` on the same GitHub release |
| Windows sender (beta) | `windows/sender` | `od-sender-{x86_64,aarch64}-pc-windows-msvc.zip` (unsigned `OpenDisplay.exe` and `od-sender.exe`, the signed MTT virtual display driver in `driver\` on x64 only, `README.txt`, licences) on the same GitHub release |
| Windows receiver (beta) | `windows/receiver` | `od-receiver-{x86_64,aarch64}-pc-windows-msvc.zip` (unsigned `od-receiver.exe`, `README.txt`, licences) on the same GitHub release |
| Android receiver | `Android/` (Gradle) | Signed `OpenDisplay-Android.apk` plus its `.sha256` on GitHub Releases, and an App Bundle uploaded to a Google Play testing track |

Both macOS apps are rebuilt and published on every release. The iPhone/iPad
build is uploaded to TestFlight on every release, but publishing it to the App
Store is a separate manual decision. A TestFlight upload does not update App
Store users. The Linux artifacts are built by `linux-release.yml`, which
`release.yml` calls with the new tag (job `build-linux`); it uploads them,
each with a `.sha256`, next to the DMGs and appends a "Linux" section
to the release notes. The Windows zips are built the same way by
`windows-release.yml` (job `build-windows`), which appends a "Windows
(beta)" section. A failed Linux or Windows build does not hold back
the Mac, iOS or Android jobs, or each other; re-run the failed jobs of that
`Release` run (the upload uses `--clobber` and the notes section is
replaced, not duplicated). The Linux and Windows jobs edit the notes one at
a time (a shared concurrency group), so neither overwrites the other's
section.

The new release is public from the start, but it only becomes GitHub's
"latest" release once every file is attached: both DMGs, the APK, the four
Linux files, the four Windows zips and their checksums. Until then the previous release stays
latest, so the `releases/latest/download/...` links on the website and in
the docs keep working. The `publish-latest` job at the end of `release.yml`
checks the files and moves "latest". If a build fails, that job is skipped
and the old release stays latest; re-running the failed jobs runs it too.
It never moves "latest" back to an older version.

The uploads replace files that are already there, so a re-run can finish a
half-done upload. The catch: the manual `workflow_dispatch` rebuild (run it
from `main`) replaces the DMGs of a release that already shipped with a new
build of the same version and rewrites the Sparkle feeds for it. Use it only
for a release whose builds never finished. A rebuild builds only the
Windows apps the tag has: a tag from before the Windows receiver (v1.33.0
and older) skips the Windows job, a tag from before the Windows sender
builds the receiver alone, and `publish-latest` checks only the files the
tag has.

When only the Linux part failed and a re-run fails the same way because the
fix belongs in `linux-release.yml` itself (a re-run uses the workflow as it
was at the release commit): merge the fix, then run **Linux release** by
hand from `main` with the tag. It builds the tag's sources with the fixed
workflow and attaches the Linux files and notes; nothing else is rebuilt.
`publish-latest` does not run then, so check that all twenty files (sixteen
for a tag without the Windows sender) are on the release and mark it latest with `gh release edit vX.Y.Z --latest`.

Windows works the same way: when only the Windows part failed and a re-run
cannot fix it, merge the fix to `windows-release.yml`, run **Windows
release** by hand from `main` with the tag (it builds only the apps the tag
has, and writes the notes for those), then check the files and mark the
release latest as above. A Windows failure therefore keeps the previous
release latest until it is fixed, exactly like a Linux failure; the new
release's other files are already downloadable from its own page.

Every run of `windows-release.yml` also uploads the zips as workflow
artifacts named `od-sender-<arch>-pc-windows-msvc-<version>` and
`od-receiver-<arch>-pc-windows-msvc-<version>`: the test builds to hand to
testers. A pull request that touches either app builds them; for `main`,
run **Windows release** by hand without a tag. Such a run never touches a
release.

The x64 sender zip carries the MTT Virtual Display Driver 25.7.23, pinned in
`windows-release.yml` by URL and SHA-256 together with its licence. The job
fails unless the driver's catalog is validly signed and covers every driver
file. The Arm64 zip has no driver: Windows on Arm refuses its signature.
Moving to another driver release means new pins there and a hardware test
of the new driver first.

## One version for every platform

Every app ships in lockstep under one version: the `vX.Y.Z` tag that
release-please creates. There are no per-platform tags.

- **macOS and iOS:** `release.yml` sets `APP_MARKETING_VERSION` from the tag
  (`X.Y.Z`) and the build number from the run number.
- **Linux:** release-please runs in manifest mode
  (`release-please-config.json`, `.release-please-manifest.json`) only so its
  `extra-files` can bump `linux/Cargo.toml` (`[workspace.package] version`)
  and the workspace crates in `linux/Cargo.lock` in the release PR. The
  tagged tree therefore builds with `cargo --locked`, and `linux-release.yml`
  refuses a tag that differs from the workspace version. `od-sender
  --version` and `od-receiver --version` print the tag. The Arch PKGBUILDs
  use the version as `pkgver`; after the release, `arch-bump.yml` (called
  from `release.yml`) runs `linux/packaging/arch/opendisplay-sender/bump.sh
  X.Y.Z` (and the receiver's) and commits the checksum and `.SRCINFO` to
  main.
- **Windows:** release-please bumps `windows/receiver/Cargo.toml`,
  `windows/sender/Cargo.toml` and the workspace crates in
  `windows/Cargo.lock` the same way, and `windows-release.yml` refuses a tag
  that differs from that version. The receiver writes `od-receiver X.Y.Z` as
  the first line of its log and in its tray tooltip; `od-sender --version`
  and `od-sender doctor` print the version, and each zip's `README.txt`
  names it. The zip
  names carry no version, so `releases/latest/download/...` links keep
  working.
- **Android** reads `versionName` and
  `versionCode` from `Android/version.properties` so plain Gradle release builds and F-Droid
  update checks read the release version directly.

The manifest's version must always be the latest released version. Never edit
it by hand except when bringing this config to a branch: a branch that adds
it must carry the version of the latest `vX.Y.Z` release at merge time (and
`linux/Cargo.toml`/`Cargo.lock`, `windows/{receiver,sender}/Cargo.toml`,
`windows/Cargo.lock`, and `Android/version.properties` the same), or
release-please proposes a version that already exists.

### Android receiver

The app in `Android/` reads its version from the tracked
`Android/version.properties` file, so a plain `cd Android && ./gradlew
assembleRelease` on a release tag builds the exact release version and
F-Droid (`UpdateCheckMode: Tags`) can read both values from the tree without
running Gradle or CI. `versionName` is the release version (`X.Y.Z`, the tag
without the `v`), and `versionCode` is
`major*1000000 + minor*10000 + patch*100 + rebuild` (`1.37.1` becomes
`1370100`).

In every release PR, release-please bumps `versionName` in
`Android/version.properties` through `extra-files`, and the `release-please`
job runs `tools/android/version.py sync` to commit the matching `versionCode`
(with `rebuild = 0`) onto the release PR branch. Do not edit
`Android/version.properties` by hand. PR checks (`tests.yml`) fail if it
disagrees with `.release-please-manifest.json` or the formula, and both
`build-android` and `upload-play` fail if a release tag disagrees with it.
Manual recovery builds of tags through `v1.37.1` still use the original
Gradle project properties when the tracked file is absent.

For a manual Google Play re-upload of the same version (since Play never frees
a `versionCode` once used), leave `Android/version.properties` untouched and
pass `-PappVersionCode=<base + rebuild>` to Gradle together with
`-PappMinSdk=24` (for example `-PappVersionCode=1370101` for rebuild 1 of
`1.37.1`).

An Android-only fix still goes out as `X.Y.Z` of the shared version (a
`fix(android):` commit), so the version a user reports names the same protocol
and feature set on every platform.

Every release builds two Android artifacts from the tag:

- **GitHub APK** (`build-android`): minSdk 21, so Android 5 and 6 devices
  work. Signed with our own app signing key from the `ANDROID_KEYSTORE_BASE64`,
  `ANDROID_KEYSTORE_PASSWORD`, `ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD`
  secrets; without them the job builds but attaches nothing. APK installs do
  not update themselves.
- **Google Play bundle** (`upload-play`): minSdk 24 (Play rejects lower), signed
  with the upload key and uploaded to a testing track, like the iOS build goes
  to TestFlight. Releasing it to production is a manual promotion in Play
  Console. Without its secrets the job uploads nothing and logs a warning.

Play App Signing re-signs Play installs with a key Google generated, so a Play
install and a GitHub APK cannot update each other: switching channel means
uninstalling first.

One-time setup for the Play upload:

1. In Google Cloud Console, create a project, enable the **Google Play Android
   Developer API**, create a service account and download a JSON key for it.
2. In Play Console, **Users and permissions**: invite the service account's
   email with release rights for the OpenDisplay app only.
3. Add the secrets `PLAY_SERVICE_ACCOUNT_JSON` (the JSON file's contents),
   `ANDROID_UPLOAD_KEYSTORE_BASE64` (`base64 -i upload.jks`),
   `ANDROID_UPLOAD_KEYSTORE_PASSWORD` and `ANDROID_UPLOAD_KEY_ALIAS` (`upload`).
4. If the closed testing track is not Play Console's default one, set the
   repository variable `PLAY_TRACK` to its track name. The default closed
   track is `alpha`.

#### Reproducing the GitHub APK locally

The signing job saves the APK and checksum as a workflow artifact.
On a fresh runner, `verify-android-reproducible` rebuilds the tag without
signing credentials and checks that the original signature verifies on the
rebuild. Only then can `publish-android` attach the verified bytes and
`publish-latest` promote the release. A mismatch leaves the previous release
as latest. Download the `android-reproducibility-diffoscope` artifact from
the failed run to inspect the differences.

Use Ubuntu 24.04 with Temurin JDK 17, Android SDK command-line tools on
`PATH` and `ANDROID_HOME` set. From a clean checkout, set `TAG` to a
published release that includes this workflow and run the following.

```sh
git checkout --detach "$TAG"
sudo apt-get update
sudo apt-get install -y --no-install-recommends apksigcopier
sdkmanager "platforms;android-36" "build-tools;35.0.0" platform-tools
export PATH="$ANDROID_HOME/build-tools/35.0.0:$PATH"
python3 tools/android/version.py check --tag "$TAG"
(cd Android && ./gradlew --no-daemon assembleRelease)
curl -fLO "https://github.com/peetzweg/opendisplay/releases/download/$TAG/OpenDisplay-Android.apk"
apksigcopier compare OpenDisplay-Android.apk --unsigned \
  Android/app/build/outputs/apk/release/app-release-unsigned.apk
```

A successful comparison exits with status 0. Use Ubuntu's system package
(Python 3.12). Python 3.15 changes ZIP filename flags when copying the
signature with apksigcopier 1.1.1. Keep `--alignment-preserved` when signing
with Build Tools 35.0.0. Otherwise apksigner rewrites ZIP padding after
zipalign, breaking verification even when every file's contents match.

## Release impact record

Fill this section in and post it as a comment on the release PR before
merging it (release-please rewrites the PR body, so a comment keeps it).
"Changed" means its source or assets changed. "Affected" includes behavior
changed through shared code or a peer's protocol behavior. "Required" means
users need that release to receive the fix or remain compatible.

| App | Changed? | Affected? | Release required? | Reason |
| --- | --- | --- | --- | --- |
| macOS sender | | | | |
| macOS receiver | | | | |
| iPhone receiver | | | | |
| iPad receiver | | | | |
| Android receiver | | | | |

- App Store production release: [ ] required [ ] recommended [ ] not required
- Reason for the App Store decision:
- Minimum useful update combination, such as "sender only" or "both peers":
- User-visible behavior or migration to mention in release notes:

## Compatibility and update order

- [ ] State whether the wire format, discovery, persistence, permissions, or
      saved display identity changed.
- [ ] Record `WireProtocol.version` and `WireProtocol.minSupportedPeer` before
      and after the change.
- [ ] Confirm that new fields and messages are additive and safely ignored by
      released peers, or document the deliberate incompatibility.
- [ ] Test or explicitly reason through every relevant pairing:
  - [ ] new sender with released iPhone/iPad receiver
  - [ ] released sender with new iPhone/iPad receiver
  - [ ] new sender with released macOS receiver
  - [ ] released sender with new macOS receiver
  - [ ] new sender with released Android receiver
  - [ ] released sender with new Android receiver
  - [ ] new sender with new receiver
- [ ] State whether a forced update is required. If yes, explain why graceful
      fallback is impossible and which versions are rejected.
- [ ] When peers must be released together, publish and verify the receiving
      app first. Do not enforce its new minimum version until it is available
      to users.
- [ ] Confirm that upgrading and downgrading preserve existing permissions,
      settings, display arrangement, and pairing state where applicable.

Prefer capability negotiation and fallback over forced updates. A protocol
version bump alone does not require rejecting an older peer; change the minimum
supported peer only when continuing would be incorrect or unsafe.

## Build and automated verification

- [ ] Generate the project from the committed configuration:

  ```sh
  xcodegen generate
  ```

- [ ] Run the macOS unit suite and sender compile check:

  ```sh
  xcodebuild test \
    -project OpenSidecar.xcodeproj \
    -scheme OpenSidecarMac \
    -destination 'platform=macOS' \
    CODE_SIGNING_ALLOWED=NO CODE_SIGNING_REQUIRED=NO CODE_SIGN_IDENTITY=""
  ```

- [ ] Build the macOS receiver at its macOS 11 deployment floor (needs Xcode 26,
      like CI's `macos-26` runner; Xcode 27 cannot target macOS 11).
- [ ] Build the generic iOS/iPadOS target. This is required when `Shared/`,
      `iOS/`, protocol code, assets, or project settings changed.
- [ ] Run the Android checks when `Android/` or the wire protocol changed:

  ```sh
  cd Android && ./gradlew testDebugUnitTest lintDebug assembleRelease
  ```
- [ ] For a release candidate, build both macOS apps in Release configuration
      and verify their executables contain `arm64` and `x86_64` with
      `lipo -info` or `file`.
- [ ] Confirm required GitHub checks pass on the final commit.
- [ ] Run `git diff --check` and confirm the working tree is clean.

## End-to-end verification

Choose the rows affected by the release and record the devices, OS versions,
resolution, refresh rate, transport, and app versions used.

- [ ] Extend mode connects, displays changing content, and accepts the cursor.
- [ ] Mirror mode connects and displays changing content.
- [ ] Best, Balanced, and Fast still select valid stream configurations.
- [ ] Rotation or receiver resolution changes reconfigure without stale video.
- [ ] Disconnect, reconnect, receiver quit/reopen, and sleep/wake recover without
      requiring a logout or computer restart.
- [ ] Wi-Fi works with useful frame latency and no unbounded queue growth.
- [ ] iPhone/iPad USB works if sender, transport, framing, or shared receiver
      code changed.
- [ ] Mac-to-Mac Thunderbolt Bridge or Ethernet works if connection migration,
      framing, or transport code changed.
- [ ] Pulling a cable falls back or fails clearly according to the documented
      behavior.
- [ ] The oldest supported macOS receiver launches on Intel hardware when
      receiver or shared code changed.
- [ ] The Android receiver connects over WiFi on a current device and on an
      Android 5.x device or emulator when `Android/` or the protocol changed.
- [ ] Existing App Store iPhone/iPad builds remain usable when no production
      mobile release is planned.

For performance-sensitive changes, compare the same scene before and after.
Record resolution and frame-rate selection, p50/p95 latency, encode time,
delivered FPS, dropped frames, cursor update rate/loss, and subjective behavior.
A clean average does not excuse severe tail latency or recovery failures.

## Packaging and publication

- [ ] Release notes say which apps users need to update and whether mixed
      versions remain supported.
- [ ] Version and build numbers are correct in all generated artifacts.
- [ ] The GitHub release contains both `OpenDisplay.dmg` and
      `OpenDisplayReceiver.dmg`, and the Linux tarballs and Flatpak bundles
      for x86_64 and aarch64 with their `.sha256` files.
- [ ] The release notes have the "Linux" section, and
      `od-sender --version` from a tarball prints the release version.
- [ ] The release contains the four Windows zips with their `.sha256`
      files, the notes have the "Windows (beta)" section, the tray tooltip
      of `od-receiver.exe` from a zip shows the release version, and
      `od-sender --version` from a sender zip prints it.
- [ ] Both DMGs and contained apps pass signature, notarization, and Gatekeeper
      checks.
- [ ] Each DMG opens to the install window: the app on the left and the
      Applications alias on the laptop's screen, with both labels readable.
- [ ] The release contains `OpenDisplay-Android.apk` and its `.sha256`,
      `apksigner verify --print-certs` shows the release certificate (the same
      one as every earlier release), and the APK installs over the previous
      release without uninstalling.
- [ ] The sender and receiver Sparkle appcasts point to the correct DMGs and a
      released installation can update through each feed.
- [ ] The TestFlight upload finishes processing and launches on both an iPhone
      and an iPad when the mobile app is affected.
- [ ] If an App Store production release is required, update its notes and
      metadata, submit it after the TestFlight smoke test, and record whether
      release is manual or automatic after approval.
- [ ] Publish user-facing compatibility limits, required update order, known
      issues, and any one-time action users must take.

## After release

- [ ] Install through Sparkle on both macOS apps rather than testing only the
      downloaded DMGs.
- [ ] Repeat one representative new/new connection and one promised mixed-version
      connection using the published binaries.
- [ ] Check logs for connection loops, decode failures, encoder rejection,
      update-feed errors, or permission regressions.
- [ ] Confirm the download page, release assets, Sparkle feeds, and App Store or
      TestFlight version show the intended release.
- [ ] Confirm the `bump-arch` job pointed both Arch PKGBUILDs on main at the
      new tag; if it failed, run the "Arch PKGBUILD bump" workflow by hand
      with the tag.
- [ ] Keep the previous signed artifacts available as the rollback path and
      document any data or protocol state that prevents a safe downgrade.
