# ADR-0052: Pin More-menu actions to the hover bar

- Status: Accepted
- Date: 2026-12-07
- Relates to: ADR-0015 (tile audio), `DESIGN.md` (Camera tile)

## Context

The owner asked for pinnable actions on the tile hover bar and quick volume controls. Actions such as quick controls, preset schedule and device info were available only through the **More** menu, while changing volume also required opening that menu. The bar has limited space, and different cameras offer different actions.

## Decision

Keep one global, ordered pin list in the existing `[shortcuts]` configuration section as `pinned`. Each entry is an action id from the action registry. If the field is unset, use the default pin list containing Sound. An explicitly empty list means no pins.

- Show a pin row only for actions offered by that camera's **More** menu. The pin list is global, but each camera displays only the pinned actions it offers.
- Place pins after push-to-talk and before **More**, in saved order, on tile and focus-view hover bars. Pins use the same button size and spacing as the fixed bar buttons. When they do not fit, omit pins first; they remain available in **More**. Fixed buttons never drop.
- A pinned button dispatches the same action as its keyboard shortcut. Right-clicking a pin offers **Unpin from the bar**. The Siren pin opens the **More** menu's confirmation flow.
- Pin rows are full-width menu rows with a trailing pin icon. The filled pin and text colour show the pinned state; the unfilled muted pin shows the unpinned state.
- Sound is pinned by default. Its button toggles mute on click, changes volume by 5% per scroll notch (up is louder) with the level in a tooltip while it scrolls, and opens a context menu with the volume heading, mute switch and slider. The **More** menu uses the same per-camera volume state and controls. Only the speaker takes the wheel from the tile's zoom; the rest of the bar and a pinch still zoom.
- A camera shortcut and a pin run an action only where that camera's **More** menu offers it. Toggling a pin edits the saved id list as it is, so ids from a newer version survive.
- A pinned quick control reads its state when the bar shows, again every 30 s while it is unknown, and at once after the camera's quick state is forgotten. Its on/off state is exposed to assistive technology as a toggle, not only by fill. The Siren confirm takes the keyboard focus on **Cancel** when it opens.
- The focus view's tool bar owns its speaker and preset schedule, so the hover bar leaves those pins out there.

## Consequences

- Common actions are available directly from the hover bar, while the **More** menu remains the fallback for every offered action, including pins that do not fit.
- Users can configure one pin order for all cameras. A pin is absent from a camera that does not offer its action.
- Adding a pinnable action requires a registry action id and a matching availability check and label in the **More** menu pin section.
- Older configuration files have no `pinned` field and continue to use the default Sound pin. Once a user changes the list, Peeper saves its order in `config.toml` under `[shortcuts]`.
