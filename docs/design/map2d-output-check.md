# 2D map output check

The worked case of the [UI output check](ui-output-check.md): each frame of the approved 2D map
mockup, the build slice that owns it, and what the screenshot harness draws for it.

The approved mockup and its PNGs (1440 x 900, Vietnamese) are kept by the owner, outside the
repo. The mockup's own index page maps each frame to a slice; this table follows it.

## Render the frames

Run it in a shell that has the repo's build environment (`. .\scripts\env.ps1` in PowerShell),
as every other Cargo command here:

```sh
CARGO_BUILD_JOBS=4 MAP_SHOTS_DIR=<folder> \
  cargo test -p camdeck-app --features map-shots --lib render_map_shots -- --ignored --nocapture
```

- The ignored test `render_map_shots` (`src/camdeck-app/src/ui/sitemap_view/shots/`) draws each
  `rendered` frame with the real Map screen code into `<folder>/<id>.png`, 1440 x 900, one pixel
  per point, dark theme. It writes `<folder>/manifest.json` with the id, mockup file, slice,
  state, status and size of every frame, and the evidence of each `not-built` frame.
- `MAP_SHOTS_DIR` defaults to `<target dir>/map-shots`. Keep the PNGs out of the repo.
- `MAP_SHOTS_LANG=en` draws the English copy; the default is Vietnamese, as the mockup.
- `MAP_SHOTS_MOCKUPS=<mockup shots folder>` also writes `<id>-pair.png`: the mockup on the left,
  the build on the right.
- The `map-shots` feature is off by default. It adds a CPU renderer for egui
  (`dream-soft-render`) to the test build only; the app and its installer never include it.
  The renderer holds at most 1280 x 720 pixels, so egui lays the screen out once at 1440 x 900
  and the harness draws it in two strips. A line at y = 450 is a harness bug, not a deviation.
  The shots hide egui's debug marks for widget id clashes, so a shot does not show whether the
  screen has one.

The harness never starts the app, opens a camera or reads the owner's config. The demo site is
five invented cameras on documentation addresses (Gate cam, Yard cam, Garden cam, Side cam,
Porch), four areas and three blind spots, all built through the app's own messages. Egui's clock
moves one frame per pass, never the wall clock, and each frame is drawn until it stops
changing, so two runs give the same bytes.

## Frames

A `not-built` frame is a state the code does not have yet. The harness does not fake it; the
manifest gives where to look. The numbers in the mockup that belong to a state that is not built
(the coverage split of fixed cameras, PTZ and never seen; the prediction counts) are not drawn.

| Frame | Mockup | Slice | Harness state | Status |
| --- | --- | --- | --- | --- |
| `index` | `map2d-index.png` | `S1` | `contents and legend of the mockup` | `not-built` |
| `empty` | `map2d-empty.png` | `S1, S4` | `five cameras, no map, none live` | `rendered` |
| `scanning` | `map2d-scanning.png` | `S4` | `build running, 3 of 5 analysed` | `rendered` |
| `placed` | `map2d-placed.png` | `S1, S3` | `five cameras placed, four areas` | `rendered` |
| `blind` | `map2d-blind.png` | `S6` | `placed, three blind spots` | `rendered` |
| `predict` | `map2d-predict.png` | `S2` | `prediction for the Gate camera` | `not-built` |
| `predict-en` | `map2d-predict-en.png` | `S2` | `prediction, English` | `not-built` |
| `correct` | `map2d-correct.png` | `S1` | `placed, Gate camera selected` | `rendered` |
| `correct-done` | `map2d-correct-done.png` | `S1` | `placed, Gate camera set by the owner` | `rendered` |
| `p-off` | `map2d-p-off.png` | `S2` | `prediction off` | `not-built` |
| `e-scan` | `map2d-e-scan.png` | `S4` | `placed, last rebuild failed` | `rendered` |
| `e-low` | `map2d-e-low.png` | `S1` | `rough scale, two cameras in the tray` | `rendered` |
| `e-off` | `map2d-e-off.png` | `S1, S3` | `cameras offline` | `not-built` |
| `e-stale` | `map2d-e-stale.png` | `S3` | `map out of date` | `not-built` |

A test (`the_doc_table_lists_the_same_frames`) fails when this table and the harness's frame list
differ, so change both together.

## What a rendered frame shows today

Parts of a rendered frame's mockup are not built yet. Mark them `not-built` in the check table,
not as deviations:

- `empty`: the consent card, "Start scan" and "Place by hand" (S4).
- `scanning`: the per-camera counts, the time left and the PTZ consent (S4). The harness draws
  the build progress the code has and Stop.
- `blind`: the coverage bar with its three figures, the area tabs and "maybe hidden" (S6).
- `correct`: the popover anchored to the camera with the indoor or outdoor choice. The harness
  draws the camera editor in the side panel.
- `correct-done`: the toast with Undo.
- `e-scan`: Retry and the frame count of the failed scan (S4). The harness draws the failure
  banner above the kept map.

## Rebuild check

One row per frame a rebuild lane owns: what its pair shows next to the mockup. Write the frame id without backticks here: the frames test reads every row that starts with "| `".

| Frame | Lane | Matches the mockup | Left out by design |
| --- | --- | --- | --- |
| empty | A | Header (title, "Relative coordinates", the area actions), framed canvas with the empty title, 320 px "How the map is built" card | Consent card, "Before you scan", "Start scan", "Place by hand" (S4); legend and scale (lane B) |
| scanning | A | Framed canvas with a note, 320 px "Scanning" card with the count, the bar and "Stop scan" | Per-camera counts, time left, PTZ consent (S4); the predicted map (S2) |
| e-scan | A | With a kept map the old failure banner still shows (seam to lanes B and C). With no map: the red banner with Retry over the canvas, "Scan interrupted" and "What happened" cards | Frame count and cause of the failure, the PTZ consent card (S4) |
