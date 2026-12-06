# Action registry and keyboard shortcuts

Status: accepted, 2026-12-06. Owner backlog 5.2.1.

## Goal

One list of the things a user can do in the main window ("actions"). Keyboard shortcuts use it
now. Gamepad remapping, a command palette (in place of the dead title-bar search) and pinned
hover actions will use the same list later. This spec covers the registry, the keyboard
dispatcher and the Settings > Shortcuts page. The later features are out of scope, but the
registry must not need reshaping for them.

## Action model

`src/camdeck-app/src/actions/`:

- `mod.rs` holds `ActionId` (a closed enum) and its spec table. Each action has:
  - `id()`: a stable string such as `camera.snapshot`. It is saved in `config.toml` and must never change.
  - `label()`: an i18n `Key` (en and vi).
  - `category()`: View, Camera, Layout, PTZ or App. The Settings page groups by it, and so will the palette.
  - `defaults()`: zero or more default chords.
  - `needs()`: what must be true for the action to do anything:
    - `Needs::Nothing`;
    - `Needs::Camera`: a focused camera, meaning the fullscreen tile, else the selected tile on this page;
    - `Needs::Ptz`: a focused camera with PTZ arrows.

    The palette will grey out unavailable actions. The dispatcher simply does nothing for them.
  - `trigger()`: `Press` (fire once on key down) or `Hold` (active while the chord is down: talk and PTZ).
- `chord.rs` holds `Chord { ctrl, shift, alt, key }`, formatted and parsed as `Ctrl+Shift+S`. Key names
  are `egui::Key::name()`, so `Comma`, `Period`, `1` and `ArrowUp` round-trip.
- `keymap.rs` holds `Keymap`, which is the defaults plus the user's overrides. It provides:
  - `from_config` and `to_config`;
  - `chords(id)`;
  - `action_for(chord)`;
  - `bind`, `unbind`, `reset` and `reset_all`;
  - `conflict(chord, except)`;
  - `is_reserved(chord)`.
- `dispatch.rs` holds `run(id, &View) -> Out`, the pure mapping from an action to `Msg`s and UI changes, and
  `frame(ctx, state, keys, selected) -> Vec<Msg>`, which reads egui input each frame. `KeyState`
  caches the keymap and reports the camera a held talk chord points at (`keys.talk`).

The handlers are existing code paths. Fullscreen, snapshot, mute and layout call the gamepad's
`ui::pad::action`. Record sends `Msg::ToggleRecord`, Eco sends `Msg::SetEco`, Settings sends
`Msg::OpenSettings`. Talk does not send `Msg::TalkHold` itself: `frame` reports the held
camera in `keys.talk`, and `ui::mod` feeds it into the same held-talk value the tile's mic button
uses, so `talk::hold_msg` stays the only place that starts and stops talking. PTZ stays in `ui::ptz`, which reads its held
directions from the keymap instead of hard-coded keys. Ctrl+E and Ctrl+K stay in
`ui::shell::shortcuts`, which now looks up their chords in the keymap.

## Actions and default keys

| id | Default | Notes |
|---|---|---|
| `view.fullscreen` | `F` | Toggles fullscreen of the focused camera. `Esc` stays the fixed exit. |
| `view.focus_next` / `view.focus_prev` | `.` / `,` | Moves the focus to the next or previous camera on the page, wrapping. In fullscreen, the fullscreen moves too. `[` and `]` are avoided because Unikey Telex uses them. |
| `view.search` | `Ctrl+K` | Opens the camera list with the cursor in its search (ADR-0041). |
| `view.notifications` | `N` | Opens or closes the notification centre, like the bell. Clicking the startup summary toast runs it through the toast launch string `peeper:action:view.notifications` and only opens the centre. |
| `layout.1` / `.4` / `.9` / `.16` | `1` `2` `3` `4` | Sets the grid size. |
| `camera.snapshot` | `S` | |
| `camera.record` | `R` | |
| `camera.mute` | `M` | Turns the focused camera's sound on or off. |
| `camera.talk` | unbound | Hold to talk. Push-to-talk on the tile already exists. |
| `ptz.up` / `down` / `left` / `right` | arrow keys | Held. Same target as today: the hovered or selected PTZ tile. |
| `ptz.zoom_in` / `ptz.zoom_out` | `+` or `=` / `-` | Held. |
| `app.eco` | `Ctrl+E` | Same as today (ADR-0041). |
| `app.settings` | `Ctrl+,` | |

