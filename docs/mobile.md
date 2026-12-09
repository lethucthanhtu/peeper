# Peeper on a phone (preview)

After reading this page you can build the Peeper phone app, install it on your own phone, and
know what it can and cannot do yet.

> **Status:** preview. By default the phone apps are for sideload only: Android gets a debug APK
> and iOS gets an unsigned `.ipa` that you re-sign yourself. The workflows can also build a
> signed Android APK and a signed iOS `.ipa` (ad hoc or TestFlight) once you add your own signing
> keys, see [Signed builds](#signed-builds-owner-only-steps). See
> [ADR-0042](adr/0042-mobile-architecture.md) for why.

## What it is

One Rust engine plus two thin native apps:

- `src/camdeck-mobile` is the engine (a UniFFI library). It holds the camera list, ONVIF
  discovery, RTSP, PTZ, the EZVIZ and Imou cloud sign-in, and the notification list.
- `mobile/android` is the Android app (Kotlin, Jetpack Compose, minimum Android 8.0, API 26).
- `mobile/ios` is the iOS app (SwiftUI, iOS 16 or later).

The apps draw what the engine gives them. The phone's own video decoder (MediaCodec on Android,
VideoToolbox on iOS) plays the video, so FFmpeg is not used on a phone. The desktop app is
unchanged. The exact engine API is in the
[contract](superpowers/specs/2026-12-04-mobile-engine-contract.md).

Related decisions: [ADR-0042](adr/0042-mobile-architecture.md) (architecture),
[ADR-0043](adr/0043-mobile-tls.md) (TLS in the mobile library) and
[ADR-0044](adr/0044-licence-and-public-source.md) (licence and public source).

## What works and what does not

Works in the preview:

- One camera list for LAN (ONVIF and RTSP) cameras, EZVIZ and Imou.
- Live video from a LAN RTSP stream, sub stream in the grid and main stream on one camera. A
  camera without ONVIF plays when you give its RTSP path, and a camera without a password plays
  when you leave the password empty, as on the desktop.
- Snapshot, and pan, tilt and zoom when the camera reports PTZ.
- Notifications while the app is open on the screen.
- Vietnamese (default) and English, light and dark follow the system.

Not in the preview:

- **EZVIZ cloud live video.** The desktop gets it from a vendor library that only exists for
  Windows. On a phone an EZVIZ account gives the device list and alarms. Live video needs the
  camera on your LAN with RTSP turned on. Whether a cloud video path is possible later is open.
- **Alarms when the app is closed.** There is no push service, so alarms stop when the phone
  suspends the app. Keep Peeper open to get alerts.
- Playback of recordings, push-to-talk, local detection, preset schedules and store releases.

## Build for Android on Windows

You need the Android SDK and NDK, a JDK 17, Rust and `cargo-ndk`. As for every tool in this
project, install them on `E:` (under `E:\Applications\<Tool>`), not on `C:`.

1. Open PowerShell in the repository root.
2. Load the project environment, then the mobile one:

   ```powershell
   . .\scripts\env.ps1
   . .\scripts\mobile-env.ps1
   ```

   `mobile-env.ps1` points the Android SDK, the NDK, Gradle and Java at their `E:` folders.
3. Build the native library. This runs `cargo ndk` and generates the Kotlin bindings (neither is
   committed):

   ```powershell
   .\mobile\android\build-rust.ps1
   ```

