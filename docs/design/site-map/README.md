# Site map: 2D/3D plan mockups (owner item 19)

Status: design mockups for discussion, 2026-12-06. No ADR yet and no production code. These come
before an ADR and an MVP: the owner picks the answers to the open questions below, then an ADR
fixes the model and the first build slice.

**The idea.** A house has several cameras. The user draws a top-down plan of the floor and yard,
places each camera on it, and manages the cameras from the map: where each one looks, what it
covers, where the blind spots are, and later, which camera to turn to look at a spot.

All files are self-contained (inline CSS and SVG, no network) and open straight from disk. They
use the shipped dark theme and Layout A shell (rail, sidebar, toolbar) from
[DESIGN.md](../../../DESIGN.md) and [ui-dna.md](../ui-dna.md). The site and cameras are fake: one
24 × 16 m plot with a house, a back garden, a shed, a driveway and seven generic cameras ("Gate
cam", "Garden cam", ...). There are no real names, IPs or serials.

| # | File | Screenshot | What it shows |
|---|---|---|---|
| 1 | [01-plan-editor.html](01-plan-editor.html) | [png](png/01-plan-editor.png) | Drawing and editing the plan |
| 2 | [02-camera-placement.html](02-camera-placement.html) | [png](png/02-camera-placement.png) | Placing and aiming cameras, with the inspector |
| 3 | [03-coverage.html](03-coverage.html) | [png](png/03-coverage.png), [ptz](png/03-coverage-ptz.png) | Coverage and blind spots, and cones per PTZ preset |
| 4 | [04-3d-view.html](04-3d-view.html) | [png](png/04-3d-view.png) | 3D concept of the same site |
| 5 | [05-data-flow.html](05-data-flow.html) | [png](png/05-data-flow.png) | Proposed data flow, and where PTZ coordination hooks in later |

States: `03-coverage.html#ptz` opens the Garden cam preset card (screenshot
[png/03-coverage-ptz.png](png/03-coverage-ptz.png)). `04-3d-view.html#tip=porch` shows the hover
tooltip. Toggles, "Show" buttons and the preset card work in the browser; nothing else does.

## The mockups

### 1. Plan editor ([01-plan-editor.html](01-plan-editor.html))

The moment shown: the user is drawing a new wall from the house corner towards the shed, and the
interior Living room wall is selected.

- **The plan is the hero.** It is drawn in metres on a 1 m grid with stronger lines every 5 m. The
  tools float over it as cards: a tool palette on the left (select, wall, room, door/window, yard
  and fence, obstacle, camera, measure, label, erase) and a properties card on the right.
- **The live wall** shows a "3.4 m" length chip, a dashed alignment guide, a snap ring and a "House
  corner" tag. A status bar shows the cursor position, Snap on, Grid 1 m, and the keys: Click places
  a corner, Shift keeps it straight, Enter finishes, Esc stops.
- **Properties card** for the selected wall: length, thickness, height, material, and "Blocks
  camera view". That switch says whether cones stop at this wall, so a hedge or a glass door can be
  marked as not blocking.
- **Sidebar.** Layers with show/hide (walls, rooms and areas, doors and windows, yard and fence,
  obstacles, cameras, labels). "Start from" offers Draw by hand, Trace over an image, and From a
  panorama scan, which is disabled and says why ("Later: needs a scan from a pan-tilt camera").
  The unplaced Nursery cam is listed too.
- **Toolbar.** An "Editing plan" chip, the level switch, undo/redo, zoom, and one primary button,
  "Save plan", next to Cancel. Editing is a mode with an explicit save, so a half-drawn plan never
  changes the coverage the user relies on.
- Cameras show as markers only. Their cones belong to the placement and coverage views, which
  keeps the editor quiet.

### 2. Camera placement and inspector ([02-camera-placement.html](02-camera-placement.html))

The moment shown: Nursery cam is being dragged from "Not on the map" onto the Living room, while
Garden cam is selected.

- **Drag to place.** The ghost marker shows a dashed drop cone that is already clipped by walls (it
  leaks through the hall door, which is the point). The chip says "Drop to place. Press Esc to
  cancel." Every drag has a non-drag twin: the "Place" button on the row puts the camera in the
  middle of the plan, and the inspector fields set position, heading, view angle and range by
  number.
- **Aim on the plan.** The selected camera gets three handles: rotate (with a "Heading 330°"
  readout), the two edges of the view angle, and a grip on the range arc. A thin ring around a PTZ
  marker shows its pan range, with ticks at each preset.
- **Inspector (right, 300 px).** Live thumbnail, position x/y, mount height, range, heading with a
  small dial, view angle with "From camera model: lens 2.8 mm, about 60°", Indoor/Outdoor, Show
  cone. For a PTZ camera: the preset list (current one marked) and the note "Moving the camera on
  the plan does not move the real camera."
- **Offline camera** (Side path cam): grey dashed cone and an "Offline" chip with an icon.
- Cones are computed by ray-casting against walls, doors and trees, not drawn by hand. Range that
  runs past the fence is dimmed, not cut off.

### 3. Coverage, blind spots and PTZ presets ([03-coverage.html](03-coverage.html))

The Coverage tab of the same page.

- **Coverage** is a three-step blue scale: seen by 1 camera, 2 cameras, 3 or more. The legend
  ("How to read this") gives the area of each step.
- **Blind spots** are an amber diagonal hatch, each with a "Not covered, N m²" chip, listed in the
  sidebar with a "Show" button that zooms to it. Hatch plus words, so it never relies on colour.
- **An offline camera's area** gets a dotted fill and the note "Covered only when Side path cam is
  online, 21 m²". It counts as not covered.
- **PTZ presets.** The current preset (Lawn) is a solid cone. The other presets (Shed, Patio, Back
  door) are dashed outlines with name pills. The `#ptz` state opens a card for Garden cam listing
  each preset with its heading and its coverage gain ("Shed +39 m²", "Back door: No gain").
- **Suggestion.** "Turn Garden cam to preset Shed to cover the shed corner. Adds about 39 m².
  Nothing moves until you start it." Preview is secondary. "Turn to Shed" is the one primary
  button, and it is an explicit start in the ADR-0046 sense.
- **Show on plan** toggles: cones, blind spots, count indoor rooms, use PTZ presets (which counts
  every preset as reachable coverage: yard 30% becomes 44%).
- All the numbers are computed from the same geometry as the drawing. They are low (yard 30%, 6
  blind spots) because the fake site really is thinly covered. That is fine for a mockup and shows
  what a sparse real home looks like.

### 4. 3D concept ([04-3d-view.html](04-3d-view.html))

The 3D tab: the same plan extruded. It is not a scan.

- A cut-away isometric view. Walls are 2.7 m high with the roof off, the shed is a solid block,
  trees are simple cones, and each camera is a frustum from its mount height.
- A "View controls" card: orbit, tilt and zoom buttons (so it works without a mouse), Reset view, Top
  view, Show wall height, Roof. A compass shows north.
- An info card says what this is: "3D here is your plan with height added. A real 3D scan from the
  cameras is a later step. Mount height is editable in the inspector."
- Rendering is planned as a CPU egui painter projection of the same `SitePlan`. There is no wgpu,
  so it stays inside the 125 MB budget. A real scanned 3D model (docs/research/3d-scan.md) would
  come from an out-of-process sidecar and be shown here as a backdrop.

### 5. Data flow ([05-data-flow.html](05-data-flow.html))

An archify diagram in four stages:

1. **Where the plan comes from:** the Editor (draw, place, aim), Trace over image (an image plus
   2-point scale), and later a Scan result (a 2D panorama from ADR-0046, or 3D from a sidecar).
2. **update and saved model:** every edit is a `Msg` into the existing `update(state, Msg) ->
   Vec<Effect>`. Two saved records: `SitePlan` (levels, walls, zones, scale) and `CameraPlacement`
   (pose, height, FOV, range per camera).
3. **Coverage worker:** ray-cast and grid coverage plus blind spots, run off the UI thread on a
   save or an edit. It reads online state from the Camera registry.
4. **What it shows, and future work:** the overlay and the 3D view (egui painter). Later, dashed:
   PTZ coordination (click a spot, then the nearest camera that can reach it is offered) and
   Suggestions ("turn Garden cam to Shed"). Both only propose moves. Any move is an explicit
   start under ADR-0046 (move budget, abort on manual input, park at home).

The PTZ hook is the "spot" edge: Coverage knows which camera and preset can see a plan point, so
click-to-point needs no new data, only a new consumer with the ADR-0046 safety gates.

## Open questions for the owner

Each question lists the options with a recommendation. The ADR will record the chosen answers.

**Q1. How does the plan get made?**
- A. Draw by hand: rectangles for rooms, lines for walls and fences, with a 1 m grid and snapping.
- B. Trace over an image: import a photo of a floor plan, a sketch or a satellite screenshot, set
  the scale by clicking two points with a known distance, then draw over it.
- C. Scan from the cameras: a 2D panorama (ADR-0046) or 3D reconstruction (3d-scan.md).
- **Recommendation: A + B for the MVP, C later.** Drawing and tracing are cheap, work offline,
  and give exact geometry. A PTZ camera has no baseline, so a scan gives a panorama, not a plan.
  3D reconstruction needs a GPU sidecar and a separate spike (3d-scan.md P0). A scan can become
  a trace backdrop later without changing the model.

**Q2. Is the 3D view read-only?**
- A. Read-only: a preview of the 2D plan. Heights are set in the inspector.
- B. Editable in 3D: drag cameras and walls in 3D space.
- **Recommendation: A.** 3D editing on a desktop is fiddly and hard to make accessible. Every edit
  stays in 2D, where it is precise and keyboard-friendly. It could even ship after the 2D editor.

**Q3. Where does a camera's view angle come from?**
- A. A lens hint from the camera model (for example "2.8 mm, about 60°") that the user can override.
- B. Always typed in by hand.
- C. Measured from the live image (calibration).
- **Recommendation: A, falling back to B.** Use a small table of known models. If the model is
  unknown, default to 90° and show a hint. C belongs with the scan work.

**Q4. What counts as covered?**
- Does an offline camera count? Recommendation: no. Show its area as "Covered only when ... is
  online" (as in mockup 3).
- Do indoor rooms count in the main percentage? Recommendation: yard and house are two separate
  numbers, with a "Count indoor rooms" toggle (default on, since many homes have indoor cameras).
- Do PTZ presets count? Recommendation: off by default ("what is covered now"), with a toggle that
  shows reachable coverage.
- Blind spot threshold: what is the smallest area worth a chip? Suggest 4 m².

**Q5. Several floors?**
- A. One plan per level, with a level switcher (as mocked: "Ground floor + yard", "First floor").
- B. Ground floor and yard only in the MVP.
- **Recommendation: A in the model from day one, B in the first UI slice.** Each camera keeps its
  level, so the Nursery cam is listed as "First floor, not on the map". Open detail: dragging a
  First floor camera onto the Ground floor plan should either switch the level or refuse the drop
  with a hint. Recommend switching the level.

**Q6. Can the map move cameras?**
- A. Never: the map is for planning and viewing only.
- B. Suggest, then the user starts it: a suggestion card or click-to-point offers a move, and
  nothing moves until the user presses the button (ADR-0046: explicit start, move budget, abort on
  manual input, park at home).
- C. Automatic: cameras turn to cover gaps by themselves.
- **Recommendation: A for the MVP, B as the next step, never C.** Editing the plan never moves a
  real camera (mockup 2 says this in the inspector).

**Q7. Cones past the fence?** A camera's range can reach past the property line (Garden cam
reaches about 6 m past the fence). Recommendation: dim it on the plan and leave it out of the
coverage numbers. This connects to the privacy masking in ADR-0046 §6, but the map does not record
anything.

