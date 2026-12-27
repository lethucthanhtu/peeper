# map_eval: first-build budget and perf under a build

`map_eval` is a developer binary in `camdeck-app` (feature `dev-eval`). Besides the placement
evaluation (`--synthetic`, clip modes) it runs the accuracy gates of the 2D map (`--gates`) and
measures the 3D site map's first build against the
budgets of [ADR-0073](adr/0073-3d-site-map.md). It uses synthetic sites only: no camera, no
network, no real capture.

## `--gates`: the accuracy gates (ADR-0078 section 5d)

```text
cargo run --release -p camdeck-app --features dev-eval --bin map_eval -- --gates
```

This is the one command for every accuracy gate of
[ADR-0078](adr/0078-2d-map-automatic-calibration.md) section 5c. CI runs it in release
(`.github/workflows/map-eval-gates.yml`) on changes to the sitemap, geo, pano or app map code,
and nightly on main. It is CPU only: no camera, no network, no real clips. R-class gates (real
clips) never run in CI.

It prints one row per gate: class, name, n, mean, median, p90, the 95% bound, the abstention
rate, the verdict and the baseline. The rows follow the section 5a pass rule:

- held-out seeds `10000..10120` (120 seeds), disjoint from the tuning seeds `0..10000`
  (`gates/seeds.rs`; a build-time assert keeps them disjoint and at least 20);
- a pooled minimum: 100 cameras for an error, 200 decided cases for a rate; to reach it, add
  held-out seeds, never loosen a tolerance;
- a one-sided 95% percentile bootstrap bound (2000 resamples, fixed seed, so the bound never
  changes between runs): the upper bound for an error, the lower bound for a rate. The bootstrap
  resamples clusters, one per (seed, camera), not single values: the replicates of one camera
  share their truth, so resampling them one by one would make the bound too tight;
- the abstention cap, checked on the upper bound of the abstention share, bootstrapped over the
  same clusters.

Each gate has an owning slice and an enforced flag:

| Verdict | Meaning | Exit |
|---------|---------|------|
| `PASS` | the bound, the minimum and the cap pass | 0 |
| `FAIL` | an enforced gate missed, or an enforced gate is not built | 1 |
| `BELOW (S<n>)` | an unenforced gate missed; slice S<n> owns it | 0 |
| `NOT BUILT (S<n>)` | no estimator yet; never a pass | 0 (1 if enforced) |

Only the gates that pass at S0 are enforced (a ratchet). A slice that makes its gate pass sets
`enforced: true` in the same change, so it can never slip back.

### The gates and their baselines

Measured at S0 on the 120 held-out seeds (bound = one-sided 95%). G runs on geometry-only
synthetic yards, I on the seeded image fixture.

