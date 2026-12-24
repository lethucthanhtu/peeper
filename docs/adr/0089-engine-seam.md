# ADR-0089: The Engine seam: the step loop without a window

- Status: Accepted 2026-12-24 for the direction (the owner's decision). The details marked
  **(proposed)** are the author's; the review of each later slice confirms or changes them.
- Date: 2026-12-24
- Builds on: [ADR-0034](0034-eco-mode.md) (Eco and the working-set trim),
  [ADR-0037](0037-cloud-events.md) (a fetch Eco held back goes out when the window is back),
  [ADR-0061](0061-sign-in-sync-flow.md) (sync on start),
  [ADR-0062](0062-mcp-confirmation-modes.md) (the AI agent gate and its prompts)

## Context

`CamDeckApp` did two jobs. It was the window (egui input, tray, toasts, drawing) and it was the
loop that starts the app, takes messages, runs the reducer and carries out effects. The loop could
only be driven through eframe, so no test could run the app's steps without an `egui::Context`,
and no later host could reuse them.

The order of the steps matters. Startup is spread over frames so that the window appears first,
and the window change must reach the state before the incoming messages (ADR-0037).

## Decision

1. **The seam is a struct in the same crate.** `Engine` (`src/camdeck-app/src/engine.rs`) owns the
   state, the runtime, the Tokio runtime, the single-instance guard, the startup phase, the
   program folder and the Eco trimmer. `CamDeckApp` holds an `Engine` and calls it. There is no new crate.
2. **`engine.rs` names neither egui nor eframe.** Modules it calls still do, for example the action
   ids it uses for toast clicks, and `composition/`. The seam is therefore not yet free of egui all
   the way down.
   *(Update 2026-12-25: the action ids and `composition/` no longer name egui or `ui`. See
   [ADR-0090](0090-core-stays-ui-free.md) for what is left.)*
3. **The steps have names, and the shell calls them itself.** They are `startup`,
   `window_changed`, `incoming`, `dispatch` and `trim_when_due`. The shell does work of its own
   between them: AI agent requests are served between the window change and the incoming messages,
   and the hidden-grid work runs between the messages and the trim. Joining the steps would have
   changed that order.
4. **`Engine::pump(eco::Window)` is one step with no shell.** It runs the same steps in the same
   order as the hidden pass of `CamDeckApp::logic`. Until startup is done it only advances startup.
   It is compiled for tests only, for now; the window goes through the named steps.
5. **No behaviour changes in this slice.** It is a move plus delegation.

## What stays in the shell, and why

| Part | Why it stays |
|---|---|
| Reading the window, close and restore, repaint requests | They need the egui context. |
| Tray icon and its commands | The icon belongs to the window thread; its commands act on the window. |
| Drawn toasts and dialogs | They are UI. |
| AI agent gate, prompts and job serving | An answer can wait for a prompt the user sees. |
| `ui::grid::background` and `background_detect` | They take the grid's memory, which holds egui positions and sizes. |

After every batch the shell copies state into what it owns: the AI agent switches and the tray
labels. `CamDeckApp::dispatch` therefore wraps `Engine::dispatch`. Shell code must call the
wrapper, or do the copy itself after calling an engine step that dispatches.

## Consequences

- A test drives startup and one queued message to its effect without a window. It proves no more
  than that: not the order of the steps inside `CamDeckApp::logic`, nor the other steps.
  *(Update 2026-12-25: more tests cover the window change, the Eco trim and a dispatched action.
  The order inside `CamDeckApp::logic` is still not tested.)*
- `CamDeckApp` dereferences to `Engine`, so `app.state` and `app.rt` keep working in the AI agent
  handler, `main` and the tests. This is a bridge for the move, to be removed when those callers
  take an `Engine` **(proposed)**. It has a trap: a method that exists only on `Engine` is
  reachable from the shell without the copy described above.
- The order in which fields drop at exit matters. In the engine it is the runtime, then the Tokio
  runtime, then the single-instance guard, as before. The Tokio runtime's drop waits for blocking
  work that may still write to the data folder, so a second start must not count as a first start
  until that is over. The UI also writes on drop (what story tracking learned), so `CamDeckApp`
  declares it, the discovery handle and the bridge states before the engine. They now drop before
  the runtime instead of just after it. A test checks that the UI and the Tokio runtime both drop
  while the guard is held.

## Later slices

Done:

- The plain action ids are split from the egui key mapping: ids and labels are in
  `actions/id.rs`, the default keys in `actions/defaults.rs`.
- The helpers that need no egui moved from `ui/` to `ports/`, so `composition/` no longer uses
  `ui`.
- The engine has unit tests in `src/camdeck-app/src/engine/tests.rs`. They are not an integration
  test: they sit inside the crate and use `Engine::pump`, which is compiled for tests only.
- A check keeps egui and `ui` out of the core files: [ADR-0090](0090-core-stays-ui-free.md).

Still open:

- Decide how the engine asks the shell to quit, activate or show something. The callbacks on the
  runtime stay until then; no command type is added here.
- An integration test of the engine, in `tests/` of the crate.
- The gaps listed in ADR-0090: `i18n` and `eco` still name egui, and the detection feed stays in
  the shell.
