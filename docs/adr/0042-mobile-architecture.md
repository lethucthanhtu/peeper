# ADR-0042: Mobile architecture (Rust engine with native shells)

- Status: accepted
- Date: 2026-12-04

## Context

The owner wants Peeper on a phone: one viewer for cameras of many brands, in the same spirit as
the desktop app. On 2026-12-04 the owner decided:

- Distribution is by **sideload only**. No app stores, and no budget for code signing.
- The first priority is one viewer for many camera brands.
- The reverse-engineered EZVIZ path stays (the EZVIZ Open Platform is not free after its trial).
- Alarms are **foreground only**. There is no push backend.
- The repository is public (ADR-0044).

The desktop app is egui (ADR-0001) with FFmpeg decoding, and it stays that way. egui and FFmpeg
are poor fits for a phone: the platform decoders (MediaCodec on Android, VideoToolbox on iOS)
use the hardware and the battery much better, and native UI is what a phone user expects.
A cross-platform proposal was written before this decision (see the vault note
`camdeck-cross-platform-proposal`). This ADR adopts it with the adjustments below.

## Decision

Mobile is **one Rust engine plus two thin native shells**.

```text
mobile/android  Kotlin + Jetpack Compose  --\
                                             UniFFI (generated Kotlin / Swift)
mobile/ios      SwiftUI                   --/
                                             |
                          src/camdeck-mobile  (cdylib + staticlib)
                                             |
        camdeck-core  camdeck-lan  camdeck-config  camdeck-bridge  camdeck-media (AU seam)
                                             |
                  in-process first-party bridges (EZVIZ, Imou) over tokio duplex pipes
```

The exact API, directory layout and shell screens are in the contract
`docs/superpowers/specs/2026-12-04-mobile-engine-contract.md`. Change it only together with
every side. The points that matter for the architecture:

1. **Crate `src/camdeck-mobile`.** A UniFFI crate (proc-macro, no UDL) with
   `crate-type = ["lib", "cdylib", "staticlib"]`. It owns an `Engine` object: a tokio runtime,
   the config store, the providers and the in-process bridges. Kotlin and Swift bindings are
   generated at build time and are never committed.
2. **Shells.** `mobile/android` (Kotlin, Compose, `minSdk 26`) and `mobile/ios` (SwiftUI,
   iOS 16 and later). The shells hold no camera logic: they draw state the engine gives them
   and call the engine. User-facing strings come from each shell's own catalogue (Vietnamese
   first, English second, as on the desktop, ADR-0014); the engine returns codes, not
   sentences.
3. **Video through native decoders.** `camdeck-media` gets an access-unit seam: the RTSP
   depacketiser hands out Annex B access units (parameter sets repeated before each key frame,
   `pts_us`, key-frame flag) through a `VideoSink` callback. The shell feeds them to
   MediaCodec or VideoToolbox and draws the result in a surface. **FFmpeg is not linked on
   mobile.** The desktop decode path is unchanged.
4. **Bridges in process.** Phones cannot spawn helper executables the way the desktop does, so
   mobile adds an `InProcSpawner` behind the existing `Spawner` trait (`docs/architecture.md`
   §5.1). It runs a first-party bridge as a task in the engine and connects it to the host with
   tokio duplex pipes. The wire protocol (`camdeck-bridge/1`, `docs/bridge-protocol.md`) is
   unchanged, so supervision, handshake and conformance tests work as before. Only first-party
   bridges run this way; there is no third-party bridge loading on mobile. This is why the
   mobile library needs a TLS stack (ADR-0043).
5. **Threading and callbacks.** Every engine call is synchronous and may block on the network.
   Shells call it off the main thread (Kotlin `Dispatchers.IO`, Swift `Task.detached`).
   Callbacks (`EngineListener`, `VideoSink`) arrive on engine threads and the shell hops to the
   main thread itself. `LiveStream::stop` is idempotent, and after it returns the sink gets no
   more calls. `Engine::shutdown` stops every stream and bridge.
6. **Secrets.** The `SecretStore` role on mobile is played by a `SecretVault` callback that the
   shell implements: Android Keystore (an AES key held in the Keystore encrypts the values in
   app-private storage) and iOS Keychain. The engine never writes a password, verification
   code, token or app secret to `config.toml` or a log. This is the same rule as on the desktop
   (`SECURITY.md`), with a different store.
