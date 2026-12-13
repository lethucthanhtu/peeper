# ADR-0070: One map screen

- Status: Accepted (owner, 2026-12-10). Decision 2 superseded 2026-12-13 by ADR-0078
- Date: 2026-12-10
- Amends: ADR-0060 (camera areas and the 2D area sketch), ADR-0064 (spatial site map)
- Builds on: ADR-0067 (placement cues), ADR-0069 (every camera on the site map)
- Design: [one map screen design](../superpowers/specs/2026-12-10-one-map-screen-design.md)

## Context

Peeper had two map screens behind one sidebar entry. A segmented control switched between
**Areas** (ADR-0060: named rectangles holding camera markers, in a layout with no unit) and
**Site map** (ADR-0064: a geometry map in metres, built by **Build map** from camera pictures,
with blind spots). The owner read the two names as the same thing, and the Vietnamese names
("Sơ đồ khu vực" and "Bản đồ khu vực") made it worse. An interim fix proposed "Bản đồ thực địa"
for the site map; it never shipped.

The two views also never met. A camera moved on the site map did not change its area, and the
areas were not visible on the real layout.

## Decision

1. **One screen, one sidebar entry.** English **Map**, Vietnamese **Bản đồ**. The view switch
   (the tab bar, `sitemap::Mode` and `SitemapMsg::SetMode`) is removed. No second map entry
   exists anywhere. The "Open 2D map" button in Settings > Areas becomes "Open map" ("Mở bản
   đồ"); Settings > Areas stays the list editor.
2. **The phase follows the data.** With no site file the screen shows the area sketch with all
   its ADR-0060 tools (New area, Auto-arrange, Manage areas, dragging cameras between areas,
   keyboard moves) and a call to action, "Build map from cameras" ("Dựng bản đồ từ camera").
   Starting a build reads pictures only: nothing leaves the computer and no camera moves. With a
   site file the screen shows the site canvas with the areas drawn on it. Before a build the
   wording is "area sketch" ("bản phác thảo khu vực").
3. **Areas stay editable on the site canvas.** Select a zone to rename the area (Esc or Close
   closes the zone bar); add a new area; move a camera to another area from the camera editor.
   Deleting an area stays in Settings > Areas. Areas with no placed camera are listed beside the
   map. Suggestions use only cameras the build linked: an unlinked camera sits in a placeholder
   row, so its distance to the others means nothing.
4. **Zones are computed from camera positions, not drawn from the sketch rectangles.** An area's
   zone is the padded bounding box of its cameras' site positions. The sketch rectangles live in
   a layout with no unit and would misstate geometry if drawn on a map in metres. Moving a camera
   on the map therefore reshapes its zone. The exact padding is an implementation constant.
5. **Area suggestions from positions.** After a build, cameras that are in no area and sit close
   together (single-linkage clustering, about 8 m) are suggested as an area named "Near {camera}".
   The owner accepts or ignores each one. Accept goes through the existing area-suggestion flow
   of ADR-0060; Ignore hides it for the session. Suggestions are computed on the fly and never
   persisted, and an existing area is never changed silently.
6. **Data stays separate.** Areas stay in the config `[[areas]]` and camera marker positions as
   before; the built map stays in its own site file. No schema change and no migration.
7. **Naming.** The screen is "Map" / "Bản đồ". The interim "Bản đồ thực địa" is superseded.

## Consequences

- One map concept for the owner; the sketch becomes the "before" state of the same screen
  instead of a rival map.
- The screen module is one place, `ui/map/`. The old 2D sketch module is split into one file per
  responsibility under it, and the site view is called from the same screen. Behaviour of the
  sketch tools does not change (ADR-0060 section 3 still describes them).
- A zone is a rough outline, not a surveyed boundary. An area whose cameras are all unplaced has
  no zone and appears only in the side list. Two areas whose cameras are interleaved can have
  overlapping zones.
- Ignored suggestions return after a restart, since nothing is stored. Suggestions need placed
  cameras, so they appear only after a build.
- Old config and site files open as they are. A newer Peeper's files open in an older build the
  way they did before.
- The build flow itself (ADR-0064, ADR-0067, ADR-0069) is unchanged.

## Alternatives considered

- **Keep both views and only rename the tabs.** Rejected: still two maps for the owner to tell
  apart.
- **Draw the sketch rectangles on the site canvas.** Rejected: they are in a unit-less layout
  and would lie about geometry.
- **Persist suggestions or ignored suggestions.** Rejected: new stored data for a hint that is
  cheap to recompute.
- **Rename the site map "Bản đồ thực địa" and keep the sketch as "Sơ đồ khu vực".** Rejected: it
  keeps two screens and two names for one idea.

## Superseded in part 2026-12-13: decision 2 (ADR-0078)

Decision 2 (the area sketch before a build) is superseded by [ADR-0078](0078-2d-map-automatic-calibration.md). The Map is one metric canvas from the start; before data it shows an empty state and scan progress, never a sketch. Areas stay as labelled zones. The other decisions stand. The text above is kept as the record.
