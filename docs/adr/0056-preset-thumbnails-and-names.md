# ADR-0056: PTZ preset preview thumbnails and editable names

- Status: accepted (amended 2026-12-13 by ADR-0078: a second picture source for the map, see the amendment at the end)
- Date: 2026-12-07
- Relates to: ADR-0008 (TOML config), ADR-0027 (per-preset detection areas), ADR-0029 (preset schedules), ADR-0046 (local frame capture), ADR-0051 (E2E sync), ADR-0059 (provider preset names are canonical)

## Context

Each PTZ camera can store named positions (presets). Until now, the preset picker on a camera tile (`ui/ptz.rs`) was a plain text dropdown:

1. Users had to remember what each position looked like from its label alone — unlike the EZVIZ app's visual preset list, where each preset shows a preview image and an editable name.
2. Renaming a preset opened a modal dialog and only wrote a local display override (`Config.preset_names`), never calling the bridge even when the vendor supports preset names (such as Imou's `modifyCollection` or bridges implementing `ptz.presets.set` / `ptz.presets.rename`).
3. `camdeck-bridge/1` already declared `ptz.presets.set` and `ptz.presets.remove` as reserved, and `BridgeDevice` did not wire them.

We want each PTZ preset to show a preview thumbnail captured from the live stream and an editable name right inside the preset picker, with vendor write-through where the protocol supports it safely and local fallback where it does not.

## Decision

### 1. Local preset thumbnail store (`<DataDir>\preset-thumbs\`)

Thumbnails are captured purely from the locally decoded live video stream via `TileHandle::frame_jpeg()` (the same local-frame rule as ADR-0046). No cloud API call or device snapshot request is required or made.

- **On-disk layout**: `<DataDir>\preset-thumbs\<camera-hash>\<preset-hash>.jpg`, where `<camera-hash>` and `<preset-hash>` are the first 16 hex characters of `SHA-256(device_id)` and `SHA-256(preset_id)` respectively. No device serial, IP address, or preset name appears in any directory or file name.
- **Size and encoding**:
  - Downscaled to fit `320 × 180` (aspect ratio preserved, never upscaled) using triangle filtering.
  - Encoded as JPEG at quality 80 (re-tried at quality 60 if over the per-file cap).
  - Hard caps: `128 KiB` per file (enforced on write and read), `256` files total, and `16 MiB` total disk usage across all cameras. Exceeding the count or byte budget evicts the oldest files by modification time and removes empty camera directories.
  - Writes are atomic (unique `<hash>.<n>.tmp` → `sync_all` → `rename`), so two captures never share a temp file.
  - Decoded pictures kept in memory for drawing are capped at `8 MiB` in total; the oldest are dropped first and reload from disk when shown again.
- **Lifecycle**:
  - **Capture on save**: when `Msg::PresetSaved` arrives and the tile is live, capture a thumbnail from the live frame immediately.
  - **Refresh on arrival (after settle)**: when a preset is recalled (`PtzCmd::Goto`, scheduled preset goto reached, or `PtzObserved(Preset)`), schedule a settle timer (`4 s` after goto so the pan/tilt motor finishes moving and the picture settles; `1.5 s` after `PtzObserved`, where the camera has already arrived). The capture is guarded by the camera's `ptz_moves` generation, `active_preset`, live tile state, and preset membership — any newer PTZ move, failed goto, or disconnect cancels the stale capture.
  - **Delete & prune**: deleting a preset removes its thumbnail file immediately; removing a camera deletes its `<camera-hash>` folder. Every disk operation of the store runs under one lock, and each capture takes a delete generation before it grabs the frame and checks it again at write time, so a capture still in flight when its preset or camera is deleted writes nothing (a deleted picture never comes back). `PresetsLoaded` prunes orphaned files only for a non-empty list: an empty list (a failed or route-uncertain read looks the same) never prunes, and files younger than two minutes survive a prune because the list may predate them. Pictures read back from disk reach the UI as `PresetThumbsRestored`, which never replaces a picture that is already shown, so older pixels cannot overwrite a newer capture.
  - **In-memory GPU cache**: `PresetThumbCache` holds uploaded `egui::TextureHandle`s in an LRU cache capped at `8 MiB`, keyed by `(DeviceId, PresetId)` with a revision counter so refreshed thumbnails replace stale textures immediately.
  - **Sync**: preset thumbnails are local caches derived from the live video and are never synced (consistent with ADR-0051).

### 2. Preset names and vendor write-through

- **`camdeck-core::traits::Ptz`**: adds `rename_preset(&self, id: &PresetId, name: &str)` defaulting to `Error::NotSupported`. Existing `set_preset(name: Option<&str>)` and `remove_preset(id)` remain unchanged.
- **`camdeck-bridge/1`**:
  - Activates `ptz.presets.set` (`PresetSetParams { deviceId, presetId?, name? }` → `{ presetId }`) and `ptz.presets.remove` (`{ deviceId, presetId }` → `null`) in `BridgeDevice`.
  - Adds the optional RPC `ptz.presets.rename` (`PresetRenameParams { deviceId, presetId, name }` → `null`). It is an additive method inside `camdeck-bridge/1` at the current protocol version 1.2: there is no version bump, and a host or bridge that does not know a method answers `-32601` (`METHOD_NOT_FOUND`) or `-32010` (`NOT_SUPPORTED`), both of which map to `Error::NotSupported` in the host. `ptz.presets.set` and `ptz.presets.remove` moved from reserved to optional in the same way.
- **Provider behaviour**:
  - **ONVIF (`camdeck-lan`)**: reads `<Name>` in `GetPresets` and sends `<tptz:PresetName>` on `SetPreset` (create). `rename_preset` intentionally returns `NotSupported`: ONVIF has no rename-only SOAP operation, and calling `SetPreset` with an existing `PresetToken` overwrites the preset's saved pan/tilt/zoom coordinates with the camera's current position.
  - **Imou (`camdeck-bridge-imou`)**: implements `ptz.presets.set` (`POST /openapi/setCollection`), `ptz.presets.rename` (`POST /openapi/modifyCollection` with `oldName` / `newName`), and `ptz.presets.remove` (`POST /openapi/deleteCollection` with `names: [name]`) in both the HTTP client (wiremock-tested, awaiting live check) and `FakeApi`. The cloud addresses points by name only, so the bridge never guesses: `set` refuses a name already in use and finds the new point by diffing `getCollection` before and after (zero or several new points is an error); `rename` and `remove` refuse, with the vendor error code `PRESET_AMBIGUOUS`, when the point's name is shared with another point (or the new name is already taken), and answer `DV1002` when the point is no longer in the list.
  - **EZVIZ (`camdeck-bridge-ezviz`)**: bridge plumbing exists (`CloudApi`, `Accounts`, `FakeApi`, RPC handlers, tested against the fake), but the real `HttpApi` returns `NotSupported` for set, rename and remove and makes no cloud call. Static RE recovered legacy list/write endpoints; modern cloud response shapes remain unverified. See ADR-0059 and `docs/recon/ezviz-preset-names.md`.
- **App fallback**: renaming a preset updates `Config.preset_names` immediately and dispatches `PtzCmd::RenamePreset` asynchronously. Provider-reported names are canonical and take precedence after refresh; the local name is used only when the provider has no name or a refresh fails. When rename is unsupported or fails, the UI explains that the name is saved only in Peeper. When the provider succeeds, presets are re-fetched so the canonical vendor name is reflected.

### 3. Preset picker UI (`ui/ptz.rs`)

- The preset button on the video tile opens an anchored themed popup (`menu::anchored_wide`) displaying a **2-column thumbnail card grid** (falling back to 1 column on narrow viewports).
- Each card shows a 16:9 clipped thumbnail (or a calm placeholder with position chip when no thumbnail has been captured yet), an active selection indicator pairing the accent border with a check badge (never colour alone), a single-line truncated name with full-name tooltip, and compact Edit and Delete icon buttons (`28 × 28` minimum hit target). The thumbnail button is the card's one control for going to the preset; the name under it is plain text with no focus stop.
- Clicking **Rename** switches the card's label into an inline `TextEdit` right inside the picker, labelled `Rename: <name>` for assistive technology, with Save and Cancel buttons (`Enter` saves; `Esc` or Cancel cancels the inline edit without closing the preset popup; a second `Esc` closes the popup). The picker no longer opens the rename modal. The `Msg::OpenRenamePreset` / `Dialog::RenamePreset` path is still handled by the state machine but nothing in the UI opens it.
- Full keyboard navigation (strict visual Tab order, double focus rings on thumbnail cards) and unique AccessKit labels for every card and action button.

## Alternatives considered

1. **Fetch preset images from vendor cloud (`sPicUrl` / `snapshot.get`)**: EZVIZ cloud preset image endpoints are unverified on live accounts, Imou's `getCollection` does not return thumbnail URLs, ONVIF has no preset image concept, and cloud snapshot calls burn monthly API quotas (Imou's 30k/month cap). Local decoded frames work identically for every brand with zero cloud calls.
2. **Use ONVIF `SetPreset(PresetToken, PresetName)` for rename**: rejected because ONVIF specifies that `SetPreset` updates the preset's stored PTZ coordinates to the camera's current position, which would silently corrupt a preset whenever the user renames it while viewing a different angle.
3. **Store thumbnails in SQLite or base64 in `config.toml`**: rejected by ADR-0008 / ADR-0011 (no SQLite, keep `config.toml` small and human-readable) and ADR-0051 (thumbnails must not bloat synced config).

