# ADR-0055: Governance gates

- Status: Accepted
- Date: 2026-12-07

## Context

The owner asked for a process that keeps the app's goals, architecture and security correct
over time. Much is already enforced: `scripts/check.ps1` runs fmt, clippy, tests, `cargo deny`,
`cargo audit` and `check-deps.ps1` on every pull request, and Dependabot opens weekly updates.

Some gaps were left:

- No check looked for a secret committed to the repository or its history.
- No static analysis covered rules that clippy and `cargo deny` cannot see. Examples: "no TLS
  check turned off", "no secret in a log line" and "no secret in a child process argument".
- `cargo audit` reads only the root `Cargo.lock`. The 32-bit `helpers/ezviz-cas` helper has its
  own lockfile that nothing scanned.
- No check reported drift in the workflows themselves, such as an unpinned action or a broad
  token permission.

The repository is public (ADR-0044), so GitHub code scanning, CodeQL and OpenSSF Scorecard are
free and need no new secret.

The human side of the process (goals, reviews, release checks) is in
[process.md](../process.md), "Architecture, goals and security gates". The threat model is in
[security/threat-model.md](../security/threat-model.md).

## Decision

Add these automated gates. Each one runs on GitHub-hosted Linux runners, needs no secret, and
pins every action to a full commit SHA.

| Gate | Workflow and job | Runs on | Fails the pull request on |
|---|---|---|---|
| Secret scanning | `ci.yml` `secrets` (gitleaks 8.30.1) | pull request, push to main | any finding over the whole history |
| Project Semgrep rules | `ci.yml` `semgrep`, steps 1 and 2 | pull request, push to main | a broken rule test or any finding |
| Semgrep registry packs | `ci.yml` `semgrep`, step 3 (`p/rust`, `p/secrets`, `p/github-actions`) | pull request, push to main | any finding not excluded below |
| CodeQL | `security.yml` `codeql` (rust, actions) | pull request, push to main, weekly | nothing by itself; alerts go to the Security tab, and a code scanning rule can block merge |
| Dependency advisories | `security.yml` `osv-scanner` (both `Cargo.lock` files) | pull request, push to main, weekly | a known advisory not in `.github/osv-scanner.toml` |
| Repository practices | `scorecard.yml` (OpenSSF Scorecard) | push to main, weekly | nothing; it reports only |

Details:

- **gitleaks** is downloaded from its GitHub release and checked against a pinned SHA-256,
  because the official action needs a licence key for organisation accounts and the binary needs nothing. It runs with `--redact`
  so no value reaches the log. `.gitleaksignore` lists three reviewed fingerprints; all are fake
  values in tests. A local run over 798 commits found no other leak.
- **Semgrep** runs in the `semgrep/semgrep:1.188.0` container pinned by digest, with metrics off.
  - Project rules live in `.semgrep/rust-guards.yaml`, with tests in `.semgrep/rust-guards.rs`.
    The job tests the rules before it uses them. The rules are `rust-no-invalid-certs`,
    `rust-no-secret-in-log` and `rust-no-secret-in-child-process`. `rust-no-invalid-certs` flags
    `danger_accept_invalid_certs` and `danger_accept_invalid_hostnames` with any value except a
    literal `false`, and the rustls `dangerous()` and custom verifier calls.
  - Registry packs are not pinned: the registry serves the latest rules. A new rule can fail a
    pull request that did not change anything related. Then review the finding and either fix
    it or add an exclusion with a reason to this ADR and to `ci.yml`.
  - Excluded registry rules. Each is an audit hint, not a bug, and fires on code that is
    correct by design:

    | Rule | Why it is excluded |
    |---|---|
    | `rust.lang.security.unsafe-usage.unsafe-usage` | About 300 hits, all Win32, D3D11, FFmpeg or vendor DLL FFI. The workspace already reviews `unsafe` through clippy and code review (AGENTS.md). |
    | `rust.lang.security.current-exe.current-exe` | Bridges and the detection model are found next to `peeper.exe` on purpose (ADR-0018). |
    | `rust.lang.security.args.args` and `args-os.args-os` | Normal command line parsing in the app, the bridges and the helper. |
    | `rust.lang.security.temp-dir.temp-dir` | Used only by the `ezviz-cas` report tool and the test kit, for files that hold no secret. |
    | `rust.lang.security.insecure-hashes.insecure-hashes` | SHA-1 is required by ONVIF WS-UsernameToken (`src/camdeck-lan/src/onvif/wsse.rs`). It is not used for integrity. |

