# Security audit, December 2026

- **Audited code:** `main` at `98d2a51` (version 0.5.13). The fixes were then tested again on top of `main` at `ac8077b`.
- **Date:** 2026-12-07.
- **Verdict:** no Critical or High finding. Every confirmed Medium and every cheap Low is fixed, almost all with a regression test (exceptions under Method). Open items need a design choice, an owner action or a live check. They are listed with their status, without reproduction details.

## Scope

All workspace crates, `helpers/ezviz-cas` and the build and release inputs that live in the repository:

- **Secrets:** the keyring and DPAPI store, the log redactor, `Debug` output, error text and the clipboard.
- **Network and TLS:** reqwest clients, vendor cloud hosts, redirects, RTSP (retina), ONVIF and WS-Discovery, and the EZVIZ VTM/VTDU relay.
- **Bridges and IPC:** bridge framing and JSON-RPC, the supervisor, the credential flow, named pipes and the process spawn.
- **MCP:** the `peeper-mcp` front door, the token, the tool switches and the text handed to an AI agent.
- **Update channel:** the release lookup, the MSI download and its hash check.
- **File paths:** config writes, recordings, snapshots and imports.
- **Unsafe code and FFI:** ffmpeg, Win32 and the toast image decode.
- **Mobile:** the `camdeck-mobile` UniFFI surface.

Out of scope:

- `third_party/retina` internals, apart from how Peeper configures them.
- CI workflows and GitHub settings. ADR-0055 covers them.
- Real cameras, vendor clouds and accounts. No live call was made.

## Method

1. Three source-first reviews, one each for secrets, bridges and MCP, and network. Each candidate needed a named lower-trust input, a crossed boundary and a concrete effect.
2. Tool runs:
   - `cargo audit`: no vulnerabilities. Warnings: 4 unmaintained crates and 1 yanked crate.
   - `cargo deny` via `scripts/deny.ps1`: ok.
   - `cargo clippy` with extra lints such as `indexing_slicing`, `arithmetic_side_effects`, `cast_possible_truncation` and `multiple_unsafe_ops_per_block`. These were informational and used to pick hot spots.
3. Fixes went in one small commit per finding, with the regression test written first. Three fixes have no test of their own: SEC-09 (the crate cannot capture log output in tests, and the change replaces the logged text with a constant), SEC-16 (a constant change), and SEC-17 (the compiler now enforces it, because the match is exhaustive).
4. Fuzzing:
   - `cargo-fuzz` targets live in `fuzz/`, outside the default workspace. They cover bridge framing and JSON-RPC, MCP, vendor JSON models, config load, ONVIF/XML and media/pipe-record framing.
   - Each target ran briefly on nightly.
   - Stable, deterministic hostile-input corpus tests in each crate keep these inputs covered in the normal test run. See `docs/testing.md`.
5. Review of the whole diff by an independent quality and security reviewer.

## Findings

Severity follows the impact shown, not the worst case. "Fixed" means fixed in code with a test. Items that need a live check are marked as such.

