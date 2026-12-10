# One map screen (design)

Owner question Q-37, approved 2026-12-10. Small UI-level change: no schema
change, no migration.

## Intent

Peeper had two map screens behind one sidebar entry: the 2D area sketch and the
site map, switched by a segmented control. Owners read the two names as the
same thing. Merge them into one screen called **Map** (vi **Bản đồ**).

## Goals

- One nav entry "Map" / "Bản đồ"; no second map entry anywhere.
- Before a Build map: the area sketch with its tools, plus a call to action
  "Build map from cameras" / "Dựng bản đồ từ camera".
- After a build: the site canvas with each area drawn as a named zone; areas
  stay editable (rename, new area, move a camera to another area; delete stays in
  Settings > Areas).
- Build map suggests areas from where cameras sit; the owner accepts or
  ignores; existing areas are never overwritten.
- Settings > Areas stays the list editor. Data files stay separate.

## Non-goals

- No change to the build flow (it is out of scope for this work).
- No new persisted data; suggestions are computed on the fly.

## Approaches

1. **Phase by state, one screen module (chosen).** The screen shows the sketch
   when there is no site file and the site canvas when there is one. The tab
   bar, `sitemap::Mode` and `SitemapMsg::SetMode` go away.
2. Keep both views and only rename the tabs. Rejected: still two maps.
3. Draw the sketch rectangles on top of the site canvas. Rejected: sketch
   rectangles are in a different, unit-less world and would lie about
   geometry.

## Design

- `ui/map/` holds the screen. `ui/map2d.rs` is split into `ui/map/sketch/*`
  (one responsibility per file); the site view keeps its files and is called
  from the same screen module.
- Zones: each area's zone is the padded bounding box of its cameras' site
  positions, painted translucent with the area name, focusable, with an
  AccessKit label. Areas with no placed camera are listed in the side panel.
- Suggestions after a build: cameras not in any area are clustered by
  distance (single linkage, about 8 m). Each cluster of two or more becomes a
  suggestion named after its first camera ("Near {camera}"). Accept sends the
  existing `AcceptAreaSuggestion`; Ignore hides it for this session.
- Wording: screen "Map"/"Bản đồ"; pre-build view "area sketch"/"bản phác
  thảo khu vực". The interim vi name "Bản đồ thực địa" is superseded.

## Left to the builder

Exact padding and threshold values, layout of the CTA banner, and test names.
