# ADR-0009: Test harness: nextest, MediaMTX, wiremock, conformance, perf gate

- Status: accepted
- Date: 2026-11-22

## Context

CI has no access to the real cameras, and tests must not use real credentials (AGENTS.md).

## Decision outcome

Following [rust-stack "Testing"]:

- Tooling: `cargo nextest` (one process per test), `cargo deny` (licences, with an explicit WTFPL allow for ffmpeg-next; bans; advisories) and `cargo audit`.
- RTSP integration runs against MediaMTX v1.21.4, fed by FFmpeg `testsrc` at 2560×1440 in H.264 and HEVC. These tests skip with a message when the binaries are missing from `tools/` / `CAMDECK_TOOLS`.
- ONVIF is tested with wiremock fixtures that have credentials stripped. WS-Discovery is tested with a loopback responder.
- Bridges are tested with `camdeck-bridge-conformance` against `camdeck-bridge-fake --stdio --fake` (12 checks, `docs/bridge-protocol.md` §13). Both binaries come from one crate, `camdeck-bridge-testkit` (ADR-0011). Supervisor fault tests cover crash, hang, slow ping during login, initialize timeout, blocked stdin, garbage output, stderr flood and secret leaks.
- CI has no real GPU, so RTSP integration tests run on the **CPU decode path** (`CAMDECK_DECODE=cpu`, ADR-0005). The hw path is covered in CI only by unit tests with fakes (path selection, `DeviceManager`).
- GPU device loss is tested with the media feature `fault-injection` (`CAMDECK_FAULT=device_lost_after=N`) on a real GPU, plus manual TDR and sleep/resume on the owner's PC.
- Tile session transitions and `SecretStore` failure mapping are unit-tested with a fake clock and `InMemorySecretStore`.
- The perf gate (< 80 MB private working set with two 2K streams, < 1 s to the first presented frame) runs manually or nightly on hardware like the owner's. It must pass before a release.
- On-device acceptance on the H8c follows the owner checklist ([ezviz-protocols §7]).

## Consequences

- Good: CI is deterministic without cameras, and RAM or start-up regressions are caught before release.
- Bad: CI has no real GPU (WARP routes to the CPU path), so the hardware decode path and device loss are fully tested only on the perf machine. The perf gate and the device-loss test are required before every release.

## Sources

[rust-stack "Testing", "What to measure first"], [prior-art-and-bridge-protocol §2.10], [ezviz-protocols §7].
