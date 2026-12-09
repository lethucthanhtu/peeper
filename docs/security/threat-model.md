# Peeper threat model

- Date: 2026-12-08
- Scope: the Windows desktop app (`peeper.exe`), the EZVIZ and Imou bridges, the 32-bit
  `ezviz-cas` helper, the MCP server inside `peeper.exe`, the auto-update flow, the Android and
  iOS apps in `mobile/`, the web UI proof of concept, and the CI and release pipeline.
- Method: STRIDE per trust boundary. Every mitigation below was checked in the code, in a
  workflow or in an ADR. Anything not checked is marked "not verified".
- Refresh: redo this file at every release ([process.md](../process.md), "Every release"). Check
  the diff of `deny.toml`, `scripts/check-deps.ps1`, `.github/workflows/`,
  `docs/bridge-protocol.md`, `docs/mcp.md` and `src/camdeck-app/src/update/`. Move closed gaps to
  "Closed" and update the date.
- How to report a problem: [SECURITY.md](../../SECURITY.md).

## 1. Assets

| Asset | Where it lives | Why it matters |
|---|---|---|
| Camera passwords (RTSP, ONVIF) | Windows Credential Manager via `SecretStore` (ADR-0007); Android Keystore; iOS Keychain | Gives live and recorded video |
| Vendor tokens and sessions (EZVIZ, Imou) | Credential Manager through `account.credentialsUpdated`; the bridge never stores them on disk | Gives cloud control of the account |
| Device keys and verification codes | Credential Manager; sent to a bridge as `{"secret": ...}` | Decrypt vendor streams |
| Live video | RTSP over TCP, the bridge pipe, in memory | Privacy of the home |
| Snapshots, recordings, clip exports, alarm pictures | Local disk under the data folder or a folder the user picks | Privacy of the home |
| MCP bearer token | Credential Manager, key `mcp/http-token` (256 random bits) | Lets a program read cameras and, if allowed, control them |
| Sync account keyring and device key (ADR-0051, not shipped yet) | Device secret store: `camdeck-sync/sync/keyring`, `camdeck-sync/sync/device-key` (Credential Manager; Keystore and Keychain vaults on mobile) | Decrypts every synced record of the account |
| Sync recovery code | Nowhere: shown once, the user keeps it | Unlocks the keyring on a new device with no other device left |
| Config and layout | `config.toml` in the data folder (no secrets) | Camera names, hosts, rooms |
| Logs | App log (daily, 7 files) and per-bridge logs (10 MB per day cap) | May show hosts and names; secrets must not appear |
| Update binaries | GitHub release MSI plus `.sha256` and `.minisig` (minisign signature, ADR-0057) | Code run as the user |
| Build and signing secrets | GitHub Actions secrets (minisign release key `MINISIGN_SECRET_KEY`, Android keystore, Apple signing, App Store Connect key) | Allow someone to ship as the owner |

## 2. Trust boundaries

```text
                     Internet
   GitHub releases (B5)      Vendor clouds (B2)      AI agent host (B4)
        |                         |                     |   (loopback only)
        |  WinHTTP                |  rustls             |
   +----v-------------------------v---------------------v-----------+
   |  peeper.exe  (user rights, egui, MCP listener, update checker) |
   +----^-------------^----------------------^----------------------+
        | stdio JSON-RPC (B1)          | RTSP/ONVIF/HTTP (B3)
   +----+-----------------+       LAN cameras (often cleartext)
   | bridges (ezviz, imou)|
   |  +-- ezviz-cas.exe   |  (B6, 32-bit, loads vendor DLLs)
   +----------------------+
   Mobile app (B7): same engine in one process, bridges in-process.
   Web UI POC (B8): not released. CI and release (B9).
```

| # | Boundary | Who is on each side |
|---|---|---|
| B1 | App and bridges | `peeper.exe` and a child process with the same user rights |
| B2 | Bridges and vendor clouds | Bridge TLS client and EZVIZ or Imou servers, plus URLs the cloud returns |
| B3 | App and LAN cameras | `camdeck-lan` and cameras on the home network |
| B4 | App and MCP clients | Loopback HTTP and any local program with the token |
| B5 | App and update channel | WinHTTP in `peeper.exe` and GitHub |
| B6 | EZVIZ bridge and `ezviz-cas` helper | A 32-bit process that loads vendor DLLs |
| B7 | Mobile app | Shell, engine, platform vault, vendor clouds, LAN |
| B8 | Web UI POC | Not released, not in this tree |
| B9 | CI and release supply chain | Contributors, GitHub Actions, crates.io, release assets |

