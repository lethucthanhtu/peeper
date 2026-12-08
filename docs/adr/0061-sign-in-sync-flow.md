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
- `FakeSyncService` is in memory and is what tests use.
- `trait KeyStep { unlock(account) }` is where Q-11 lands. `PassphraseKeyStep` is a placeholder
  that unlocks nothing and calls nothing; it is marked pending. When option A or B is decided,
  the real step replaces it without touching the flow. If the step fails, the half signed-in
  account is signed out again.

### State machine (`SyncFlow` in `AppState`)

States: signed out, signing in, syncing, up to date, failed (with the reason). The transitions
are plain functions on `SyncFlow`, driven by `Msg` and `Effect` like the rest of the app:

- App start: `Msg::SyncStart` asks the service; a left-over session syncs at once.
- Sign-in finishes: the account and a preview of what will come down are kept, and the first
  sync starts without another click.
- A failure keeps the reason; **Try again** (the same `SyncNow`) restarts the sync.
- Sign-out clears the account. A sync result that arrives afterwards is dropped.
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
- A small status dot sits next to the app name in the title bar while signed in, with a tooltip
  and the same live region. It is not a control, so it adds no Tab stop. It is drawn in
  `ui/mod.rs` (`toolbar`), so `ui/shell.rs` is untouched.
- Light and dark themes use the existing palette tokens (`StatusTone`, `error_notice`, settings
  rows); no new colours.
- Every string is in the Vietnamese and English tables.

### Not decided here

- Encryption, keys, passphrase, the record format and the transport (ADR-0051, Q-11).
- Which backend, and the real sign-in method.
- Where the real `SyncService` is built and given to `Runtime::sync` in `main`. Until then the
  disabled one is installed.

## Consequences

Good:
- The whole flow is tested end to end with fakes, including keyboard and AccessKit.
- Option A or B is a swap of `KeyStep` and `SyncService`, not a UI rewrite.
- Builds today show an honest "not available" state and send nothing.

Bad:
- Users cannot sign in yet. The feature is visible only as a note in Settings.
- The first-sign-in preview is a count per kind; its real content comes with the protocol.
