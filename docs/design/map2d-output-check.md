# 2D map output check

The worked case of the [UI output check](ui-output-check.md): each frame of the approved 2D map
mockup, the build slice that owns it, and what the screenshot harness draws for it.

The approved mockup and its PNGs (1440 x 900, Vietnamese) are kept by the owner, outside the
repo. The mockup's own index page maps each frame to a slice; this table follows it.
A state the mockup does not draw has a frame of its own here (`e-scan-nomap`, `scanning-ptz`) and
is compared with the closest mockup frame.

## Render the frames

Run it in PowerShell with the repo's build environment, as every other Cargo command here. Once
in Vietnamese (the language of the mockup) and once in English, each into its own folder:

```powershell
. .\scripts\env.ps1
$env:CARGO_BUILD_JOBS = 4
$env:MAP_SHOTS_MOCKUPS = '<the approved mockup folder>'
$env:MAP_SHOTS_DIR = '<folder>/vi'
cargo test -p camdeck-app --features map-shots --lib render_map_shots -- --ignored --nocapture
$env:MAP_SHOTS_LANG = 'en'
$env:MAP_SHOTS_DIR = '<folder>/en'
cargo test -p camdeck-app --features map-shots --lib render_map_shots -- --ignored --nocapture
```

- The ignored test `render_map_shots` (`src/camdeck-app/src/ui/sitemap_view/shots/`) draws each
  `rendered` frame with the real Map screen code into `<folder>/<id>.png`, 1440 x 900, one pixel
  per point, dark theme. It writes `<folder>/manifest.json` with the id, mockup file, slice,
  state, status and size of every frame, and the evidence of each `not-built` frame.
- `MAP_SHOTS_DIR` defaults to `<target dir>/map-shots`. Keep the PNGs out of the repo.
- `MAP_SHOTS_LANG=en` draws the English copy; the default is Vietnamese, as the mockup.
- `MAP_SHOTS_MOCKUPS=<the approved mockup folder>` also writes `<id>-pair.png`: the mockup on the
  left, the build on the right. Without it the harness writes the build shots only.
- The `map-shots` feature is off by default. It adds a CPU renderer for egui
  (`dream-soft-render`) to the test build only; the app and its installer never include it.
  The renderer holds at most 1280 x 720 pixels, so egui lays the screen out once at 1440 x 900
  and the harness draws it in two strips. A line at y = 450 is a harness bug, not a deviation.
  The shots hide egui's debug marks for widget id clashes, so a shot does not show whether the
  screen has one. The id-clash test below does.

The harness never starts the app, opens a camera or reads the owner's config. The demo site
(`shots/demo.rs`) is seven invented cameras on documentation addresses: Gate, Yard, Porch, Side
and Garden outside, Living room and Kitchen inside. It has four areas and three blind spots, all
built through the app's own messages. The build's poses, how sure each one is and its inside or
outside guesses are set by hand, with the camera places, reaches and confidence of the mockup, so
the demo map has no walls and no counts of a scan the code does not run. Egui's clock moves one
frame per pass, never the wall clock, and each frame is drawn until it stops changing, so two
runs give the same bytes.

## Id clashes

`shots/id_clash.rs` draws every state the fixture can build (empty, scanning, a PTZ camera
turning, failed scan, placed, low confidence, correcting, corrected, blind spots) with egui's
`warn_on_id_clash` on and fails when egui reports a widget id used twice. It runs in the default
test build, without the `map-shots` feature. Salt every widget id of the Map screen with
`("map2d", kind, key)`.

## Frames

A `not-built` frame is a state the code does not have yet. The harness does not fake it; the
manifest gives where to look. The numbers in the mockup that belong to a state that is not built
(the coverage split of fixed cameras, PTZ and never seen; the prediction counts; the walls and
the scan counts of S2 and S6) are not drawn.

