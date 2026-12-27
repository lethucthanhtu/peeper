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
  `predict-en` is always English.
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

The prediction frames set no path, count or time by hand. `shots/walks.rs` feeds invented people to
the app's own story hub, which learns from them: 26 walks from Gate to Yard and 9 from Gate to Side
(20 are needed), then one person on the way from Gate while another crosses Garden. Only the live
poses are set surer of their lens and tilt than the map is (5 degrees), because the prediction
draws no line from a less certain angle. Each shot keeps its learned counts in a file of its own.

## Id clashes

`shots/id_clash.rs` draws every state the fixture can build (empty, scanning, a PTZ camera
turning, failed scan, placed, low confidence, correcting, corrected, blind spots, prediction on
and off) with egui's
`warn_on_id_clash` on and fails when egui reports a widget id used twice. It runs in the default
test build, without the `map-shots` feature. Salt every widget id of the Map screen with
`("map2d", kind, key)`.

## Frames

A `not-built` frame is a state the code does not have yet. The harness does not fake it; the
manifest gives where to look. The numbers in the mockup that belong to a state that is not built
(the coverage split of fixed cameras, PTZ and never seen; the walls and the scan counts of S6) are
not drawn. The prediction frames show the counts of the invented walks, not those of the mockup.

| Frame | Mockup | Slice | Harness state | Status |
| --- | --- | --- | --- | --- |
| `index` | `map2d-index.png` | `S1` | `contents and legend of the mockup` | `not-built` |
| `empty` | `map2d-empty.png` | `S1, S4` | `seven cameras, no map, none live` | `rendered` |
| `scanning` | `map2d-scanning.png` | `S4` | `build running, 3 of 7 analysed` | `rendered` |
| `scanning-ptz` | `map2d-scanning.png` | `S4` | `Gate camera turning by itself over a saved map, build not started` | `rendered` |
| `placed` | `map2d-placed.png` | `S1, S3` | `seven cameras placed, two indoors, Gate camera selected` | `rendered` |
| `blind` | `map2d-blind.png` | `S6` | `placed, three owner-drawn blind spots` | `rendered` |
| `predict` | `map2d-predict.png` | `S2` | `prediction for the Gate camera` | `rendered` |
| `predict-en` | `map2d-predict-en.png` | `S2` | `prediction, English` | `rendered` |
| `correct` | `map2d-correct.png` | `S1` | `Kitchen camera selected, guessed outside` | `rendered` |
| `correct-done` | `map2d-correct-done.png` | `S1` | `Kitchen camera set inside by the owner` | `rendered` |
| `p-off` | `map2d-p-off.png` | `S2` | `prediction off` | `rendered` |
| `p-tracking-off` | `map2d-p-off.png` | `S2` | `story tracking off` | `rendered` |
| `e-scan` | `map2d-e-scan.png` | `S4` | `placed, last rebuild failed` | `rendered` |
| `e-scan-nomap` | `map2d-e-scan.png` | `S4` | `first build failed, no map` | `rendered` |
| `e-low` | `map2d-e-low.png` | `S1` | `seven cameras placed, rough scale, Side and Garden cameras unsure` | `rendered` |
| `e-low-tray` | `map2d-e-low.png` | `S1` | `rough scale, Side and Garden cameras in the tray` | `rendered` |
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
| empty | `ui/map/view/cards/empty.rs`, `ui/map/view/frame.rs` (ground, legend and caption); words in `i18n/map/map2d.rs` | The scale bar: nothing is measured yet, so "Scale unknown, scale bar hidden" stands there. The cards "Allow cameras to turn" and "Before you scan", the buttons "Start scan" and "Place by hand", and the mockup's line about 5-15 seconds (the build words it differently). No turning-range wedge: no camera is on the map. See "Departures from the mockup" |
| scanning | `ui/map/view/cards/scanning.rs`; over a saved map, `sitemap_view.rs` with `sitemap_view/turn_range.rs` | The card "Pictures per camera" (counts per camera), the time left, the footnote about announcements at most every 5 seconds, the words "you can close this panel", the growing map and the predicted map. This frame has no saved map, so its canvas is empty and has no scale and no legend; the saved map that stays while a scan runs is pinned by tests, not drawn by this frame. No selected camera card: the side column holds only the progress card. There is no PTZ consent: ADR-0078 section 4 dropped that step. See "Departures from the mockup" |
| scanning-ptz | `ui/map/view/cards/scanning.rs` | The mockup has no frame of a PTZ camera turning; compare the card and **Stop scan** against `map2d-scanning.png`. The card names the turning camera and has no bar, no counts per camera and no time left. The scan runs over a saved map, so the frame shows that map, view only, with its scale, its legend and the two turning ranges; the progress card is alone in the side column |
| placed | `sitemap_view/pane_canvas.rs`, `pane_side.rs`, `pane_side/facts.rs`, `pane_side/aim.rs`, `sitemap_view/edit.rs` (the number field of Change) | The header tool "Blind spots" (S6). Walls and the 50 / +11 / 39 / 48 counts (S6). The "Prediction" switch is on, but story tracking is off in this frame, so no path is drawn; see predict |
| blind | `sitemap_view/pane_canvas.rs` | Coverage bar with its three figures, area tabs, "maybe hidden" (S6); only the spots the owner named carry a pill; the ones the build found keep a faint tint |
| predict, predict-en | `sitemap_view/prediction.rs` (arrow, corridor, dashes, chips), `ui/map/view/toolbar.rs` (switch), `ui/map/view/prediction_info.rs` (info popover); words in `i18n/map/predict_view.rs` and `i18n/map/predict.rs` | Compare the kinds of marks, not the numbers. A way ends where people enter the next picture. The demo's wide, steeply tilted cameras see the ground beside themselves, so that point is outside the drawn cone. The list of the same chips is in the side column below the camera's facts, out of view at 1440x900 |
| p-off | as predict | The same walks with the switch off: no arrow, corridor, dashes or prediction chips. The card that says the prediction is off is the first one in the side column |
| p-tracking-off | as predict | The mockup has no frame of it. As p-off, but the first card says story tracking is off |
| correct | `ui/map/view/popover.rs`, `popover/side.rs`, `cards/why.rs`; words in `i18n/map/map2d_why.rs` | The popover opens at the camera, on the side that covers no camera or area name (when no side is free, on one that keeps it on the map). The "Why it matters" card shows only while the question is open. It sits above the camera's facts, wholly in view at 1440x900. See "Departures from the mockup" |
| correct-done | `ui/map/view/toast.rs`, `undo_icon.rs`, `cards/why.rs` | The "What changes" card shows after the answer, in the same place. The two-line toast has Undo with an icon. See "Departures from the mockup" |
| e-scan | the site map view over the kept map; `ui/map/view/cards/failed.rs` (banner and cards) | The count "Kept 8 of 22 frames" with its bar, the camera named in the banner, the rows per camera in "What happened", the partial map of the failed run, and the "Retry" card with its consent (ADR-0078 section 4 dropped that step; **Retry** is the banner button only). The map shown is the last saved one, and the card says so. Gate shows its white ring, as the mockup does. See "Departures from the mockup" |
| e-scan-nomap | `ui/map/view/cards/failed.rs` | The mockup has no frame without a map; compare the banner and the retry against `map2d-e-scan.png` |
| e-low | `ui/map/view/frame.rs` (legend and caption), `cards/low.rs`, `sitemap_view/pane_side/help.rs` (the two buttons of a camera in the tray or that the map is unsure of), `sitemap_view/place.rs`; the camera's facts as in placed; words in `i18n/map/map2d_canvas.rs` and `map2d_place.rs` | Confirm and Change of **Reach**: at a low scale the row says "Unsure", with no metres and neither button. **Field of view** has both, as in placed. The scale text says "Scale unknown, scale bar hidden". See "Departures from the mockup" |
| e-low-tray | as e-low, with `ui/map/view/cards/tray.rs` | The mockup has no frame with cameras in the tray; compare the low-confidence card and the two buttons against `map2d-e-low.png`. Garden is unplaced, so it has no fact rows at all; unlike `e-low`, no **Reach** row or Confirm/Change actions are shown |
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
- **The toast and the chips of the side pane say 100%.** The app stores an owner's side without a
  confidence number. An owner fact has no uncertainty, so the toast shows "Source changed to Owner
  (100%)." and the pane shows "Owner" and "100%", on screen and to a screen reader. The number is
  `OWNER_PERCENT` in `src/camdeck-app/src/i18n/map/badge.rs`.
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
- **The header keeps "New area", "Manage areas" and "Back to grid".** The mockup does not draw
  them. They work today, and taking them out would remove what they do.
