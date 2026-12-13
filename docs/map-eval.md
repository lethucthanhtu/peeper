# map_eval: first-build budget and perf under a build

`map_eval` is a developer binary in `camdeck-app` (feature `dev-eval`). Besides the placement
evaluation (`--synthetic`, clip modes) it measures the 3D site map's first build against the
budgets of [ADR-0073](adr/0073-3d-site-map.md). It uses synthetic sites only: no camera, no
network, no real capture.

## `--budget`: the first build of a synthetic yard

```text
map_eval --budget [--scale full|ci] [--helper <peeper-stitch.exe>] [--json <file>]
```

- Builds a synthetic yard with `camdeck-geo`'s synth yard3d (seed 1) and writes it as
  `sitemap/site.json` under a scratch data root in `%TEMP%`, removed afterwards.
- Runs the helper exactly as the app does: `build3d::run_with_timeout` with the full profile
  (4 threads, full resolution), through `job::spawn_helper` (kill-on-close Job, 2048 MB cap,
  below-normal priority) and the 60-minute hard stop.
- Reports wall time, helper CPU time (`GetProcessTimes`; the Job holds one process, so this is
  the Job's CPU), CPU/wall, the Job's peak memory and each stage. A stage is `completed` when
  its checkpoint (`checkpoints/NN-stage.json`) exists and `started` when the helper only
  reported progress for it. The stage list comes from the helper, so new stages need no change.
- `--helper` defaults to `peeper-stitch.exe` next to `map_eval.exe`.

| Scale | Cameras | PTZ | Where it runs |
|-------|---------|-----|---------------|
| `full` (default) | 8 | 4 | Locally, before a release of a new estimator |
| `ci` | 3 | 1 | `tests/perf_budget.rs`, in `check.ps1` |

Targets (`budget/targets.rs`); a miss prints `MISS`, ends with `FAIL` and exits 1 (2 on an
error before the build):

| Check | Target |
|-------|--------|
| `build_wall_s` | at most 30 min (hard stop 60 min) |
| `cpu_per_wall` | at most 4.2 |
| `helper_peak_mb` | at most 2048 MB (unmeasured counts as a miss) |

The run also fails when the build fails, reports no stage, or leaves a stage incomplete.

## `--burn`: synthetic build load

```text
map_eval --burn <secs> [--threads <n>]
```

Keeps `n` threads (default 4, the helper's cap) busy for `secs` seconds. The output is labelled
`synthetic`: it is the helper's CPU shape, not the helper. It runs as a plain process, not inside
a helper Job, because `map_eval` needs the FFmpeg DLLs on `PATH` and the Job's environment
holds only the helper's folder.

## Frame drops in `--perf-report`

`peeper --perf-report <file>` now also writes:

- `frames_presented`: decoded frames the UI showed.
- `frames_skipped`: decoded frames the UI never showed, counted from gaps in each camera's frame
  `seq`. Frames lost before decode are not counted.
- `frame_drop_pct`: `frames_skipped` as a percentage of both.

The counter is one relaxed atomic load per shown frame when `--perf-report` is off.

`tests/perf.rs` (`perf_report_two_2k_streams`, ignored; release app on owner-class hardware)
runs two 2K streams for a baseline, then again while `map_eval --burn` runs, and fails when the
drop rate rises by more than 1 percentage point, the first frame takes 1 s or more, or the
private working set reaches 125 MB.