**Q8. Sample data.** In the fake data, the Garden cam "Back door" preset (200°) points into the
house wall, so it shows "No gain". That is kept on purpose to show the "No gain" state. Say if a
more realistic sample is wanted.

## Design notes

- **Same shell, new rail item.** "Site map" is a rail destination between Notifications and
  Preset schedule. The toolbar holds the view switch (Plan, Coverage, 3D) and the level switch, and
  the sidebar lists cameras with their state.
- **Proposed plan tokens** (calm, near-black, low chroma): `--plan-yard #171B18`, `--plan-lawn
  #1B231D`, `--plan-floor #22252A`, `--plan-paving #1F2124`, `--plan-wall #C9C5BD`, `--plan-fence
  #7E8590`, `--plan-grid #23262A` (every 5 m `#2B2F34`). Cones use the accent at 14–18% fill.
  Blind spots use the warning colour as a hatch, never as a fill.
- **Status is never colour alone.** Offline has an icon and the word. Blind spots have a hatch and
  a chip. Presets show solid vs dashed lines plus a name. Coverage steps are labelled in the
  legend.
- **Every drag has a keyboard or field path**, the plan SVG has a text list of cameras, and icon
  buttons have tooltips and names.
- **Idle Rule.** Nothing animates on its own. Only 120 ms fades on hover and popovers.
- **Copy.** English here, because the fake names are English. Vietnamese strings come with the
  implementation, through the usual i18n.
- **Cones and coverage are computed** (ray-casting against walls and trees) by small throwaway
  scripts outside the repo. The geometry in the pictures is therefore real, and those numbers are
  what an MVP coverage pass would produce.

## How this was made

The shared spec, the integration, the reviews and this README were done in the main session. Each
mockup was built by its own subagent working from that spec: 01 plan editor, 02 camera placement,
03 coverage, 04 3D concept, and 05 data flow (archify). Screenshots are 1440 × 900, taken with
headless Chromium.
