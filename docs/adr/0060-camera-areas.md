# ADR-0060: Camera areas and name-based grouping suggestions

- Status: accepted (amended 2026-12-11 by ADR-0075: a camera may sit outside its area or on its wall on the sketch map; amended 2026-12-13 by ADR-0078: areas become labels on the map)
- Date: 2026-12-08
- Relates to: ADR-0008 (TOML config), ADR-0027 (per-preset detection areas), ADR-0041 (camera list groups), ADR-0051 (E2E sync)

## Context

Users with multiple cameras want to group cameras by physical area (for example grouping `Garden 1` and `Garden 2` into `Garden`). Previously Peeper only stored an unstructured `group: String` field on individual `[[camera]]` entries (`CameraConfig.group`), which had no stable area identifier, no explicit camera ordering inside an area, no handling of linked twin cameras (a LAN camera and its cloud bridge twin for the same physical device), and no dedicated management page.

A broader site-map feature (auto-detection and spatial placement) is deferred pending product scope decisions. We need the area data model, persistence, simple name-based suggestions, Settings UI, and a clean read-only state API so the camera list can group by area without coupling to config internals.

## Decision

### 1. Model and config persistence (`camdeck-config::areas`, `config.toml`)

- Introduce `Area { id: String, name: String, cameras: Vec<DeviceId> }` in `camdeck-config::areas`, persisted as `[[areas]]` on `Config`.
  - This is a location grouping of cameras and is intentionally distinct from `PresetArea` / `DetectionArea` (motion-detection grid masks, ADR-0027).
  - `id` is a stable unique identifier (minted as `area:<uuid-v4>` on creation).
  - `name` is cleaned (`clean_area_name`: control characters removed, interior whitespace collapsed, trimmed, capped at 64 Unicode scalar values, non-empty).
  - `cameras` is an ordered list of `DeviceId`s. Every camera belongs to at most one area.
- **Additive schema migration (no version bump)**: `Config.areas` uses `#[serde(default, skip_serializing_if = "Vec::is_empty", deserialize_with = "lenient_areas")]` under config schema `version = 1`.
  - Old v1 configs without `[[areas]]` (including those with legacy `camera.group` strings) load cleanly with `areas = []` and zero unknown-key warnings.
  - Keeping `version = 1` avoids forcing older Peeper builds or `layout.toml` (which shares `migrate::CURRENT`) into read-only mode on downgrade, matching `preset_schedules`, `preset_areas`, and `shortcuts.pinned`.
  - `lenient_areas` + `sanitize_areas` drop malformed entries individually, enforce unique area IDs and single-area membership per camera (first area in saved order wins), and log only the numeric entry index so device IDs / serials are never written to logs.
  - Legacy `camera.group` remains untouched until the sidebar camera list migrates from `state.group()` to `state.area_groups()`.

### 2. Linked twin cameras count as one camera (`AppState`)

- Area operations reuse `AppState::physical_camera_groups()`, which matches linked twins (such as an ONVIF LAN camera paired with its EZVIZ cloud twin) via unambiguous hardware serial matching (`wiring::group_by_serial`).
- `AppState::area_canonical` selects one canonical `DeviceId` per physical camera group, preferring a LAN (non-bridge) camera over its cloud bridge twin, then earliest list order.
- **Read-only projections on `AppState`** (consumed by both the Settings page and future sidebar camera list grouping):
  - `areas(&self) -> &[Area]` — raw persisted areas in saved order.
  - `canonical_cameras(&self) -> Vec<DeviceId>` — one canonical ID per configured physical camera.
  - `area_of(&self, id: &DeviceId) -> Option<&Area>` — resolves across linked twins; first area in saved order wins if twins previously diverged before serials arrived.
  - `area_groups(&self) -> Vec<AreaSummary>` — ordered `{ id, name, cameras }` summaries with linked twins collapsed to their canonical ID and each physical camera appearing in at most one area.
  - `unassigned_cameras(&self) -> Vec<DeviceId>` — configured canonical cameras not in any area, in list order.
  - `area_suggestions(&self) -> Vec<AreaSuggestion>` — pure suggestions over `unassigned_cameras()`.
