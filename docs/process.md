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
| Conformance | A real bridge binary answers the 16 protocol checks from [bridge-protocol.md](bridge-protocol.md) | `camdeck-bridge-conformance` with each bridge's `fixtures/fake.json` | `check.ps1`, steps 10 and 11 |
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

`.github/workflows/ci.yml` and `.github/workflows/security.yml` run on every pull request and
every push to `main`. `security.yml` and `scorecard.yml` also run weekly.

| Job | Runs | Gate |
|-----|------|------|
| `windows` | `scripts\check.ps1` on `windows-latest`: fmt, clippy `-D warnings`, typos, machete, bridge builds, the 32-bit helper, package layout, conformance, nextest, deny, audit, dependency shape, third-party notices | Required. The same gate as a local run. |
| `installer` | Builds the MSI and runs `scripts\installer-smoke.ps1`: install, upgrade into a custom folder, uninstall | Required. |
| `portable` | `cargo check` and `cargo test` on Ubuntu and macOS for the crates with no Windows dependency: `camdeck-core`, `camdeck-lan`, `camdeck-bridge` (without `host`), `camdeck-bridge-sdk`, `camdeck-bridge-testkit`, `camdeck-config` | Advisory (`continue-on-error`) until it has a green history. Peeper itself, `camdeck-media` and the bridge host need Windows APIs and FFmpeg, so they are not built off Windows. |
| `secrets` | gitleaks over the whole git history, with `.gitleaksignore` for reviewed fake values (ADR-0055) | Required. |
| `semgrep` | The rule tests in `.semgrep/`, the project rules over the repository, then the `p/rust`, `p/secrets` and `p/github-actions` registry packs with the exclusions listed in ADR-0055 | Required. |
| `codeql` (`security.yml`) | CodeQL for Rust and for the workflow files, without a build (ADR-0055) | Results go to the Security tab. Needs code scanning turned on. |
| `osv-scanner` (`security.yml`) | OSV-Scanner over `Cargo.lock` and `helpers/ezviz-cas/Cargo.lock`, with reviewed exceptions in `.github/osv-scanner.toml` (ADR-0055) | Required. |
| `scorecard` (`scorecard.yml`) | OpenSSF Scorecard on pushes to `main` and weekly; not published (ADR-0055) | Report only. |

Branch protection that requires the `windows` job is a repository setting; the owner turns it on.
Dependabot opens one grouped pull request a week per ecosystem (cargo, the 32-bit helper's
cargo workspace, GitHub Actions). It goes through the same loop as any change.
[actionlint](tooling.md) must report nothing for any workflow change.

## Architecture, goals and security gates

Goals are in [vision.md](vision.md). Boundaries are in [architecture.md](architecture.md) and
the [ADRs](adr/). Threats are in [security/threat-model.md](security/threat-model.md). This
section says who checks what, and when. The automated part is recorded in ADR-0055.

### Every feature spec

A spec in `docs/superpowers/specs/` starts with two lines:

- **Goal:** the goal in [vision.md](vision.md) it serves (P1 to P8), or "none, because ...".
- **Boundary:** the architecture boundary it touches (crate, provider seam, bridge protocol,
  media pipeline, data folder, secret store, TLS, MCP, update, mobile), or "none".

A boundary or dependency change needs an ADR before the code. That means a new crate, a new
dependency of `camdeck-app`, a change to the bridge protocol, a new network destination, a new
place where data is stored, or anything that moves TLS or secrets. A change that makes a
number in [vision.md](vision.md) worse needs the owner's decision and an ADR addendum.

### Review before merge

These run in addition to the independent review in the review loop above. The reviewer writes
in the pull request which of them ran. "Not applicable" is a valid answer.

| Review | When | What the reviewer checks |
|--------|------|--------------------------|
| Code review | Every change | The diff and the test output. The behaviour is tested at the right level. |
| Architecture fit | Every change that adds a dependency, a crate, a seam, or code that spans modules | The change follows [architecture.md](architecture.md) and the ADRs of the area. The spec's Goal and Boundary lines are true. |
| Security review | The change touches secrets, network, bridges, MCP, update, file paths or user input | No secret in logs, config, fixtures or errors. Input from cameras, vendor clouds, bridges and MCP clients is validated. Paths cannot leave the data folder. New network surface is off by default or loopback only. [security/threat-model.md](security/threat-model.md) still holds. |
| UI and accessibility review | The change touches UI | An `egui_kittest` AccessKit test covers it. Both themes and both languages look right. [DESIGN.md](../DESIGN.md) and [design/ui-dna.md](design/ui-dna.md) are followed. |

### Every release

