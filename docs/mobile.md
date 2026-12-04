# Peeper on a phone (preview)

After reading this page you can build the Peeper phone app, install it on your own phone, and
know what it can and cannot do yet.

> **Status:** preview. The phone apps are for sideload only. There is no app store build, and
> no signing budget. Android gets a debug APK and iOS gets an unsigned `.ipa` that you re-sign
> yourself. See [ADR-0035](adr/0035-mobile-architecture.md) for why.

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

Related decisions: [ADR-0035](adr/0035-mobile-architecture.md) (architecture),
[ADR-0036](adr/0036-mobile-tls.md) (TLS in the mobile library) and
[ADR-0037](adr/0037-licence-and-public-source.md) (licence and public source).

## What works and what does not

Works in the preview:

- One camera list for LAN (ONVIF and RTSP) cameras, EZVIZ and Imou.
- Live video from a LAN RTSP stream, sub stream in the grid and main stream on one camera.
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

   `mobile-env.ps1` points the Android SDK, the NDK and Java at their `E:` folders. It is added
   by the toolchain lane of wave 4 (to be confirmed).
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

Unit tests and lint: `.\gradlew.bat testDebugUnitTest lintDebug`. CI runs the same steps on
Linux (`.github/workflows/mobile.yml`) and keeps the debug APK as an artifact for 7 days.

### Check the Rust crates for the phone targets

`.\scripts\check-mobile.ps1` runs `cargo check --lib` for every crate that is not UI
(`-Target android`, `ios` or `all`). On Windows the iOS pass skips the crates that need Apple's
C toolchain for `ring`; `ios.yml` covers them on a macOS runner. The desktop gate
(`scripts\check.ps1`) is unchanged.

### Test cameras

`scripts\dev-mtx.ps1` starts a local MediaMTX with looping test streams on your PC. The Android
emulator reaches your PC at the host alias `10.0.2.2`, not at `127.0.0.1`. A real phone needs
the PC's address on your Wi-Fi, and the PC's firewall must allow the port. Whether the script
can listen on more than the loopback address is to be confirmed.

## Install the Android app on a phone

1. Get the APK: download the `peeper-android-debug` artifact from a run of the Mobile workflow
   on GitHub, or build it yourself as above. Unzip the artifact.
2. Copy the `.apk` file to the phone.
3. Open it. Android asks you to allow installs from that app (for example Files or your
   browser). Allow it for this install.
4. Open Peeper.

The APK is signed with a debug key, so Android may warn about it, and an update from a different
build machine needs an uninstall first.

## Build for iOS (macOS only)

You need a Mac with Xcode, Rust with the iOS targets, and XcodeGen.

1. Build the native library and the XCFramework:

   ```sh
   mobile/ios/build-rust.sh
   ```

   The output is `mobile/ios/build/CamdeckMobile.xcframework` (not committed).
2. Generate the Xcode project and build:

   ```sh
   cd mobile/ios
   xcodegen generate
   ```

   Then build the `Peeper` scheme in Xcode, or with `xcodebuild`. The exact command is in the
   iOS workflow (`.github/workflows/ios.yml`; to be confirmed).

The iOS workflow on GitHub builds the same thing on a macOS runner and uploads an unsigned
`.ipa`. You cannot build the iOS app on Windows.

## Install the iOS app on a phone

An unsigned `.ipa` does not run as it is. Re-sign and install it with
[AltStore](https://altstore.io) or [Sideloadly](https://sideloadly.io) and a free Apple ID.

- A free Apple ID signature lasts **7 days**. After that the app stops opening until you
  re-sign it. AltStore can refresh it on your home Wi-Fi.
- A free Apple ID allows **3 apps** at the same time on a device.
- Both tools send your Apple ID to Apple to get the signature. Use an account you trust them
  with.

## Where Peeper keeps your data on a phone

The engine keeps `config.toml` and logs in the app's private storage. Passwords, verification
codes and tokens go to the Android Keystore (an AES key in the Keystore encrypts them) or the iOS
Keychain, never to `config.toml` or a log. This is the same rule as on the desktop
(`SECURITY.md`).

## Troubleshooting

- **The app shows no video for a LAN camera.** Check that RTSP is on in the camera, that the
  phone is on the same network, and the user name and password. An emulator cannot see your LAN
  directly; use the host alias above.
- **An EZVIZ camera has no live button.** Cloud video is not on mobile. Add the camera again as
  a LAN camera (host, RTSP port) to see it live.
- **Alerts stop after a while.** The phone suspended the app. Keep it open.
- **`build-rust` fails to find the NDK.** Run `mobile-env.ps1` first, or set `ANDROID_NDK_HOME`
  to the NDK folder.

## To be confirmed

- The name and content of `scripts\mobile-env.ps1` (toolchain lane).
- Whether `scripts\dev-mtx.ps1` can serve cameras to a phone on the network.
- The exact `xcodebuild` command (iOS lane).
- Which JNA licence option the final Gradle dependencies use (ADR-0037 assumes Apache-2.0).
- Whether `camdeck-media` builds for the mobile targets without FFmpeg (Rust lane).
