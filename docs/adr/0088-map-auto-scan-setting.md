# ADR-0088: The automatic scan of the 2D map has a switch in Settings

- Status: Accepted 2026-12-24 (owner decisions 1 to 3 below)
- Date: 2026-12-24
- Amends: [ADR-0078](0078-2d-map-automatic-calibration.md) section 4 ("There is no consent step and
  no setting"). There is still no consent step; there is a setting now. The other rules of section 4
  are unchanged.
- Builds on: [ADR-0046](0046-ptz-panorama-scan.md) (the scan, its stop and its return),
  [ADR-0064](0064-spatial-map-and-blind-spot-tracking.md) (story tracking)

## Context

ADR-0078 section 4 lets every PTZ camera that is due scan by itself while the Map is open, with no
setting. On 2026-12-24 the owner asked that every feature can be switched in Settings, starting with
this one, and that the data a feature collected is kept while the feature is off.

In the same round the owner decided that the camera area keeps its own background. That was already
true: the stage uses `bg_app`, while the toolbar, the rail and the camera list use `bg_panel`
(`src/camdeck-app/src/ui/mod.rs`). Nothing changes for it; this line records the choice.

## Decision

### Owner decisions (2026-12-24, final)

1. **The switch is on by default.** An update changes nothing for the user.
2. **Switching off during a scan the Map started stops that scan** and returns the camera to its
   first saved position. Scans the owner started by hand are not affected.
3. **Switching off story tracking still deletes the story data**, as
   [ADR-0078](0078-2d-map-automatic-calibration.md) section 6a says. "Keep the data" holds for this
   switch, not for that one.

### How it works

- **Config.** `[map] auto_scan`, a boolean, default `true` (`src/camdeck-config/src/model/map.rs`).
  The table is written only when it differs from the default.
- **Settings.** One row, "Auto-turn to scan", in Settings > Local detection
  (`src/camdeck-app/src/ui/settings_map.rs`).
- **The gate.** `auto_scan::start_due` starts nothing while the switch is off. It is the only place
  where the Map's own pass begins, so there is one check. Eco mode is checked there too: it holds
  the pass back, and the pass begins when Eco mode ends while the Map is still open.
- **Switching off during a pass** uses the existing Stop path (`sweep::cancel`):
  - The step in progress ends first. Then the camera goes to its first saved position, and the
    remaining cameras are not scanned. This also holds when the Map was closed and the last scan is
    still running.
  - A camera that has not moved yet stays where it is, and gets back the scan record it had before.
  - As after Stop, the map is then built from still pictures.
- **Going home after a crash is not gated.** A camera that a crash or an exit left turned away is
  still sent home once, after the Map opens and before the pass of that opening begins
  (`recovery::next`). This is a repair, not a scan. Once the pass has begun, a camera that could not
  turn before it waits for the next opening.
  - Eco mode does hold it back: no camera starts its way home while Eco mode is on.
  - With the setting on, the end of Eco mode sends it home if the Map is open and that pass has
    not begun.
  - With the setting off, the end of Eco mode by itself sends nothing home. The camera waits until
    the Map is opened again. On a Map that stays open and had no pass yet, a later `MapShown` also
    does it, for example when a camera comes back online or a build ends.
- **Scans the owner starts are not gated**, neither to begin nor to go on.
- **Switching on while the Map is open** begins the pass of that opening. If the pass has already
  begun once, nothing more starts until the Map is opened again.
- **Nothing collected is deleted.** The switch removes no scan record, map, still or panorama.
- **No general on/off framework.** This is one field and one row. A framework can be drawn from the
  code when a second switch of the same kind is built.

## Consequences

- The first saved position may not be where the camera pointed before the scan. Peeper cannot return
  a camera to a direction that is not saved.
- A camera whose scan is stopped by the switch is recorded as declined, as with Stop. It does not
  scan by itself again, even after the switch is turned back on. Cameras the pass had not
  reached yet get no record: once the switch is on again, they are due the next time the Map opens.
- The setting belongs to one PC. Sync does not carry it.
- The config schema version does not change. An older file has no `[map]` table and reads as on.
- S4 of ADR-0078 stays "built, not done": the scan was tested on synthetic pictures only. Until a
  real camera is measured, the switch is also the way to keep the Map from starting that scan.
- The switch covers only scans the Map starts by itself. A camera can still turn for another reason:
  a preset schedule, an MCP request, the return home after a crash, or its own auto-tracking.

## Alternatives considered

- **Let the running camera finish, then stop**, as when the Map is closed. Not chosen: a user who
  switches this off expects the camera to stop moving.
- **Off by default until a real camera is measured.** Not chosen (decision 1).
- **Put the field in `[ui]`.** Not chosen: that table takes its defaults from the type, which would
  make the switch off.