| Check | How | Recorded in |
|-------|-----|-------------|
| Threat model refresh | Read [security/threat-model.md](security/threat-model.md) against the changes since the last release. Update it when a boundary, bridge, MCP tool, update path, stored file or secret was added or changed. | A commit to the threat model, or "threat model: no change" in the release pull request. |
| Dependency and advisory audit | `scripts\deny.ps1`, `cargo audit` and the `osv-scanner` job are green on the release commit. Re-read every ignored advisory in `deny.toml`, `.cargo/audit.toml` and `.github/osv-scanner.toml` and confirm the reason still holds. Bump the Semgrep image and gitleaks by hand if a new release exists. Look at open CodeQL and Scorecard alerts. Dependabot pull requests are merged or answered. | CI and the release pull request. |
| Architecture conformance | `scripts\check-deps.ps1` is green. Check that every accepted ADR since the last release is reflected in [architecture.md](architecture.md). | CI and the release pull request. |
| Goals check | Run `tests/perf.rs` and the device-loss test on a machine with a GPU. Compare with [vision.md](vision.md): G1 RAM and first frame below 1 s. | The numbers go in the release pull request, and in `CHANGELOG.md` when they moved. |
| Policies | [PRIVACY.md](../PRIVACY.md) still matches what the app stores and sends. Open items in [legal/review-needed.md](legal/review-needed.md) are not blocking this release. | The release pull request. |

### What enforces each rule

| Rule | Enforced by | Kind |
|------|-------------|------|
| No `.rs` file over 800 lines; larger legacy files may not grow | `scripts\check-file-size.ps1` against `scripts\file-size-baseline.txt` (ratchet: `-Update` after a shrink) | Automated, required |
| Formatting, no lint warnings, spelling, no unused dependencies | `scripts\check.ps1`: fmt, clippy `-D warnings`, typos, machete | Automated, required |
| Behaviour is tested | `scripts\check.ps1`: nextest steps | Automated, required. That a change has a test is review only. |
| A bridge speaks the bridge protocol and masks secrets | Conformance step per bridge in `scripts\check.ps1` | Automated, required |
| Bridges stay out of process and depend only on the wire types and the SDK | `scripts\check-deps.ps1` | Automated, required |
| No TLS stack in `peeper.exe`; one TLS provider | `scripts\check-deps.ps1`, bans in `deny.toml` | Automated, required |
| No `wgpu`; the UI stack only in `camdeck-app`; UI colours only from the theme | `scripts\check-deps.ps1`, `deny.toml` | Automated, required |
| FFmpeg is dynamically linked; third-party notices are complete | `scripts\check-deps.ps1`, notices step in `scripts\check.ps1` | Automated, required |
| Licences and sources of dependencies are allowed | `deny.toml` through `scripts\deny.ps1` | Automated, required |
| No known vulnerable dependency | `cargo audit` in `scripts\check.ps1`; OSV-Scanner over both lockfiles (`security.yml`); weekly Dependabot | Automated, required |
| The MSI installs, upgrades and uninstalls | CI `installer` job | Automated, required |
| No secret in the repository or its history | CI `secrets` job (gitleaks) | Automated, required (ADR-0055) |
| TLS checks stay on; no `expose_secret()` written directly in a log line, a panic or a child process argument (indirect cases need review) | CI `semgrep` job with the rules in `.semgrep/` | Automated, required (ADR-0055) |
| Common Rust and workflow security bugs | CI `semgrep` registry packs; CodeQL (`security.yml`) | Automated (ADR-0055). CodeQL needs code scanning turned on. |
| Third-party actions pinned to a commit SHA; workflow tokens least privilege | Convention, kept current by Dependabot; actionlint on workflow changes; Scorecard and CodeQL `actions` report drift | Review and report (ADR-0055) |
| The Semgrep image digest and the gitleaks version are current | Not bumped by Dependabot | Manual, every release |
| RAM and start targets | `tests/perf.rs` | Manual, every release |
| GPU device loss recovers | `tests/device_loss.rs` | Manual, every release |
| Real-camera behaviour | The manual checklist above | Manual, every release |
| A spec names its goal and boundary | Spec header and the architecture-fit review | Review only |
| Boundary and dependency changes have an ADR | Architecture-fit review | Review only |
| Security review for secrets, network, bridges, MCP, update, paths and input | Security review | Review only |
| The threat model and the privacy policy are current | Release checks | Review only |
| No vendor binary in the repository or the package | Code review and AGENTS.md | Review only |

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
- The spec's Goal and Boundary lines are true, and every review from "Review before merge"
  that applies has run.
- `CHANGELOG.md` has an entry under **Unreleased**, and any docs the change touches are updated in the same PR.
- No secret, real credential, personal data or machine-specific path is in the diff.
- Tools and build output are on E: (see [tooling.md](tooling.md)); any new tool is listed there.
