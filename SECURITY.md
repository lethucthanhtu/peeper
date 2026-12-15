# Security policy

This document explains how Peeper handles secrets, what rules apply to everyone who works on
the code, and how to report a security problem.

Peeper is a project under construction with public source (ADR-0044). These rules
apply in full: the app holds the sign-in details of real cameras and cloud accounts.

## What counts as a secret

- Camera verification codes and device encryption keys.
- Cloud account passwords.
- SMS, email and picture-captcha answers entered during sign-in.
- Session tokens and refresh tokens.
- Imou `appSecret` values (and the `appId` that goes with them).
- Local camera (RTSP/ONVIF) passwords.

## The rule

From `AGENTS.md`, which applies to every human and every AI agent:

> Never print, log, commit or copy secrets: camera verification codes, cloud passwords,
> tokens, appKeys. Tests use fake credentials only. Real credentials come from the user
> secret store at runtime (Windows Credential Manager / DPAPI).

## How Peeper stores secrets

### Windows Credential Manager

The only secret store is Windows Credential Manager, reached through `keyring-core`
(`KeyringSecretStore` in the `camdeck-config` crate; see
[ADR-0007](docs/adr/0007-secret-storage-keyring.md)). Windows protects these entries with
DPAPI, so they are tied to your Windows user account.

Each secret is one Credential Manager entry. The target name is `camdeck/<ref>`:

| Secret | Target name |
|--------|-------------|
| Password of a LAN camera | `camdeck/lan/<camera uuid>` |
| Value stored by a bridge sign-in | `camdeck/bridge/<bridgeId>/<accountId>/<name>` |
| Encryption key or verification code of a cloud camera | `camdeck/device-key/<camera id>` |
| Token of the local MCP server ([docs/mcp.md](docs/mcp.md)) | `camdeck/mcp/http-token` |

The `camdeck` prefix is the original project name. It is kept on purpose so existing entries
keep working after the rename to Peeper.

Rules the code enforces:

- A secret is at most 2560 bytes (`MAX_SECRET_BYTES`). Larger values are rejected before any
  call to Windows.
- A secret is held in a `SecretString` (from the `secrecy` crate) while in memory. Its
  `Debug` output is redacted and it has no `Display`, so it cannot leak by accident through
  a log line or a `{:?}` print. The add-camera form redacts its secret in `Debug` output
  too.
- If Credential Manager cannot be opened, every read and write fails with an
  "unavailable" error. Peeper does not fall back to a file. A LAN camera still works for the
  current run, and a bridge account works for the current run only; nothing is written to
  disk.
- The LAN camera password is optional ([ADR-0007](docs/adr/0007-secret-storage-keyring.md)).

### What is never written to disk

- `config.toml`, `layout.toml` and every other file in the data folder contain no secrets.
  They hold camera names, addresses, layout and settings only.
- The EZVIZ bridge signs in with your EZVIZ password and keeps only the resulting session.
  Peeper itself keeps the password (and the Imou app ID and app secret) in Windows Credential
  Manager only while **Sync camera passwords** is on, so it can sync them end to end encrypted to
  your other devices (ADR-0083).
- Verification codes and captcha answers typed during sign-in are used once and not stored.

## How bridges are kept away from secrets

Bridges are separate programs. The bridge protocol
([docs/bridge-protocol.md](docs/bridge-protocol.md), section 11) sets these rules:

- A secret appears on the wire only in the shape `{"secret": "<value>"}`. This lets the app
  mask secrets in protocol traces without understanding each message.
- A bridge must not write a secret to stderr, to files in its data folder, or anywhere else.
  The app also scans each bridge's stderr for every secret it sent that bridge and masks any
  match. The conformance suite checks this masking with a fake bridge that prints a secret.
- A per-device key (`key` in `stream.open`) must not be persisted by the bridge or printed
  to stderr.
- The text and image of a picture captcha, and the answer, are not logged.
- When a sign-in completes, the app stores each returned credential value in Credential
  Manager and forgets the plaintext. A bridge sends new or refreshed tokens back to the app
  with `account.credentialsUpdated` instead of caching them on disk.
