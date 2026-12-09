# Contributing to Peeper

This document describes how to propose changes, write commits and run the required checks
before a merge.

## Workflow

1. Open an issue or start from an existing one.
2. Create a topic branch from `main`.
3. Make your changes. Keep the branch focused on one feature or fix.
4. Run the full check pipeline (see below).
5. Open a pull request against `main`. The PR description should explain the change and
   link the issue.
6. After review and passing checks, merge.

Do not push directly to `main`. Do not merge a PR unless you are told to.

## Commit style

Use [Conventional Commits](https://www.conventionalcommits.org/):

```
feat: add tap-to-point PTZ mode
fix: handle ONVIF GetStreamUri fallback
test: add conformance check for PTZ preset rename
docs: update user guide for clip export
chore: bump ffmpeg-sys-next to n9.0.2
```

Scope is optional but encouraged for larger areas: `feat(app):`, `fix(lan):`, etc.

The commit message subject line must be 72 characters or less. Use the imperative mood
("add" not "adds" or "added").

## Checks before merge

Every merge must pass the full CI pipeline. GitHub Actions runs `scripts\check.ps1` on every
pull request (see [docs/process.md](docs/process.md)); run it locally first:

```powershell
. scripts\env.ps1
scripts\check.ps1
```

`check.ps1` runs 16 steps and stops at the first failure:

1. `scripts\check-file-size.ps1` (no `.rs` file over 800 lines; baselined larger files may not grow, see `scripts\file-size-baseline.txt`; `-Update` lowers the baseline after a shrink)
2. `cargo fmt --all -- --check`
3. `cargo clippy --workspace --all-targets --all-features -- -D warnings`
4. `typos`
5. `cargo machete src tests helpers`
6. `cargo check -p camdeck-bridge --no-default-features`
7. Build test binaries (one `cargo build` per bridge crate)
8. Helper fmt / clippy / test / build (per helper, its own target triple)
9. `scripts\package.ps1 -Profile debug -NoBuild`
10. Per-bridge conformance (`camdeck-bridge-conformance.exe` against each bridge with its `fake.json`)
11. `cargo nextest run --workspace --all-features` (bridge crates excluded, `CAMDECK_REQUIRE_HELPER=1`)
12. `cargo nextest run -p <bridge> --all-features` (`CAMDECK_REQUIRE_CONFORMANCE=1`)
13. `scripts\deny.ps1` (cargo-deny with bridge crates injected into rustls wrappers)
14. `cargo audit`
15. `scripts\check-deps.ps1`
16. Third-party notices check (FFmpeg version, DLLs, source URL, LGPL not GPL)

Paste the summary line (the last line `check.ps1` prints) into the PR description.

## Testing rules

- **No real credentials in tests.** Use the fake fixtures only. Verbatim from `AGENTS.md`:
  > Tests use fake credentials only. Real credentials come from the user secret store at
  > runtime (Windows Credential Manager / DPAPI).
- Unit tests live next to the code.
- Integration tests are in `tests/` (package `camdeck-tests`).
- `camdeck-bridge-testkit` provides:
  - `camdeck-bridge-fake` — a conforming fake bridge with fault-injection flags
    (`--crash-after`, `--hang`, `--stdout-garbage`, `--leak-secret`, `--slow-ping`,
    `--print-env`, `--stderr-flood`, `--reply-to-notifications`, `--crash-on-eof`,
    `--stream-pipe`).
  - `camdeck-bridge-conformance` — runs the 16 checks from `docs/bridge-protocol.md §13`
    against a real bridge binary (`--bridge`, `--fixture`, `--only`, `--bridge-arg`).
- WireMock is used for ONVIF SOAP mocking in `camdeck-lan` tests.
- Set `CAMDECK_REQUIRE_HELPER=1` to run tests that need the 32-bit `ezviz-cas` helper.
- Set `CAMDECK_REQUIRE_CONFORMANCE=1` to run bridge conformance checks inside nextest.

## Environment rules

- All tools and build artefacts must live on the **E: drive**. Never put them on C:.
- `scripts\env.ps1` sets `RUSTUP_HOME`, `CARGO_HOME`, `CARGO_TARGET_DIR`
  (one folder per git worktree), `TMP`, `TEMP`, `CAMDECK_TOOLS`, `FFMPEG_DIR`,
  `LIBCLANG_PATH`, `CAMDECK_DECODE=cpu`, `CARGO_INCREMENTAL=0`. Dot-source it in every
  shell that runs `cargo`.
- `scripts\fetch-tools.ps1` downloads the pinned FFmpeg and MediaMTX into `tools/`
  (git-ignored). Run it once per worktree.

## Secrets

- Never commit, log, print or copy secrets: camera verification codes, cloud passwords,
  tokens, app keys, app secrets. See [SECURITY.md](SECURITY.md).
- The only secret store is Windows Credential Manager at runtime. Config files contain no
  secrets.

## Adding a new bridge

See [docs/bridges/new-bridge.md](docs/bridges/new-bridge.md). In short:

1. Create a new crate in `src/` with a `bridge.toml` (manifest).
2. Implement the `camdeck-bridge/1` protocol over stdio (JSON-RPC 2.0, Content-Length
   framing, protocol v1.2).
3. Add the capabilities your bridge supports (live, ptz, snapshot, audio, playback,
   discovery, events).
4. Ship helper executables via `[package.metadata.camdeck.helpers]` in `Cargo.toml`.
5. Add a `fixtures/fake.json` with a fake account for conformance tests.
6. The scripts discover it automatically (ADR-0018).

## Documentation

- Documentation changes belong in the same PR as the code change.
- The seven core documents are `README.md`, `docs/README.md`, `docs/user-guide.md`,
  `docs/development.md`, `CONTRIBUTING.md`, `SECURITY.md`, `CHANGELOG.md`.
- Update `CHANGELOG.md` under **Unreleased** using the Keep a Changelog categories
  (Added, Changed, Deprecated, Removed, Fixed, Security).
- Link to `docs/release.md` from the README and docs index — that file is written by the
  engineer who builds the installer.

## Related documents

- [AGENTS.md](AGENTS.md) — rules every human and AI agent working in this repo must follow.
- [docs/development.md](docs/development.md) — full development guide (prerequisites,
  build, check pipeline, crate layout, testing, commit conventions, data folder, env vars,
  i18n, useful scripts).
- [docs/process.md](docs/process.md) — branch per task, test pyramid, review loop, CI gates,
  release steps and the Definition of Done.
- [docs/tooling.md](docs/tooling.md) — every tool used or installed, with version and source.
- [docs/release.md](docs/release.md) — building, publishing (GitHub Actions or `release.ps1`) and installing.
- [docs/user-guide.md](docs/user-guide.md) — end-user guide.
- [SECURITY.md](SECURITY.md) — secret handling and how to report a problem.