4. Build the debug APK:

   ```powershell
   cd mobile\android
   .\gradlew.bat assembleDebug
   ```

   The APK is at `mobile\android\app\build\outputs\apk\debug\`.
5. Install it on a phone or an emulator with USB debugging on:

   ```powershell
   adb install -r app\build\outputs\apk\debug\<apk-name>.apk
   ```

Unit tests and lint: `.\gradlew.bat testDebugUnitTest lintDebug`. The Robolectric Compose
smoke tests cover loading, failure/retry, camera actions, and alerts using invented camera data.
CI runs these tests on Linux and uploads the test reports for 7 days. The iOS CI workflow runs
its launch and landscape smoke tests on an iPhone simulator and retains the screenshot result
bundle for 7 days.

### Check the Rust crates for the phone targets

`.\scripts\check-mobile.ps1` runs `cargo check --lib` for every crate that is not UI
(`-Target android`, `ios` or `all`). On Windows the iOS pass skips the crates that need Apple's
C toolchain for `ring`; `ios.yml` covers them on a macOS runner. The desktop gate
(`scripts\check.ps1`) is unchanged.

### Test cameras

`scripts\dev-mtx.ps1` starts a local MediaMTX with looping test streams on your PC. The Android
emulator reaches your PC at the host alias `10.0.2.2`, not at `127.0.0.1`. A real phone needs
the PC's address on your Wi-Fi, but the script listens on `127.0.0.1` only, so it serves the
emulator and not a real phone. To test on a phone, use a camera on your LAN.

## Install the Android app on a phone

1. Get the APK: download the `peeper-android-debug` artifact from a run of the Mobile workflow
   on GitHub, or build it yourself as above. Unzip the artifact.
2. Copy the `.apk` file to the phone.
3. Open it. Android asks you to allow installs from that app (for example Files or your
   browser). Allow it for this install.
4. Open Peeper.

The APK is signed with a debug key, so Android may warn about it, and an update from a different
build machine needs an uninstall first. A release APK signed with your own keystore updates in
place; see [Signed builds](#signed-builds-owner-only-steps).

## Build for iOS (macOS only)

You need a Mac with Xcode, Rust with the iOS targets, and XcodeGen.

1. Build the native library and the XCFramework:

   ```sh
   mobile/ios/build-rust.sh
   ```

   The output is `mobile/ios/build/camdeck_mobile.xcframework` (not committed).
2. Generate the Xcode project and build:

   ```sh
   cd mobile/ios
   xcodegen generate
   ```

   Then build the `Peeper` scheme in Xcode, or with `xcodebuild` as the iOS workflow does
   (`.github/workflows/ios.yml`, step "Build the app (unsigned)").

The iOS workflow on GitHub builds the same thing on a `macos-26` runner with Xcode 26.x
selected explicitly, and uploads an unsigned `.ipa`. It picks an iPhone simulator for the
PeeperKit tests at run time, so it does not depend on one device name. You cannot build the iOS
app on Windows.

`DEVICE_ONLY=1 mobile/ios/build-rust.sh` builds only the device library (no simulator slice).
The signed job uses it because a signed build never runs in a simulator.

## Install the iOS app on a phone

An unsigned `.ipa` does not run as it is. Re-sign and install it with
[AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) and a free Apple ID.

- A free Apple ID signature lasts **7 days**. After that the app stops opening until you
  re-sign it. AltStore can refresh it on your home Wi-Fi.
- A free Apple ID allows **3 apps** at the same time on a device.
- Both tools send your Apple ID to Apple to get the signature. Use an account you trust them
  with.

## Signed builds (owner-only steps)

The default builds need no secrets. Everything in this section is optional and only you, the
account owner, can do it: it needs your own Apple and Google accounts and keys. The workflows
never create accounts and never log in for you.

### How the CI gate works

- The signed jobs (`ios-signed` in `ios.yml`, `android-release` in `mobile.yml`) never run for
  pull requests. Secrets are therefore never exposed to code from a fork.
- A job only runs when you set the repository variable `IOS_SIGNED_BUILD` or
  `ANDROID_SIGNED_BUILD` to `true` (Settings, Secrets and variables, Actions, Variables).
- Each job uses a protected GitHub Environment (`ios-release`, `android-release`). Create them
  under Settings, Environments. Put the secrets in the Environment, not in the repository, limit
  the deployment branches to `main` (and release tags), and add yourself as a required reviewer.
- If a secret is missing, the job prints a notice, skips every build step and ends green. The
  unsigned iOS IPA and the debug APK are then still the result.
- A signed artifact is kept 3 days (iOS) or 7 days (Android). On a public repository any
  signed-in GitHub user can download an artifact, and an ad hoc profile lists the IDs of the
  devices in it. Download it soon and treat it as semi-public.

### Android: your own release keystore

1. Create the keystore once, outside the repository (a folder such as `E:\secrets\peeper`):

   ```powershell
   keytool -genkeypair -v -keystore peeper-release.p12 -storetype PKCS12 `
     -keyalg RSA -keysize 2048 -validity 10000 -alias peeper-release
   ```

2. Back it up offline (two copies, and keep the passwords in a password manager). If you lose
   it you can never update an installed app: users must uninstall first. Never commit it.
3. Encode it for GitHub:

   ```powershell
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("peeper-release.p12")) | Set-Clipboard
   ```

4. In the `android-release` Environment add these secrets:

   | Secret | Value |
   | --- | --- |
   | `ANDROID_KEYSTORE_BASE64` | the base64 text from step 3 |
   | `ANDROID_KEYSTORE_PASSWORD` | the store password you typed |
   | `ANDROID_KEY_ALIAS` | `peeper-release` |
   | `ANDROID_KEY_PASSWORD` | the key password (the same as the store password for PKCS12) |

