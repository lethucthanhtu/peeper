# Process

How a change gets from idea to a release. The rules every agent must follow are in
[AGENTS.md](../AGENTS.md); commit style and the check list are in
[CONTRIBUTING.md](../CONTRIBUTING.md). This page is the short version of how they fit together.

## One task, one branch, one worktree

- Every task gets its own branch off `main` and, when more than one task runs at once, its own
  git worktree. `scripts\env.ps1` gives each worktree its own `CARGO_TARGET_DIR`, so parallel
  builds do not block each other.
- Work only inside your worktree. Do not merge, push or touch `main` unless told to; the owner
  merges.
- Keep a branch to one feature or fix. Small commits, conventional subjects of 72 characters or less.

## Test pyramid

From the cheapest and most numerous to the most expensive. A change adds tests at the lowest
level that can catch the bug.

| Level | What it covers | Where it lives | Runs |
|-------|----------------|----------------|------|
| Unit | Pure logic, parsing, state machines | next to the code (`#[cfg(test)]`) | `cargo nextest run` |
| Integration over I/O boundaries | Bridge supervision, ONVIF SOAP, RTSP, config files, with fakes instead of real cameras | `tests/` (`camdeck-tests`), `camdeck-bridge-testkit` (`camdeck-bridge-fake`), WireMock in `camdeck-lan` | `cargo nextest run` |
| UI state | What the egui state does for a given event, without a window | tests in `camdeck-app` | `cargo nextest run` |
| Conformance | A real bridge binary answers the 16 protocol checks from [bridge-protocol.md](bridge-protocol.md) | `camdeck-bridge-conformance` with each bridge's `fixtures/fake.json` | `check.ps1`, steps 9 and 10 |
| Installer smoke | The MSI installs, shows the right shortcut and Apps entry, and uninstalls leaving only `data\` | `scripts\installer-smoke.ps1` | before a release, and in the release workflow |
| Manual, real camera | Live view, PTZ, playback, talk and recording on a real EZVIZ, Imou and ONVIF camera | the checklist below | before a release, by a person |

Tests use fake credentials only. No test needs a real camera or a network account.

Manual real-camera checklist (about 15 minutes, on the built MSI):

1. Install the MSI, start Peeper, add one camera of each brand you own.
2. Live view starts, and an unplugged camera shows a reason and recovers when plugged back in.
3. PTZ moves and stops, and a preset can be saved and recalled.
4. Playback of a recorded clip; local recording and a clip export open in a player.
5. Detection in Objects mode marks a person; the detection area follows the camera.
6. Check for updates reports the right state; uninstall keeps `data\`.

## Review loop

1. **Implementer.** One agent (or person) builds the change on its branch, with tests, and runs
   `scripts\check.ps1` until it passes.
2. **Independent reviewer.** A second agent, running on a different model from the implementer,
   reviews the diff and the test output, not the implementer's summary. It reports findings; it
   does not push fixes.
3. **Fixes.** The implementer fixes what the review found and answers each finding (fixed, or why not).
4. **Coordinator.** The coordinator re-runs `scripts\check.ps1` itself on the final commit, reads
   the summary line, and only then lets the branch be merged by the owner.

## CI gates

`.github/workflows/ci.yml` runs on every pull request and every push to `main`.

| Job | Runs | Gate |
|-----|------|------|
| `windows` | `scripts\check.ps1` on `windows-latest`: fmt, clippy `-D warnings`, typos, machete, bridge builds, the 32-bit helper, package layout, conformance, nextest, deny, audit, dependency shape, third-party notices | Required. The same gate as a local run. |
| `portable` | `cargo check` and `cargo test` on Ubuntu and macOS for the crates with no Windows dependency: `camdeck-core`, `camdeck-lan`, `camdeck-bridge` (without `host`), `camdeck-bridge-sdk`, `camdeck-bridge-testkit`, `camdeck-config` | Advisory (`continue-on-error`) until it has a green history. Peeper itself, `camdeck-media` and the bridge host need Windows APIs and FFmpeg, so they are not built off Windows. |

Branch protection that requires the `windows` job is a repository setting; the owner turns it on.
Dependabot opens one grouped pull request a week per ecosystem (cargo, the 32-bit helper's
cargo workspace, GitHub Actions). It goes through the same loop as any change.
[actionlint](tooling.md) must report nothing for any workflow change.

## Release steps

1. On a branch: bump `version` in `Cargo.toml`, move the `Unreleased` entries of
   `CHANGELOG.md` under the new version, and refresh `THIRD_PARTY_NOTICES.md` if dependencies changed.
2. Merge after the review loop and a green CI run on the merge commit.
3. Tag the merge commit `v<version>` and push the tag. The **Release** workflow builds the MSI,
   smoke-tests it, writes the `.sha256` and creates the GitHub release.
4. Run the manual real-camera checklist on the published MSI. If it fails, fix forward with a
   new version; do not edit or re-point a published tag.

Details, the local `scripts\release.ps1` path and the update contract are in [release.md](release.md).

## Definition of Done

A change is done when all of these are true:

- The behaviour is covered by a test at the right level, or the PR says why it cannot be.
- `scripts\check.ps1` ends with `All checks passed.` and the summary line is in the PR description.
- CI is green on the pull request.
- An independent review has run and every finding is answered.
- `CHANGELOG.md` has an entry under **Unreleased**, and any docs the change touches are updated in the same PR.
- No secret, real credential, personal data or machine-specific path is in the diff.
- Tools and build output are on E: (see [tooling.md](tooling.md)); any new tool is listed there.
