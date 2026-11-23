# ADR-0011: Bridge crate consolidation and YAGNI cuts

- Status: accepted (amended 2026-11-24: ADR-0012 allows TLS in the EZVIZ bridge only)
- Date: 2026-11-22 (design review)

## Context

The first design had nine crates. Two pairs only ever changed together: `camdeck-bridge-proto` and `camdeck-bridge-host`, and `camdeck-bridge-fake` and `camdeck-bridge-conformance`. Both reviews (antigravity, opencode) also flagged speculative parts: an `Events` trait with no v1 implementor, a hand-written JSON Schema that duplicates the Rust types, a `rusqlite` dependency for a LocalDB the importer must not read, and TLS for HTTPS ONVIF, which no target camera needs. Several required dependencies were missing from the list.

## Decision outcome

- **`camdeck-bridge`** replaces proto and host. Module `proto` holds the wire types and needs only serde. Module `host` holds the supervisor, spawner and Job Object code behind the default feature `host`. A future out-of-tree bridge written in Rust depends on it with `default-features = false`.
- **`camdeck-bridge-testkit`** replaces fake and conformance. It is one crate with two binaries, `camdeck-bridge-fake` and `camdeck-bridge-conformance`, that share the fake's scenario code. It is never shipped.
- **The `Events` trait is removed.** Bridge login and account calls are inherent methods on `BridgeProvider`. A trait is added when a second implementor exists.
- **The JSON Schema is generated** from the `proto` types with `schemars` and committed at `src/camdeck-bridge/schema/camdeck-bridge-1.schema.json`. A test fails when the committed file is stale.
- **No `rusqlite`.** The Studio importer reads INI/XML settings only and matches cameras to IPs by serial through WS-Discovery (architecture §6.3).
- **No TLS stack.** HTTPS ONVIF is deferred; v1 speaks HTTP digest ONVIF only. *Amended by ADR-0012 (2026-11-24): one exception, a rustls/ring stack inside the EZVIZ bridge crate only. `camdeck.exe` and every other crate stay TLS-free, and HTTPS ONVIF is still deferred.*
- **Added dependencies** that the design already needed: `sha1` and `base64` (WS-Security digest), `rand` (nonces), `socket2` (multicast on every NIC), `ffmpeg-sys-next` (D3D11VA and VideoProcessor FFI).
- Tile sessions and GPU device loss are specified in architecture §4.8 and §4.9; they need no separate ADR.

Final crate list: `camdeck-core`, `camdeck-media`, `camdeck-lan`, `camdeck-bridge`, `camdeck-config`, `camdeck-app`, `camdeck-bridge-testkit`, plus the `camdeck-tests` integration crate.

## Consequences

- Good: two fewer crates and manifests; the wire types and the schema cannot drift apart.
- Good: fewer dependencies to audit for licences (cargo-deny) and fewer bytes in the exe.
- Bad: a third-party Rust bridge pulls a crate that also contains host code, kept out by the feature flag.
- Bad: removing `Events` means a later event-capable provider needs a small trait addition.

## Sources

docs/reviews/design-review-antigravity.md, docs/reviews/design-review-opencode.md, architecture §2, §5, §6.3.