- Bridge stderr is limited: lines are cut at 8 KiB, output is rate-capped at 64 KiB/s, and
  10 MB per day is kept per bridge.

### Isolation

- Each bridge runs in a Windows Job Object. If a bridge crashes, hangs or breaks the
  protocol, the app kills the whole job and restarts it with backoff. After 5 crashes in
  10 minutes the bridge is disabled until you retry.
- TLS lives only in bridge processes, not in `peeper.exe`
  ([ADR-0012](docs/adr/0012-tls-in-ezviz-bridge.md)). `deny.toml` bans TLS crates from the
  main app, and `scripts\deny.ps1` and `scripts\check-deps.ps1` enforce it in the check
  pipeline.
- The 32-bit `ezviz-cas` helper gets its request (session ids, feature code, serial) as one
  JSON line on stdin, never in command-line arguments or environment variables.

## Rules for contributors

1. Never put a real secret in code, tests, fixtures, docs, commit messages, issues or pull
   requests. Use obviously fake values such as `FAKE-CODE-123`.
2. Never log a secret, even at `trace` level. Log the fact ("sign-in failed"), not the
   value.
3. Do not add a way to read a secret out of the app, for example a debug dump or a
   "show password" export.
4. Hold secrets in `SecretString` (Rust) and send them as `{"secret": ...}` (protocol).
5. Do not put secrets in command-line arguments or environment variables of child
   processes.
6. Do not copy real device serials, account names, camera IP addresses or screenshots that
   show them into the repository. Scrub examples before you commit.
7. Do not store secrets in config files, even temporarily.

### Automated checks

- `scripts\check.ps1` runs `cargo deny` and `cargo audit` on every merge candidate.
- The bridge fake (`camdeck-bridge-fake --leak-secret`) and the conformance suite
  (`camdeck-bridge-conformance`) test that the app masks a secret a bridge tries to print.
- The CI `secrets` job scans the whole git history with gitleaks. Reviewed false positives
  (fake keys in test fixtures) are listed in `.gitleaksignore`. Add an entry there only after
  you have confirmed that the value is fake.
- The CI `semgrep` job runs the project rules in `.semgrep/` (TLS checks stay on; no `expose_secret()`
  written directly in a log line, a panic or a child process argument) and the `p/rust`, `p/secrets` and
  `p/github-actions` registry packs.
- `security.yml` runs CodeQL on the Rust code and the workflows, and OSV-Scanner on both
  `Cargo.lock` files. `scorecard.yml` runs OpenSSF Scorecard. Results go to the Security tab.
- Why each check exists and what it skips is in
  [ADR-0055](docs/adr/0055-governance-gates.md). The threats these checks cover are in
  [docs/security/threat-model.md](docs/security/threat-model.md).

## If a secret leaks

If a real secret reaches a commit, a log, a screenshot, an issue or a chat:

1. Treat it as compromised. Change the password, revoke the token, or rotate the appKey
   and appSecret at the vendor.
2. For a verification code or device key, reset it in the vendor app if the vendor allows.
3. Remove it from the working tree and tell the owner. Removing it from git history is not
   enough on its own, because anyone who has cloned the repository still has it.
4. Delete the matching Credential Manager entry if you want to force a fresh sign-in:
   `cmdkey /delete:camdeck/lan/<camera uuid>` (or the bridge target name above).

## Reporting a security problem

If you find a vulnerability, a secret in the repository or logs, or behaviour that could
expose a camera:

1. Do not open a public issue, pull request or discussion about it.
2. Report it privately through GitHub: open the repository's **Security** tab and choose
   **Report a vulnerability**. This creates a private security advisory that only you and the
   maintainers can see.
3. Include what you saw, how to reproduce it, which version it affects (the version in the
   About screen or `Cargo.toml`, and the commit if you built it yourself), and the impact you
   expect. Do not include real secrets, device serials or camera addresses in the report;
   describe where they are instead.

If the **Report a vulnerability** button is missing, open a public issue that says only that
you have a security report and asks for a private channel. Put no details in that issue.