Plain letters and digits are safe: nothing in the main window takes them, and the dispatcher stays
quiet while a text field has the keyboard.

## Reserved chords

The following chords cannot be bound. Trying shows "reserved" inline.

- Owned by egui or by the app: `Escape`, `Tab`, `Shift+Tab`, `Enter`, `Space`, `F3` (debug overlay), `Shift+F10`
  (context menu).
- Owned by Windows: `F10`, `Alt+F4`, and editing keys `Ctrl+C`, `Ctrl+V`, `Ctrl+X`, `Ctrl+A`, `Ctrl+Z`, `Ctrl+Y`.

Keys that Windows takes before the app (for example the Win key and `Alt+Tab`) never reach egui,
so they can't be captured.

## Dispatcher rules

Shortcuts fire only when all of these hold:
- `!ctx.egui_wants_keyboard_input()` (no text field has focus);
- no dialog is open;
- no popup or menu is open;
- no playback is open;
- no picture lightbox is open.

This is the same gate `ui::playback` uses. The Settings page captures keys inside its own
dialog, so the dispatcher never sees a key being bound.

Matching:
- A press fires on a non-repeat key-down event whose modifiers match exactly (`Modifiers::matches_exact`), so `S` and
  `Shift+S` are different chords.
- The event is consumed.
- A hold action is active while its key is down and the modifiers match.
- When the gate closes, `keys.talk` goes back to `None`, so a held talk stops the same way as
  letting go of the mic button.

## Conflicts

- One chord maps to at most one action across the whole registry, with no per-context scopes in v1.
- Binding a chord that another action owns shows "Used by &lt;other action&gt;" with **Replace** and **Cancel**.
  Replace removes the chord from the other action, which may leave it unbound.
- The default table has no conflicts, and a test enforces that.
- When a saved config has a conflict (edited by hand), loading keeps the first action in registry order and drops the
  chord from the later one.

## Config storage

`camdeck_config::model::ShortcutsConfig { bindings: BTreeMap<String, Vec<String>> }` is stored under
`[shortcuts]` and marked `#[serde(default)]` on both the struct and the `Config` field. That means:
- an old config without the table loads with the defaults;
- only actions that differ from their defaults are saved;
- an empty list means "unbound";
- unknown ids and unparsable chords are skipped on load.

The app keeps the config in `SettingsView.shortcuts`. `Msg::SetShortcuts` saves it.

## Gamepad mapping (later task, no behaviour change now)

| Gamepad action | Registry action |
|---|---|
| Fullscreen (A) | `view.fullscreen` |
| Snapshot (X) | `camera.snapshot` |
| Audio tap (Y) | `camera.mute` |
| Layout (Select) | cycles `layout.*` |
| Prev / Next (LB / RB) | `view.focus_prev` / `view.focus_next` in fullscreen. On the grid they change page; this stays pad-only. |
| D-pad | grid selection step, pad-only for now |
| Back (B), More (Start) | pad-only for now (contextual back, tile menu) |
| Left stick, triggers | `ptz.*` (analog, pad-only) |

The pad will later hold `BTreeMap<PadButton, ActionId>` next to the keymap. The dispatcher's
`run` is the shared handler, so the pad and the keyboard cannot drift apart.

## Palette and hover actions (later tasks)

Both read `ActionId::ALL`, `label()`, `category()`, `needs()` and the keymap's `chords()` to show
keycaps, and call `dispatch::run`. Nothing in the registry is keyboard-only except the chords
themselves.

## Settings > Shortcuts

- A new nav entry (keyboard icon) in Settings.
- Actions are grouped by category. Each row shows:
  - the label;
  - the chords as `kbd_cap`, or a dash when unbound;
  - a **Change** button;
  - a **Reset** button when the action differs from its default.
- **Change** starts a capture ("Press a key…"). The next key press is the chord. `Esc` cancels.
- A reserved chord shows a reserved note.
- A conflicting chord shows "Used by X" with **Replace** and **Cancel**.
- **Reset all** sits at the bottom.
- Every control is a labelled button for AccessKit and is reachable with Tab.

## Tests

- Registry ids are unique and stable, and the defaults have no conflict and no reserved chord.
- Chord parse/format round-trips, and bad input is rejected.
- The keymap's overrides round-trip through config, an old config loads, and unknown ids are skipped.
- The dispatcher fires the right message for each action, and stays quiet while a text field has the focus or
  a dialog is open.
- A kittest test of the Settings page drives the bind and conflict flow through AccessKit.