- **Mutations (`Msg::CreateArea`, `RenameArea`, `DeleteArea`, `AssignCameraToArea`, `ReorderCameraInArea`, `AcceptAreaSuggestion`)**:
  - Assigning or unassigning any twin removes all members of its physical camera group from all areas and stores the canonical `DeviceId` once.
  - Mutations canonicalize known twin entries in `state.settings.areas` while preserving unknown `DeviceId`s (for example a cloud camera whose bridge has not yet connected) so offline bridges do not lose area assignments.
  - `Msg::RemoveCamera(id)` hands `id`'s area membership to its surviving canonical linked twin if one remains configured (keeping the physical camera in the same area and position), or removes `id` when no surviving twin exists.

### 3. Name-based area suggestions (`suggest_areas`)

- Pure, deterministic function `suggest_areas(cameras: &[CameraNameInput], existing_areas: &[Area]) -> Vec<AreaSuggestion>` with no I/O, no network scanning, and no image comparison.
- Tokenizes Unicode alphanumeric words (preserving Vietnamese diacritics such as `"Sân vườn"` and `"Cổng trước"`), splits attached trailing digits from alphabetic stems (`"Garden1"` -> `["Garden", "1"]`, while leaving model codes like `"H8c"` intact), and trims leading/trailing generic camera/vendor terms (`cam`, `camera`, `ipc`, `ch`, `ezviz`, `imou`, `hikvision`, `dahua`, `onvif`, etc.).
- Greedily claims groups of ≥2 unassigned cameras by **longest shared valid word prefix** first, so `"Front Yard 1"` + `"Front Yard 2"` and `"Front Porch 1"` + `"Front Porch 2"` become two specific suggestions rather than one generic `"Front"` suggestion.
- Rejects purely numeric, single-letter, or generic-only prefixes, and skips names colliding case-insensitively with existing areas.
- Users explicitly click **Accept** (creates the area and assigns its cameras in one save) or **Ignore** (dismisses for the session).

### 4. Settings > Areas page (`ui/area_settings.rs`)