| Frame | Mockup | Slice | Harness state | Status |
| --- | --- | --- | --- | --- |
| `index` | `map2d-index.png` | `S1` | `contents and legend of the mockup` | `not-built` |
| `empty` | `map2d-empty.png` | `S1, S4` | `seven cameras, no map, none live` | `rendered` |
| `scanning` | `map2d-scanning.png` | `S4` | `build running, 3 of 7 analysed` | `rendered` |
| `scanning-ptz` | `map2d-scanning.png` | `S4` | `Gate camera turning by itself, build not started` | `rendered` |
| `placed` | `map2d-placed.png` | `S1, S3` | `seven cameras placed, two indoors, Gate camera selected` | `rendered` |
| `blind` | `map2d-blind.png` | `S6` | `placed, three owner-drawn blind spots` | `rendered` |
| `predict` | `map2d-predict.png` | `S2` | `prediction for the Gate camera` | `not-built` |
| `predict-en` | `map2d-predict-en.png` | `S2` | `prediction, English` | `not-built` |
| `correct` | `map2d-correct.png` | `S1` | `Kitchen camera selected, guessed outside` | `rendered` |
| `correct-done` | `map2d-correct-done.png` | `S1` | `Kitchen camera set inside by the owner` | `rendered` |
| `p-off` | `map2d-p-off.png` | `S2` | `prediction off` | `not-built` |
| `e-scan` | `map2d-e-scan.png` | `S4` | `placed, last rebuild failed` | `rendered` |
| `e-scan-nomap` | `map2d-e-scan.png` | `S4` | `first build failed, no map` | `rendered` |
| `e-low` | `map2d-e-low.png` | `S1` | `rough scale, Side and Garden cameras in the tray` | `rendered` |
| `e-off` | `map2d-e-off.png` | `S1, S3` | `cameras offline` | `not-built` |
| `e-stale` | `map2d-e-stale.png` | `S3` | `map out of date` | `not-built` |

A test (`the_doc_table_lists_the_same_frames`) fails when this table and the harness's frame list
differ, so change both together. The other tables here write the frame id without backticks: the
test reads every line that starts with "| `".

## Where each frame is drawn

`ui/map/view/` draws the header of every frame, the area chips over a built map (not after a
failed scan) and picks the state (`router.rs`). A state with no map gets its own canvas and cards
(`ui/map/view/cards/`). A built map is drawn by the site map view: the canvas by
`sitemap_view/pane_canvas.rs`, the side column by `sitemap_view/pane_side.rs`. The camera, summary, low-confidence and tray cards, the anchored
popover and the Undo toast have their seams in `ui/map/view/`. The legend and its caption are
drawn by `ui/map/view/frame.rs`.

| Frame | Drawn by | Not built, and why |
| --- | --- | --- |
| index | none | A page of the mockup itself, not a screen of the app |
| empty | `ui/map/view/cards/empty.rs` | "Before you scan" and "Place by hand" (in the mockup, but in no slice of the ADR). "Start scan" is dropped: the scan starts by itself (ADR-0078 section 3). There is no consent card: ADR-0078 section 4 dropped that step |
| scanning | `ui/map/view/cards/scanning.rs` | Per-camera counts and time left (S4); the predicted map (S2). There is no PTZ consent: ADR-0078 section 4 dropped that step |
| scanning-ptz | `ui/map/view/cards/scanning.rs` | The mockup has no frame of a PTZ camera turning; compare the card and **Stop scan** against `map2d-scanning.png` |
| placed | `sitemap_view/pane_canvas.rs`, `pane_side.rs` | Walls and the 50 / +11 / 39 / 48 transit counts (S2, S6) |
| blind | `sitemap_view/pane_canvas.rs` | Coverage bar with its three figures, area tabs, "maybe hidden" (S6); only the spots the owner named carry a pill; the ones the build found keep a faint tint |
| predict, predict-en, p-off | none | No prediction view (S2) |
| correct | `ui/map/view/popover.rs`, `popover/side.rs`, `cards/why.rs`; words in `i18n/map/map2d_why.rs` | The popover opens at the camera, on the side that covers no camera or area name (when no side is free, on one that keeps it on the map). The "Why it matters" card sits above the camera's facts, wholly in view at 1440x900. See "Departures from the mockup" |
| correct-done | `ui/map/view/toast.rs`, `undo_icon.rs`, `cards/why.rs` | The "What changes" card replaces "Why it matters" in the same place. The two-line toast has Undo with an icon. See "Departures from the mockup" |
| e-scan | the site map view over the kept map | Frame count and cause of the failure (S4). There is no PTZ consent card: ADR-0078 section 4 dropped that step |
| e-scan-nomap | `ui/map/view/cards/failed.rs` | The mockup has no frame without a map; compare the banner and the retry against `map2d-e-scan.png` |
| e-low | `ui/map/view/frame.rs` (legend and caption), `cards/low.rs`; words in `i18n/map/map2d_canvas.rs` | The scale text says "Scale unknown, scale bar hidden". See "Departures from the mockup" |
| e-off | none | No offline state; the result only counts cameras skipped offline (S1, S3) |
| e-stale | none | No stale-map state: the Map screen never reads the age of the map (S3) |