## 3. Threats and mitigations per boundary

### B1. App and bridges (stdio JSON-RPC)

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S | A fake program runs as a bridge | The core only starts executables named by a `bridge.toml` in `bridges\<id>\` next to `peeper.exe`; `exec` must resolve inside that folder (`docs/bridge-protocol.md` 2.1, ADR-0018). Anyone who can write there already owns the install. |
| T | A bridge sends oversized or malformed frames | 4 MiB frame cap, 64 outstanding requests, invalid JSON or non-protocol stdout kills the job and goes to backoff; 5 crashes in 10 min disables it (protocol 3 and 12; ADR-0010). |
| R | No audit of what a bridge did | Bridge stderr is kept per day and capped; secrets are masked. There is no per-call audit log. Low risk. |
| I | A bridge leaks a secret to logs | Secrets are `{"secret": ...}` on the wire so traces mask them structurally; the core scans bridge stderr for every secret it sent and masks it; conformance fails a leaking bridge (protocol 11). Core URLs go through `camdeck_core::redact::Redacted` (`src/camdeck-core/src/redact.rs`). A stream `url` with userinfo is rejected (protocol 7.1). The CI Semgrep rules `rust-no-secret-in-log` and `rust-no-secret-in-child-process` catch the direct cases only: an `expose_secret()` call written inside a log, print or panic macro, or inside a child process `arg`, `args` or `env` call (`.semgrep/rust-guards.yaml`, ADR-0055). A secret first copied into a variable is not caught. |
| D | A bridge hangs or eats memory | Job Object with kill-on-close and a 256 MB cap, `$/ping` with 3 misses, request timeouts, backoff with jitter (ADR-0010, protocol 12). |
| E | A bridge acts with the user's rights | Accepted: a bridge is trusted code (ADR-0018). No sandbox yet (`docs/refactor/bridge-sandbox-follow-up.md`). The named pipe for media is created by the core with a current-user ACL and the bridge only accepts names that start with `\\.\pipe\camdeck-` (protocol 7.3). |

### B2. Bridges and vendor clouds

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S | Man in the middle of the vendor API | TLS 1.2+ with rustls (ring) and the OS trust store through `rustls-platform-verifier`. No `danger_accept_invalid_certs`, no custom verifier and no `dangerous` API in the bridges, the SDK, `camdeck-mobile` or `camdeck-bridge` (grep, 2026-12-07). The CI Semgrep rule `rust-no-invalid-certs` flags these calls (`danger_accept_invalid_*` with any value but `false`, rustls `dangerous()` and custom verifiers) in new code (ADR-0055). TLS crates are allowed only in bridges and the mobile crate (`deny.toml`, `check-deps.ps1` rule 4, ADR-0012, ADR-0043). EZVIZ hosts must be under `*.ezvizlife.com` or `*.ezvizru.com`, also after a regional redirect (`src/camdeck-bridge-ezviz/src/api/region.rs`). |
| T | Cloud or attacker changes API data | Redirects are off (`redirect::Policy::none()`, `src/camdeck-bridge-ezviz/src/api/http.rs`); the API base URL is fixed (`fixed_base_url` in `src/camdeck-bridge-sdk/src/http.rs`). |
| I | Credentials sent in the clear | API calls are HTTPS. Alarm pictures: the bridge tries HTTPS first and may fall back to http when the cloud gives an http URL (`picture_urls`, `check_picture_url`). The picture is not a secret, but the URL can carry a signed query. See gap 8. |
| D | Cloud rate limits or outage | `RATE_LIMITED` and `TIMEOUT` errors keep the login step; backoff and circuit breaker (ADR-0010). |
| E | SSRF: the cloud returns a picture URL that points at the LAN or loopback | `public_host` lexical check and `only_public_ips` (SDK `http.rs`), a `PublicOnlyDns` resolver (`api/dns.rs` in both bridges), a no-proxy picture client and no redirects. |

### B3. App and LAN cameras

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S | A fake camera or router on the LAN | None for RTSP and plain ONVIF: the protocols have no server identity. Cameras are chosen by the user or by WS-Discovery. |
| T, I | Someone on the LAN reads or changes video and credentials | RTSP is played over TCP (ADR-0004). ONVIF tries WS-Security UsernameToken first and falls back to HTTP Digest (`src/camdeck-lan/src/onvif/mod.rs`). WS-UsernameToken needs SHA-1 by the ONVIF standard (`src/camdeck-lan/src/onvif/wsse.rs`). Whether RTSP Basic is used, and whether any camera path uses TLS: not verified. The desktop app has no TLS crate by design. This is a residual risk of the camera protocols. See gap 4. |
| I | Password in a URL or log | The `Redacted` wrapper drops userinfo and sensitive query keys before logging. Passwords come from `SecretStore` and are `SecretString`. Hosts and IP addresses stay visible in logs. |
| D | A camera floods or stalls | Per-call ONVIF timeout; tile state machine with backoff. |
| E | Parsing a hostile reply | Rust memory safety. CI compile-checks the fuzz targets; this is not a continuous fuzz campaign. See gap 12. |

### B4. App and MCP clients (Streamable HTTP, loopback)

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S | Another program connects | Bearer token with 256 random bits (`pmcp_` prefix, `getrandom`, `src/camdeck-app/src/mcp_http.rs`), compared in constant time (`ConstantTimeEq`, `src/peeper-mcp/src/http.rs`). After 10 failures in 60 s, each failure waits 1 s. |
| S | A web page in the browser calls the port (DNS rebinding, CSRF) | `Host` must be `127.0.0.1`, `localhost` or `[::1]` with the port; any request with an `Origin` header is refused with 403; only `POST /mcp` is served (`docs/mcp.md`, `http.rs`). |
| S | Another program takes the port first | `SO_EXCLUSIVEADDRUSE` and `127.0.0.1` only (`src/peeper-mcp/src/bind.rs`). A program that is already listening before Peeper starts is not stopped; the user sees "port in use" and can pick a new port. |
| T | Huge or many requests | Body cap 1 MiB, 8 in-flight requests, stateless server, 20 s call timeout. |
| R | Weak record of tool use | Each accepted or refused call is logged at INFO with the tool name only (`src/camdeck-app/src/mcp.rs`), in the normal app log that keeps 7 days. There is no dedicated audit log with the agent, the arguments and the result. See gap 7. |
| I | Token or camera data leaks | The token is in Credential Manager and never logged. Two switches, both off by default (`src/camdeck-config/src/model.rs`), read live on each call: "Allow AI agents (MCP)" starts the HTTP server and allows the read-only tools, and "Let AI agents control Peeper" allows changes. There is no separate HTTP switch; the `http` field in `config.toml` only serves the one-time migration from the stdio helper. Cameras use opaque ids. Snapshots and alarm pictures go to the AI app and its provider; `docs/mcp.md` says so. |
| I | Token copied out of Peeper | **Copy token** excludes it from Windows clipboard history and cloud clipboard sync; after 30 s Peeper clears it only if the clipboard still contains the matching token hash (`src/camdeck-app/src/mcp_clipboard.rs`). If the protected system clipboard path is unavailable, token copying fails closed. A clipboard manager that reads clipboard contents may still retain it. The Claude Desktop extension (`extensions/claude-desktop`) keeps the token in its `user_config` (marked `sensitive`) and passes it to its local proxy in the `PEEPER_MCP_TOKEN` environment variable, so it is as safe as Claude Desktop's own storage. |
| D | Agent spams PTZ or recording | PTZ moves are bounded; the two gates; the in-flight cap. |
| E | An agent gains control | Control tools need the second switch. A program running as the same Windows user can read the token from Credential Manager; this is documented and accepted (`docs/mcp.md`, "Who can reach it"). A prompt-injected agent can use any tool the switches allow. See gap 3. |

### B5. App and update channel

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S | Fake update server | Only HTTPS to a GitHub host allow-list (`update/url.rs` `allowed_host`, `parse_https`); WinHTTP and SChannel with the OS trust store, TLS 1.2 or 1.3; WinHTTP does not follow redirects itself, and the code follows them by hand with the same allow-list (`update/winhttp.rs`). |
| T | MSI is replaced in transit or at rest | The MSI SHA-256 is read from the `.sha256` of the same release and checked after download, then the minisign signature is verified (next row); the update helper hashes the file again before `msiexec` (`update/helper.rs`); the MSI UpgradeCode and product name are checked; `msiexec` is run by absolute path (ADR-0039, ADR-0024). |
| T | **Attacker controls the release itself** (replaced MSI, replaced or forged `.sha256`, an old signed MSI served under a new name) | **Mitigated in code, live once the owner's key is pinned** (ADR-0057). Every release asset is signed with minisign (Ed25519) by the `publish` job. The app fetches `<msi>.minisig` first and verifies the MSI against the public key pinned in `update/release_key.rs` before it keeps the file. The signed trusted comment must name the file (`file:<name>`), so an old signed MSI cannot be reused under another name. A missing, malformed, foreign or wrong-file signature fails closed: the file is deleted, nothing is installed, and the dialog links to the release page. There is no fallback to the `.sha256`, which stays as a second, non-authentic check. **Residual risks:** (1) the secret key is the GitHub secret `MINISIGN_SECRET_KEY` of the Environment `release` (only `v*` tags), unencrypted, so whoever can administer the repository or change the tag workflow can sign code (gap 2); (2) while `RELEASE_PUBLIC_KEY` is empty, a build installs no update at all; (3) a compromised key cannot be revoked in installed copies, only replaced from the next release, and a lost key needs a manual install of a build with a new key; (4) the helper re-verifies the SHA-256 and the signature over a handle that denies write and delete until `msiexec` exits, so a swapped staged file is refused; a same-user program can still interfere in other ways (same-user threats are out of scope, `SECURITY.md`); (5) the first release that carries the verifier reaches old copies by hash only; (6) freeze and rollback are not covered. |
| R | Which build was installed | Release assets are named with the version; the publish job re-checks every `.sha256` (`release.yml`). |
| D | Update loop or bad file | Failed downloads retry after 15 s, 60 s and 300 s; the check runs every 6 hours. Size and version checks: details not verified. |
| E | Elevation | Per-user MSI, no administrator rights (`docs/release.md`). |

### B6. EZVIZ bridge and the 32-bit `ezviz-cas` helper

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| S, T | A planted DLL is loaded | The helper loads `libCASClient.dll` in place from `<studio>\hplugin\netstream`, with `SetDefaultDllDirectories` and `LoadLibraryEx` flags (`helpers/ezviz-cas/src/win.rs`, `cas.rs`). The default folder is a fixed path of the vendor's desktop app (`DEFAULT_STUDIO`). The vendor DLLs are not in this repository (ADR-0044). No signature or hash check of the DLL. See gap 6. |
| I | Secrets in argv or env | Session ids, feature code and key go as one JSON line on stdin, never argv or env; the bridge reads only the first 160 characters of the helper's stderr, scrubbed (protocol Appendix A). The helper has its own `redact.rs`. The Semgrep rule `rust-no-secret-in-child-process` guards the argv and env part. |
| E | Vendor DLL bugs run as the user | `selftest` relaunches at low integrity so the DLLs cannot write into the vendor folder. Whether `live`, `playback` and `search` also run at low integrity: not verified. |
| D | Helper crash loop | The bridge restarts it 3 times (0.5 s, 1 s, 2 s) then ends the session; the Job Object kills the tree. |

### B7. Mobile app

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| I | Secrets on the device | The shell implements `SecretVault`; secrets never go to `config.toml` (`src/camdeck-mobile/src/vault.rs`). Android uses an AES-256-GCM key in the Keystore (`KeystoreVault.kt`). iOS uses the Keychain with `kSecAttrAccessibleWhenUnlockedThisDeviceOnly`, so items are not in backups and do not sync (`KeychainVault.swift`). Android has `allowBackup="false"` and excludes everything from cloud backup and device transfer. Keychain errors log only the status code. |
| S, T | Cloud TLS on the phone | The same rustls bridge code runs in-process (ADR-0043). Certificates are checked through `rustls-platform-verifier`. No bypass found. Whether the Android JNI setup for the platform verifier works in every case: not verified. |
| I | Cleartext on the LAN | Android's `usesCleartextTraffic` covers only the Java stack; the Rust sockets used for RTSP and ONVIF are not affected. LAN traffic has the same exposure as B3. iOS ATS: no override found in `mobile/ios`. |
| T | Fake app or tampered APK or IPA | APK: debug-signed by default; a release APK is signed with the owner's keystore only if the `android-release` environment has the secrets (`mobile.yml`). IPA: unsigned in the release (`ios.yml`: `CODE_SIGNING_ALLOWED=NO`). Both come with a `.sha256` and a `.minisig` from the same release; only the MSI is checked by an app, the mobile files are verified by hand (`SECURITY.md`, "Verify a release"). Sideload only (ADR-0042). |
| E | Exported components | One exported activity (the launcher). No other exported component found. |
| I | Logs on mobile | Engine and shell log content on device, and log rotation: not verified. |

### B8. Web UI proof of concept

The web UI is a design only (ADR-0045). It is not released and its code is not in this tree.
It would open a LAN and Tailscale listener. ADR-0045 requires opt-in, auth always and no
plain-text secrets. If it is ever released, it needs its own section here and a TLS decision
(ADR-0012 bans TLS crates in `camdeck-app`).

### B9. CI and release supply chain

| STRIDE | Threat | Mitigation (confirmed) |
|---|---|---|
| T | Malicious or vulnerable dependency | `cargo deny` (`unknown-registry` and `unknown-git` = deny; bans for native-tls, openssl, aws-lc, wgpu, rusqlite) and `cargo audit` in `scripts/check.ps1`, which CI runs. OSV-Scanner checks the main `Cargo.lock` and the 32-bit helper's, on every pull request and weekly (`security.yml`, ADR-0055). Dependabot opens weekly updates. `spikes/s1/Cargo.lock` is not scanned, because spikes are not built or shipped. |
| T | Unsafe code pattern slips into a change | CodeQL for Rust and for the workflows (`security.yml`); Semgrep with the `p/rust`, `p/secrets` and `p/github-actions` packs plus the project rules in `.semgrep/` (`ci.yml`). Both run on every pull request (ADR-0055). The registry packs are not pinned, which ADR-0055 accepts. |
| T | Malicious action update | All actions are pinned to full commit SHAs with a version comment. Tools downloaded by hand (gitleaks) are checked against a pinned SHA-256, and the Semgrep container is pinned by digest. OpenSSF Scorecard reports pinning and permission drift weekly (`scorecard.yml`). |
| T, E | Poisoned build or cache reaches a release | Every workflow has a top-level `permissions:` block; the default is `contents: read`, and only the release `publish` job has `contents: write`. The tool cache is saved right after a checksum-verified download and never in a post step. FFmpeg, MediaMTX, YOLOX and WiX downloads check a pinned SHA-256 (`fetch-tools.ps1`, `fetch-wix.ps1`). |
| E | Fork pull request reads secrets | No workflow uses `pull_request_target`. Signing jobs run only on pushes to main and release tags, and without secrets the steps are skipped (`ios.yml`, `mobile.yml`). |
| T | Release from a wrong commit | The `gate` job requires the tag commit to be on `main` and the tag to match `Cargo.toml`. The publish job needs all builds, re-checks every hash and creates the release as a draft first (`release.yml`). |
| I | Secret in the repository | The CI `secrets` job runs gitleaks over the whole history, with a reviewed `.gitleaksignore` for fake test values (ADR-0055). |
| E | Branch and tag protection | GitHub settings, not visible in the repository. Not verified. See gap 2. |

### B10. Account sync and keys (ADR-0051, code only, not connected)

Production builds install `DisabledSyncService` and `NoKeys`, so nothing below runs yet. The
backend does not exist. These rows describe the code in `src/camdeck-sync` and
`src/camdeck-app/src/sync_keys.rs` for when it is connected.

| STRIDE | Threat | Mitigation (confirmed in code and unit tests) |
|---|---|---|
| I | Server or backend dump reads synced data | Records are sealed with XChaCha20-Poly1305 under the account keyring; the server holds only envelopes and per-device wraps (X25519 + HKDF-SHA256, wrap v2). Camera passwords, verification codes and vendor tokens are never synced: there is no secret record kind. |
| T | Server swaps, replays into another record, or edits the key id | The envelope header (magic, version, key id, nonce) and `record_aad(kind, record_id)` are AEAD associated data; tampering fails to open. Rollback or withholding of whole records is not prevented (accepted, ADR-0051). |
| S | Server inserts its own key as a "new device" | Commit-then-reveal pairing: the new device commits to a fresh nonce, the approver answers with its key and nonce, then the new device pins the approver and reveals. Both screens show an 80-bit code over both public keys and both nonces, and the user confirms the match on both: **Approve** on the old device and **Codes match** on the new one. The new device takes a wrap only from the approver it pinned and only after that confirmation, which is bound to the approver key and both nonces, so a forged answer planted before the real one leaves it waiting. A server in the middle gets one 2^-80 guess per attempt. Approving a request for an already listed device id is refused. Requests live 10 minutes, answer and reveal are single use, 10 requests per hour (directory contract, enforced in the in-memory fake). |
| S, T | Server forges a wrapped keyring, or sends a smaller or changed keyring | Wraps are sender-authenticated (static-static X25519 in the key schedule). A device adopts a bundle only from the pinned account key, or as a new device only from the approver it pinned, and only if the keyring keeps every key it already holds with the same bytes. |
| T | Server replays an old wrap set or a stale recovery wrap | The epoch is in the authenticated wrap header and in the bundle; a device refuses any epoch older than the one it holds (`Rollback`). **New recovery code** rotates the keyring, so a stale recovery wrap only opens to old keys. |
| I | Offline guessing of the recovery code from the recovery wrap | The code has 120 random bits and goes through Argon2id (64 MiB, t = 3, p = 4); readers refuse parameters below the OWASP floor or above a ceiling, so a hostile directory cannot weaken or inflate them. |
| I | Recovery code leaks from the app | Shown once; `Debug` of the code and of the UI state redacts it; it is dropped from memory after **I saved it**. Not written to disk or logs. |
| E | Removed or stolen device keeps reading | Removal rotates the keyring and `A`, re-wraps it for the remaining devices, and makes a new recovery code (new recipient and authentication key) that the app shows once, so the removed device cannot forge a recovery wrap. The new code is shown even if the local save fails or the commit reply is lost. The card says the old code no longer works and the paper copy should be destroyed. Records written before the removal stay readable to a device that kept the old keyring (rotation does not re-encrypt). |
| T, D | Two devices rotate at once | Every write is one all-or-nothing `commit` with compare-and-swap on the account epoch; the loser gets `Conflict` and nothing changes, so a failed removal can be retried. The backend must implement the same (ADR-0051 backend sketch, gap 16). |
| T | Secret store error read as "no key" | `load` returns an error for a store failure; the key step stops and never starts a first setup over an existing account. |
| S | Spoofed device names (control or bidi characters) | Names from the directory and `COMPUTERNAME` lose control and bidi characters and are cut to 64 characters before they are shown. |
| E | A removed device colluding with the server (fork) | Accepted residual risk (ADR-0051 known limits): while the server withholds the real rotation, the removed device can sign a higher-epoch superset bundle with the old account key for a device that has not refreshed. It cannot drop or change keys. A device that adopted the real rotation refuses the old key, also after signing out. The "Devices changed" notice does not detect this: the same server serves the device list and the baseline lives only in memory. |
| I | Device id identifies the hardware | The device id is a random UUID made on first use, never a serial or hardware id. |

## 4. Open gaps, highest risk first

| # | Gap | Risk | Suggested fix | Effort |
|---|---|---|---|---|
| 1 | **Update signature is live only once the owner's key is pinned.** Fixed in code by ADR-0057: assets are signed in CI, the app verifies the MSI, and the detached helper verifies it again over a handle that denies write and delete until `msiexec` exits. Until `RELEASE_PUBLIC_KEY` is set no build installs updates, and the first verifier release reaches old copies by hash only. | Medium (residual) | Owner: generate the key, create the Environment `release` (`v*` tags only), set `MINISIGN_SECRET_KEY` there and `RELEASE_PUBLIC_KEY` in the app; CI verifies against the key compiled into the app (`docs/release.md`). Follow-up: add a second pinned key so that a lost key needs no manual install. | S |
| 2 | **Maintainer account and release path.** One compromised GitHub account, or anyone who can administer the repository or change the `v*` tag workflow, can use the minisign release key (`MINISIGN_SECRET_KEY` in the Environment `release`, unencrypted by design, ADR-0057) and so sign code for every install; it also ships the mobile apps. | High | Require 2FA with a hardware key, protect `v*` tags and `main`, protect the `publish` job with a required-reviewer Environment, keep `contents: write` only there (already the case). Scorecard's Branch-Protection check shows part of this. | S |
| 3 | **The MCP token is the only barrier, and any same-user program can read it** from Credential Manager. A prompt-injected agent can use every allowed tool, and snapshots go to a third-party AI provider. | Medium | The switches are off by default; confirmation modes (**never**, **control** by default, **all**) add a per-call gate. Add a tool-call log (gap 7); warn in the UI while control is on. | M |
| 4 | **Cleartext camera protocols on the LAN** (RTSP, ONVIF Digest) and no server identity. Same on mobile, where Android's cleartext policy does not cover Rust sockets. | Medium | Prefer RTSPS or ONVIF over HTTPS when a camera offers it; warn when a password would go in cleartext on first setup. | M |
| 5 | **Bridges are not sandboxed.** A bridge, or a hostile server reply that exploits a bridge bug, runs with the user's rights. | Medium | Run bridges at low integrity or in an AppContainer with network only; follow `bridge-sandbox-follow-up.md`. | L |
| 6 | **`ezviz-cas` loads vendor DLLs by path with no hash or signature check**, from a fixed folder of the vendor app, and the DLLs are closed code. Low integrity is confirmed only for `selftest`. | Medium | Check the Authenticode signature or a pinned SHA-256 of `libCASClient.dll` before load; confirm every command runs at low integrity; refuse a DLL folder that other users can write. | S |
| 7 | **No audit log for MCP and bridge actions.** MCP calls are logged with the tool name only, and the log keeps 7 days. | Low to medium | Add the outcome and which agent called (no pictures, no ids); consider a separate log that is kept longer. | S |
| 8 | **Alarm picture fallback to http** after HTTPS fails (EZVIZ and Imou bridges). SSRF is blocked, but a network attacker can swap or read the picture. | Low | Make the fallback opt-in, or drop it for vendors that serve HTTPS. | S |
| 9 | **Mobile TLS and logs not fully verified:** the Android platform-verifier setup, the content of device logs, ATS on iOS. | Low (not verified) | Add a test that a bad certificate fails on both platforms; review log calls in the shells and the engine. | S |
| 10 | **Logs:** secrets are masked in bridge stderr and URLs are redacted, and Semgrep catches only a secret written directly in a log macro, but no test proves that no secret reaches the app log from every provider. | Low | Add a log-capture test per bridge that feeds a known secret through login and stream open and asserts it is absent. | S |
| 11 | **Release mobile builds:** the default APK is debug-signed and the IPA is unsigned. Users can verify a build by hand with its `.minisig` and the published key (`SECURITY.md`), but nothing on the phone checks it. | Low | Publish the APK signing certificate fingerprint in the README and sign releases with the owner keystore (`mobile.yml` already supports it). | S |
| 12 | **Parser hardening:** fuzz targets cover bridge framing/JSON-RPC, MCP, vendor JSON, config loading, ONVIF/XML and media/pipe-record framing; RTSP/SDP still lack direct targets. | Low | Keep the fuzz crate compile-checked in CI; add targets for RTSP/SDP. | M |
| 13 | **Web UI POC and ADR-0051 sync** would add a network listener and a cloud service. | Future | B10 covers the sync keys; review the transport, auth and backend before connecting one. The web POC still needs a section. | M |
| 14 | **Signing out of a cloud account leaves secrets behind.** `account_logout` (`src/camdeck-bridge/src/host/provider.rs`) attempts to remove account credentials and persisted, cached, and listed camera verification-code refs even when remote logout fails, retaining refs whose local deletion fails so they can be retried; removing a camera also deletes its verification code. | Low to medium | Fixed in code; verify account logout and camera removal against a real account/device before release. | Closed in code |
| 15 | **iOS Keychain items survive app deletion** (`mobile/ios/Peeper/Engine/KeychainVault.swift`). | Low | On first launch after reinstall, wipe the app's Keychain service when app data is empty; preserve data on upgrades. | Fixed in code, awaiting live check |
| 16 | **Sync backend guarantees** (not built): the single `commit` with compare-and-swap on the account epoch, pairing request expiry (10 minutes), single-use answer and reveal, 10 requests per hour, and rate limits on recovery reads. The client already enforces epochs and authenticated wraps; the backend must still keep this contract. | Future | Build these into the backend before `NoKeys` is replaced (ADR-0051 "Backend work waiting on owner OK"). | M |

## 5. Closed or accepted

- No TLS crate in `peeper.exe`; enforced in `deny.toml` and `check-deps.ps1`.
- No MCP stdio or named pipe any more (ADR-0047).
- Secrets only in the OS vault; never in `config.toml` or argv.
- A bridge is trusted code by decision (ADR-0018), with the sandbox open as gap 5.
- Secret scanning runs in CI: the `secrets` job (gitleaks) and the `p/secrets` Semgrep pack
  (ADR-0055). Closed on 2026-12-07.
- Supported versions: the latest release and `main` ([SECURITY.md](../../SECURITY.md)).