### What happens next

Peeper is maintained by one person in their free time, so these are targets, not promises:

| Step | Target |
|------|--------|
| Confirm that the report arrived | 7 days |
| First assessment (valid or not, rough severity) | 14 days |
| Fix or mitigation for a high or critical problem | 30 days, or as soon as a release can be made |
| Fix for a low or medium problem | The next regular release |

The fix is listed under **Security** in [CHANGELOG.md](CHANGELOG.md). With your agreement, the
advisory is published after a fixed release is out, and you are credited by the name you choose.

### Scope

In scope:

- The Windows app (`peeper.exe`) and its installer.
- The bridges (`camdeck-bridge-ezviz`, `camdeck-bridge-imou`), the bridge protocol and the
  32-bit `ezviz-cas` helper.
- The local MCP server ([docs/mcp.md](docs/mcp.md)): authentication, the switches, and what a
  tool can reach.
- The update check and update install.
- The Android and iOS apps in `mobile/`.
- How Peeper stores, sends or logs secrets, and the CI and release workflows in this repository.

Out of scope:

- Problems in vendor clouds, vendor apps, vendor DLLs or camera firmware. Report those to the
  vendor.
- Attacks that need administrator rights or full control of the user's Windows account. A
  program that runs as the same user can already read that user's Credential Manager entries.
- Cleartext RTSP or ONVIF on the local network when the camera offers nothing else. This is a
  known limit of those protocols (see the threat model).
- Reports from automated scanners with no shown impact.

Known limit: the update signature is only as safe as the release signing key. Someone who can read
the GitHub secret that holds it, or who can change the release workflow, can sign code for every
install. See [ADR-0057](docs/adr/0057-pinned-release-signature.md) and gap 2 in the
[threat model](docs/security/threat-model.md).

## Verify a release

Every file on a release is signed with the owner's minisign key, and Peeper checks that signature
itself before it installs an update. Releases made before the key was in place (0.5.19 and older)
carry no signature. To check a download by hand, install [minisign](https://jedisct1.github.io/minisign/),
put the file and its `.minisig` file in one folder, and run:

```
minisign -Vm Peeper-<version>-x64.msi -P RWTZj7ck4moMkVp5vfICFI8mbvaEfrBzpPVbGx6gXHXmI7yLdnHFbB/H
```

The owner's public key (key id `910C6AE224B78FD9`) is this one line:

```
RWTZj7ck4moMkVp5vfICFI8mbvaEfrBzpPVbGx6gXHXmI7yLdnHFbB/H
```

Use the key from this file on the default branch, not a key copied from the release page. When
minisign says `Signature and comment signature verified`, it prints the trusted comment. It must
contain `file:<name>` with the exact name of the file you downloaded, for example
`file:Peeper-<version>-x64.msi`. If the name differs, do not run the file.

The `.sha256` files only show that a download is complete and not damaged. They sit on the same
release as the file, so they do not prove who made it. Only the signature does.

## Supported versions

Security fixes go into `main` and ship in the next release. Only the latest release and the
latest commit on `main` are supported. Older releases do not get separate fixes; update to the
latest release (Peeper checks for updates itself unless you turned that off).

## Related documents

- [AGENTS.md](AGENTS.md) – rules for every contributor, human or AI.
- [CONTRIBUTING.md](CONTRIBUTING.md) – workflow and checks.
- [docs/bridge-protocol.md](docs/bridge-protocol.md) – section 11, credentials and
  redaction.
- [ADR-0007](docs/adr/0007-secret-storage-keyring.md) – secret storage.
- [ADR-0012](docs/adr/0012-tls-in-ezviz-bridge.md) – TLS only in bridges.
- [ADR-0055](docs/adr/0055-governance-gates.md) – automated security checks.
- [ADR-0057](docs/adr/0057-pinned-release-signature.md) – signed releases (minisign).
- [docs/security/threat-model.md](docs/security/threat-model.md) – threats and open gaps.
- [PRIVACY.md](PRIVACY.md) – what Peeper stores and sends.
