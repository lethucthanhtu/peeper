# Adding a bridge

A bridge connects one camera brand's cloud (or LAN protocol) to CamDeck. It is its own
process and speaks camdeck-bridge/1 over stdin/stdout (`docs/bridge-protocol.md`, "bp"
below). Since ADR-0017 a new bridge needs no edit to `camdeck-core`, `camdeck-bridge`,
`camdeck-app` or `scripts/`, unless it brings a capability no bridge has yet. Use
`src/camdeck-bridge-ezviz` as the worked example.

## 1. Create the crate

Add `src/camdeck-bridge-<id>/` and list it in the root `Cargo.toml` `members`:

```
src/camdeck-bridge-<id>/
  Cargo.toml          # [[bin]] camdeck-bridge-<id>; depends on camdeck-bridge-sdk
  bridge.toml         # the manifest, shipped next to the exe
  fixtures/fake.json  # fake credentials for the conformance runner
  src/main.rs         # argument parsing, then camdeck_bridge_sdk::serve(stdin, stdout, ...)
  tests/conformance.rs
```

`<id>` is lower-case ASCII letters, digits and `-` (bp §2.1). It appears on the wire as the
device id prefix `<id>:` and on disk as `bridge:<id>`.

Dependencies:

- `camdeck-bridge-sdk.workspace = true` and `camdeck-bridge = { workspace = true,
  default-features = false }` (protocol types only, no host code).
- TLS and HTTP clients (`reqwest` with rustls) only here, never in a core crate
  (ADR-0012). `scripts/deny.ps1` and `scripts/check-deps.ps1` find the crate by its
  `bridge.toml` and allow it.
- A helper exe built for another target (the EZVIZ `ezviz-cas.exe` is 32-bit) goes in its
  own workspace under `helpers/` and is listed in `Cargo.toml`:

  ```toml
  [package.metadata.camdeck]
  helpers = [{ manifest = "../../helpers/x/Cargo.toml", target = "<triple>", exe = "x.exe" }]
  ```

  `scripts/package.ps1` builds it and copies it next to the bridge exe.

## 2. Write the manifest

```toml
id = "acme"
name = "Acme"
version = "0.1.0"
exec = "camdeck-bridge-acme.exe"
brands = ["Acme"]
protocol = { min = "1.0", max = "1.2" }
display_name = "Acme"            # "Sign in to Acme"; defaults to `name`
# i18n_key = "bridge_acme"       # optional; only if the app catalogue has a translated name
serial = { strip_prefix = "" }   # vendor id -> camera serial, to match a LAN twin
login = "password"               # none | password | captcha_sms | app_key
memory_limit_mb = 128            # optional, 1..=256
```

The app builds the bridge list, the sign-in entry and the cloud hint from these fields
(bp §2.1). `login` picks the sign-in steps: `none` hides the sign-in entry, `captcha_sms`
allows the CAPTCHA picture and SMS code steps. Unknown keys are rejected, so a typo fails
loudly.

## 3. Implement the bridge

`camdeck-bridge-sdk` owns framing (4 MiB cap), the request loop, `initialize` (version and
feature negotiation), `$/ping`, `shutdown`, `exit` and stdin EOF. You implement
`camdeck_bridge_sdk::Bridge`:

```rust
use std::sync::Arc;
use camdeck_bridge_sdk::{
    BoxFut, Bridge, BridgeIdentity, Peer, Reply, Request, method_not_found,
};
use serde_json::{Value, json};

struct Acme { peer: Arc<Peer> }

impl Bridge for Acme {
    fn identity(&self) -> BridgeIdentity {
        BridgeIdentity { id: "acme".into(), name: "Acme".into(),
                         version: env!("CARGO_PKG_VERSION").into() }
    }
    fn capabilities(&self) -> Value {
        json!({"account": {"loginFlows": ["user_input"]},
               "devices": {"list": true}, "live": {"kinds": ["rtsp"]}})
    }
    fn handle(self: Arc<Self>, req: Request) -> BoxFut<'static, Reply> {
        Box::pin(async move {
            Reply::new(match req.method.as_str() {
                // "login.start" => ..., "devices.list" => ..., "stream.open" => ...
                other => Err(method_not_found(other)),
            })
        })
    }
}

#[tokio::main]
async fn main() {
    camdeck_bridge_sdk::serve(tokio::io::stdin(), tokio::io::stdout(),
                              |peer| Arc::new(Acme { peer })).await;
}
```

Rules the SDK cannot enforce for you:

- **Capabilities.** Report only what works. A method behind an absent capability answers
  `not_supported(..)` (−32010). Device capabilities are a subset of the bridge's (bp §5).
  Protocol 1.2 flags (`privacy`, `siren`, `settings.*`, …) are optional; leave them out
  until you implement them.
- **Features.** Override `Bridge::features()` with the features you support. The SDK
  echoes only the ones the core offered; check `Peer::has_feature` before sending anything
  a feature gates (bp §4.3).
- **Secrets.** Read passwords and tokens into `camdeck_bridge_sdk::Secret`; it prints
  `[REDACTED]`. Error messages are fixed strings: use `parse`, `invalid_params`,
  `not_supported`, `method_not_found`, `internal`, never the text of a parse or HTTP error.
  Log only through `camdeck_bridge_sdk::log` (JSON lines on stderr), never secrets,
  verification codes or serials.
- **Slow work after a reply.** `Reply::new(result).then(fut)` sends the reply first, then
  runs `fut` (for example `account.connect` followed by state notifications).
- **Shutdown.** `Bridge::shutdown` stops moving cameras and open streams; `Bridge::stop`
  also ends background pollers. Both run before the process exits.
- **Fake mode.** `--stdio --fake --fixture <file>` must answer from the fixture and never
  open a socket, and must send `$/fake.ptzState` on every simulated PTZ start/stop
  (bp §13 check 9). Tests and the conformance runner use it; nothing calls the real cloud.

## 4. Fixture and conformance

`fixtures/fake.json` holds fake credentials only:

```json
{"accountId": "acme-test", "fields": {"account": "fake-user", "password": "FAKE-PASSWORD"}}
```

`fields` are the values the runner submits at `login.submit`; it replaces the password with
a sentinel in check 8 and fails if the sentinel shows up on stderr or in `dataDir`.

`tests/conformance.rs` runs every check against the bridge exe (copy the EZVIZ one):

```
camdeck-bridge-conformance --bridge <exe> --fixture fixtures/fake.json [--only <n>]
```

The checks (bp §13) cover framing, schema, versions, unknown fields and methods, login and
devices, stream descriptors, absent capabilities, secret leaks, the PTZ safety timeout,
shutdown, invalid JSON, stdin EOF, oversize frames, feature negotiation, events and audio.
A check that does not apply to your capabilities reports "not applicable" and passes.

## 5. Check and package

```powershell
. .\scripts\env.ps1
.\scripts\check.ps1     # builds the bridge in its own cargo run, lays it out under
                        # target\debug\bridges\<id>, runs conformance, tests, deny, deps
.\scripts\package.ps1   # release layout: bridges\<id>\{bridge.toml, exe, helpers}
```

Both find the bridge by its `bridge.toml`; nothing to edit there.

## 6. When you do need a core change

Only a capability no bridge has yet needs one: a new protocol method or flag
(`docs/bridge-protocol.md`, the JSON schema, `camdeck-bridge::proto`, a protocol MINOR or a
feature) and the app code that uses it, with i18n strings in both catalogues (ADR-0014).
Write an ADR for it first.
