# EZVIZ live quality, light and siren, PTZ preset names

Findings for three features that match the native EZVIZ app. Sources: static analysis of the installed EZVIZ Studio binaries (read in place, never run, copied or changed), pyezvizapi constants and client, and the camdeck code. Nothing here was sent to a real camera or cloud account; tests use wiremock and fakes.

Confidence tags: **PROVEN** means read in a binary or in our code and tests. **INFERRED** means reasoned from a library, a naming pattern or a second source, and needs an owner hardware test.

## 1. Live view resolution (Smooth / SD / HD / Ultra HD)

What the native app does:

- PROVEN: Studio names four quality slots (Fluency, Balance, High, VeryHigh) and drives the choice with a cloud call `api/camera/setVideoLevel`. The body format string in `LibDataAccess.dll` is `clientType=%d&sessionId=%s&cameraId=%s&deviceSerialNo=%s&channelNo=%d&videoLevel=%d`.
- PROVEN: the H8c ability XMLs report `MultipleStreamSupport=1` and `SubStreamSupport=1`, so it has a main and a sub stream and nothing else.
- INFERRED: the HTTP verb, the host, the numbering of `videoLevel` (0..3 is the likely order) and the `supportExt` gates. pyezvizapi has `supportExt` 660 (quality switching disabled) and 729 (auto video level); both are only candidate gates.

What camdeck does (PROVEN, tests in `camdeck-core`, `camdeck-config`, `camdeck-app`):

- `LiveQuality { Auto, Smooth, High }` in `camdeck-core::caps`. `stream(auto, has_sub)` maps Auto to the tile-size rule, Smooth to the sub stream (main if the camera has no sub) and High to the main stream.
- The choice is local per camera: `Config.live_quality` (omitted when empty, so old configs load unchanged; no config version bump), `Msg::SetLiveQuality`, cleanup when a camera is removed.
- `want_stream` in `ui/grid.rs` applies it after the tile-size rule. The runner is unchanged: it still opens on the main stream and upgrades in the background to the wanted sub stream (`Want`, `UPGRADE_TRIES`, `Ctrl::Switch`, `try_upgrade`). Choosing HD keeps the main stream; choosing Smooth makes the upgrade happen even in a large tile.
- UI: an Auto / Smooth / HD segmented row (`ui/live_quality.rs`) in the tile More menu, shown only when the camera capabilities list both a main and a sub stream.

Not done, on purpose: the cloud `setVideoLevel` write. Only two physical streams exist, so SD versus Smooth and HD versus Ultra HD would be the same stream, and the call's verb and numbering are unverified. If the owner wants the camera-side level to follow the app, it needs a hardware test first and a new bridge setting (MINOR protocol bump plus schema regen, see commit 06374ff for the pattern).

## 2. White light and siren

Already shipped before this work, so nothing new was needed. See [ezviz-quick-controls.md](ezviz-quick-controls.md).

- PROVEN (code and wiremock tests): alarm light is `SWITCH` row type `303`, written with PUT `/v3/devices/{serial}/{ch}/{enable}/{type}/switchStatus`, offered only with `supportExt` 113. Siren is PUT `/v3/devices/{serial}/0/sendAlarm` with `enable=2` (start) or `1` (stop), offered only with `supportExt` 7 or 214, with a confirm step and a 60 s auto-stop. Both are `QuickControl` entries (`AlarmLight`, `Siren`) shown in the More menu only when the device reports them.
- INFERRED, not implemented: siren sound mode (pyezvizapi `SoundMode`: soft 0, intense 1, silent 2), floodlight brightness and the intelligent fill light. Brightness would reuse the `NightVision_Model.luminance` keyValue path that `camdeck-bridge-ezviz/src/controls.rs` already writes for night vision, but which keyValue holds the white-light brightness on the H8c is unconfirmed.

## 3. PTZ preset names

- PROVEN: Studio's DataCenter has `api/device/preset/list`, `set`, `update` and `config`, and the CAS layer has `PtzPresetCtrl`. The request and response shapes were not recovered, so none of it is implemented.
- PROVEN (our code): names are stored locally per camera in `Config.preset_names` (`state.rs`), shown by `resolve_preset_name` in `ui/ptz.rs` (user name, else the camera's name, else "Position N"), and can be renamed, saved and deleted; covered by `preset_names_rename_save_delete_and_roundtrip_config`. On ONVIF the name is also sent as `PresetName` when a preset is saved (`camdeck-lan/src/onvif/soap.rs`), so a camera that keeps it shows it back. Existing presets keep working because the local name only overrides the display.
- PROVEN: ONVIF has no rename-only call; a rename must be a save over the same token.
- INFERRED: whether the H8c returns custom preset names over ONVIF, the maximum preset count, and the shape of the cloud preset calls (the Open Platform has similar endpoints that were not checked).
- Consequence: names are consistent inside camdeck. They are not synced to the EZVIZ app, because the cloud preset calls are unverified.

## Owner hardware test list

1. Open More on an H8c tile, pick Smooth then HD then Auto, and confirm the picture changes size and the tile does not flicker (the main stream still shows first).
2. Toggle the white light and the siren on a camera that has them; confirm both are hidden on a camera without them.
3. Save a preset with a name, reload the list, and check whether the camera returns the name (ONVIF `PresetName`).
4. Optional, to unlock cloud sync: capture the traffic of the native app for `setVideoLevel` and `api/device/preset/*` and compare with the guesses above.
