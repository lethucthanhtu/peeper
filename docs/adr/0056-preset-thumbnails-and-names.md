# ADR-0056: PTZ preset preview thumbnails and editable names

- Status: accepted
- Date: 2026-12-07
- Relates to: ADR-0008 (TOML config), ADR-0027 (per-preset detection areas), ADR-0029 (preset schedules), ADR-0046 (local frame capture), ADR-0051 (E2E sync)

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
  - Writes are atomic (`<hash>.tmp` → `sync_all` → `rename`).
- **Lifecycle**:
  - **Capture on save**: when `Msg::PresetSaved` arrives and the tile is live, capture a thumbnail from the live frame immediately.
  - **Refresh on arrival (after settle)**: when a preset is recalled (`PtzCmd::Goto`, scheduled preset goto reached, or `PtzObserved(Preset)`), schedule a settle timer (`4 s` after goto so the pan/tilt motor finishes moving and the picture settles; `1.5 s` after `PtzObserved`, where the camera has already arrived). The capture is guarded by the camera's `ptz_moves` generation, `active_preset`, live tile state, and preset membership — any newer PTZ move, failed goto, or disconnect cancels the stale capture.
  - **Delete & prune**: deleting a preset removes its thumbnail file immediately; removing a camera deletes its `<camera-hash>` folder; `PresetsLoaded` prunes orphaned thumbnail files for presets no longer reported by the camera and lazily loads existing thumbnails for the camera's presets on a blocking worker (no startup disk I/O before first paint).
  - **In-memory GPU cache**: `PresetThumbCache` holds uploaded `egui::TextureHandle`s in an LRU cache capped at `8 MiB`, keyed by `(DeviceId, PresetId)` with a revision counter so refreshed thumbnails replace stale textures immediately.
  - **Sync**: preset thumbnails are local caches derived from the live video and are never synced (consistent with ADR-0051).

### 2. Preset names and vendor write-through

- **`camdeck-core::traits::Ptz`**: adds `rename_preset(&self, id: &PresetId, name: &str)` defaulting to `Error::NotSupported`. Existing `set_preset(name: Option<&str>)` and `remove_preset(id)` remain unchanged.
- **`camdeck-bridge/1`**:
  - Activates `ptz.presets.set` (`PresetSetParams { deviceId, presetId?, name? }` → `{ presetId }`) and `ptz.presets.remove` (`{ deviceId, presetId }` → `null`) in `BridgeDevice`.
  - Adds additive optional RPC `ptz.presets.rename` (`PresetRenameParams { deviceId, presetId, name }` → `null`). Bridges that do not implement it answer `-32010` (`NOT_SUPPORTED`) or `-32601` (`METHOD_NOT_FOUND`), both of which map to `Error::NotSupported` in the host.
- **Provider behaviour**:
  - **ONVIF (`camdeck-lan`)**: reads `<Name>` in `GetPresets` and sends `<tptz:PresetName>` on `SetPreset` (create). `rename_preset` intentionally returns `NotSupported`: ONVIF has no rename-only SOAP operation, and calling `SetPreset` with an existing `PresetToken` overwrites the preset's saved pan/tilt/zoom coordinates with the camera's current position.
  - **Imou (`camdeck-bridge-imou`)**: implements `ptz.presets.set` (`POST /openapi/setCollection` followed by `getCollection` lookup to resolve the new ID), `ptz.presets.rename` (`POST /openapi/modifyCollection` with `oldName` / `newName`), and `ptz.presets.remove` (`POST /openapi/deleteCollection` with `names: [name]`) in both the HTTP client (wiremock-tested, awaiting live check) and `FakeApi`.
  - **EZVIZ (`camdeck-bridge-ezviz`)**: wires `ptz.presets.set`, `ptz.presets.rename`, and `ptz.presets.remove` through `CloudApi`, `Accounts`, `FakeApi`, and RPC handlers. Static RE of `Client_DataCenter.dll` / `LibDataAccess.dll` recovered the legacy v1 endpoints `api/device/preset/{list,set,update,config}` (recorded in `docs/recon/ezviz-live-quality-light-presets.md`), but their live response envelope on modern accounts is unverified; `HttpApi` therefore continues returning `NotSupported` without making cloud calls until verified on a real account.
- **App fallback**: renaming a preset updates `Config.preset_names` immediately (optimistic local save) and dispatches `PtzCmd::RenamePreset` asynchronously. When the provider returns `NotSupported`, the local name stays in effect silently with no warning banner. When the provider succeeds, presets are re-fetched so the canonical vendor name is reflected.

### 3. Preset picker UI (`ui/ptz.rs`)

- The preset button on the video tile opens an anchored themed popup (`menu::anchored_wide`) displaying a **2-column thumbnail card grid** (falling back to 1 column on narrow viewports).
- Each card shows a 16:9 clipped thumbnail (or a calm placeholder with position chip when no thumbnail has been captured yet), an active selection indicator pairing the accent border with a check badge (never colour alone), a single-line truncated name with full-name tooltip, and compact Edit and Delete icon buttons (`28 × 28` minimum hit target).
- Clicking **Rename** switches the card's label into an inline `TextEdit` right inside the picker (`Enter` saves; `Esc` cancels the inline edit without closing the preset popup; a second `Esc` closes the popup). `Dialog::RenamePreset` remains supported for direct dialog callers.
- Full keyboard navigation (strict visual Tab order, double focus rings on thumbnail cards) and unique AccessKit labels for every card and action button.

## Alternatives considered

1. **Fetch preset images from vendor cloud (`sPicUrl` / `snapshot.get`)**: EZVIZ cloud preset image endpoints are unverified on live accounts, Imou's `getCollection` does not return thumbnail URLs, ONVIF has no preset image concept, and cloud snapshot calls burn monthly API quotas (Imou's 30k/month cap). Local decoded frames work identically for every brand with zero cloud calls.
2. **Use ONVIF `SetPreset(PresetToken, PresetName)` for rename**: rejected because ONVIF specifies that `SetPreset` updates the preset's stored PTZ coordinates to the camera's current position, which would silently corrupt a preset whenever the user renames it while viewing a different angle.
3. **Store thumbnails in SQLite or base64 in `config.toml`**: rejected by ADR-0008 / ADR-0011 (no SQLite, keep `config.toml` small and human-readable) and ADR-0051 (thumbnails must not bloat synced config).

## Consequences

- **Positive**: Every PTZ camera (ONVIF, Imou, EZVIZ, future bridges) gets visual preset previews with zero cloud dependency, bounded disk and GPU memory usage, and inline renaming that writes through to vendors that support safe in-place rename.
- **Trade-offs**: A preset created before this feature has no thumbnail until the user recalls it once (at which point it settles and captures automatically). Re-capturing on arrival assumes the camera finishes panning within the settle window (4 s); slower cameras will capture on the next visit or can be updated by saving at the position.
- **Live verification needed**: Imou `setCollection` / `modifyCollection` / `deleteCollection` wire shapes and ONVIF H8c `PresetName` retention are verified via unit and wiremock tests and await a live hardware check.