## Departures from the mockup

The build says or draws these differently from the mockup on purpose.

- **Indoor and outdoor cameras count the same, for now.** The mockup says an indoor camera is
  left out of the viewed area and the blind spots. The grid in
  `src/camdeck-app/src/sitemap/grid.rs` never gets the indoor or outdoor answer, so it cannot
  leave an indoor camera out. The "Why it matters" card says that both count for now.
- **The caption says "reference direction", not "landmark".** Up on the map runs along the home
  direction of the origin camera (`src/camdeck-sitemap/src/model/site.rs`). No landmark exists.
- **The legend keeps its own words.** It says Inside, Outside and Reach unsure, because the
  mockup's words would not describe what is drawn. The words are in
  `src/camdeck-app/src/i18n/map/map2d_canvas.rs` and `iso.rs`.
- **"Later scans will not overwrite your choice" is tested.** The test
  `an_unmeasured_camera_keeps_its_guess_and_the_owner_fact_wins` in
  `src/camdeck-app/src/sitemap/layout/mount_tests.rs` proves it.
- **The toast says 100%.** The app stores an owner's side without a confidence number. An owner
  fact has no uncertainty, so the toast shows "Source changed to Owner (100%)." The number is
  `OWNER_PERCENT` in `src/camdeck-app/src/i18n/map/badge.rs`.
- **The chip in the side pane says "Good", not "100%" (open).** After an owner's answer the mockup
  shows "Owner" and "100%"; the build shows "Owner" and "Good". The chip and its spoken text are
  built in `src/camdeck-app/src/ui/sitemap_view/pane_side/facts.rs`, which passes only the level.
  To close this, that file passes `OWNER_PERCENT` on for the Owner source.
- **The card about the question stands above the camera's facts.** The mockup shows it under a
  camera card with one row. The build's camera card has every fact, so under it the card was cut
  off at 1440x900. The test `the_card_about_the_question_is_in_view_without_scrolling` checks both
  cards in Vietnamese and in English.
- **The toast stands higher than in the mockup.** The mockup puts its lower edge 57 px above the
  lower edge of the map's frame, and the build 90 px. The build keeps the legend and the caption
  below the map, so the mockup's place is 23 px below the map's edge, on the legend. The toast
  stays 12 px inside the map.
- **The toast says to a screen reader what pauses its time.** Pointing at the toast or focusing
  Undo stops the 10 seconds, and the spoken text says so. It is not on the screen.

## Quality check

A different agent from the one that wrote the code runs the check, as the
[UI output check](ui-output-check.md) says. It renders both languages, opens each `<id>-pair.png`
and fills one row per frame:

| Frame | Pass or deviation | What differs from the mockup | Slice that fixes it |
| --- | --- | --- | --- |
| placed | deviation | Example: the camera labels sit below the icons, the mockup puts them to the right | S1 |

- Pass: the build matches the mockup, apart from parts listed as not built above.
- Deviation: a part that is built but looks or reads different. Name it, the slice that owns it,
  and whether it blocks the slice.
- A `not-built` frame or part is never a deviation and never a pass. List it as not built.
- A slice is done only when every frame it owns passes in Vietnamese and in English.
