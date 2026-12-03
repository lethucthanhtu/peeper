# ADR-0024: Update check over WinHTTP, no TLS library in peeper.exe

- Status: accepted
- Date: 2026-12-03
- Relates to: ADR-0012 (TLS only in the EZVIZ bridge)

## Context

Peeper gets a "Check for updates" feature. It reads the latest release of the GitHub repo
`lethucthanhtu/peeper` (HTTPS only), downloads the MSI and its `.sha256`, verifies them and starts
`msiexec /i`.

ADR-0012 keeps every TLS stack (rustls, ring, aws-lc, native-tls, openssl) out of `peeper.exe`.
It says: "If a future non-bridge feature needs HTTPS, it needs a new ADR". This is that ADR.

## Considered options

1. **WinHTTP through the `windows` crate** (feature `Win32_Networking_WinHttp`). The TLS stack is
   SChannel, which is part of Windows. `peeper.exe` links `winhttp.dll`, which is always present,
   and gets no new crypto code. `camdeck-app` already depends on the `windows` crate. Certificates
   and protocol versions follow the OS, so a root update from Windows Update just works.
2. **A bridge process for updates.** Consistent with ADR-0012, but it needs a new bridge protocol,
   a second exe in the MSI and a supervisor entry for one HTTPS GET a day. Too heavy.
3. **`reqwest` or `ureq` with rustls in `camdeck-app`.** Rejected: it breaks ADR-0012, adds ring and
   rustls to the main process and fails `scripts/check-deps.ps1` check 4.
4. **Shell out to `curl.exe` or PowerShell.** Rejected: it needs parsing of tool output, quoting
   rules and an exe we do not control, and a missing tool looks like "offline".

## Decision

- Option 1. `camdeck_app::update::WinHttpClient` implements the small `Http` trait
  (`get(url, max_bytes, sink) -> status`). It is the only code that touches the network.
- **No TLS crate is added.** `deny.toml` bans and `scripts/check-deps.ps1` check 4 keep passing
  unchanged; they are what enforces this ADR.
- The client refuses, before any network call, a URL that is not `https` or whose host is not
  `api.github.com`, `github.com` or a `*.githubusercontent.com` download host. It follows redirects itself (WinHTTP
  auto-redirect is off) and applies the same check to every hop, so a redirect cannot leave
  GitHub or fall back to HTTP.
- Only that repo's release assets are used: the asset URLs must be exactly
  `https://github.com/lethucthanhtu/peeper/releases/download/v<version>/<name>`. Drafts and
  prereleases are ignored. A release without both assets is an error, not an update.
- The MSI is saved to `<data dir>\updates\`. It is kept only if its size matches the release
  metadata and its SHA-256 matches the `.sha256` asset; otherwise it is deleted. Only then does
  Peeper run `msiexec /i <msi>` and close.
- The whole flow sits behind `Http` so tests use a fake (`update::fake::FakeHttp`) and never use the
  network. Tests cover offline, 403/429, 404, malformed JSON, prerelease, same and older version,
  size mismatch and hash mismatch.
- The check runs on user request, and automatically at most once a day after start (setting
  "Check for updates once a day", default on). An automatic check is silent unless an update exists.
- Peeper never installs anything by itself: the user must press "Download and install".

## Consequences

- Good: no new third-party crypto in the main process; RAM and attack surface stay as in ADR-0012.
- Good: no new dependency (only an extra feature of the `windows` crate we already use).
- Bad: the hash and the MSI come from the same GitHub release, so the hash protects against a
  damaged or truncated download, not against someone who can replace both release assets. The MSI
  is not code-signed yet. Authenticity rests on HTTPS to GitHub and on the repo owner's account.
  Code signing the MSI is the real fix and is out of scope.
- Bad: the client uses WinHTTP's automatic proxy discovery (WPAD and the machine settings). A proxy
  that only the user's browser settings describe is not used, and the check shows "Cannot reach
  GitHub".
- The `unsafe` code for the WinHTTP calls lives in `update/winhttp.rs` (`#[allow(unsafe_code)]`,
  every block has a `SAFETY` comment), like the other Win32 modules.
