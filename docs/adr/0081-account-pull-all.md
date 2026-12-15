# ADR-0081: Account pull-all: a new device gets everything, passwords included

- Status: Accepted 2026-12-14 (owner decisions 1 to 5 below)
- Date: 2026-12-14
- Amends: [ADR-0063](0063-record-sync.md) ("What never syncs": camera passwords, bridge
  credentials and the layout), [ADR-0066](0066-family-share-and-credential-sync.md) (§3, the
  `secret` kind is no longer off by default and not only for Strict),
  [ADR-0077](0077-easy-mode-server-escrowed-recovery-code.md) (owner decision 2 in §1, the switch
  rules in §4 and the Strict-only gate in §6)
- Amended by [ADR-0083](0083-sync-cloud-bridge-sign-ins.md) (2026-12-15): the slice "Bridge" is
  specified there.
- Amended by [ADR-0084](0084-reconcile-sync-state-per-account-and-camera.md) (2026-12-15): the
  Easy-mode secret gate is `sync_passwords` alone (the unused Strict-only helper goes), and
  `needs_secret` applies to LAN cameras only.
- Amended by [ADR-0085](0085-peeper-account-is-the-only-sign-in.md) (Proposed 2026-12-16): with
  session sync, Remove device must also sign out at the vendor; a server relay stays rejected.
- Builds on: [ADR-0051](0051-account-and-e2e-sync.md) (account keys), ADR-0063 (record sync),
  ADR-0066 (`secret` kind), ADR-0077 (Easy and Strict)

## Context

Today a second PC gets the camera list, but each camera asks for its password again, and a
camera on a LAN address does not play from another network (see
[sync-setup.md](../sync-setup.md#cameras-do-not-play-on-a-second-pc)). The goal is simpler: sign in
on a new device and everything is there, as in a messaging app that restores the account.

What exists:
- Six record kinds (ADR-0063); only `camera` and `prefs` sync today. There is no `secret` kind
  yet; ADR-0066 §3 designed one, opt-in.
- ADR-0077 §6 allows camera passwords to sync only on a Strict account, because on an Easy account
  the server holds the recovery code.
- Bridge cameras (EZVIZ, Imou) are reached through the vendor cloud. The bridge account
  credentials never sync today.

A design with a relay or an always-on agent on a home PC was rejected: it adds a service to run
and secure, and it does not match how the app is used.

## Decision

The account is the source of truth. Signing in on a new device pulls the cameras, the camera
passwords, per-camera preferences, areas and the map, and the layout.

### Owner decisions (2026-12-14)

1. **Easy syncs camera passwords by default.** Settings show one warning line: on an Easy account
   the sync operator could read synced passwords. Strict keeps them end-to-end, as before.
2. **A second address ("alt") per camera** for use from another network (Tailscale, a VPN or
   DDNS). Each device tries the address that last worked first.
3. **Sign-out keeps pulled data.** A separate **Delete synced data** button removes it, including
   passwords that came from sync.
4. **Cloud cameras first.** The Peeper account first targets cloud cameras behind bridges (EZVIZ,
   Imou), which play from any network. LAN and RTSP cameras need Tailscale or a VPN by default.
   No relay and no agent.
5. **Bridge account credentials** get their own slice, through the new `secret` record kind.

### Passwords

- A new record kind `secret`, one per camera, sealed under the existing keyring. The server needs
  no migration: it only checks the length of the kind name.
- A pulled password is applied only when its login fingerprint (a hash of host, port and user)
  matches the camera, so a password never lands on a camera whose host or user changed.
- A device-local consent flag replaces the Strict-only gate of ADR-0077 §6. It is on by
  default on this device, both for Easy and Strict; the user can turn it off in Settings. The
  server may clear it, never set it. Switching between Easy and Strict no longer turns it off.
- After **Remove device** or **New recovery code**, the `secret` rows are sealed again under the
  new key.

### Plan

| Slice | Content |
| --- | --- |
| S1 | `secret` kind, the consent flag, the Easy warning line. |
| S2 | Re-seal after Remove device and New recovery code; **Delete synced data**; account switch. |
| S3 | New kinds: per-camera preferences, `site` (areas and the map) and `layout`. |
| S4 | Second address per camera, last-working address first. |
| Bridge | Bridge account credentials as `secret` records, so a new device signs in to EZVIZ and Imou without asking. Specified in [ADR-0083](0083-sync-cloud-bridge-sign-ins.md). |

## Consequences

- A new device is ready after sign-in, with no password to type for each camera.
- On an Easy account the sync operator can read synced passwords. That is acceptable while the
  only user runs the sync project. A privacy notice must say so before anyone else uses it.
- A removed device keeps the passwords it already had in plain form. The app shows a card that
  suggests changing the camera password.
- LAN cameras still need a network path (Tailscale, a VPN or DDNS) from another network. Peeper
  does not provide one.

## Open risk

- A vendor cloud may ask for a CAPTCHA or a verification code when a bridge account signs in from
  a new device. Whether synced bridge credentials sign in without that step is not verified. The
  bridge slice must test it before it ships.
- *Added by ADR-0083:* it is also not verified whether an Imou token issued to a second device
  cancels the first device's token.

## Alternatives rejected

- **Relay or home agent.** A service to run, secure and keep online; rejected (decision 4).
- **Passwords only in Strict (ADR-0077 §6).** Keeps the server blind, but every Easy device asks
  for every password again, which is the problem this ADR solves.