7. **Foreground only.** Notifications come from the live bridge and detection connections. They
   arrive while the app is on screen or running in the foreground, and they fill the
   notification list. When the OS suspends the app, alarms stop until it is opened again. A
   push backend would need a server, an account with each push provider and a way to keep the
   cloud credentials on it; the owner chose not to build that.
8. **Build outputs.** `mobile/android/build-rust.*` runs `cargo ndk` for `arm64-v8a` (and
   `x86_64` for the emulator). `mobile/ios/build-rust.sh` builds the device and simulator
   static libraries and packs an XCFramework. CI builds both (`.github/workflows/mobile.yml`
   for Rust and Android, `.github/workflows/ios.yml` for iOS). The setup is in
   `docs/mobile.md`.
9. **Distribution.** Android: a debug-signed APK for sideload. iOS: an unsigned `.ipa` from a
   macOS runner that the user re-signs with AltStore or Sideloadly and a free Apple ID (the
   signature lasts 7 days). No store submission.

### Adjustments to the proposal

- **No `camdeck-engine` extraction in this wave.** The proposal moved the shared engine out of
  `camdeck-app`. Six other lanes of wave 4 edit `camdeck-app`, so a move would collide with
  all of them. `camdeck-mobile` re-implements the few small pieces it needs (tile state
  mapping, camera list assembly) on top of `camdeck-core`, `camdeck-lan` and `camdeck-config`.
  The duplication is small and is the price of not blocking the other lanes. Extracting a
  shared engine is a later change that needs its own ADR.
- **EZVIZ cloud live video is not on mobile.** The desktop gets EZVIZ cloud video from the
  vendor's Windows-only `libCASClient`, through the 32-bit `ezviz-cas` helper
  (`docs/recon/`). It cannot run on a phone. On mobile an EZVIZ account gives the device list
  and alarms, and live video only through LAN RTSP (a camera that is on both the account and
  the LAN is linked, as on the desktop). Whether a pure-Rust cloud video path is possible is
  not decided here.
- **UniFFI is MPL-2.0.** It is file-level copyleft and fits `MIT OR Apache-2.0` first-party
  code (ADR-0044). `deny.toml` gets an exception scoped to the `uniffi*` crates.

### Not in wave 4

Playback of recordings, push-to-talk, local detection (tract is the planned engine), preset
schedules, push notifications, and any store release. The shells show nothing for these, and
the user guide says so (`docs/mobile.md`).

## Consequences

- Good: hardware decoding and native UI, with one tested Rust core for networking, ONVIF,
  RTSP and the bridges. The first-party bridges and their conformance tests are reused.
- Good: the desktop is untouched except for an additive access-unit seam in `camdeck-media`
  and a mobile-only `InProcSpawner`.
- Bad: the engine API is a contract across three codebases. A change needs the Rust crate and
  both shells updated together. The contract file is the single source.
- Bad: small duplicated logic between `camdeck-app` and `camdeck-mobile` until a shared engine
  is extracted.
- Bad: alarms stop when the OS suspends the app. Users must keep the app open for alerts.
- Bad: an iOS sideload signature lasts 7 days and a free Apple ID allows 3 apps. Android needs
  "install unknown apps" turned on. Both are accepted for a personal tool.
- Bad: the mobile library statically contains TLS (rustls with ring). ADR-0043 limits that to
  the mobile library.
- The CI cannot run a device test. The Android emulator and a real phone are manual checks
  (`docs/mobile.md`).

## Alternatives considered

1. **Flutter or React Native with the Rust core over FFI.** One UI codebase, but video
   decoding still needs platform code, and a camera grid is the part where the framework
   overhead shows. Rejected.
2. **Kotlin Multiplatform or Compose Multiplatform for both.** Less Swift code, but iOS video
   through a non-native view adds risk and the owner prefers native shells. Rejected for now.
3. **egui on mobile.** Reuses the desktop UI, but it would pull FFmpeg onto the phone, give
   non-native text input and accessibility, and drain the battery. Rejected.
4. **A web or PWA front end on a home server.** Needs a server running all the time and does
   not decode HEVC well in a browser. Rejected.
5. **Extract `camdeck-engine` first.** Cleaner, but it blocks on six other lanes. Deferred.

## Sources

Contract `docs/superpowers/specs/2026-12-04-mobile-engine-contract.md`; ADR-0001, ADR-0010,
ADR-0012, ADR-0014, ADR-0043, ADR-0044; `docs/architecture.md` §2 and §5.1;
`docs/bridge-protocol.md`; `docs/mobile.md`.
