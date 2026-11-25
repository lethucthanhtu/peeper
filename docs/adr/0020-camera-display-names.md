# ADR-0020: One resolver for camera display names

- Status: accepted
- Date: 2026-11-25

## Context

Labels read `CameraView.name` directly and fell back to the device id when a camera was
not in the config. LAN cameras saved with their id or serial as the name, and cloud
devices whose vendor name was empty or the serial, showed ids or full serials in the tile
header, the slot picker, notifications, toasts, playback and file names.

## Decision outcome

- `crate::names::display_name` is the only way to turn a device into a label. Order:
  1. the user's alias (the config name);
  2. the vendor name; for a LAN camera the name of its cloud twin (same serial, tail match
     as in PTZ routing) comes before its own ONVIF name;
  3. the model and the last four characters of the serial (`CS-H8c ·4567`);
  4. the generic word "Camera".
- A candidate is skipped when it is empty, the device id, the vendor id, the serial or
  looks like a serial (one token of capitals and digits with at least five digits).
- The vendor names, models and serials live in `AppState.names` (`NameBook`). It is runtime
  only and never saved. The composition rebuilds it at most once a second and sends
  `Msg::NamesUpdated` only when it changed.
- `AppState::display_name` is used by the tile header, slot picker, camera list, More menu
  dialogs, Device sheet, notification centre and filters, toasts, playback, presets,
  bridges dialog (LAN twins), recording, snapshot and clip file names.

## Consequences

- A label can change once the bridges report their devices; the first frames may show the
  model or the generic word.
- The import dialog still lists serials, because it shows the imported Studio data.
