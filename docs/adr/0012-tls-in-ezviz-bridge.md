# ADR-0012: TLS only in the EZVIZ bridge (rustls with ring)

- Status: accepted
- Date: 2026-11-24
- Amends: ADR-0011 ("No TLS stack")

## Context

The EZVIZ cloud API is HTTPS only. The EZVIZ account bridge (`camdeck-bridge-ezviz`, design `docs/superpowers/specs/2026-11-24-ezviz-account-design.md` §7) must sign in, list cameras and send PTZ commands over HTTPS, so it needs a TLS client.

ADR-0011 removed TLS from v1 because HTTPS ONVIF was deferred and no LAN camera needs it. That reason still holds for `camdeck.exe`. The RAM budget (architecture §4.6) lists the TLS stack at 0 MB, and the bridge runs in its own process, so the main process does not pay for a TLS stack the bridge needs.

## Considered options

1. **rustls 0.23 with the ring provider**, through `reqwest` with `rustls-no-provider`. Pure Rust plus ring's C and assembly, which `cc` builds with the MSVC toolchain already installed. No extra build tools.
2. **rustls with aws-lc-rs** (the rustls default). The build needs cmake and NASM, and `aws-lc-sys` is a large extra build. Rejected: more tools on E: for no gain here.
3. **native-tls (Windows SChannel).** No extra crypto code in the exe. Rejected: it gives a second TLS policy surface (OS protocol and cipher settings that CamDeck does not control), and it behaves differently from the platform that a Linux test run uses.

## Decision outcome

- The workspace allows `rustls` 0.23 with features `ring`, `std`, `tls12` and nothing else. `aws-lc-rs`, `aws-lc-sys`, `native-tls` and `openssl` stay banned.
- `reqwest` gets the `rustls-no-provider` feature **only in `camdeck-bridge-ezviz`**. The bridge installs `rustls::crypto::ring::default_provider()` itself at start-up (`install_crypto_provider()`), because `rustls-no-provider` picks no provider.
- Certificates are verified with `rustls-platform-verifier`, which `reqwest` uses with rustls. On Windows it uses the system certificate store, so the bridge ships no root list (no `webpki-roots`) and a corporate or updated root works without a new build.
- No other crate gets a TLS dependency. `camdeck-app`, `camdeck-lan` and the rest stay TLS-free. HTTPS ONVIF is still not supported (ADR-0011).

### Enforcement

- `deny.toml`: `rustls` may only be depended on by `camdeck-bridge-ezviz`, `reqwest`, `hyper-rustls`, `tokio-rustls` and `rustls-platform-verifier`. `native-tls`, `openssl`, `openssl-sys`, `aws-lc-rs`, `aws-lc-sys` and `aws-lc-fips-sys` are banned.
- `scripts/check-deps.ps1` check 4: the normal dependency tree of `camdeck-app` has no `rustls`, `ring`, `aws-lc`, `native-tls`, `openssl`, `hyper-rustls`, `tokio-rustls`, `rustls-platform-verifier` or `webpki` crate. Check 5: the bridge's tree has no workspace crate except itself and `camdeck-bridge` (wire types only).
- `scripts/package.ps1` and `scripts/check.ps1` build `camdeck-app` and `camdeck-bridge-ezviz` in **separate** `cargo build` runs. One run would unify the `reqwest` features across both packages and compile rustls into `camdeck.exe`, which `cargo tree -p camdeck-app` would not show.

## Consequences

- Good: the EZVIZ cloud works with a small, auditable TLS stack and no new build tools.
- Good: a TLS or crypto bug is confined to a bridge process that the supervisor can restart (ADR-0010); `camdeck.exe` keeps its RAM budget and attack surface.
- Bad: the bridge exe carries ring and rustls, which adds a few MB on disk. `THIRD_PARTY_NOTICES.md` lists their licences.
- Bad: ring contains C and assembly code. We trust its audited releases and update it through `cargo audit` and `cargo deny`.
- Bad: anything that builds `camdeck-app` and the bridge in one cargo invocation (for example `cargo build --workspace --release`) can leak rustls into `camdeck.exe`. Release builds go through `scripts/package.ps1`.
- Bad: `camdeck-lan` uses `reqwest` too (plain HTTP for ONVIF). In a run that also builds the bridge (`cargo test --workspace`, `cargo build --workspace`), feature unification turns on `rustls-no-provider` for it, and its client panics with "No rustls crypto provider is configured". `scripts/check.ps1` therefore runs `nextest --workspace --exclude camdeck-bridge-ezviz` and tests the bridge in a second run. Use the same split locally.
- If a future non-bridge feature needs HTTPS, it needs a new ADR; the `deny.toml` wrappers list is where the exception is recorded.

## Sources

Design `docs/superpowers/specs/2026-11-24-ezviz-account-design.md` §7; plan `docs/superpowers/plans/2026-11-24-ezviz-bridge.md` Task 4; ADR-0010, ADR-0011.

## Amendment (2026-12-04)

`src/camdeck-mobile` (the mobile engine, ADR-0035) may also depend on `rustls` with the `ring`
provider. It hosts the first-party bridges in process through an `InProcSpawner` and needs
HTTPS for the same reason they do. `ring` is installed as the process-default crypto provider
and trust roots come from the OS store through `rustls-platform-verifier`. `camdeck-app` and
the other desktop crates are unaffected and stay TLS-free. See ADR-0036 for the decision and
its enforcement in `deny.toml` and the check scripts.
