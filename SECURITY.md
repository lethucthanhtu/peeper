# Security policy

This document explains how Peeper handles secrets, what rules apply to everyone who works on
the code, and how to report a security problem.

Peeper is a private project under construction. These rules still apply in full: the app
holds the sign-in details of real cameras and cloud accounts.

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
- Peeper never stores your EZVIZ password. The EZVIZ bridge signs in with it once and keeps
  only the resulting session.
- Verification codes and captcha answers typed during sign-in are used once and not stored.

## How bridges are kept away from secrets

Bridges are separate programs. The bridge protocol
([docs/bridge-protocol.md](docs/bridge-protocol.md), section 11) sets these rules:

- A secret appears on the wire only in the shape `{"secret": "<value>"}`. This lets the app
  mask secrets in protocol traces without understanding each message.
- A bridge must not write a secret to stderr, to files in its data folder, or anywhere else.
  The app also scans each bridge's stderr for every secret it sent that bridge and masks any
  match. A bridge that leaks a secret fails the conformance suite.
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
- The repository is scanned with gitleaks. Reviewed false positives (fake keys in WireMock
  test fixtures) are listed in `.gitleaksignore`. Add an entry there only after you have
  confirmed that the value is fake.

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

This repository is private. If you have access and you find a vulnerability, a secret in
the repository or logs, or behaviour that could expose a camera:

1. Do not open a public issue or discuss it in a place where others can read it.
2. Tell the repository owner directly and privately. Use the same channel you normally use
   to reach the owner.
3. Include what you saw, how to reproduce it, which version (`Cargo.toml` version and
   commit) it affects, and the impact you expect. Do not include real secrets in the
   report; describe where they are instead.

The owner will confirm receipt, decide on a fix, and record the change under **Security** in
[CHANGELOG.md](CHANGELOG.md).

## Supported versions

Only the latest commit on `main` is supported. Peeper is under construction and has no
released versions that receive separate security fixes.

## Related documents

- [AGENTS.md](AGENTS.md) – rules for every contributor, human or AI.
- [CONTRIBUTING.md](CONTRIBUTING.md) – workflow and checks.
- [docs/bridge-protocol.md](docs/bridge-protocol.md) – section 11, credentials and
  redaction.
- [ADR-0007](docs/adr/0007-secret-storage-keyring.md) – secret storage.
- [ADR-0012](docs/adr/0012-tls-in-ezviz-bridge.md) – TLS only in bridges.