- **The scale bar of `placed` says "~2 m · ±30%", not "5 m · ±20%".** The length follows the zoom,
  and the first view is closer than the mockup's. The confidence table of ADR-0078 fixes one text
  per level: Good "±10%", Fair "±30%". The demo map has a spread of 20%, which is Fair.
- **On a map of unknown scale every far cone is dashed.** The mockup dashes only two. Without a
  scale no reach is known, so a solid cone would be false. The low-confidence card says so and
  names the cameras Peeper is least sure of. The mockup's card reads "The far part of the cone is
  dashed: Peeper is unsure how far the Garden and Side cams see. The scale is unknown, so the bar is
  hidden." The build's reads "The far part of every view is dashed, because the scale is unknown.
  Peeper is least sure how far Side cam and Garden cam can see. The scale bar is hidden." In Vietnamese:
  "Phần xa của mọi vùng nhìn bị gạch đứt vì chưa rõ tỉ lệ. Peeper kém chắc nhất về tầm nhìn của Cam
  Hông và Cam Vườn. Thước đo bị ẩn."
- **On a map of unknown scale no row gives metres.** The mockup does. The app has none to give, so
  Reach says "Unsure" and Position shows only its source and how sure the place is.
- **The summary stays above the camera in `e-low`, `correct` and `correct-done`.** The mockup
  leaves it out of these three. The counts are still true at a low scale and while a camera is
  corrected.
