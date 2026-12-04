# ADR-0043: TLS in the mobile library (rustls with ring, OS trust roots)

- Status: accepted
- Date: 2026-12-04
- Amends: ADR-0012

## Context

The mobile library `src/camdeck-mobile` builds a `cdylib` and `staticlib` that run inside the
app process on Android and iOS. It hosts the first-party EZVIZ and Imou bridges **in process**
through the `InProcSpawner` (ADR-0042). Those bridges sign in, list cameras and send PTZ
commands over HTTPS, so the mobile library carries a TLS client.

ADR-0012 allows TLS only in bridge crates, as separate processes: `rustls` 0.23 with the `ring`
provider, `aws-lc-*`, `native-tls` and `openssl` banned, and `camdeck-app` and the other desktop
crates TLS-free. On the desktop that keeps TLS out of `peeper.exe`. A phone cannot spawn the
bridge executables, so the bridge code, and with it TLS, moves into the mobile library.

## Decision

- **`camdeck-mobile` may depend on `rustls` 0.23 with the `ring` provider**, the same stack as
  the bridges. `aws-lc-rs`, `aws-lc-sys`, `aws-lc-fips-sys`, `native-tls`, `openssl` and
  `openssl-sys` stay banned in every crate, the mobile one included.
- **`ring` is the process-default `CryptoProvider`.** The bridges use `reqwest` with
  `rustls-no-provider`, which picks no provider, so the library installs
  `rustls::crypto::ring::default_provider()` once before the first bridge starts (the engine
  constructor, `Engine::new`, does it). No TLS client may start before that.
- **Trust roots come from the operating system.** `rustls-platform-verifier` reads the Android
  and iOS trust stores, as it reads the Windows store for the desktop bridges. No `webpki-roots`
  list is bundled. If the verifier on a mobile target pulls in `webpki-root-certs`, the existing
  `deny.toml` CDLA-Permissive-2.0 exception for it already covers the licence (`scripts/deny.ps1`
  passes with the mobile crate in the tree).
- **The desktop crates stay TLS-free.** `camdeck-app`, `camdeck-media`, `camdeck-lan`,
  `camdeck-config`, `camdeck-core` and the bridge host (`camdeck-bridge`) must not gain a
  `rustls` or `ring` dependency because of mobile. ADR-0012 checks 4 and 5 of
  `scripts/check-deps.ps1` keep running on the desktop trees.
- **Enforcement.**
  - `deny.toml`: `camdeck-mobile` is added to the crates that may depend on `rustls`
    (`scripts/deny.ps1` already builds that wrapper list from the bridge crates; the Rust lane
    adds the mobile crate). The bans on `native-tls`, `openssl` and `aws-lc` apply to it as
    they do everywhere.
  - The mobile CI job (`.github/workflows/mobile.yml`) builds and tests the mobile crate in
    its **own** `cargo` run (`-p camdeck-mobile`), so feature unification cannot turn on
    `reqwest` TLS features in the desktop crates (the failure mode ADR-0012 describes).
    `scripts/check.ps1` does the same locally: the mobile crate gets its own nextest run.
  - Check 8 of `scripts/check-deps.ps1` walks the `camdeck-mobile` tree per mobile target and
    fails on Windows-only or banned crates. `scripts/check-mobile.ps1` runs `cargo check` of
    every non-UI crate for Android and iOS.

## Consequences

- Good: one TLS stack and one policy (rustls with ring) for the desktop bridges and for mobile,
  with OS trust roots, so a corporate or updated root works without a new build.
- Good: `peeper.exe` keeps its TLS-free dependency tree and its RAM budget. The mobile library
  does not touch it.
- Bad: the mobile library carries `ring` and `rustls`, which adds a few MB to the library.
- Bad: `ring` contains C and assembly code. We trust its audited releases and update it through
  `cargo audit` and `cargo deny`, as for the bridges.
- Bad: a TLS bug now sits in the app process on mobile, where on the desktop it is confined to
  a restartable bridge process (ADR-0010). The bridges are first-party and the library carries
  no third-party bridge code, which limits the exposure.
- Bad: anything that builds the mobile crate together with `camdeck-app` in one `cargo`
  invocation can unify features. Keep the separate runs.

## Alternatives considered

1. **`aws-lc-rs` on mobile.** Rejected for the reason in ADR-0012: it needs cmake and NASM, and
   cross-compiling it for the NDK and iOS adds more build tooling for no gain.
2. **`native-tls` (Android and iOS system TLS).** Rejected: a second TLS policy surface that
   differs per platform, and a bridge-to-OS-library link the engine does not otherwise need.
3. **TLS in the shell (OkHttp, URLSession) with the engine calling back.** Rejected: the
   bridges are Rust code written against `reqwest`; splitting their HTTP across the FFI would
   change the bridge code and its conformance tests.

## Sources

ADR-0010, ADR-0012, ADR-0042, ADR-0044; `deny.toml`; `scripts/check-deps.ps1`;
`scripts/deny.ps1`; `.github/workflows/mobile.yml`; `docs/architecture.md`.