| Class | Gate | Target | n | Value | Bound | Abstain | Enforced | Slice |
|-------|------|--------|---|-------|-------|---------|----------|-------|
| G | Inside/outside clean, right among decided (footprint cue) | >= 95%, undecided <= 20% | 1570 | 99.0% | 98.5% | 10.8% | yes | S6 |
| G | Inside/outside clean, ECE | <= 0.05 | 1570 | 0.011 | 0.011 | - | yes | S6 |
| G | Inside/outside clean, worst band shortfall | <= 0.10 | 1570 | 0.011 | 0.011 | - | yes | S6 |
| G | Inside/outside hard, right among decided | >= 90%, undecided <= 40% | 6701 | 71.0% | 67.3% | 4.8% | no | S6 |
| G | Inside/outside hard, ECE | <= 0.05 | 6701 | - | 0.312 | - | no | S6 |
| G | Inside/outside hard, worst band shortfall | <= 0.10 | 6701 | - | 0.348 | - | no | S6 |
| G | Inside/outside on a wall, not called inside (5e own row; no ADR target, the hard set's 90% used) | >= 90% | 1760 | 89.4% | 88.2% | - | no | S6 |
| I | Inside/outside with sky, not worse than footprint only (paired score) | >= 0, undecided <= 20% | 200 | -0.005 | -0.015 | 27.0% | no | S5 |
| I | Sky alone never decides (share undecided) | 100% | 200 | 87.5% | 83.5% | - | no | S5 |
| G | Camera XY error, median | <= 1.5 m, unlinked <= 20% | 307 | 1.89 m | 2.35 m | 12.8% | no | S7 |
| G | Camera XY error, p90 | <= 3 m | 307 | 22.99 m | 25.09 m | 12.8% | no | S7 |
| G | Heading error, median | <= 10 deg, unknown <= 20% | 307 | 22.3 deg | 25.9 deg | 12.8% | no | S7 |
| G | Heading error, p90 | <= 20 deg | 307 | 55.8 deg | 62.3 deg | 12.8% | no | S7 |
| G | Blind-spot top-1 | >= 60% | 232 | 28.9% | 24.1% | - | no | S6 |
| G | Next camera top-1 | >= 70% | 1085 | 99.1% | 98.5% | 93.6% | yes | S2 |
| G | Next camera, 80% time window covers, low side | >= 70% | 1085 | 96.3% | 94.7% | 93.6% | yes | S2 |
| G | Next camera, unrounded p10-p90 time window covers, high side | <= 90% | 1085 | 88.8% | 100.0% | 91.8% | no | S2 |
| G | 2 s ahead ground error, median | <= 1.5 m, no prediction <= 30% | 1544050 | 0.33 m | 0.35 m | 2.3% | yes | S2 |

The inside/outside rows judge the footprint-containment cue of the fixture below (`p_in`,
decided at T2 = 0.80). Next to them the table prints the product's mount guess
(`camdeck_sitemap::mount::guess`) re-measured on the same cases: 99.9% right at 88% decided on
the clean set, 85.2% right at 30% decided on the hard set, 96.7% not called inside on a wall (earlier: 97.8% / 82.3% at 58% / 37%).
The placement rows use the oracle handoffs of `--synthetic`; their baselines are computed from
the same run, the mean of the per-seed means of the oracle row: 5.88 m XY, 24.8 deg heading,
36.5% blind-spot top-1. On the window-sky cases the two variants are right on 100% and 98% of the
cases they decide; the gate misses on the abstention cap.
Findings for S5: the sky cue alone decides 12.5% of the cases, and with sky 27% of the cases stay
undecided, over the 20% cap. Finding for S6: on the hard set the footprint cue is right on 71.0%
of the cases it decides.

The four S2 rows were added and measured at S2, not S0, on the first 20 held-out seeds with 480
walkers per yard (the other rows use 120 seeds). The live pipeline runs without appearance. A zone
pair needs 20 learned transits before its story points anywhere, and with the default 120 walkers
no pair gets there. A story is judged on its last forecast before the walker arrived; a forecast
that names the wrong camera or none is a miss, and so is a story that gave up before the arrival. The abstentions of the three next-camera rows are the
arrivals whose pairs were still learning; the ADR sets no cap on them. Besides these, 9697 arrivals
came before the story had opened and 146 before its first forecast. So the three rows judge 1085 of
26906 true transits (4%); stderr prints the split by cause.

The last column of the four rows shows, in place of a baseline, how many of all cases the row
judged (of all true transits, or of all track points) and `enforced` or `NOT enforced`. It is there
to be read with the verdict and does not change it: a `PASS` speaks for the judged share only, and
a miss of a `NOT enforced` row does not fail the run.

The 2 s row uses every calibrated camera, because the synthetic calibration has no confidence label
to pick "Good" poses with; a camera without a calibration counts as no prediction. That calibration
knows the true lens and is fitted on poles and people of the same yard (height, tilt and roll), so the row does not show the cost of a
wrong field of view. 364625 track points (19%) have no truth, mostly because the camera no longer
saw the walker 2 s later; they count neither as scored nor as abstained, so the row judges 79% of
the points. A motion measured over less than 0.2 s, faster than 12 m/s on the ground, or with an end
more than 50 m from the camera (a foot near the horizon), has no path and counts as no prediction:
3 points of this run. The 50 m limit alone removes no further point here.

Finding for S2: the rounded whole-second time window covers 96.3% of the judged arrivals; this is
reported openly but not judged by the high-side gate. The <= 90% ceiling is scored against the
unrounded p10-p90 window from `transit.rs`, while the >= 70% floor remains scored against the
shown window. Both samples use the same arrivals and miss/abstention rules. The unrounded row's
bootstrap bound is 91.8%, above the 90% ceiling, so this row is not enforced. Its measured mean is
88.8%; its median is 100.0%; 1085 cases are scored, with 93.6% abstention across all 26906 eligible
transits. The displayed rounded window covers 96.3% and remains not judged by this ceiling.

### Unenforced gates and their owners

| Gate | Verdict at S0 | Slice |
|------|---------------|-------|
| Inside/outside hard: rate, ECE, worst band | BELOW | S6 |
| Inside/outside on a wall, not called inside | BELOW | S6 |
| Inside/outside with sky, not worse than footprint only | BELOW | S5 |
| Sky alone never decides | BELOW | S5 |
| Camera XY error median, p90 | BELOW | S7 |
| Heading error median, p90 | BELOW | S7 |
| Blind-spot top-1 | BELOW | S6 |
| FOV edge error (M2D-28) | NOT BUILT | S3 |
| Blind spots IoU, recall, false-blind area (M2D-30) | NOT BUILT | S6 |
| Next camera time window, high side (M2D-30) | BELOW (measured at S2) | S2 |
| Live heading, matched (I) | NOT BUILT | S4 |
| Notification registration (I) | NOT BUILT | S5 |
| Day/night cue, hard set (M2D-19, I) | NOT BUILT | S5 |

### The footprint-containment fixture (section 5e, class G)

`camdeck_geo::synth::containment_cases(seed, replicates)` builds, from each yard3d seed, one case
per camera and replicate: the estimated position, its sigma, and the estimated building
footprints, with a true label (inside, outside or on a wall) that never depends on the perturbed
inputs. No pixels. Besides the clean cases there are five hard kinds (`CaseKind::HARD`), each
seeded. The kinds are not equal parts: "on a wall" and "unlinked" use the yard's first building
and skip a yard with none, and "no wall cue" applies only to cameras whose `wall_cue_visible` is
false (every yard3d camera today). Cases on a wall are scored in their own row, not in the
right-among-decided rate. Same seed, same cases; the rendered pictures are the same bytes on one
platform. The
cue is `p_in(case)` (a Monte Carlo share of position draws inside a footprint); `decide` maps it
to inside, outside or undecided at T2. A camera on a wall counts as right unless called inside.

### The image fixture (M2D-32, class I)

`camdeck_pano::fixture` (feature `fixture`, off in the app build) renders seeded frames: outdoor,
indoor, and indoor with a window showing sky, by day and by night, and encodes the 364 x 180
notification JPEG. The I runner renders 200 clean held-out cases (100 inside with a window
showing sky, 50 inside with no window, 50 outside, picked at even steps over the held-out
seeds; day and night alternate), reads each JPEG
back and measures the app's own sky share (`composition::sitemap::sky_share`). The I gates take
about 13 s and the whole run about 55 s after the release build, well under the 10-minute limit,
so they run in the same job rather than only nightly. The S2 rows, added later, take another 20
to 45 s on a busy machine.

### How to add a gate

1. Write the runner in `src/camdeck-app/src/bin/map_eval/gates/` (one module per estimator). It
   returns `(Gate, Measure)` pairs: `Gate::new(class, name, stat, goal, slice)` plus `min_n`,
   `abstain_cap` and `baseline`, and a `Measure::Sample` of pooled values on `seeds::HELD_OUT`.
   Fill the sample with `Sample::add(cluster, value, abstained)` (or `Sample::abstain(cluster)`
   for a case with no value), the cluster from `cluster_id(seed, index)` with `index` the camera
   or item of that yard, so the bootstrap resamples a camera's cases together.
2. Remove its `NOT BUILT` row from `gates/pending.rs` and call the runner from `gates::run`.
3. Run the command above. Set `enforced: true` once it passes; update the tables here.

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
