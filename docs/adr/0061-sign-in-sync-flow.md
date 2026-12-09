# ADR-0061: Sign-in and sync flow (UI and state)

- Status: Accepted
- Date: 2026-12-08

## Context

Owner wave 7 item 6: "login gives everything". The user signs in once and the cameras and
settings come down by themselves, with no manual steps in between.

[ADR-0051](0051-account-and-e2e-sync.md) proposes the account, the end-to-end encryption and the
sync backend. It is still **Proposed**, and the key question (Q-11: a passphrase, option A, or a
key from another device, option B) is open. Today the repo has no sync code, no sign-in and no
sync screen, so there are no manual steps to remove yet.

This ADR covers only the UI and the state machine, so that whichever option wins plugs into a
finished flow. It changes nothing about encryption, keys, the passphrase or the protocol, and it
calls no network. Nobody creates a cloud project or logs in for real (ADR-0051, owner gate).

## Decision

### Seams (`src/camdeck-app/src/sync_flow.rs`)

- `trait SyncService`: `available`, `session`, `sign_in`, `sign_out`, `preview`, `sync`. Calls
  block, so the runtime runs them with `spawn_blocking`, like the update check.
- `DisabledSyncService` is the production service. `available()` is false, so no network, no
  sign-in form, and Settings says sign-in is not available in this version.
- `FakeSyncService` is in memory and is what tests use. It is behind `#[cfg(test)]`, so a release
  build cannot be wired to it by mistake.
- `trait SyncKeys { prepare, view, act, forget_local }` is the key step (updated 2026-12-08, Q-11 =
  A, automatic keys; see ADR-0051 "Update 2026-12-08"). It replaced the `KeyStep` placeholder.
  `prepare` answers ready, a new recovery code to show once, or waiting for approval with a code.
  `act` approves, denies or removes a device, makes a new recovery code or unlocks with one.
  `DirectoryKeys` (`sync_keys.rs`) is the real implementation over `camdeck-sync`.
- Production installs `DisabledSyncService` and `NoKeys` (every call answers "not available").
  Both stay until the owner approves a backend; no network directory exists yet.

### State machine (`SyncFlow` in `AppState`)

States: signed out, signing in, syncing, up to date, failed (with the reason). The transitions
are plain functions on `SyncFlow`, driven by `Msg` and `Effect` like the rest of the app:

- App start: `Msg::SyncStart` asks the service; a left-over session syncs at once.
- Sign-in finishes: the account and a preview of what will come down are kept, and the key step
  runs without another click. Ready starts the first sync at once.
- Key step answers a new recovery code: status "Needs your attention" until **I saved it**; then
  the code is dropped from memory and the first sync starts. Answers waiting for approval: the
  PC shows its code, **Check again** runs the key step again, or a recovery code unlocks it.
- Key actions run one at a time; a finished action refreshes the device list, and a recovery
  unlock also starts the sync. A failed action keeps its reason as an assertive alert.
- A failure keeps the reason; **Try again** (the same `SyncNow`) restarts the sync.
- Sign-out clears the account and this PC's keyring copy. A sync or key result that arrives
  afterwards is dropped.
- A second sign-in or sync while one runs is ignored.

### UI

- **Settings > Accounts & bridges > Peeper account** (`ui/sync_settings.rs`), a group above
  Bridges. Signed out: labelled e-mail and password fields and one primary **Sign in** button
  (Enter submits). Signed in: who, the preview counts, the status, **Sync now** (secondary) or
  **Try again** (primary, after a failure) and **Sign out**. A failure shows an error notice with
  a sentence per reason.
- The password lives only in the form buffer. It is moved into a `SecretString` on submit,
  cleared from the form, and never printed (`Debug` of the form and of `Msg` redact it).
- Status is a dot plus a word (never colour alone), a polite live region for screen readers.
  A failed sign-in or key action is an assertive alert (wave 7 QC).
- A small status glyph sits next to the app name in the title bar while signed in, with a tooltip
  and the same live region. Each state has its own icon shape (wave 7 QC: not colour alone), and
  the AccessKit node is a `Status` with the state in words. It is not a control, so it adds no Tab stop. It is drawn in
  `ui/mod.rs` (`toolbar`), so `ui/shell.rs` is untouched.
- Light and dark themes use the existing palette tokens (`StatusTone`, `error_notice`, settings
  rows); no new colours.
- Every string is in the Vietnamese and English tables.

### Not decided here

- The record format and the transport (ADR-0051). Keys were decided on 2026-12-08 (Q-11 = A).
- Which backend, and the real sign-in method.
- Where the real `SyncService` is built and given to `Runtime::sync` in `main`. Until then the
  disabled one is installed.

## Consequences

Good:
- The whole flow is tested end to end with fakes, including keyboard and AccessKit.
- The key flows (first setup, approval, recovery, device removal, new recovery code) are tested
  with an in-memory directory; a backend is a swap of `KeyDirectory` and `SyncService`.
- Builds today show an honest "not available" state and send nothing.

Bad:
- Users cannot sign in yet. The feature is visible only as a note in Settings.
- The first-sign-in preview is a count per kind; its real content comes with the protocol.
