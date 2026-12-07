# Vision and goals

Why Peeper exists, what it must achieve, what it will not do, and how we know. The rules for
every agent are in [AGENTS.md](../AGENTS.md). Module boundaries are in
[architecture.md](architecture.md). This page owns the goal list. A number comes from the
document it cites; if the two ever differ, the cited document wins and this page is fixed.

## What Peeper is

One light Windows app that shows and controls the cameras of every brand in one grid, like
Beeper does for chat apps. It replaces EZVIZ Studio (a 32-bit Qt4 and CEF app, about 750 MB on
disk) and the per-brand apps like it.

## Goals

| ID | Goal | What it means |
|----|------|---------------|
| P1 | One app for every brand | EZVIZ, Imou/Dahua and ONVIF/RTSP cameras in one grid, with one capability model (live, PTZ, snapshot, audio, playback, discovery, events). The UI shows a control only when the camera has the capability. |
| P2 | Less RAM | Far below EZVIZ Studio with two live cameras. |
| P3 | Fast start | Video on screen in about a second. |
| P4 | Smooth video | Hardware decode where the GPU allows it, one media pipeline, recovery from GPU device loss. |
| P5 | A crashing bridge never crashes the app | Proprietary and cloud brands run as separate bridge processes in a Job Object. The app only restarts them. |
| P6 | Secrets stay on the device | Passwords, codes and tokens live in the system secret store. Never in config, logs or the repository. See [SECURITY.md](../SECURITY.md). |
| P7 | Public, licence-clean source | `MIT OR Apache-2.0` (ADR-0044). FFmpeg is LGPL and dynamically linked. No vendor binary ships with Peeper. |
| P8 | Phones as a companion | Android and iOS apps, sideload only ([mobile.md](mobile.md), ADR-0042). |

## Measurable targets

A target needs a number and a way to measure it. Where the repository has no number, the cell
says "to set by owner". Nobody invents one.

| Goal | Target | Source | How it is measured today |
|------|--------|--------|--------------------------|
| P2 | Private working set below 125 MB with two live 2K streams, 60 s after start (gate G1). | [architecture.md](architecture.md) "Targets", ADR-0005 addenda | `tests/perf.rs`, an ignored test run by hand on a machine with a GPU. It asserts the limit and warns above 110 MB. |
| P2 | Working set below 200 MB with two cameras and Eco mode on. | ADR-0034 | Manual measurement recorded in ADR-0034. |
| P2 | A bridge uses at most 256 MB (Job Object limit; a manifest may ask for less). | [architecture.md](architecture.md) "Bridge supervision" | Enforced by the bridge host at run time. |
| P2 | Baseline to beat: EZVIZ Studio uses about 650 MB with two cameras. | [recon/ezviz-studio-baseline.md](recon/ezviz-studio-baseline.md) | One manual measurement. |
| P3 | Process start to first frame on screen below 1 s. | `tests/perf.rs`, [architecture.md](architecture.md) test table | Same manual run as G1. |
| P3 | Start time with 4, 9 or 16 cameras. | none | Not measured as a gate yet. To set by owner. |
| P4 | First frame from a stream below 5 s; recovery from GPU device loss below 5 s. | [architecture.md](architecture.md) test table | Integration tests with MediaMTX and the device-loss test (`tests/device_loss.rs`). |
| P4 | Frame rate, dropped frames, latency to the camera. | none | Not measured yet. To set by owner. |
| P2, P4 | CPU use when idle and with two live cameras. | none | Not measured yet. To set by owner. |
| P5 | A crashing, hanging or noisy bridge leaves the app running. | [architecture.md](architecture.md) "Bridge supervision" | Bridge supervisor integration tests and the conformance runner in `scripts\check.ps1`. |
| P1 | Every bridge passes the protocol conformance checks of [bridge-protocol.md](bridge-protocol.md). | [process.md](process.md) | `scripts\check.ps1`, conformance step. |
| P6 | No secret in the repository or its history. | [SECURITY.md](../SECURITY.md) | gitleaks CI job (ADR-0055). |
| P8 | Mobile RAM, start time and battery use. | none | Not measured yet. To set by owner. |
| all | Installer size. | none | Not measured yet. To set by owner. |

Counter note: G1 counts the private working set. ADR-0034 reports the working set and private
bytes. These are different counters and give different numbers for the same run. A goals check
must name the counter it reads.

## Non-goals

- No cloud service run by the project. Cloud features call the vendor's own service through a
  bridge. The one proposed exception, account sign-in with end-to-end encrypted sync, is
  ADR-0051 (proposed) and is not a goal until the owner accepts it.
- No vendor DLL inside Peeper or a bridge. The only exception is the standalone
  `ezviz-cas selftest` cross-check described in AGENTS.md.
- No TLS stack inside `peeper.exe`. TLS lives in the bridges and the mobile engine only
  (ADR-0012, ADR-0043).
- No telemetry or analytics. See [PRIVACY.md](../PRIVACY.md).
- No app-store release of the phone apps without the owner's approval after legal review.
- No abstraction beyond the provider and bridge seams in [architecture.md](architecture.md)
  (ADR-0011).
- No Linux or macOS desktop app. The platform-neutral crates are built there only as an early
  warning.

## How the goals are checked

- Every change: `scripts\check.ps1` and CI. See [process.md](process.md).
- Every release: the goals check in "Architecture, goals and security gates" in
  [process.md](process.md).
- A feature spec names the goal it serves. A change that makes a number above worse needs the
  owner's decision and an ADR addendum, as G1 did (ADR-0005).