| ID | Severity | CWE | Location | Finding | Status |
|---|---|---|---|---|---|
| SEC-01 | Medium | CWE-1427 | `src/camdeck-mcp-proto/src/lib.rs:78` | Camera, preset and alarm text supplied by a device reached an AI agent unfiltered. | Fixed (`9042797`) |
| SEC-02 | Medium | CWE-639 | `src/camdeck-bridge/src/host/provider.rs:1364` | A bridge could name any stored credential in `stream.open`. | Fixed (`4016ee7`) |
| SEC-03 | Medium | CWE-770 | `src/camdeck-media/src/demux.rs` | RTSP sessions set no message size or access-unit limit. | Fixed (`87b046e`), awaiting live check |
| SEC-04 | Medium | CWE-494 | `src/camdeck-app/src/update/` | The MSI hash comes from the same release as the MSI, and the release has no pinned signature. | Fixed in code, live once the owner's key is in place (ADR-0057, accepted 2026-12-08). The release workflow signs every asset with minisign and `release.ps1` requires a `.minisig`; the app verifies the MSI against a pinned key and fails closed (commits `ecaa609`, `8534fcf`, `081fab3`). Until the owner sets the key, no build installs updates. |
| SEC-05 | Low | CWE-918 | `helpers/ezviz-cas/src/vtm.rs:296` | A VTM redirect could point the helper at any host. | Fixed (`2b6a82c`), awaiting live check |
| SEC-06 | Low | CWE-770 | `helpers/ezviz-cas/src/ps.rs`, `rtp.rs` | The CAS demuxers had no access-unit size cap. | Fixed (`49d899a`) |
| SEC-07 | Low | CWE-770 | `src/camdeck-bridge-ezviz/src/api/http.rs`, `src/camdeck-bridge-imou/src/api/client.rs` | Vendor JSON reply bodies were read without a size limit. | Fixed (`4c3b140`, `e92095c`) |
| SEC-08 | Low | CWE-532 | `src/camdeck-bridge/src/host/errors.rs:47` | Bridge RPC error text was logged unredacted. | Fixed (`2261d9c`) |
| SEC-09 | Low | CWE-532 | `src/camdeck-bridge/src/host/provider.rs` | Serde error text from `stream.ended` and `event.alarm` was logged. | Fixed (`7b92759`) |
| SEC-10 | Low | CWE-20 | `src/camdeck-bridge/src/host/provider.rs` | Account ids and keys from a bridge were stored without validation. | Fixed (`c543d8d`) |
| SEC-11 | Low | CWE-444 | `src/camdeck-bridge/src/proto/framing.rs:17` | Framing allowed unlimited header lines and a second `Content-Length`. | Fixed (`a1cad3d`) |
| SEC-12 | Low | CWE-400 | `src/camdeck-app/src/notify_toast.rs` | A bridge-supplied alarm picture was decoded without size limits. | Fixed (`9591e75`) |
| SEC-13 | Low | CWE-532 | `src/camdeck-mobile/src/types.rs` | Derived `Debug` printed sign-in and LAN camera secrets. | Fixed (`1d03d3d`) |
| SEC-14 | Low | CWE-377 | `src/camdeck-config/src/atomic.rs` | Config writes used a predictable temp file name. | Fixed (`b6841c4`) |
| SEC-15 | Low | CWE-601 | `helpers/ezviz-cas/src/https.rs` | WinHTTP followed redirects by default. | Fixed (`329adfe`) |
| SEC-16 | Low | CWE-400 | `src/peeper-mcp/src/http.rs:53` | The MCP request-header timeout was long. | Fixed (`bfe902c`) |
| SEC-17 | Low | CWE-636 | `src/camdeck-mcp-proto/src/lib.rs` | The control check used a non-exhaustive `matches!`, so a new tool could fail open. | Fixed (`e28f655`) |
| SEC-18 | Low | CWE-20 | `src/camdeck-app/src/mcp.rs:487` | `set_layout` changed the grid before validating the page. | Fixed (`f7c68f2`) |
| SEC-19 | Low | CWE-248 | `helpers/ezviz-cas/src/records.rs` | A non-ASCII record time from the cloud could panic the bridge (found by fuzzing). | Fixed (`1488531`) |
| SEC-20 | Info | CWE-209 | `src/camdeck-media/src/demux.rs` | RTSP error text can include the camera address. | Fixed (`1905dd4`) |
| SEC-32 | Low | CWE-1427 | `src/camdeck-mcp-proto/src/lib.rs` | The text filter for AI agents missed variation selectors and other invisible format characters. | Fixed (`bbce783`) |
| SEC-33 | Low | CWE-770 | `src/camdeck-bridge/src/host/provider.rs` | A bridge's credential update was stored before the account was checked, and the number of keys was not limited. | Fixed (`ed91cbd`) |
| SEC-34 | Low | CWE-117 | `src/camdeck-bridge/src/host/errors.rs` | Bridge error text kept control and bidi characters, and a letters-only token was not masked. | Fixed (`7c6a780`) |
| SEC-21 | Low | CWE-250 | bridge process spawn | The bridge job object sets no UI limits and no restricted token. | Open: design choice |
| SEC-22 | Low | CWE-319 | ONVIF client | ONVIF digest auth runs over plain HTTP when the camera offers only HTTP. | Open: camera limit, documented |
| SEC-23 | Low | CWE-940 | WS-Discovery | A discovery reply's service address is not tied to the reply's source address. | Open: design choice |
| SEC-24 | Low | CWE-400 | `src/camdeck-bridge-ezviz/src/stream.rs` | The record-search helper wait had a deadline but buffered stdout without a bound. | Fixed: 60 s timeout, kill-on-drop and bounded output with regression test |
| SEC-25 | Low | CWE-200 | `src/camdeck-app/src/ui/mcp_connect.rs` | If the system clipboard cannot be opened, the MCP token falls back to egui clipboard handling, without history/cloud exclusions or conditional clearing. | Fixed in code, awaiting live Win+V check: token copy fails closed rather than using egui's unprotected clipboard path; the Windows path excludes the copy from monitoring, history and cloud sync, clears it after 30 s only if unchanged (one retry), and clears it on app exit too |
| SEC-26 | Low | CWE-283 | single-instance guard | Another local process can take the single-instance name first. | Open: same-user threat only |
| SEC-27 | Info | CWE-316 | secret handling | Secrets in memory are not zeroized. | Open: design choice; comprehensive zeroization needs a broader secret-lifetime/API review |
| SEC-28 | Info | CWE-532 | log redactor | The redactor masks only values registered with it. | Open: design choice; only known secret values can be reliably masked without corrupting ordinary log text |
| SEC-29 | Info | CWE-276 | log folder | The log folder inherits its parent's ACL. | Open: design choice; changing ACLs needs a Windows-specific data-directory policy |
| SEC-30 | Info | CWE-367 | recordings, snapshots, bridge manifest | Check-then-use file name races, same user only. | Open: same-user threat only; other-user access is excluded by the data-directory boundary |
| SEC-31 | Info | CWE-1104 | `Cargo.lock` | Unmaintained crates: `basic-toml`, `zbus_names`, `zvariant`, `zvariant_derive`. Yanked: `pin-project-lite 0.2.18`. | Open: upstream maintenance; replacements need compatibility review |

