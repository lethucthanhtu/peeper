# ADR-0085: The Peeper account is the only sign-in

- Status: Proposed 2026-12-16. Session sync starts only after the vendor proof (A1 to A5 below)
  passes on real accounts.
- Date: 2026-12-16
- Amends: [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) ("Never synced", "Alternatives
  rejected" and decision 4: with session sync, a vendor sign-out reaches the other
  devices), [ADR-0084](0084-reconcile-sync-state-per-account-and-camera.md)
  (decision (e) banner, the limits and the test-plan allow-list),
  [ADR-0051](0051-account-and-e2e-sync.md) (vendor tokens never sync),
  [ADR-0063](0063-record-sync.md) (`secret` rows are never tombstoned),
  [ADR-0077](0077-easy-mode-server-escrowed-recovery-code.md) (Easy threat text),
  [ADR-0081](0081-account-pull-all.md) (Remove device)
- Builds on: ADR-0063 (record sync), ADR-0066 (`secret` kind), ADR-0077 (Easy and Strict),
  ADR-0083 and ADR-0084

## Context

The owner's goal: one sign-in with the Peeper account, and no other camera sign-in on a new
device. Today a new device signs in to EZVIZ and Imou by itself from the synced password
(ADR-0083), but EZVIZ treats it as a new terminal and may ask for an SMS code or a CAPTCHA.
LAN cameras on another network still need Tailscale or a VPN (ADR-0084 (g)).

The vendor facts are not settled. EZVIZ allows at most 10 terminals per account, and a login from
an unknown `featureCode` can return code 6002 (a one-time code). Whether a copied session works on
a second device, and what a refresh does to the other copy, is not verified:

- **A1.** A login from a new `featureCode` triggers the SMS code or a CAPTCHA.
- **A2.** A known `featureCode` with a valid `refreshSessionId` refreshes with no code.
- **A3.** A refresh rotates `refreshSessionId` and kills the old one.
- **A4.** The same `featureCode` on two devices does not log either one out.
- **A5.** How long a session and a refresh id live.

The proof passes when A2 and A4 hold. A1 decides whether a per-device terminal costs one code per
device. If A3 holds, the single refresher (invariant 3) is required. A5 sets `expires_at`.

## Decision

### Owner decisions (2026-12-16)

1. **Vendor proof first.** A1 to A5 are checked on the owner's real accounts, with consent, before
   any session sync code ships.
2. **Strict only.** Session sync is for Strict accounts. Easy keeps password-only sync.
3. **One SMS code per new EZVIZ device is acceptable** if A2 fails. Then each device keeps its own
   terminal and session sync is not built for EZVIZ.
4. **No relay server, ever, in the product.**

### The record

- The sealed `BridgeLogin` secret gets `schema: 2`. Beside the ADR-0083 fields, an EZVIZ record
  may carry `sessionId`, `refreshSessionId`, `apiDomain` and `featureCode`, plus `issued_at`,
  `expires_at` and `refresher` (the device id allowed to refresh). The LAN password payload keeps
  schema 1, so `BridgeLogin` gets its own schema constant.
- The allow-list stays closed and in one place. A schema-1 reader keeps rejecting schema 2.
- Imou syncs `appId` and `appSecret` only. Its `accessToken` is not synced.
- The password stays in the record as the backup path.

### Switch and modes

- A new `[sync] session_sync` switch, default **off** for one build after the proof passes, then
  reviewed. `sync_passwords` stays the outer gate.
- Session sync needs Strict, `sync_passwords` on and `session_sync` on, per account.
- Easy never pushes a session, whatever the switches say.

### Invariants

1. **Never-synced fields stay out until this ADR is Accepted.** Until then the ADR-0083 and
   ADR-0084 allow-list (no session, token, `featureCode` or `apiDomain`) holds, and its tests stay.
2. **Imou host allow-list first.** Imou `apiDomain` never syncs. Before session sync ships for any
   bridge, the Imou client checks its `apiDomain` against an allow-list of https Imou hosts, on
   sign-in and on each call.
3. **One refresher.** Only the device named in `refresher` refreshes and re-pushes after each
   refresh. Every other device uses the session read-only. When it fails, that device signs in
   with the password (its own terminal), never with a refresh.
4. **Expiry and revoke.** A peer drops a session past `expires_at` and falls back to the password.
   Remove device, New recovery code and vendor sign-out log out at the vendor, sign in again and
   push the new session. The old session must stop working on the other devices; how the record
   expires is not decided (below).
5. **Logs never carry sessions.** `sessionId`, `refreshSessionId`, `featureCode`, `accessToken`
   and `apiDomain` never reach a log, the redactor allow-list, MCP, a crash dump or `Debug`.

### Bootstrap on a new device

The state is saved on disk: Pulled, then ClonedSession, then Live. A failed session goes to
Refreshing (refresher only) or straight to PasswordLogin, then NeedsCode or Live.

## Consequences

- With the proof passed and the switch on, a Strict device opens EZVIZ cameras with no code.
- A synced session is worth more than a password: it has already passed the 6002 check. A stolen
  recovery code or a removed device holds a live session until the vendor revokes it. This is
  why Easy is excluded and revoke is part of the decision.
- All devices on one cloned terminal count as one of the 10 EZVIZ terminals.
- If A2 or A4 fails, nothing ships for EZVIZ: each new device asks one code once (decision 3).

## Not decided

- Per-device `featureCode` (one code per device) against a cloned one: chosen after the proof.
- How a session record expires on the server side: `secret` rows have no tombstone today.
- Replay of an older sealed record by the server (denial of service, not escalation): no fix yet.
- The default of `session_sync` after the first build.
- Mobile apps, which have no account and no sync (ADR-0084 (f)).

## Alternatives rejected

- **A relay server** that holds vendor sessions for all devices. It breaks end-to-end encryption
  for cameras and puts vendor terms and data duties on the operator (decision 4, ADR-0081).
- **Session sync in Easy mode.** The operator could read a session that skips the SMS check.
- **Sync the Imou `accessToken`.** It saves quota but adds a token that any peer can replay; the
  appSecret already signs in with no code.
- **Every device refreshes.** Last writer wins by HLC; two refreshes in one round leave a dead
  refresh id in the record (A3).