- Added `SettingsSection::Areas` right after `Accounts & bridges` in `SettingsSection::ALL` with a dedicated vector icon (`Icon::Areas`).
- Built strictly with UI DNA tokens (`theme::palette()`, `settings_group`, `settings_divider`, `icons::button`, `add_button`, `static_chip`) with zero colour literals outside `theme.rs`, supporting Dark, Light, and all accent presets.
- Interaction and accessibility:
  - **Create**: labelled text input + Primary **Create** button; Enter creates; inline assertive validation error for duplicate names; disabled Primary renders neutral with a tooltip explaining why.
  - **Suggestions**: shown only when active suggestions exist; each row has unique AccessKit names (`Accept suggestion: <name>`, `Ignore suggestion: <name>`).
  - **Per-area cards**: area name + camera count chip + **Assign cameras**, **Rename**, and **Delete** controls in visual == Tab order.
  - **Inline rename**: swaps header to a labelled text input + **Cancel** + **Save**; Enter saves; Esc cancels without closing Settings and returns focus to **Rename**.
  - **Inline delete confirmation**: polite live prompt inside the card with **Cancel** focused first (safe default for Enter) and **Delete** (`DangerSolid`); Esc cancels without closing Settings and returns focus to **Delete**. Never opens a nested modal.
  - **Ordered camera rows**: Move up / Move down / Remove icon buttons (`≥ 28 × 28` hit targets, unique AccessKit names naming both camera and area).
  - **Inline camera assignment tray**: adds unassigned cameras or moves cameras from another area (explicitly noting `"In <other area>"` so reassignment is never surprising); Esc closes the tray without closing Settings and returns focus to **Assign cameras**.
  - **Focus restoration after row removal**: accepting or ignoring a suggestion moves focus to the next remaining suggestion (or the new area's **Assign cameras** / **New area** input), removing a camera moves focus to the next remaining camera's Remove button (or **Assign cameras** when empty), and adding a camera in the assign tray moves focus to the next candidate (or **Done** when none remain).

### 5. Camera sidebar grouping and coexistence with legacy groups (`ui/shell.rs`)

- **Precedence rule**:
  - When at least one area is defined (`!state.areas().is_empty()`), the camera sidebar in **both List view and Card view** groups cameras by area using `state.area_groups()` and `state.unassigned_cameras()`.
  - Unassigned visible cameras appear first under no header, followed by each area in saved order with its visible cameras in saved area order (omitting areas with zero matching visible cameras under the active provider filter or search query).
  - Folded state (`ListState::collapsed`) is keyed by `area.id`, so renaming an area preserves whether it is folded or open. Searching expands matching areas automatically and shows only matching counts.
  - Right-clicking a camera row or card (or pressing `Shift+F10` when focused) opens the **Move to area** context menu listing each area (with a check mark and `MenuItemCheckBox` toggled state on the camera's current area) and **Remove from area** when assigned, dispatching `Msg::AssignCameraToArea`.
- **Backwards-compatible coexistence**:
  - When no areas exist (`state.areas().is_empty()`), legacy per-camera `camera.group` grouping (`state.group()` / `state.group_names()` and **Set group…** / `Dialog::CameraGroup`) stays active unchanged.
  - Legacy `camera.group` strings are never deleted when areas are created; if a user removes all areas, legacy groups resume non-destructively. This lets existing users keep their sidebar organization until they adopt **Settings > Areas**.

## Alternatives considered

1. **Reuse `CameraConfig.group` directly**: rejected because `camera.group` has no stable area ID (renaming requires mutating every camera), cannot represent empty areas or explicit camera order, and does not survive canonical twin merging cleanly.
2. **Bump `migrate::CURRENT` from 1 to 2**: rejected because `Layout` shares `migrate::CURRENT` and bumping it would make `config.toml` / `layout.toml` read-only on older Peeper builds, whereas an additive optional `[[areas]]` table is fully backwards-compatible.
3. **Auto-detect areas via LAN discovery, mDNS, or image similarity**: deferred until product scope for the site map (Q-12) is decided by the owner.
4. **Confirm area deletion in a nested modal dialog**: rejected in favour of the UI DNA §3.7 inline confirmation pattern used by Shortcuts Reset All and MCP Regenerate Token.

## Consequences

- **Positive**: Users can organize cameras into ordered areas immediately with optional zero-cost suggestions from camera names, linked twins never double-count, and `AppState` exposes a clean read-only seam ready for the sidebar camera list.
- **Trade-offs**: Ignored suggestions are dismissed per Settings session (reopening Settings re-evaluates unassigned camera names rather than persisting a separate ignore list in `config.toml`). Legacy `camera.group` remains as a fallback only while no areas exist; once any area is defined, the sidebar displays areas instead of legacy groups.

---

## Addendum (2026-12-08): 2D area sketch map and multi-signal local auto-grouping (Q-12)

### Scope decision (owner Q-12)

The owner confirmed that a **2D sketch map** is sufficient for now and **3D visualization / 3D scanning is explicitly out of scope** for this phase. The accepted user workflow is: Peeper automatically proposes camera groups from local signals and lays them out on a calm 2D sketch map; the user accepts or ignores suggestions, renames areas inline (e.g. `"Garden"` = `camA`, `camB`), and drags or resizes to adjust mistakes.

### 1. Multi-signal local auto-grouping (`suggest_areas_from_signals`)

Area suggestions remain pure, deterministic, local-only heuristics with **zero cloud calls** and **zero image comparison** (visual scene similarity / camera overlap analysis is explicitly deferred as a future option). Suggestions are **never applied silently**: every suggestion requires explicit **Accept** or **Ignore** in **Settings > Areas** or on the 2D sketch map strip, and displays the local signal that produced it (`SuggestionReason`).

Unassigned canonical cameras (with linked LAN + cloud twins collapsed so signals from either twin apply to the physical camera) are greedily grouped in four priority passes, claiming each camera at most once and requiring at least two cameras per suggestion:

1. **Saved legacy group (`SuggestionReason::LegacyGroup`)**: ≥2 unassigned cameras sharing a non-empty legacy `[[camera]] group` label (case-insensitive).
2. **Camera name prefix (`SuggestionReason::CameraName`)**: ADR-0060 longest shared valid place-word prefix (e.g. `"Garden 1"` + `"Garden 2"` → `"Garden"`), with Vietnamese diacritic support and generic camera/vendor words stripped.
3. **Same private local network (`SuggestionReason::LocalNetwork`)**: ≥2 remaining unassigned cameras sharing the same private/link-local LAN subnet (RFC 1918 / link-local IPv4 `/24`, ULA / link-local IPv6 `/64`; excluding loopback, public IPs, hostnames, and RFC 5737 test ranges). The raw subnet/IP is used only as an opaque bucket key and is **never shown in UI or logs**; the suggested name is `"Local network"` (disambiguated as `"Local network 2"`, … if needed).
4. **Same cloud account / home (`SuggestionReason::SharedAccount`)**: ≥2 remaining unassigned cameras on the same configured bridge account. When a bridge has one account, the suggested name uses a friendly provider label (e.g. `"EZVIZ home"`). When a bridge has **multiple accounts**, cameras are matched per account via local `credential_refs` / `username` and grouped separately under neutral numbered labels (e.g. `"EZVIZ account 1"`, `"EZVIZ account 2"`) so cameras from different accounts are never merged; cameras whose owning account cannot be determined unambiguously are skipped. Email addresses and raw account IDs are **never shown in suggested names**.

### 2. Config schema v2 and 2D sketch map persistence (`camdeck-config`)

- **Schema version bump (`migrate::CURRENT = 2`)**: `migrate::migrate` runs the minimal, sequential `migrate_v1_to_v2` step on `version = 1` config and layout files, updating `version` to `2` while preserving every existing v1 field (`[[camera]]`, `[[areas]]`, `pages`, etc.) losslessly with zero unknown-key warnings (and leaving the chain clean for future `v2 -> v3` steps such as sync).
  - **Downgrade / older-version behaviour**: if an older Peeper build (supporting only schema v1) opens a v2 `config.toml` or `layout.toml`, it follows the existing `MigrateError::Newer` contract from `store.rs`: it detects `version = 2 > 1`, parses known fields best-effort so cameras and existing settings still load, logs a warning, and opens the file **read-only** (`SaveError::ReadOnly`), refusing to overwrite or corrupt it. Likewise, this build opens `version > 2` files read-only.
- **Persisted 2D map coordinates** (in resolution-independent logical world units `1000 × 650`):
  - `Area.map_rect: Option<MapRect>` (`{ x, y, w, h }`, omitted when absent) stores an area's custom position and size.
  - `Config.map_cameras: BTreeMap<String, MapPoint>` (`device_id -> { x, y }`, omitted when empty, deserialized via `lenient_map_cameras` logging only numeric entry indices) stores custom camera marker positions.
  - Non-finite values (`NaN`, `inf`) are dropped on load and coordinates are clamped inside canvas bounds and minimum area dimensions (`160 × 112`).
- **Deterministic auto-layout (`compute_map_layout`)**: Any area without `map_rect` is placed on an even, non-overlapping grid inside the logical canvas (reserving a bottom `"Unassigned"` band when auto-placed unassigned cameras exist). Any camera without a saved `MapPoint` is deterministically placed on an even sub-grid inside its area below the title header, or evenly along the unassigned band. Identical inputs always yield identical positions across runs and window sizes.
- **Twin and mutation invariants**:
  - Moving an area (`Msg::MoveArea`) shifts saved member camera markers by the same delta and clamps them inside the area.
  - Resizing an area (`Msg::ResizeArea`) clamps saved member camera markers inside the new bounds.
  - Dragging a camera (`Msg::MoveCameraOnMap`) atomically updates both its saved `MapPoint` (clamped strictly inside its target area when assigned) and its area membership (`Some(area_id)` when dropped inside an area, `None` when dropped outside all areas). Keyboard arrow moves inside an area stop cleanly at the area edge and never silently unassign the camera.
  - Removing a camera (`Msg::RemoveCamera`) hands its saved `map_cameras` entry to any surviving linked twin.
  - Reassigning a camera via Settings/sidebar or deleting its area clears its stale `map_cameras` entry so it auto-places cleanly in its new region or the unassigned band.

### 3. 2D sketch map view (`ui/map2d.rs`)

- **Where it lives**: Opens in the main window's central pane (hiding live grid tiles while open, like Playback) and is reachable from both the **sidebar areas section** (**Area map** button shown when areas exist) and **Settings > Areas** (**Open 2D map** button). Clicking the **Grid** rail button, **Back to grid**, or pressing `Esc` (when no drag or inline edit is active) returns to the camera grid.
- **Visual design & accessibility**: Follows `docs/design/ui-dna.md` and `DESIGN.md` with palette tokens only (three-surface elevation `bg_panel` canvas → `bg_card` area regions → `bg_raised` camera markers; `accent_soft` + 2 px `accent` highlight for drop targets and focus; Not-Colour-Alone camera status indicators; zero idle repaints). Supports Dark, Light, and all 8 accent presets.
- **Pointer and full keyboard parity**:
  - Click a camera marker (or press `Enter` / `Space` when focused) to close the map, place the camera if unplaced, and open it in focus view (`Msg::OpenCameraFromMap`).
  - Drag a camera marker to move it within or across areas, or focus it and use `Arrow` keys (`Shift+Arrow` fine step, `Ctrl+Arrow` coarse jump across areas; arrow moves lock focus so arrows never jump focus away, and stop at the current area edge instead of silently unassigning).
  - Drag an area header to move the area, drag the bottom-right corner handle to resize it, or focus the area and use `Arrow` keys to move and `Shift+Arrow` to resize (or focus the `Role::Button` resize handle and use `Arrow` keys, or `Enter`/`Space`/AccessKit `Click` to step-expand).
  - Rename an area inline via its **Edit** button, double-clicking the area header, AccessKit `Click`, or pressing `Enter`, `Space`, or `F2` while focused (`Enter` saves, `Esc` cancels without closing the map; validation errors appear in an assertive live label strip below the canvas where markers cannot cover it).
  - Pressing `Esc` while idle or clicking **Back to grid** closes the map and returns keyboard focus to the sidebar **Area map** button when the sidebar is open (or to the visible sidebar toggle button in the rail when collapsed, never leaving a stale focus flag behind).
  - Every area header (`Role::Button`), resize handle (`Role::Button` with keyboard/drag description and `Enter`/`Space`/`Click` resize action, chosen over 1D `Role::Splitter` for reliable Windows UIA exposure of a 2D corner grip), and camera marker (`Role::Button`) exposes unique AccessKit names and descriptions, paired with an always-mounted polite `Role::Status` live region that re-announces repeated identical moves and clears after announcement.

### Future options (out of scope here)

- **Visual / image similarity grouping**: Optional local frame comparison to suggest cameras watching overlapping scenes.
- **3D view / wall & FOV coverage editor**: Deferred per owner Q-12 (earlier design mockups remain in `docs/design/site-map/`).

## Addendum 2026-12-10: one map screen

The area sketch described here is no longer its own screen. ADR-0070 merges it with the site map into one screen called Map: the sketch is what Map shows before a map is built, and after a build the areas are drawn as zones on the site map. The areas, their file format and the sketch tools stay as decided here. The sidebar **Area map** button and the **Open 2D map** button in Settings are now **Map** and **Open map**.

## Amendment 2026-12-13: areas become labels (ADR-0078)

[ADR-0078](0078-2d-map-automatic-calibration.md) retires the area sketch from the Map screen. The text above is kept as the record.

- Areas stay: `id`, `name` and `cameras` in `[[areas]]`, the Settings > Areas page, name-based suggestions and Ignore are unchanged.
- On the Map, areas are named zones: their names are drawn as labels on the one metric canvas and in a zone strip above it. There is no sketch view before a build.
- The sketch fields `map_rect` and `map_cameras` stay readable but new code never writes them. They are used only as a weak inside/outside prior, never as metres, placement or scale.
- Dragging and resizing on the sketch and `Msg::ResetMapLayout` leave the Map screen. An owner edit of a camera position goes to the site data, not to `map_cameras`.
- No config version bump and no migration (ADR-0078 section 1a).
