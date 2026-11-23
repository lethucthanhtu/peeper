# CamDeck v1 perf report (Task 24)

Recorded 2026-11-23 on the S1 machine (`docs/spikes/s1-results.md` §1: i5-13600K, 32 GB,
RTX 5070, Windows 11 26340). The usual background load was running: Edge, WSL, Beeper and
several Claude Code sessions.

## Method

- `tests/perf.rs` (ignored) copies the release `camdeck.exe` and the four FFmpeg DLLs into a temp
  folder, the layout the package ships.
- It starts a local MediaMTX that republishes the 1440p HEVC fixture as `cam1` and `cam2`, then
  runs `camdeck.exe --perf-report <file>` with a temp `CAMDECK_HOME`.
- `src/camdeck-app/src/perf.rs` measures the run:
  - **first present:** process creation (`GetProcessTimes`) to the start of the second `ui` call,
    when the first frame is known to be on screen;
  - **memory:** `PrivateWorkingSetSize` (MiB) at 60 s;
  - **decode paths and tiles:** the paths in use and the number of running tiles.

  It then writes the JSON report and closes the window.
- LAN tiles always look up a secret. The test stores the fake `FAKE-CODE-123` under the
  test-only refs `lan/camdeck-perf-test-N` and deletes them afterwards, even on panic.
- `scripts/env.ps1` sets `CAMDECK_DECODE=cpu` for the test suite. The perf test removes that
  variable for the app it launches, so the default (Auto) decode mode is measured.
- Run: `cargo build --release -p camdeck-app`, then
  `cargo nextest run --release -p camdeck-tests --test perf --run-ignored only --no-capture`.

## Results

| Run | Decode | Tiles | First present (ms) | Private WS at 60 s (MiB) |
|---|---|---|---|---|
| 2 × 1440p HEVC, grid 4 | hw | 2 | 764 / 772 / 703 | 123.7 / 121.6 / 121.8 |
| 16 tiles (cam1/cam2 alternating), grid 16 | hw | 16 | 742 | 540.8 |
| 2 × 1440p HEVC, grid 4 (`CAMDECK_DECODE=cpu`) | cpu | 2 | 453 / 458 / 481 | 144.2 / 144.0 / 144.1 |
| 16 tiles, grid 16 (`CAMDECK_DECODE=cpu`) | cpu | 16 | 505 | 887.6 |

The 16-tile runs are for information only; G1 covers the 2-stream case.

## G1 status

- **First present under 1 s:** passes on both paths. Hardware decoding takes about 300 ms longer
  than CPU because the D3D11 device is created first.
- **Private working set under 125 MB: PASS on the hardware path (owner decision 2026-11-23).** The
  measured 121.6-123.7 MB is under the 125 MB limit. The limit is 125 MB, not 80 MB, after S1 and
  the owner's 2026-11-23 acceptance of this result (ADR-0005). The S1 spike alone measured a median of
  118.1 MB (hw h265, 2 × 2K; every h265 run read 117-124 MB). The full app is about 4 MB above
  that, which is about what its UI, config, provider and logging add. The test still warns
  above 80 MB. The limit was first set to 120 MB, then raised to 125 MB when the owner accepted
  the measured result. S1 §8 names a possible later step: break the total down (an idle window,
  then the device, then each stream).
- **CPU path:** about 144 MB, 24 MB over the limit. Auto mode uses this path only when the
  hardware path is unavailable.

## Bug found while measuring (fixed in T24)

- With the default Auto decode mode, `camdeck.exe` panicked at startup with "there is no reactor
  running".
- **Cause:** `Runtime::ensure_gpu` creates `DeviceManager` (which calls `Handle::current()`) on
  the UI thread, outside the tokio runtime.
- **Why it went unnoticed:** every earlier test ran with `CAMDECK_DECODE=cpu`.
- **Fix:** `ensure_gpu` enters the runtime handle first. The regression test
  `wiring::tests::ensure_gpu_works_outside_the_runtime` covers it.
