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

## 3. PTZ preset names and thumbnails

- PROVEN (static RE of `E:\Applications\Ezviz Studio\hplugin\Client_DataCenter\Client_DataCenter.dll`, `LibDataAccess.dll`, and `EzvizStudio.exe`):
  - `LibDataAccess.dll` registers four legacy v1 cloud preset paths (`0x12ee4..0x12f34`), backed by four `DCBusiness_*` classes in `Client_DataCenter.dll`:
    - `DCBusiness_QueryPresetPoint` → `api/device/preset/list`: form params `sessionId=%s&channelNo=%d&subSerial=%s&clientType=%d&clientVersion=%s`
    - `DCBusiness_SetPresetPoint` → `api/device/preset/set`: form params `sessionId=%s&channelNo=%d&subSerial=%s&name=%s&clientType=%d&clientVersion=%s&filePath=%s` (with multipart `Filedata` `image/jpeg` upload in `LibDataAccess.dll` when `filePath` is supplied)
    - `DCBusiness_UpdatePresetPoint` → `api/device/preset/update`: form params `sessionId=%s&channelNo=%d&index=%d&name=%s&subSerial=%s&clientType=%d&clientVersion=%s&filePath=%s`
    - `DCBusiness_ClearPresetPoint` → `api/device/preset/config`: form params `sessionId=%s&channelNo=%d&subSerial=%s&index=%d&configPreset=%s&clientType=%d&clientVersion=%s` where `configPreset` is `GOTO_PRESET` or `CLE_PRESET`
  - `EzvizStudio.exe` (`CPresetGetingThread`, `CPTZControlFm`, `CPresetItem`) models each preset item as `(nIndex, nChannelNo, sDevSerial, sPresetName, sPicUrl)` with inline rename (`CPresetItem QLineEdit#LED_Name` in `DefaultSkin.dll`) and local fallback icon `presetDef.png`.
  - CAS also defines `PtzPresetCtrl` (`0x3460`), kept forbidden in `ezviz-cas`.
  - What remains unverified: the exact JSON array/field wrapper inside `api/device/preset/list`'s `resultCode` response and whether modern regional EZVIZ accounts (which `camdeck-bridge-ezviz` accesses over `/v3/...`) still accept these legacy `api/...` v1 endpoints. Because of that, `HttpApi` keeps cloud presets disabled by default (`NotSupported`, sending zero HTTP requests); list, rename, goto and clear are implemented behind the opt-in `CAMDECK_EZVIZ_CLOUD_PRESETS=1` gate until verified against a live account (see [`ezviz-preset-names.md`](ezviz-preset-names.md)), while `FakeApi` and the RPC layer wire `ptz.presets.{list,goto,set,rename,remove}`.
- PROVEN (our code): names are stored locally per camera in `Config.preset_names` (`state.rs`), shown by `resolve_preset_name` in `ui/ptz.rs` (provider name, else local name, else "Position N"), and edited inline in the preset thumbnail picker (`ui/ptz.rs`) or via `Dialog::RenamePreset`. When a bridge supports `ptz.presets.rename` (such as Imou's `modifyCollection`), the rename is written through asynchronously; when unsupported (ONVIF, EZVIZ cloud), the local name stays cached and the UI explains that it is local-only. A non-empty provider name takes precedence over the local cache. On ONVIF, `PresetName` is sent on `SetPreset` when creating a preset (`camdeck-lan/src/onvif/soap.rs`, verified in `tests/onvif_ptz.rs`). See [EZVIZ preset names](ezviz-preset-names.md) and [ADR-0059](../adr/0059-ezviz-preset-names.md).
- PROVEN: ONVIF has no rename-only call; calling `SetPreset` with an existing `PresetToken` overwrites the stored PTZ coordinates with the camera's current position, so `LanDevice::rename_preset` intentionally returns `NotSupported` to avoid corrupting preset angles.
- PROVEN (our code, ADR-0056): preset thumbnails are captured locally from the decoded live stream (`TileHandle::frame_jpeg()`) on save and after the camera settles on arrival, stored as bounded JPEGs under `<DataDir>\preset-thumbs\` with hashed names and zero cloud calls.
- INFERRED: whether the H8c returns custom preset names over ONVIF, the maximum preset count, and whether regional EZVIZ cloud accounts accept the legacy `api/device/preset/*` endpoints above.
- Consequence: preset thumbnails and inline names work uniformly across all brands inside CamDeck without cloud calls. EZVIZ cloud sync of preset names/pictures remains off until live-verified.

## Owner hardware test list

1. Open More on an H8c tile, pick Smooth then HD then Auto, and confirm the picture changes size and the tile does not flicker (the main stream still shows first).
2. Toggle the white light and the siren on a camera that has them; confirm both are hidden on a camera without them.
3. Save a preset with a name, reload the list, and check whether the camera returns the name (ONVIF `PresetName`).
4. Optional, to unlock cloud sync: capture the traffic of the native app for `setVideoLevel` and `api/device/preset/*` and compare with the guesses above.
