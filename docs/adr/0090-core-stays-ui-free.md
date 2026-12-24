# ADR-0090: The core stays UI-free

- Status: Accepted
- Date: 2026-12-25
- Builds on: [ADR-0089](0089-engine-seam.md) (the Engine seam and its later slices)

## Context

ADR-0089 moved the step loop into `Engine`, so that it can run without a window. That only helps
while the code the engine uses does not need a window either. Two things had broken this: the
action ids carried egui keys, and `composition/` used helpers that lived in `ui/`. Both were moved
(see ADR-0089, "Later slices"). Without a check, the next `use crate::ui::...` in a core module
would bring the problem back and nobody would notice until a test needed an `egui::Context`.

## Decision

The core code of `camdeck-app` does not use egui, eframe or `crate::ui`. The build fails if it
starts to.

### The rule and where it runs

- It is rule 9 in `scripts/check-deps.ps1`.
- `scripts/check.ps1` runs that script, and the CI job `windows (scripts/check.ps1)` in
  `.github/workflows/ci.yml` runs `check.ps1`. A local run of `check.ps1` is the same gate.

What it covers: the non-test `.rs` files under `src/camdeck-app/src` in these places:

- `engine.rs` and `engine/`
- `state/`
- `sitemap/`
- `composition/`
- `record_sync/`
- `ports/`
- `actions/id.rs` only. `actions/defaults.rs` uses `egui::Key` by design: it maps the ids to keys.

What it reports, with file and line: `egui`, `eframe`, `crate::ui`, `super::ui`, `use ui::` and
grouped imports that name `ui`.

What it ignores:

- comments, strings and character literals
- `tests.rs`, `*_tests.rs`, and folders named `tests` or `*_tests`
- items marked `#[cfg(test)]`. The attribute exempts its own item only, not the lines after it.

A covered path that is missing, or a covered folder without a file to check, fails. A rename
therefore cannot switch the rule off. Only `engine/` may have nothing to check: today it holds just
`tests.rs`.

## Known gaps

The rule is narrower than the title. These are the places where the core still reaches the UI or
could do so unseen:

1. **`i18n` imports egui.** `src/camdeck-app/src/i18n/mod.rs` (`use eframe::egui`, for the font
   definitions) and `i18n/access.rs` (the AccessKit language announcement) do. `actions/id.rs`
   uses `crate::i18n::Key`, so the action ids depend on a module that names egui. The rule does
   not follow imports into `i18n`.
2. **`eco` names egui.** `eco::Window::read` takes an `&egui::Context` (`eco.rs`). The engine does
   not call it: it takes a plain `eco::Window` value (`window_changed`, `trim_when_due`). The
   callers of `read` are `app.rs` and `ui/grid.rs`. So the engine imports a module that names
   egui, but needs no `Context` to run.
3. **Detection feed.** Feeding the grid and detection (`ui::grid::background` and
   `background_detect`, called from `app.rs`) stays in the shell, because they take the grid's
   memory (ADR-0089, "What stays in the shell"). A host without a window would get no detection
   feed.
4. **`ports` and `state` use each other.** `ports/alarm_open.rs` and `ports/pages.rs` import
   `crate::state`, and `state/alarms.rs` calls `crate::ports::playback_seek`. The rule does not
   forbid a two-way link between covered modules.
5. **It is a text check.** It does not see UI reached through a module outside the list, such as
   `eco` or `i18n`, through a re-export, or through a glob import of the crate root followed by a
   bare `ui::` path.

## Consequences

- A core change that imports the UI fails `check.ps1` and CI, with the file and line.
- `Engine::pump` is compiled for tests only. The engine tests (`engine/tests.rs`) run it without a
  window, but no host other than eframe uses the engine yet, and the shell still calls the named
  steps itself. This ADR does not add a headless mode.
- A test file can use egui, as the exemption allows. The rule says nothing about test code.
- Closing the gaps above is separate work. Each one that is closed can move its path into the
  covered list, and the list has to be edited for that on purpose.
