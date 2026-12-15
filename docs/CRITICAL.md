# Critical features

A critical feature is one the product is judged by. Each has one acceptance sentence, written
by the owner. A critical feature is **done only when that sentence passes on real devices**: the
host PC, a second Windows device and a third PC. Green unit tests do not make it done.

## The list

| Feature | Acceptance sentence | Decision record |
| --- | --- | --- |
| Peeper account sync | "Signing in with the Peeper account on another device opens every camera, with no exception. Like Beeper: the Peeper sign-in is enough. The user signs in to no other camera account again." | [ADR-0084](adr/0084-reconcile-sync-state-per-account-and-camera.md) |

Add a feature here only when the owner writes its sentence.

## Rules

1. **One real-path test per critical feature.** The release gate ([ADR-0080](adr/0080-release-gate-clean-install-and-live-sync.md))
   runs one test that follows the real path: real capture on the host, push, pull on another
   device, camera usable. A test that builds its input by hand, or that starts from a fresh
   state only, does not count. It must also start from state that an older version created.
2. **Two-strike rule.** When a bug of a critical feature reopens a second time, no third patch
   is allowed. Before any fix, three things are required:
   - a root-cause analysis;
   - an architecture review;
   - an independent review, by a different reviewer than the writer.
3. **Report the evidence kind.** Every report on a critical feature says "checked on real
   devices" (which devices, which version, which steps) separately from "automated tests only".
   The two are never merged into one "verified".
4. **No silent failure.** When an item cannot sync, the user sees it on that item (a per-item
   status such as Synced, NeedsPassword, NeedsSignIn, NeedsCode, NotShared or Unsupported), not
   only in a log line.
5. **An anomaly signal exists.** The app counts rounds that look wrong and raises a log flag.
   Example: several consecutive sync rounds with `pushed=0` while a cloud account has no synced
   sign-in.

## Reopen count

| Feature | Times reopened | Next step |
| --- | --- | --- |
| Peeper account sync | 5 | The tested build still did not open cloud cameras on another device, and the acceptance sentence became stricter (no second sign-in of any camera account). Root-cause analysis and a design review come before more code. The two-strike rule applies. |

The current state of each feature is in [STATUS.md](STATUS.md).
