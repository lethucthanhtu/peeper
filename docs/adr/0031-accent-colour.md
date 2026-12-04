# ADR-0031: User-Selectable Accent Colour

- **Status:** Accepted
- **Date:** 2026-12-04

## Context

Peeper had one hard-coded blue accent (`color::ACCENT*`, `ON_ACCENT`). The owner wants a choice
of accent colour, blue by default, without the wider "A. Hearth" redesign (decision 0010). Any
accent the user can pick must keep text readable (WCAG AA) in both the light and dark theme, and
must never be confused with the error, warning and success colours.

## Decision

1. **Presets, not a free colour picker.** `AccentPref` in `camdeck-config` is Blue (default),
   Teal, Green, Amber, Rose, Violet, Graphite or Windows. It is stored as `ui.accent` with a
   serde default of Blue. An unknown value (for example from a newer build) or a value that is
   not a string (`accent = 5`) loads as Blue, and the rest of the config is kept as is.
2. **Derived palettes with a contrast guarantee.** Blue keeps the hand-tuned tokens. Every
   other preset is derived per theme from one seed colour so that text on the accent fill
   reaches 4.5:1 and the accent as a UI component reaches 3:1 against the surfaces. A unit test
   checks every preset in both themes. `on_accent` may therefore be near-black (Amber).
3. **Every accent use goes through the theme.** The legacy `color::ACCENT*` and `ON_ACCENT`
   constants are removed. Views read `theme::palette()` (or `theme::dark()` on surfaces drawn
   over video, which do not follow the light theme). A lint test already forbids colour
   literals in `ui/*.rs` outside `theme.rs`.
4. **Status colours are fixed tokens.** `info` (blue) and `on_danger` (white) are separate
   tokens, so the info toast, cloud badge and Danger button never change with the accent and a
   dark `on_accent` cannot break the danger fill contrast.
5. **Follow Windows accent** reads `AccentColorMenu` (falling back to the DWM
   `ColorizationColor`) under `HKCU`. The read is throttled to every 2 s, and it also runs when
   the Windows swatch is drawn in Settings, so the preview is right before Windows is picked.
   A failed read keeps the last colour that was read; Blue is used only while none ever was.
   The seed goes through the same derivation, so a Windows accent that is too light or dark
   still meets the contrast rules, and the test covers a grid of 512 seeds.
6. **Live apply.** `sync_accent` runs every frame next to `sync_theme` and rebuilds the egui
   visuals only when the effective seed key changed (the packed seed colour; Blue has none). While
   the effective preference is Windows it also asks for a repaint after 2 s, so an otherwise
   idle window still notices a new Windows accent; with any other accent it schedules no repaint.

## Consequences

- Derived palettes are leaked once per (theme, seed) and cached, so `palette()` stays
  `&'static`. At most a handful of seeds exist in practice; a Windows accent change adds one.
  Each thread also remembers the palette it last used per theme, keyed by the packed seed, so
  the per-frame `palette()` calls take no lock.
- The Windows accent comes from the registry rather than `UISettings`, which avoids enabling a
  `windows` crate feature and a WinRT dependency in Peeper. The cost is that the value is
  polled, not pushed.
- Adding a preset means adding an `AccentPref` variant, its seed, two i18n labels and nothing
  else: the contrast test covers it automatically.