5. Set the variable `ANDROID_SIGNED_BUILD` to `true` and run the Mobile workflow on `main`. The
   `peeper-android-release` artifact is checked with `apksigner verify`.

Locally, Gradle signs the release build when `ANDROID_KEYSTORE_PATH`, `ANDROID_KEYSTORE_PASSWORD`,
`ANDROID_KEY_ALIAS` and `ANDROID_KEY_PASSWORD` are set in the environment. Without them
`assembleRelease` makes an unsigned APK, as before.

### iOS: pick how you want to distribute

| Path | Cost | What you get | Limits |
| --- | --- | --- | --- |
| A. Free sideload | free | the unsigned IPA, re-signed on the phone by SideStore, Sideloadly or AltStore | 7-day expiry, 3 apps, your Apple ID goes to the tool |
| B. Ad hoc | Apple Developer Program, 99 USD per year | a signed IPA for up to 100 registered devices | the profile and the app expire after 1 year; each device ID must be registered |
| C. TestFlight | Apple Developer Program, 99 USD per year | builds you invite testers to, uploaded to App Store Connect | each build expires after 90 days; Apple review for external testers |

Path A needs none of this section. For B and C do the steps below. App Store Connect and
TestFlight have accepted only builds made with the iOS 26 SDK (Xcode 26 or later) since
28 April 2026, which is why the workflow selects Xcode 26.x on `macos-26`.

> **Legal gate.** Before you upload anything that contains the EZVIZ path to Apple (TestFlight
> or the App Store), read [ADR-0044](adr/0044-licence-and-public-source.md). A public release
> that includes the reverse-engineered EZVIZ path needs your explicit sign-off. Ad hoc and
> sideload builds to your own devices are not an App Store submission, but the same ADR applies
> to what you share.

### iOS steps for paths B and C

1. **Join the Apple Developer Program** (developer.apple.com/programs). Find your Team ID under
   Membership details.
2. **Register the App ID** (Certificates, Identifiers and Profiles, Identifiers). The default
   bundle ID in `project.yml` is `app.peeper.mobile`. It may already be taken by someone else, in
   which case pick your own (for example `com.yourname.peeper`) and use that for the
   `APP_BUNDLE_ID` secret. The workflow overrides the bundle ID at build time, so no file change
   is needed.
3. **Make a certificate signing request and a `.p12` on Windows** with OpenSSL. Keep every file
   outside the repository and back them up (a lost key means a new certificate):

   ```powershell
   openssl genrsa -out ios_distribution.key 2048
   openssl req -new -key ios_distribution.key -out ios_distribution.csr `
     -subj "/emailAddress=you@example.com/CN=Your Name/C=VN"
   ```

   In the Apple portal, Certificates, add an **Apple Distribution** certificate, upload the
   `.csr` and download `distribution.cer`. Then:

   ```powershell
   openssl x509 -inform DER -in distribution.cer -out distribution.pem
   openssl pkcs12 -export -legacy -out ios_distribution.p12 `
     -inkey ios_distribution.key -in distribution.pem
   ```

   The `-legacy` flag is required with OpenSSL 3.x. Without it the macOS `security import`
   step fails with a MAC verification error. Choose a password; it becomes `P12_PASSWORD`.
4. **Create the provisioning profile** (Profiles, add). For path B choose **Ad Hoc**, pick the
   App ID, the certificate and your devices. For path C choose **App Store Connect**. Download the
   `.mobileprovision` file.
5. **Path C only: create an App Store Connect API key** (App Store Connect, Users and Access,
   Integrations, App Store Connect API, role App Manager). The `.p8` file can be downloaded only
   once, so save it and back it up. Note the Key ID and the Issuer ID. Also create the app record
   in App Store Connect with the same bundle ID.
6. **Encode the files:**

   ```powershell
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("ios_distribution.p12")) | Set-Clipboard
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("Peeper.mobileprovision")) | Set-Clipboard
   [Convert]::ToBase64String([IO.File]::ReadAllBytes("AuthKey_XXXXXXXXXX.p8")) | Set-Clipboard
   ```