- **Reach has no Confirm or Change on a map of unknown scale.** Field of view has both on every
  map, and so does Reach when the scale is known; Confirm goes away once the source is Owner. Confirm
  stores the full-precision value behind the rounded value shown.
  Change opens a labelled number field below the camera facts, before Area and Known distance:
  20 to 130 degrees for Field of view, 3 to 30 metres for Reach. A value that is not a number or is
  out of range stores nothing; the field says which range is allowed. At a low scale there are no
  metres to confirm, so Reach says "Unsure"
  and has neither button (`e-low`, `e-low-tray`).
- **The Garden marker says "Fair" in `e-low`, not "Low".** The pill says how sure the place is, and
  the place is Fair in the mockup's own card too. The rough field of view and reach show in their
  rows and in the dashed cone.
- **The Gate camera reads "0 ; 0 m · Owner · 100%" in `placed`.** In the demo map the owner placed
  it, and the map starts from it. Without that answer the row says Default and Fair.
- **The camera card has more rows than the mockup's.** Indoor / outdoor, Area and Known distance to
  work today and have no other place, so the card scrolls at 1440x900.
- **The empty map has no "Before you scan" card and no "Allow cameras to turn" card.** The build
  starts by itself and asks for no consent (ADR-0078 sections 3 and 4). So these are left out: the
  titles "Before you scan" and "Allow cameras to turn", "Fixed cameras need no approval",
  "Turning stays off until you allow each camera ...", the consent rows, "5-15 seconds", and the
  buttons "Start scan" and "Place by hand". The owner accepted this on 2026-12-24: nothing is added.
  The card "How the map is built" stands there instead.
  The second sentence under the title changes with it. The mockup says "If you allow it, a turning (PTZ)
  camera scans for another 5–15 seconds." The build says "While the map is open, turning (PTZ)
  cameras may turn by themselves for a while." ("Khi bản đồ đang mở, camera xoay (PTZ) có thể tự
  xoay một lúc.")
