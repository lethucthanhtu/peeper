# ADR-0017: Manifest-driven bridges, zero core edits

- Status: accepted
- Date: 2026-11-25
- Builds on: ADR-0011 (bridges are separate processes), ADR-0012 (TLS lives in the bridge),
  ADR-0015 (audio), ADR-0016 (events)

## Context

camdeck has one bridge, `camdeck-bridge-ezviz`. Adding it left EZVIZ knowledge spread over
the core and the app (`tools/specs/v3/research-arch-review.md`, "hardcoded touch points"):

- provider ids are compared as strings (`"lan"`, `"bridge:"` prefixes) in about a dozen
  places in the app;
- the sign-in button, the bridge list and the cloud PTZ tile hint name EZVIZ through
  dedicated i18n keys (`sign_in_ezviz`, …);
- `check.ps1`, `check-deps.ps1`, `package.ps1` and `deny.toml` name `camdeck-bridge-ezviz`
  and its helper by hand;
- the protocol has one capability bit per feature that EZVIZ happened to need, and every
  new camera feature (siren, privacy, night vision, …) would need a new method, a new
  struct and new app code;
- every bridge has to rewrite framing, the request loop, version negotiation and the
  secret rules by hand (the EZVIZ bridge's `rpc.rs` is mostly that).

Imou is the next bridge. Without a change, adding it means edits to core, app, scripts and
the protocol all at once.

## Decision outcome

A new bridge is a folder with a `bridge.toml` and an executable. The core and the app read
everything brand-specific from the manifest and from the `initialize` reply.

1. **One `ProviderKind`.** `camdeck-core::ids::ProviderKind { Lan, Bridge(BridgeId) }` is
   the parsed form of `ProviderId`. Code matches on the kind; it never compares provider or
   device id strings. `ProviderId` and `DeviceId` keep their on-disk strings (`"lan"`,
   `"bridge:<id>"`, `"bridge:<id>:<vendor>"`), so `config.toml` stays compatible.
2. **Manifest v2.** `bridge.toml` gains `display_name`, `i18n_key`, `serial` (how to read
   a camera serial from a vendor id, for LAN/cloud twin matching) and `login`
   (`none | password | captcha_sms | app_key`). All new keys are optional; a v1 manifest
   still loads. The app builds the bridge list, the sign-in entry and the cloud hint from
   these fields. The EZVIZ-only sign-in steps (captcha image, SMS code) stay behind
   `login = "captcha_sms"`, not behind the bridge id.
3. **Capability v2 (protocol 1.2).** `initialize` and `devices.list` may carry typed
   feature flags: `audio.listen`, `audio.talk`, `events`, `ptz` (+ `presets`,
   `tapToPoint`), `privacy`, `siren`, `alarmLight`, `imageFlip`, `nightVision`,
   `detectionSensitivity`, `defenceMode`, `tracking`, `deviceSettings` (`reboot`,
   `storage`, `statusLed`), `playback` (`sd`, `cloud`), `clipExport`. Unknown flags are
   ignored. The existing `audio`, `ptz`, `playback` and `events` objects keep their shape;
   v2 only adds fields.
4. **Generic settings RPC.** `settings.get` / `settings.set` take a `key` from a closed
   enum (`privacy`, `siren`, `alarmLight`, `imageFlip`, `nightVision`,
   `detectionSensitivity`, `defenceMode`, `tracking`, `statusLed`) and a typed value. A new
   on/off or level setting on a camera is a new enum member, not a new method.
5. **Feature negotiation.** `initialize` params gain `features: [string]` (what the core
   understands) and the result echoes the subset the bridge will use. A bridge must not
   send a notification or field gated by a feature the core did not offer. An absent list
   means "none beyond the protocol version".
6. **Scripts loop over bridges.** Each bridge crate is found by its `bridge.toml`. Build,
   package, conformance, the "builds alone" rule (ADR-0012) and the `deny.toml` TLS
   wrapper list are driven by that list, not by the EZVIZ name.
7. **`camdeck-bridge-sdk`.** A crate with the server loop, framing, version and feature
   negotiation, typed handler trait, `Secret` sentinel and fixed error helpers. A bridge
   implements a trait and calls `sdk::serve`. The EZVIZ bridge is ported onto it. The
   conformance runner gains checks for events, audio, oversize frames, the secret
   sentinel, unknown methods and feature negotiation, and runs against any bridge exe.
8. **Lints.** `[workspace.lints.clippy]` denies `unwrap_used` / `expect_used` outside
   tests, `dbg_macro`, `todo` and `undocumented_unsafe_blocks`.

## Considered options

- **Keep per-bridge code in the app** (status quo). Each bridge costs core and app edits
  and reviews; rejected.
- **Dynamic plugins (DLLs)**. Would put vendor code and its TLS stack in `camdeck.exe`
  (against ADR-0012) and make crashes fatal; rejected.
- **Manifest + typed capability flags** (chosen). Keeps the process boundary and the
  wire contract; the manifest only carries what the app needs before the bridge starts
  (name, how to sign in), the `initialize` reply carries the rest.

## Consequences

- Good: an Imou bridge is a new crate under `src/`, a `bridge.toml` and fixture data; no
  file in `camdeck-core`, `camdeck-bridge`, `camdeck-app` or `scripts/` needs to change
  unless it brings a capability nobody has yet.
- Good: brand-blindness (`docs/architecture.md` §3) is enforced by the type system rather
  than by review.
- Bad: one more crate (`camdeck-bridge-sdk`) and a wider protocol surface to keep in the
  schema and the docs. The schema test and the conformance runner guard both.
- Bad: a bridge is still trusted code with the user's rights. Sandboxing (restricted
  token or AppContainer, a network allow-list from the manifest, a manifest hash) is a
  follow-up: `docs/refactor/bridge-sandbox-follow-up.md`.

## Sources

`tools/specs/v3/research-arch-review.md` (recommendation B); `docs/bridge-protocol.md`;
ADR-0011, ADR-0012, ADR-0015, ADR-0016; task `task_943207488424`.