7. **Add the secrets** to the `ios-release` Environment:

   | Secret | Value |
   | --- | --- |
   | `BUILD_CERTIFICATE_BASE64` | the `.p12`, base64 |
   | `P12_PASSWORD` | the `.p12` password |
   | `BUILD_PROVISION_PROFILE_BASE64` | the `.mobileprovision`, base64 |
   | `KEYCHAIN_PASSWORD` | any long random string (protects the temporary keychain on the runner) |
   | `APPLE_TEAM_ID` | your 10-character Team ID |
   | `APP_BUNDLE_ID` | the bundle ID you registered |
   | `ASC_KEY_ID`, `ASC_ISSUER_ID`, `ASC_KEY_P8_BASE64` | path C only: the API key (the `.p8` as base64) |

8. **Run it.** Set the variable `IOS_SIGNED_BUILD` to `true`, then start the iOS workflow by hand
   (Run workflow) on `main` and pick `release-testing` (path B, the signed IPA is the artifact
   `peeper-ios-signed`) or `app-store-connect` (path C, uploaded to App Store Connect when the
   three `ASC_*` secrets are set, otherwise only exported). Pushes to `main` run the
   `release-testing` method.

There is no fastlane. The job uses `xcodebuild archive` and `xcodebuild -exportArchive` with a
temporary keychain that is deleted at the end of the run.

## Decoding

Settings shows how video is decoded. See the
[GPU decode spec](superpowers/specs/2026-12-08-gpu-decode-choice.md), decision 8.

- **Android** has a choice: Settings > Video decoding > Auto, Hardware or Software. Auto and
  Hardware use the phone's hardware decoder for the stream's codec when it has one. Software
  uses a software-only decoder (`c2.android.*`, `OMX.google.*`). If the decoder you asked for
  cannot open, Peeper uses the other kind so the picture keeps playing. Hardware and Software
  then show a warning with the reason, and Auto says it quietly. The line under the choice
  reads "Now: Hardware (decoder name)". It reads "Last played" when no camera is open, because
  Settings has no picture of its own. Changing the choice restarts the picture you are
  watching. The single-camera screen names the decoder under the picture.
- **iOS** shows the decoder read-only: "Decoding: Hardware (system, VideoToolbox)". Peeper
  draws video with `AVSampleBufferDisplayLayer`, and iOS picks the decoder itself. There is no
  software option to offer, so there is no setting.

## Where Peeper keeps your data on a phone

The engine keeps `config.toml` and logs in the app's private storage. Passwords, verification
codes and tokens go to the Android Keystore (an AES key in the Keystore encrypts them) or the iOS
Keychain, never to `config.toml` or a log. This is the same rule as on the desktop
(`SECURITY.md`).

## Troubleshooting

- **The app shows no video for a LAN camera.** Check that RTSP is on in the camera, that the
  phone is on the same network, and the user name and password. A camera that answers RTSP but
  not ONVIF needs its RTSP path (for example `/stream1`) in the main or sub path. An emulator cannot see your LAN
  directly; use the host alias above.
- **A camera shows Offline for a few minutes after a failed stream.** The app waits 30 seconds
  after the first failed stream, then 1, 2 and at most 5 minutes after each further failure, so
  a camera that is really off is not hit every probe. It plays again as soon as a stream works.
  A camera whose login was refused (shown as failed) is not retried at all, because repeating a
  wrong password can lock the camera out; rename it or remove and add it again to try again.
- **An EZVIZ camera has no live button.** Cloud video is not on mobile. Add the camera again as
  a LAN camera (host, RTSP port) to see it live.
- **Alerts stop after a while.** The phone suspended the app. Keep it open.
- **`build-rust` fails to find the NDK.** Run `mobile-env.ps1` first, or set `ANDROID_NDK_HOME`
  to the NDK folder.

## Not verified yet

- The iOS app has not been built locally on this Windows machine. The iOS CI workflow now runs
  the app smoke tests on a simulator; inspect its `peeper-ios-ui-screenshots` artifact for the
  recorded launch and landscape screenshots.
- The Android UX audit changes passed `:core:test` (87 tests) and `:app:testDebugUnitTest`
  (17 tests); on this machine the full Rust gate was interrupted by low memory and a Rust compiler
  initialization failure before checking the changed code. Device testing remains outstanding.
- The decoder choice (Android) and the decoder row (iOS) are not built or run here. The Android
  chooser has JVM unit tests in `core`; the `app` module needs the Rust `.so` and the uniffi
  bindings, and the iOS change is unbuilt.
- The signed jobs (`ios-signed`, `android-release`) were checked with `actionlint`, and the
  Android signing config with `gradlew signingReport`, but have not run with real keys.
- Which JNA licence option the final Gradle dependencies use (ADR-0044 assumes Apache-2.0).