Hardening without a separate finding: packet lengths passed to ffmpeg are converted with a checked cast (`8c7db68`), and snapshot file names are capped at 80 characters (`779a9d9`).

Residual risk on SEC-03: the 16 MiB access-unit cap protects the decoder and recorder, but retina has already buffered the frame by then. SEC-05 allows public IP literals and vendor domains; DNS names are not resolved before the check, so this part stays open (Low-Medium). SEC-34 masks any letters-and-digits run of 12 or more characters, so some long English words in bridge errors are masked too.

## Noted for follow-up

Code-only Open items reviewed for this task: SEC-24 was fixed with a bounded read and regression test. SEC-25 now fails closed when the protected clipboard path is unavailable; clipboard managers that read clipboard contents remain a residual same-user risk. SEC-27 through SEC-31 remain open for the reasons recorded in their status cells; none is a narrowly scoped code-only fix.

The security workflow compile-checks every fuzz target; it does not claim to run a fuzz smoke test. Local `cargo check --locked --manifest-path fuzz/Cargo.toml` passed on the E: target after updating `fuzz/Cargo.lock`. A local executable smoke run could not be linked by this Windows MSVC environment (`LNK1561`, no entry point), so no runtime fuzz smoke is configured.

- The ONVIF `percent_decode` skips an escape at the very end of a string. This is a functional bug, not a security issue.
- `src/camdeck-app/src/composition/ptz_fallback.rs` has its own copy of the error-text redactor without the SEC-34 changes.
- Two presets whose names match after cleaning cannot be told apart by an MCP `ptz_goto_preset` call; the first one wins.
- The Imou bridge's offline error can carry the request URL text.

## Checked and fine

- No code path accepts invalid TLS certificates.
- reqwest clients do not follow redirects.
- Vendor hosts are allowlisted.
- The ONVIF parser rejects DTDs, limits depth and caps input at 1 MiB.
- The update channel checks the host, the version (no downgrade) and the SHA-256.
- The MCP front door checks the token and the switches before every tool call.
- Named pipes are created first and restricted to the current user.
- Toast XML is escaped.
- Unsafe FFI blocks check lengths and null pointers.

## Live checks for the owner

- **SEC-05:** EZVIZ streams still start through the real VTM relays.
- **SEC-03:** RTSP streams from real cameras stay under the new limits.
- **Threat-model gap 14:** sign out of a real cloud account while offline and confirm indexed camera verification codes are removed; verify camera removal too.
- **Threat-model gap 15:** fixed in code, awaiting live check; reinstall iOS and confirm stale Keychain items are wiped while an app upgrade preserves them.
