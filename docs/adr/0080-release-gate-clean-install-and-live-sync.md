# ADR-0080: Release gate: clean install and live sync before every tag

- Status: Accepted 2026-12-14 (owner decisions 1 to 3 below, all A)
- Date: 2026-12-14
- Builds on: ADR-0051 (account and end-to-end sync), ADR-0063 (record sync), ADR-0077 (Easy mode)

## Context

Two kinds of fault reached users without a test that could catch them:
- **Clean install.** An MSI can pass every test on a developer PC and still fail on a fresh
  Windows, for example with "VCRUNTIME140.dll was not found". The developer PC has the Visual C++
  runtime; a clean Windows does not.
- **Multi-device sync.** Sync is tested in-process against a mock server. A second real device,
  the real Supabase API and the real sign-in flow are checked by hand, if at all.

What exists today:
- **PE-import scan.** `scripts/pe-imports.ps1` reads the DLL imports (and delay-loads) of every
  staged `.exe` and `.dll`. `scripts/installer.ps1` stops when one needs a DLL that is neither a
  Windows system DLL nor shipped in the MSI (see [release.md](../release.md)).
- **Sandbox smoke.** `scripts/sandbox-smoke.ps1` starts a Windows Sandbox with no network and no
  vGPU, maps the MSI in read-only and an output folder read-write, and waits for
  `scripts/sandbox/guest.ps1`. The guest checks the MSI's SHA-256, installs it silently, checks
  that no Visual C++ runtime was installed, starts Peeper and checks that it stays alive, runs
  every other shipped `.exe` with `--version` or `--help`, looks for crash events, uninstalls it
  and checks for leftovers.
- **In-process multi-device tests** under `src/camdeck-app/src/record_sync/`: first sync, Easy
  unlock, Strict waiting for approval, a password needed again after a host or user change, a
  foreign record that cannot be opened, and sign-out.
- **Live contract test.** `scripts/sync-live-test.ps1` against a local Supabase is in progress.
- CI already runs the S1 scan (`installer.ps1 -NoSync`) and `installer-smoke` on a clean runner.
  A hosted runner still has developer tools and runtimes that a home PC does not have.

## Decision

A release is tagged only after a local release gate passes. Someone other than the person who
wrote the change runs it. CI keeps its scan and installer smoke as they are.

### Stages

| Stage | What | Proves |
| --- | --- | --- |
| S1 | PE-import scan as a gate in `installer.ps1` (exists). Fails on `vcruntime140*`, `msvcp140*`, `vcomp140`, `concrt140`, or any DLL that is neither from Windows nor shipped. Covers `peeper.exe`, `peeper-stitch.exe`, both bridges, the 32-bit EZVIZ helper, the FFmpeg DLLs and delay-loads. | The MSI needs nothing a clean Windows lacks. |
| S2 | `sandbox-smoke.ps1` + `sandbox/guest.ps1` (exist): install, start every shipped `.exe`, uninstall, leftovers. | The MSI installs, starts and uninstalls on a clean Windows. |
| S3 | Matrix in the Sandbox: real upgrade from the previous release (SHA-256 and signature checked), downgrade refused with the "newer version" message, install on another drive, install as a standard user (per-user, no UAC prompt, no machine-wide keys). Only exit code 0 passes. | Upgrade, downgrade and install-scope rules hold. |
| S4 | In-process sync tests (`record_sync`, `cloud`): the cases listed in Context. They run in `check.ps1`. | Sync logic for two devices, without a network. |
| S5 | Live contract test (`#[ignore]` test + `sync-live-test.ps1`) against a local Supabase in a container. Fresh users each run, a test-only HTTP adapter, loopback URLs only, keys never printed. A strict switch turns a skip into a failure. | The client and the real server API agree. |
| S6 | Manual checklist for a second device ([sync-setup.md, Two PCs](../sync-setup.md#two-pcs)). | Sign-in, unlock and remote view on a real second device. |
| S7 | One script runs the stages in order: release dry run, `check.ps1`, a strict-sync MSI build with the S1 scan, `installer-smoke.ps1`, S2 and S3, S5, then the S6 sign-off. It writes `summary.md` under `dist\release-check\<version>\`. | One record per release. |

### Owner decisions (2026-12-14)

1. **Live backend: A.** A local Supabase in a container (podman). Rejected: B, a hosted test
   project (costs, keys to manage, shared state); C, no live test.
2. **Sandbox scope: A.** A clean-Sandbox pass blocks every tag. Rejected: B, only when the
   installer or the toolchain changed (a DLL dependency can come from any crate update).
3. **Evidence: A.** `summary.md` goes into the QC report, and the release notes get one
   "Verified" line that names the stages that passed. Rejected: B, committing each summary under
   `docs/releases`.

## Consequences

- A tag needs Windows Sandbox and a container runtime on the release PC. Without them the gate
  cannot pass, so the release waits.
- The gate takes longer than CI (the Sandbox alone can take up to 10 minutes).
- Missing-DLL faults are caught at build time (S1) and again on a clean Windows (S2), before a
  user sees them.
- Sync faults between the client and the real server are caught by S5. Faults that need a second
  network or a real camera still rely on the manual S6 checklist.
- The live test never touches the production project: it refuses any URL that is not loopback.

## Amendment 2026-12-15: gate signing

The owner decided that the release key stays in CI only and a release is never
signed on a developer machine. So that the gate can run stage a unattended, `release-check.ps1
-GateSign` signs the MSI with a separate **gate key** that nothing trusts: Peeper pins only the
release key, and `release.ps1` refuses the gate key and any signature whose trusted comment says
`gate-key` outside `-DryRun`. The maintainer creates the gate key once with `minisign -G -W` and
protects it with DPAPI; steps in [docs/release.md](../release.md#gate-signing). A gate-signed run
records `signature: gate key` in `summary.md` and `state.json`, and stage a then proves the
signature format, not an owner signature. Gate signing that fails stops the run with exit code 6.

## Open points

- Whether the Sandbox command-line tool is present on every Windows build used for releases.
- S3 and S7 are not built yet. S5 is in progress.
