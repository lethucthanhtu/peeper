# ADR-0027: Detection area

- Status: accepted
- Date: 2026-12-03

## Context

The owner wants to see and edit which part of the picture a camera watches for motion alerts,
like the EZVIZ app does. EZVIZ and Imou expose a cell grid through their clouds; ONVIF has a
cell motion rule that many cameras either lack or ignore. A misread or half-written area would
silently stop alerts, so safety matters more than coverage. Research and the
verified/assumed split are in `docs/recon/detection-area.md`.

## Decision outcome

- **One neutral model.** `camdeck_core::area::DetectionArea` is a grid of up to 32 x 32
  cells with a zone kind. The `DetectionAreas` device trait has whole-area `get` and `set`;
  `ControlCaps.detection_area` advertises it and `detection_area_read_only` marks a
  read-only source.
- **Protocol 1.3.** The area travels as the `detectionArea` setting, reusing
  `settings.get`/`settings.set` instead of a new method. This is a minor version bump, and the
  testkit gets conformance check 17.
- **Fail-safe writes.** Bridges read the current area first, refuse a size change, write the
  whole area, read it back and restore the original on a mismatch. Parsers are strict. The
  host validates both directions.
- **ONVIF is read only.** `ModifyRules` would replace vendor rule parameters we do not model,
  and cameras may not use the ONVIF rule for their own alerts. A LAN tile prefers an editable
  cloud twin (matched by serial) and falls back to its own read-only area.
- **UI.** `src/detection_area.rs` is a pure state machine (overlay toggle, editor, save
  sequence). `ui/detection_area.rs` is its own layer: it paints the overlay through the tile's
  zoom UV mapping, and it holds the More menu section and the editor window. The section is
  shown only when the device offers the area. All text is in English and Vietnamese.

## Consequences

- Editing needs a cloud bridge; a LAN-only camera can only show its area.
- Only the motion zone is edited for now. `Human` exists in the model for cameras that report a
  separate human zone.
- The grid size, bit order and capability flags marked "assumed" in the recon note need a
  check on real cameras. If one is wrong, the strict parsers fail closed (the area is shown as
  unreadable) rather than writing a wrong area.