- **CodeQL** uses `build-mode: none`. It reads the source without a build, so the Windows-only
  crates do not need a Windows runner, FFmpeg or WiX. The `actions` language checks the workflow
  files.
- **OSV-Scanner** uses Google's reusable workflow. It scans `Cargo.lock` and
  `helpers/ezviz-cas/Cargo.lock`. `spikes/s1/Cargo.lock` is left out, because spikes are not built
  or shipped. The Android and iOS apps have no lockfile yet (no Gradle
  lockfile, no `Package.resolved`), so there is nothing to scan there. `.github/osv-scanner.toml`
  ignores four "unmaintained" notices until 2027-03-01, each with a reason: `zvariant`,
  `zbus_names`, `zvariant_derive` and `basic-toml`. They have no security fix to take. It also
  ignores one vulnerability until the same date, RUSTSEC-2026-0724 in `zbus`: the crate is only on
  the Linux accessibility path of eframe, which we do not build, and the fixed version does not
  fit what `accesskit_unix` and `atspi` accept. `deny.toml` and `.cargo/audit.toml` ignore the
  same id. On a pull request from a fork the SARIF upload is skipped, because the token is
  read-only.
- **Scorecard** runs with `publish_results: false`, so it needs no `id-token` and the results stay
  in the Security tab. Without a personal access token, the Branch-Protection check is partial;
  that is accepted.

Audit of the existing workflows (`ci.yml`, `release.yml`, `mobile.yml`, `ios.yml`), done on
2026-12-07:

- Every workflow has a top-level `permissions: contents: read`. Only the release `publish` job
  has `contents: write`.
- Every action is pinned to a full commit SHA with a version comment.
- Every checkout sets `persist-credentials: false`.
- No workflow uses `pull_request_target`.
- No change was needed. The new workflows follow the same rules: top-level `contents: read`,
  and `security-events: write` only on the jobs that upload results.

The owner must do two things in the GitHub settings, because a workflow cannot do them:

1. Turn on code scanning (Settings, Code security). Without it the SARIF uploads fail.
2. Turn on private vulnerability reporting, which [SECURITY.md](../../SECURITY.md) now points to.

## Consequences

- A committed secret, a turned-off TLS check, or an `expose_secret()` call written directly in a
  log macro or a child process argument now fails the pull request before review. The Semgrep
  rules see only these direct cases; a secret first copied into a variable still needs review.
- The helper lockfile is scanned too. Its first scan found `serde_json` 1.0.154
  (RUSTSEC-2026-0649 and RUSTSEC-2026-0650), which was then updated to 1.0.157.
- Dependabot bumps the pinned actions, but not the Semgrep image digest or the gitleaks version
  and hash. Check both by hand at every release ([process.md](../process.md), "Every release").
- The Semgrep registry packs (`p/rust`, `p/secrets`, `p/github-actions`) are not pinned. This is
  an accepted risk: a changed pack can fail a pull request without a related change, or drop a
  rule without notice. The cost is a rare triage; the gain is new rules without upkeep. The
  project rules in `.semgrep/` are versioned with the code.
- The new jobs add about 5 to 15 minutes of Linux runner time per pull request, in parallel with
  the Windows jobs. The repository is public, so this is free.
- The rule tables in [process.md](../process.md) and the threat model name these gates. Change all
  three together.
