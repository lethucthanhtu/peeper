# ADR-0060: Camera areas and name-based grouping suggestions

- Status: accepted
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