- **The canvas of `scanning` shows no map.** The mockup shows the map as it grows, with its scale
  and a legend with "PTZ sweep range" ("Phạm vi xoay (PTZ)"). This frame is a first scan with no
  saved map, so the build says "The map appears when the scan is done." ("Bản đồ hiện ra khi
  quét xong.") and draws no scale, no legend and no wedge. When a saved map exists, a scan or a
  re-scan keeps that map on screen, view only: zoom and pan work, and drag, keys, place by hand,
  heading change, undo and zone edit do not. The progress card and **Stop scan** sit in the side
  column, with the line "The saved map stays until the new one is ready. It cannot be changed
  during the scan." An edit open on the map ends and saves nothing; words typed in a
  side field stay as typed. The map that grows during the scan is not
  built: the build draws only the saved map. `scanning-ptz` shows this state.
- **What the build leaves out of `scanning` and `scanning-ptz`, and why.**
  - "Pictures per camera" with its counts (3/3, 2/2 ...): the build counts only cameras done out of
    all ("3 of 7 cameras", "3/7 camera") and the percent. It keeps no count of pictures per camera.
  - "About 40 seconds left": the build makes no estimate of the time.
  - "Progress is announced to screen readers at most once every 5 seconds.": the count is a polite
    live region that the screen reader hears when it changes; there is no 5 second limit, so the
    sentence would be false.
  - "you can close this panel": left out on purpose. After you leave the Map, an automatic scan
    turns no further camera (a plain build carries on), so the text would mislead.
  - The selected camera card (`side`, not placed yet): while a scan runs the side column holds the
    progress card only.
  - The predicted map: `scanning` has no saved map to draw on, and `scanning-ptz` gets no walks.
  - In `scanning-ptz` the card has no bar: a sweep has no count of cameras done, so it names the
    camera that turns ("k of n") and, for a cloud camera, the note about alerts.
- **The wedge of the turning range shows wherever a camera has a measured range, also where the
  mockup draws none.** A PTZ camera with a measured turning range gets a light amber, dashed,
  hatched wedge under its cone, measured from its home heading, on every built map: so also in
  `placed`, `correct`, `correct-done`, `e-low`, `e-low-tray` and (over the kept map) `e-scan`,
  where the mockup draws it only in `scanning`, `blind` and `e-scan`. The demo map has the
  mockup's ranges, 180° for Gate and 140° for Garden. The range is the extent of picture edges, so
  the field of view is already inside it. With low confidence or no range there is no wedge, and the
  camera card says "Turning range: unknown" ("Phạm vi xoay: chưa rõ"). When the position or the
  home heading is only a guess, the wedge has no hatch.
  The legend row "PTZ sweep range" shows only when a wedge is drawn. The card has a row "Turning
  range" ("about 120°") with its confidence and Auto, and no **Confirm** or **Change**: the
  value is what the camera saw in the last scan and nothing in the model takes an answer from the
  owner. A live heading moves the cone, not the wedge.
- **The side cards of `e-scan` differ from the mockup.** The mockup has "Scan interrupted"
  ("Quét bị gián đoạn"), "What happened" ("Chuyện gì đã xảy ra") and "Retry" ("Thử lại") beside a
  partial map. The build keeps the last saved map under a red banner with a button "Retry"
  ("Thử lại") and puts two cards beside it. "Scan interrupted" says "This scan made no new map.
  The map shown is the last saved one." ("Lần quét này không tạo được bản đồ mới. Bản đồ đang hiện là
  bản đã lưu gần nhất."). "What happened" shows the same lines as the result card of a finished
  build, and only when there is a count, a retry waiting or a note from a sweep. Left out, with
  the reason:
  - The camera in the banner ("Scan stopped: the Gate cam lost its connection while turning."): the
    failure is plain text (`BuildState::Failed`) and holds no sweep cause or camera, so the banner
    says "Scan stopped: the map could not be built. Try again in a moment."
  - "Kept 8 of 22 frames (partial map)" with its bar: the failure holds no frame count, and the map
    shown is the whole saved map, not a partial one.
  - The rows per camera ("turned 112°/180°, then lost its link", "are done", "are not scanned"):
    nothing records how far each camera got.
  - The "Retry" card and its consent: ADR-0078 section 4 dropped consent.
- **The toast has two lines.** The mockup writes one paragraph. The build puts "Kitchen cam set to
  indoor." ("Đã đặt Cam Bếp là trong nhà.") in bold on the first line and "Source changed to Owner
  (100%)." ("Nguồn đã đổi thành Chủ nhà (100%).") in grey on the second.
- **The legend of the empty map shows only the field of view.** No camera is drawn there, so the
  other signs would explain nothing.
- **The line round the ground is drawn only on the empty map.** On a built map it would read as a
  wall.
- **A built map has a faint brown tint on its ground.** It marks the blind spots the build found,
  the ground no camera sees.
- **Cones are cut at the edge of the map.** The mockup does the same, and M2D-03 in ADR-0078 says so
  since 2026-12-24. The first view fits the cameras and the named blind spots, not the
  cones. Zooming out shows the cones whole.
- **A blind spot without a name may lie outside the first view.** It then has no box on the map, but
  the side pane lists it. Once it has a name, the first view includes it.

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
