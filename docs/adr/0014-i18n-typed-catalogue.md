# ADR-0014: Compile-time typed i18n catalogue and dual-palette theming

- Status: accepted
- Date: 2026-11-24

## Context

CamDeck v1/v2 shipped with Vietnamese-only UI strings scattered across `src/camdeck-app/src/i18n.rs`, dialog modules (`settings.rs`, `add_camera.rs`, `bridges.rs`, `import.rs`), `tile.rs`, `ptz.rs`, and `paths.rs`, plus a single hardcoded dark theme in `src/camdeck-app/src/ui/theme.rs`.

V3 introduces:
1. **Vietnamese + English UI** with a live language switcher (`System` / `Tiếng Việt` / `English`), defaulting to the Windows UI language (`vi` → Vietnamese, everything else → English), persisted in `config.toml` with backward compatibility. Adding a third language later must require only one new table file and registration, with no changes across UI modules.
2. **Light + Dark theme** with a live switcher (`System` / `Light` / `Dark`), defaulting to Windows (`AppsUseLightTheme` / egui system theme), with WCAG AA contrast verified by unit tests on both palettes and dark video-tile surrounds preserved in both modes.

CamDeck also has strict RAM (< 125 MB private working set, ADR-0005), cold-start (< 1 s), and dependency-hygiene budgets.

## Considered options (i18n)

1. **Typed Rust catalogue (`i18n::Key` enum + per-language lookup modules `vi.rs`, `en.rs`)**
   - A single `Key` enum defines every user-visible message key and an auto-generated `Key::ALL` slice.
   - Each language is a standalone module (`i18n/vi.rs`, `i18n/en.rs`) with an exhaustive `match key { ... } -> &'static str` (no wildcard arm).
   - Dynamic parameters use named placeholders (`{name}`, `{path}`, `{count}`, …) substituted by helper functions, so future languages can reorder arguments freely.
   - Zero external dependencies, zero runtime parsing, zero heap allocation for static labels (all strings live in `.rodata`), and instant compile-time errors if any key is missing in any language.
   - A unit test iterates `Key::ALL × Lang::ALL` to assert non-empty strings, matching placeholder sets across languages, and Vietnamese diacritics.

2. **Project Fluent (`fluent-bundle` / `fluent-templates`)**
   - Strong linguistic model (plurals, gender, selectors) via `.ftl` files.
   - Rejected: pulls in a sizeable dependency graph (`fluent-bundle`, `fluent-syntax`, `unic-langid`, `intl-memoizer`, `type-map`, etc.), parses `.ftl` at runtime, and keys are runtime strings unless wrapped in custom codegen. CamDeck has ~180 short desktop UI strings with simple interpolation and no complex grammatical agreement rules.

3. **`rust-i18n` (YAML/JSON + proc macro)**
   - External YAML/JSON files compiled via proc macro `t!("key")`.
   - Rejected: adds proc-macro build dependencies and lockfile churn, uses stringly-typed keys that weaken IDE refactoring, and missing translations in a non-default locale silently fall back instead of failing compilation.

## Decision outcome

- **i18n**: Adopt **Option 1** (typed Rust catalogue in `src/camdeck-app/src/i18n/` with `mod.rs`, `vi.rs`, `en.rs`).
  - Adding a third language later means adding `src/camdeck-app/src/i18n/<lang>.rs`, adding its variant to `Lang` and `LanguagePref`, and wiring one match arm in `i18n::tr`. No UI module changes.
  - Windows UI language is detected via `GetUserDefaultUILanguage()` (`lang_id & 0x03FF == 0x002A` → `Lang::Vi`, everything else → `Lang::En`), kept inside `single_instance.rs` (the existing `#[allow(unsafe_code)]` Win32 shell module).
  - Active language is stored in an `AtomicU8` synced from `config.toml` at startup and on every live change (`Msg::SetLanguage`), so UI modules, reducer banners, and background tasks all reflect switches immediately without restart.

- **Theming**: Define `ThemeMode::{Dark, Light}` and `Palette` (`theme::DARK`, `theme::LIGHT`) in `src/camdeck-app/src/ui/theme.rs`.
  - Both palettes are registered into egui 0.37's `style_mut_of(Theme::Dark)` and `style_mut_of(Theme::Light)` at startup, and the active `ThemeMode` is synced every frame from `ThemePref` (`System` / `Light` / `Dark`), `ctx.system_theme()`, and Windows `HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize\AppsUseLightTheme`.
  - Chrome, toolbar, sidebar, dialogs, toasts, playback bars, and empty grid slots read `theme::palette()`.
  - Video tiles and playback video viewports always render on dark surrounds (`DARK.bg_tile` and dark-surface overlay tokens) so camera feeds remain legible in both modes.
  - Existing WCAG AA contrast tests run over both `DARK` and `LIGHT` palettes, and the color-literal guard in `theme.rs` and `scripts/check-deps.ps1` remains enforced.

- **Config persistence**: Add `[ui]` (`language = "system" | "vi" | "en"`, `theme = "system" | "light" | "dark"`) to `camdeck-config::model::Config` with `#[serde(default)]`, so existing `config.toml` files without `[ui]` load cleanly as `System` / `System`.

## Consequences

- Good: Zero new external crates; `Cargo.lock` untouched; RAM and cold-start overhead is effectively zero.
- Good: Missing translation keys are compile errors; empty strings and placeholder mismatches fail unit tests.
- Good: Language and theme changes apply live on the next frame with no restart.
- Good: Adding a third language is isolated to one catalogue file.
- Bad: Non-developer translators would edit a simple Rust `match` file rather than `.ftl`/`.po`; acceptable while CamDeck is a private app and trivially exportable later if needed.
