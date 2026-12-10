# Untangle pass: the app state reducer (2026-12)

Scope: `src/camdeck-app/src/state.rs` (10,427 lines with its tests) and a file-size
ratchet for every `.rs` file. No behaviour changes. The public API of `camdeck_app::state`
did not change: every public type is re-exported from `state` under the same name.

## Problems found

1. **One god file.** `state.rs` held the message and effect enums, every view type, the
   `AppState` struct with 47 methods, about 30 free functions, and one `update` match of
   about 210 arms, 2,457 lines long. Two extra test files (`state_detect_tests.rs`,
   `state_settings_tests.rs`) and `state_rename.rs` were attached with `#[path]`.
2. **Tests in one block.** About 5,000 lines of reducer tests lived at the bottom of the
   same file, with no grouping by feature.
3. **No size limit.** Nothing stopped a file from growing. 82 files were already over
   800 lines.

## Decisions

### D1. A `state/` module tree, one module per feature

`state.rs` became `state/mod.rs` and was then cut by feature. Each feature module owns its
view types, its `AppState` methods, its helpers and the `update` arms of its messages.

| Module | Holds |
| --- | --- |
| `mod.rs` | `AppState`, `AppState::new` and `to_config`, the `update` router, `unrouted` |
| `msg.rs` | `Msg` |
| `effect.rs` | `Effect` |
| `shell.rs` | dialogs and banners |
| `prefs.rs` | `SettingsView` and the preference messages |
| `bridges.rs` | bridge on/off and account steps |
| `cameras.rs` | the camera list, list groups, import, linked twins |
| `live.rs` | grid, tiles, pages, fullscreen, stream quality |
| `ptz.rs` | PTZ moves, observed positions, failed moves |
| `recording.rs` | snapshots, recordings and their folders |
| `sync.rs` | the cloud sync flow |
| `app_update.rs` | app update check, download, install, skip |
| `audio.rs` | live audio and talk |
| `controls.rs` | quick controls, camera settings, detection areas, maintenance |
| `playback.rs` | playback days, segments, cloud clips, clip export |
| `alarms.rs` | alarms, the notification center, alarm pictures, toasts |
| `presets.rs` | presets, preset undo, preset thumbnails |
| `detection.rs` | detection settings and preset detection areas |
| `schedule.rs` | preset schedules |
| `areas.rs` | areas and area suggestions |
| `map.rs` | the site map |
| `rename.rs` | camera renaming (was `state_rename.rs`) |
| `tests/` | one test file per feature, shared builders in `tests/mod.rs` |

`app_update` is not called `update` because `crate::update` (the updater) already exists.

Options considered:

- *Split by kind* (types, methods, reducer). Rejected: a change to one feature would still
  touch three large files.
- *Sub-message enums* (`Msg::Sync(SyncMsg)`). Rejected for this pass: it changes the public
  `Msg` that the UI, wiring and MCP code build, and every caller would change.
- *Split by feature, keep `Msg` flat.* Chosen. Callers do not change.

### D2. `update` routes, feature reducers handle

`update` now only routes: each arm is `m @ (Msg::A(..) | Msg::B { .. }) => feature::reduce(state, m)`.
Each feature has `pub(super) fn reduce`, with the original arms moved over unchanged. A
message routed to the wrong reducer falls into `unrouted`, which fails debug builds and
logs in release builds. It never logs the message, because a message may carry a secret.

The arms moved verbatim, so arm order inside each reducer is the original order. Or-pattern
arms with a guard (`SyncStart`, `SyncSignIn`, `DownloadUpdate | InstallUpdate`) stay in one
module together with the unguarded arm that follows them, so match order is kept.

### D3. Visibility

Items used by more than one feature module are `pub(super)`. Public types keep `pub` and are
re-exported from `state`, so `crate::state::X` paths still work everywhere.

### D4. Tests moved with their feature

Every test moved unchanged into `state/tests/<feature>.rs`. The count of `state::` tests
before and after is the same (188), and the crate total is unchanged.

### D5. File-size ratchet

`scripts/check-file-size.ps1` runs in `scripts/check.ps1` and so in CI. A new `.rs` file
over 800 lines fails. A file in `scripts/file-size-baseline.txt` may not grow past its
baseline, and a stale entry fails too, so the baseline only goes down. `-Update` lowers or
drops entries and refuses to add new paths.

## Special cases removed

- The `#[path]` attributes that attached `state_detect_tests.rs`, `state_settings_tests.rs`
  and `state_rename.rs` to `state.rs`. They are plain child modules now.
- The one 2,457-line `update` match. Its arms now sit next to the types they change.

## Possible bugs (found while moving, since fixed)

These were seen while moving code. None was changed in that pass, because it changes no
behaviour. Each was fixed afterwards with a failing-first test.

1. `recheck_ready` (app_update) starts a background download without checking
   `dev_build`, while `update_checked` does check it (ADR-0039). Fixed in `54114362`.
2. `OpenMap` and `ToggleMap` (map) drop the open playback without `cancel_clip` and without
   `day_events.forget_deferred()`, unlike `ClosePlayback`. Fixed in `d826f261`.
3. `RemoveCamera` (cameras) drops that camera's playback without `cancel_clip`, and does
   not forget its `ptz_failures` or `preset_undo` entries. Fixed in `4fa70f9f`.
4. `AddCamera` with an id that already exists moves the camera to the end of the list and
   keeps its presets, chosen stream and preset thumbnails, which `EditCamera` forgets. Fixed in `82759065`.
5. `clip_effects` (playback) pushes its "failed" banner without the duplicate check of
   `push_banner`, so the same banner can stack. Fixed in `ea18215f`.
6. `AssignTile` (live) can empty the slot shown in fullscreen and stay in fullscreen.
   `RemoveCamera` leaves fullscreen when its slot empties. Fixed in `2189217e`.

## Duplication left in place

- Forgetting a camera's state was written out three times (remove, edit, replace by add). Those
  three now share `forget_connection`. The twin handling in `RemoveCamera` is different work
  (it hands area membership on) and stays.
- About 25 preference arms repeat "compare, set, `SaveConfig`". A helper would remove them,
  but it changes the shape of every arm, so it is left for a later pass.
- The banner duplicate check is written out five times instead of calling `push_banner`.

## Results

| File | Before | After |
| --- | --- | --- |
| `state.rs` | 10,427 | gone |
| `state/mod.rs` | — | 598 |
| largest `state/` code file (`msg.rs`) | — | 521 |
| `state/` code, 22 files | — | 5,930 |
| `state/tests/`, 19 files | — | 6,238 |
| largest test file (`tests/alarms.rs`) | — | 652 |
| `state_detect_tests.rs` | 949 | moved to `tests/detect.rs` |
| `state_settings_tests.rs` | — | moved unchanged to `tests/reload.rs` |
| `app.rs` | 989 | 989 |

Tests: 2,730 passed and 2 ignored in the crate's unit tests before and after; 188 of them
under `state::`. The file-size baseline went from 82 to 80 entries.
