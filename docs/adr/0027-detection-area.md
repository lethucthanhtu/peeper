# ADR-0027: Detection area

- Status: accepted
- Date: 2026-12-03
- Updated: 2026-12-04 (wave 4 lane detect-area)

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

## 2026-12-04 Update (wave 4 detect-area)

**Problem:** "Show detection area" failed on the owner's H8c cameras. The bridge log showed
`unreadable cloud response (shape: {data:{area:string,height:int,width:int},resultCode:string,resultDes:string})`
with HTTP 200 and resultCode 200.

**Root cause (hypothesis):** The log records only key names and JSON types, not values. Two hypotheses remain:
1. The `area` field in the real reply might be a JSON-encoded string (double-encoded): `"\"4194303,0,..."` instead of a plain string `"4194303,0,..."`. Both appear as `string` in the log.
2. The actual mask values might exceed the grid width (e.g., a mask ≥ 2^22 for width=22), or the mask count might not equal `height=18`.
The parser already handles the wrapper shape (`data` with `resultCode`/`resultDes` siblings), as shown by the test `motion_area_is_found_in_every_plausible_shape` passing for that exact shape.

**Fix:** Made `parse_motion_area` more tolerant:
- The `area_masks` function now strips one layer of JSON string encoding if `area` starts and ends with quotes (handles the double-encoding hypothesis).
- The `area_holder` already searched recursively through wrappers (`data`, `result`, etc.).
- The strict grid validation (exactly `height` masks, each fitting in `width` bits) remains unchanged — this is a safety feature.

**Degradation path:** If the camera returns a reply that still cannot be parsed (wrong grid size, masks don't fit, etc.), the bridge logs the raw body shape (keys and types only) at warn level and returns a clear error: "unreadable motion area response (shape: ...)". The app shows "Couldn't read the detection area: vendor error" and the overlay stays off. The owner can then share the shape log to teach the parser the new shape.

**Owner test step to confirm root cause:** Run the feature with the bridge log at `info` level. If it still fails, the log will show the exact shape. If the parser accepts it but masks exceed width or count != height, that confirms hypothesis 2. If the area is a double-encoded string, that confirms hypothesis 1. No claim of "confirmed on H8c" is made without a log line proving it.