## Consequences

- **Positive**: Every PTZ camera (ONVIF, Imou, EZVIZ, future bridges) gets visual preset previews with zero cloud dependency, bounded disk and GPU memory usage, and inline renaming that writes through to vendors that support safe in-place rename.
- **Trade-offs**: A preset created before this feature has no thumbnail until the user recalls it once (at which point it settles and captures automatically). Re-capturing on arrival assumes the camera finishes panning within the settle window (4 s); slower cameras will capture on the next visit or can be updated by saving at the position.
- **Live verification needed**: Imou write shapes and ONVIF H8c `PresetName` retention still await hardware checks. The EZVIZ cloud preset list is read-only and on by default (Q-13 answered 2026-12-08, verified live; ADR-0059). EZVIZ cloud preset writes (rename, goto, clear) stay behind `CAMDECK_EZVIZ_CLOUD_PRESETS`, off by default.

## Amendment 2026-12-13: picture source for the map (ADR-0078)

[ADR-0078](0078-2d-map-automatic-calibration.md) owner decision 2 adds one picture source for map calibration only. It applies from ADR-0078 slice S5, which ships it.

- Preset thumbnails keep the local-frame rule above: locally decoded frames only, never a device or cloud snapshot.
- The map may also read a notification picture that the toast path has already saved on this PC, once, when it is saved, with the camera known at alarm time. The map never fetches a picture from a vendor or cloud, never indexes the cache and never deletes a cached file.
- From such a picture the map keeps per-camera numbers only (yaw samples, picture counts, brightness per day-part). It stores no pixels and no thumbnails. People and vehicles are masked before registration.
- The details are in ADR-0078 section 9.
