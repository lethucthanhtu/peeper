# Family Share and Credential Sync Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Let Peeper users form a family, share per-camera settings (names, groups, presets and
schedules, detection areas, alert mode and quiet hours), one grid layout and one site map, with
both sides able to edit. Add the opt-in **Sync camera passwords** switch: LAN passwords and
verification codes are E2E encrypted to your own devices and, per camera, to chosen members.
Vendor tokens and account passwords are never synced.

**Architecture:** All crypto and merge logic is pure code in `camdeck-sync` (new `share/` module:
identity, group keyring, wraps, signatures, membership log, field-clock merge, secret payload).
camdeck-app gets a cloud client (`cloud/share*.rs` with an in-memory mock), record mappers
(`record_sync/share_*.rs`, `record_sync/secret.rs`), and UI (`ui/family_settings/`,
`ui/share_dialog.rs`). The server is new tables and `SECURITY DEFINER` functions in the `peeper`
schema, as a migration file that is **written and tested locally but not applied** until the owner
says so.

**Tech Stack:** Rust, egui (+ egui_kittest), serde/JSON, RustCrypto (`chacha20poly1305`, `hkdf`,
`hmac`, `sha2`), dalek (`x25519-dalek`, `curve25519-dalek`, new `ed25519-dalek`), `subtle`,
`zeroize`; Postgres + pgTAP for the schema draft.

**Spec:** [docs/superpowers/specs/2026-12-09-family-share-design.md](../specs/2026-12-09-family-share-design.md),
[ADR-0066](../../adr/0066-family-share-and-credential-sync.md) (must be Accepted by the owner
before any lane starts).

## Global Constraints

- **No schema change is applied to any hosted project** by any lane. Lane B writes the migration
  and runs it only against a local Supabase stack (`supabase start`) or a pgTAP container. Applying
  it is owner gate 3.
- No real sign-in, no hosted Supabase calls in tests. Every client test uses the mock directory.
  Never name the hosted project or its ref in code, tests, docs or commits.
- Crypto comes only from audited crates with MIT, Apache-2.0, BSD or ISC licences (spec §10). No
  hand-rolled primitives. Every new dependency is followed by `cargo deny check licenses`.
- Secrets: `SecretString` only, zeroized on drop, `Debug` = `<redacted>`. Never log, print, snapshot,
  send to MCP or put in an error message a password, verification code, key, token, serial, IP,
  device id or e-mail. Fixtures are synthetic (`hunter2-test`, `192.0.2.x` from RFC 5737,
  `TESTSERIAL01`).
- The credential allow-list is closed (spec §3.5): only `lan/<uuid>` (built by
  `CredentialRef::lan`) and `device-key/<device id with ':' replaced by '/'>` (built by
  `device_key_ref` in `src/camdeck-bridge/src/host/provider.rs`, for example
  `device-key/bridge/<provider>/<serial>`). The mapper builds the reference from a camera the user
  picked and never parses one from a payload or the store's listing. Everything else is refused:
  `bridge/<bridge>/<account>/<name>`, `camdeck-sync/…`, `mcp/…`, `share/…` and unknown prefixes. A
  new credential kind needs an ADR change.
- Received secrets go only to `share/<group_id>/<record_id>/<secret kind>`; the member's own secret
  wins on connect; a share copy is never pushed again.
- Production builds keep `DisabledSyncService`. Family share code sits behind a new cargo feature
  `family-share` in `camdeck-app` (off by default, like `story-preview`) until owner gates 4 and 6.
- `ui/settings.rs`, `app.rs`, `state.rs`: one-line wiring only (a `Msg` variant, a sub-state
  field, a sidebar entry). No god-file growth; new code lives in new modules under 400 lines each.
- Untrusted text (group, member, camera and preset names) is sanitised by one shared helper (spec
  §3.6) before it is stored or drawn.
- Every label string comes from `share/labels.rs` (spec §4.1); no lane writes a label literal
  anywhere else.
- RAM is tight on the build PC: `CARGO_BUILD_JOBS=2`, one cargo command at a time. Run the lane
  gate (`cargo test -p <crate>`, `cargo clippy -- -D warnings`, `cargo fmt --check`) before
  `worker_done`.

## Review Focus

1. **Removed member is cut off at once, whatever the group size:** `begin_rotation` is one small
   call; after it the removed person holds no wrap, every old-epoch write is refused, and RLS stops
   their reads. Re-seal runs later in chunks. Tests: `removed_member_cannot_open_rows_after_rotation`,
   `removed_members_ck_scopes_marked_stale` (Task C4); pgTAP `removed_member_reads_nothing`,
   `stale_scope_secret_hidden`, `member_filling_group_cannot_block_removal`,
   `old_epoch_write_refused_after_leave` (Task B2).
2. **Non-recipient never sees a shared password or LAN address:** neither by RLS nor by key. Only
   the sharer writes CK wraps and `camera_recipients`; admins can only drop a recipient. Tests:
   `secret_needs_camera_key_not_group_key`, `ck_wrap_from_non_sharer_refused` (Task C3),
   `admin_self_wrap_not_rekeyed` (Task C4), pgTAP `secret_rows_hidden_from_non_recipient`,
   `set_camera_recipients_sharer_only` (Task B2).
3. **Vendor credentials never leave the PC, and a member's own credential is never uploaded:**
   Tests: `allow_list_accepts_only_lan_and_device_key_refs`,
   `linking_never_uploads_members_own_credential`, `share_copy_never_overwrites_own_secret` (Task
   S1).
4. **No secret in logs:** a test drives push, pull, apply and turning the switch off with a known
   secret and a log capture. Test: `secret_never_reaches_log_or_debug` (Task S2).
5. **Server cannot add a member, fake a key or swap a camera:** Tests:
   `log_rejects_add_without_admin_signature`, `invite_mac_mismatch_blocks_approve`,
   `join_code_differs_when_any_bound_field_or_nonce_differs`, `join_commit_checked_before_code`,
   `diverging_log_pauses_group`, `bad_signature_pauses_not_skips`,
   `key_change_gets_no_wraps_until_confirmed`, `bundle_without_pinned_group_refused` (Task C1,
   C2), `foreign_camera_address_ignored`, `second_secret_row_for_camera_refused` (Task C4).
6. **Concurrent edits converge:** Test: `merge_is_commutative_associative_idempotent` property
   test for every shared kind (Task C5).
7. **The server cannot wipe a member's data:** a 403 or an empty read only pauses; a removed
   member wipes only after reading its own signed `remove` through `my_removal`. Tests:
   `forbidden_or_empty_never_deletes_local`, `removed_member_reads_own_remove_and_wipes` (Task R2).
8. **Members cannot take over owner-only fields:** Tests: pgTAP `owner_set_by_server`,
   `owner_only_kinds`, `sharer_only_kinds`, `locked_camera_sharer_only`,
   `kind_scope_camera_immutable`, `rid_must_match` (Task B2); `changed_host_asks_before_password`
   (Task R2).
9. **Key epoch is enforced on every write:** pgTAP `key_epoch_must_match_current_or_published_epoch`,
   `ck_epoch_must_match_scope_wraps` (Task B2); `old_epoch_row_rejected_after_new_key_held` (Task C4).
10. **A GK rotation finishes in a family that shares a password** (round-2 review N1): GK and CK
    rows carry separate `key_epoch` / `ck_epoch` columns; re-seal and finish touch only
    `scope = 'group'` rows. Tests: pgTAP `rotate_with_live_ck_rows` (Task B2),
    `gk_rotation_keeps_ck_rows_readable` (Task C4).
11. **An admin's drop survives the sharer's re-key** (N2): pgTAP `admin_drop_survives_sharer_rekey`
    (Task B2), `camera_drop_honoured_by_sharer_client` (Task C4).
12. **A fresh row cannot borrow the attestation** (N3): pgTAP `backdated_fresh_row_refused`,
    `finish_attestation_count_must_match_resealed_rows` (Task B2); `backdated_fresh_row_ignored`,
    `log_seq_column_mismatch_ignored` (Task C4).
13. **One member cannot fill the group** (N4): pgTAP `member_sub_quota_enforced_admin_exempt`,
    `tombstones_of_removed_owners_purged_after_90_days`, `unshare_deletes_camera_rows_without_tombstones`
    (Task B2).
14. **Record ids agree byte for byte between Rust and SQL** (N5): `rid_known_answer` in
    `share/rid.rs` (Task C1) and in pgTAP (Task B2), with the vectors of spec §3.1.

## Lanes for Orca workers

Each lane owns its files exclusively. Arrows are dependencies.

```
C (crypto core, camdeck-sync/share) ─┬─► K (cloud client + mock) ─┬─► R (share mappers + round) ─► U (Family UI + Share dialog)
                                     │                            └─► S (secret mapper + switch) ─┘
B (schema draft + pgTAP, not applied) ┘ (contract only; K codes against spec §6)
D (threat model, docs) ── any time after C2
```

| Lane | Owns | Size | Parallel with |
|---|---|---|---|
| C | `src/camdeck-sync/src/share/**`, one `mod` line in `src/camdeck-sync/src/lib.rs`, `ed25519-dalek` in `src/camdeck-sync/Cargo.toml` | L | B |
| B | `supabase/migrations/2026121X000000_family_share.sql` (name dated at write time), `supabase/tests/database/family_share.test.sql` | M | C |
| K | `src/camdeck-app/src/cloud/share.rs`, `cloud/share_wire.rs`, `cloud/mock_share.rs`, `cloud/share_tests.rs`, one `mod` line in `cloud/mod.rs` | M | — (after C1–C2) |
| R | `src/camdeck-app/src/record_sync/share_*.rs`, `src/camdeck-config/src/share.rs`, one `mod` line each in `record_sync/mod.rs` and `camdeck-config/src/lib.rs` | L | S |
| S | `src/camdeck-app/src/record_sync/secret.rs`, `record_sync/secret_tests.rs`, the switch in `ui/sync_settings/credentials.rs` | M | R |
| U | `src/camdeck-app/src/ui/family_settings/**`, `ui/share_dialog.rs`, `ui/text_safe.rs`, wiring lines | L | — (after R, S) |
| D | `docs/security/threat-model.md` (Family share section), the Family section of `docs/user-guide.md`, CHANGELOG line | S | any |

C1 requires owner gate 2 (ed25519-dalek). Until then C can start with C3 and C5, which need only
crates already in the lock.

---

### Task C1: identity keys, safety code and labels

**Files:** Create `src/camdeck-sync/src/share/mod.rs`, `share/identity.rs`, `share/labels.rs`, `share/rid.rs`. Modify `src/camdeck-sync/Cargo.toml` (add `ed25519-dalek` with the `zeroize` feature, same curve backend as `x25519-dalek`).

**Interfaces:**
- Produces:
  - `pub struct Identity { dh: x25519_dalek::StaticSecret, sig: ed25519_dalek::SigningKey }` (no `Debug` beyond `<redacted>`, zeroize on drop)
  - `pub struct PublicIdentity { pub dh: [u8; 32], pub sig: [u8; 32], pub self_sig: [u8; 64], pub epoch: u64 }`
  - `impl Identity { pub fn generate(rng) -> Self; pub fn public(&self) -> PublicIdentity; pub fn sign(&self, label: &Label, msg: &[u8]) -> [u8; 64] }`
  - `impl PublicIdentity { pub fn verify_self(&self, user_id, epoch) -> Result<()>; pub fn verify(&self, label, msg, sig) -> Result<()> }` (Ed25519 `verify_strict` only)
  - `pub fn safety_code(a: &PublicIdentity, b: &PublicIdentity) -> String` (100 bits, 20 base32 chars in groups of 4, same result whichever side computes it)
  - `labels.rs`: every label from spec §4.1 as a `const`, nothing else, plus `lp()` length-prefix encoding.
  - `rid.rs`: `pub fn rid(group, parts: &[&[u8]]) -> Uuid` = first 16 bytes of `SHA-256(lp("peeper-share-rid/v1") …)` as a UUIDv8 (spec §3.1), with the byte encoding of spec §4.2 (`lp` = u32 BE length; UUIDs as 16 raw bytes; kind strings UTF-8; version nibble 0x8, variant `10`). Test `rid_known_answer` checks both vectors of spec §3.1.
- Bundle v2: identity and the pinned log heads `(group_id, seq, head hash)` are added to the ADR-0051 key bundle (`keys.rs` stays owned by the sync crate; C adds a `BundleV2` struct in `share/identity.rs` and a version check). A v1 bundle loads, gets an identity on first unlock, and the upgrade bumps the account epoch so a v1 bundle cannot be served back.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn self_signature_verifies_and_tamper_fails() { /* flip one byte of dh → verify_self Err */ }
#[test] fn signature_is_label_bound() { /* sign under SIG, verify under LOG → Err */ }
#[test] fn safety_code_is_symmetric_and_100_bits() { /* fixed keys → known 20-char code (KAT); code(a,b) == code(b,a) */ }
#[test] fn self_sig_bound_to_user_and_epoch() { /* other user_id or epoch → verify_self Err */ }
#[test] fn non_canonical_signature_rejected() { /* malleated s → verify Err (verify_strict) */ }
#[test] fn debug_is_redacted() { /* format!("{:?}", identity) contains no key bytes */ }
#[test] fn bundle_v1_upgrades_to_v2_once_and_bumps_epoch() { /* load v1 → v2 with identity, epoch + 1; save; load → same identity */ }
#[test] fn bundle_without_pinned_group_refused() { /* device pinned group G; bundle lacks G or has a head off the chain → Err, unless own leave/remove seen */ }
#[test] fn label_kats() { /* one KAT per label in spec §4.1: bytes and one derived value */ }
#[test] fn rid_kats_and_uuid_v8() { /* fixed inputs → known UUID; version nibble 8 */ }
```

- [ ] **Step 2:** `cargo test -p camdeck-sync share::identity` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS; `cargo deny check licenses` → ok; `cargo tree -d -p camdeck-sync` shows one `curve25519-dalek`.
- [ ] **Step 5:** Commit `feat(sync): share identity keys and safety code`.

### Task C2: membership log and invites

**Files:** Create `share/log.rs`, `share/invite.rs`.

**Interfaces:**
- `pub enum LogOp { Create, Add, Remove, Leave, Promote, Demote, KeyChange, ConfirmKey, Rotate, Share, Unshare }`; `pub struct LogEntry { group, seq, prev_hash, time, actor, actor_epoch, op, subject, subject_keys: Option<PublicIdentity>, camera_id: Option<Uuid>, epoch }`.
- `pub struct LogView { head: (u64, [u8; 32]), members: BTreeMap<UserId, Member>, sharers: BTreeMap<Uuid, UserId> }` where a member's key state is `Verified | Unverified(PublicIdentity)` and a member's state is `Pending | Active | Removed { removed_seq }`; `pub fn LogView::apply(&mut self, signed: &SignedEntry, keys: &dyn KeyLookup) -> Result<Applied, LogError>` enforcing spec §4.4:
  - `Applied::Skipped` only for an entry whose signature verifies against the actor's key at that point but breaks a role rule;
  - `LogError::Paused` for a broken chain, a bad signature, an unknown or unconfirmed actor key, or an entry that depends on a skipped one.
- `pub fn LogView::key_at(user, seq) -> Option<&PublicIdentity>`: the key valid at a log position; readers use it to verify record signatures by log position, never by `hlc`.
- Invites (spec §4.3, commit then reveal):
  - `pub fn new_invite(group, admin: &Identity, head, …) -> (InviteSecret, InviteRow)`;
  - `pub fn post(code: &str, joiner: &Identity, user_id, name) -> Result<(InvitePayload, JoinerState, SealedPost)>` (picks `n_j`, commits);
  - `pub fn answer(secret, post, redeemed_by) -> Result<(AdminState, SealedAnswer)>` (constant-time MAC check, joiner signature, user id = `redeemed_by`, picks `n_a`);
  - `pub fn reveal(joiner_state, answer) -> Result<(SealedReveal, JoinCode)>` (checks the answer MAC first);
  - `pub fn check_reveal(admin_state, reveal) -> Result<JoinCode>` (checks the commitment before computing the code);
  - `JoinCode` is 16 Crockford base32 characters (80 bits), shown as four groups of four.
- `InviteSecret` is 16 bytes, zeroized, Crockford base32 encode/decode with check of length and alphabet.

- [ ] **Step 1: Tests** `create_must_be_seq0_self_signed`, `log_rejects_add_without_admin_signature`, `leave_must_be_self`, `last_admin_cannot_leave`, `admin_cannot_remove_or_demote_admin`, `demote_self_allowed`, `key_change_needs_old_and_new_signatures`, `key_change_gets_no_wraps_until_confirmed` (view marks `Unverified`; `confirm_key` by an admin makes it `Verified`), `sole_admin_key_change_confirmed_by_member`, `old_key_signature_after_key_change_ignored_whatever_hlc`, `share_signed_by_sharer_unshare_by_sharer_or_admin`, `reshare_needs_new_record_id`, `role_rule_break_with_valid_signature_is_skipped`, `bad_signature_pauses_not_skips`, `entry_after_skipped_promote_pauses`, `diverging_log_pauses_group` (same seq, different hash), `shorter_log_is_rejected`, `joiner_starts_from_invite_head`, `invite_roundtrip`, `invite_mac_mismatch_blocks_approve`, `invite_mac_binds_user_id_and_name`, `answer_refused_when_user_id_differs_from_redeemed_by`, `joiner_signature_required`, `join_commit_checked_before_code`, `join_code_differs_when_any_bound_field_or_nonce_differs`, `join_code_is_16_chars_80_bits`, `invite_code_rejects_bad_alphabet_and_length`, `invite_blob_wrong_secret_fails`, `mitm_with_two_sessions_gets_different_codes` (simulated: a middle party running one session with each side ends with codes that differ).
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): signed membership log and invites`.

### Task C3: group and camera key rings, wraps

**Files:** Create `share/keyring.rs`, `share/wrap.rs`.

**Interfaces:**
- `pub struct GroupKey { id: u32, epoch: u64, key: Zeroizing<[u8; 32]> }` (current key only; no old keys).
- `pub fn wrap_for(sender: &Identity, recipient: &PublicIdentity, wc: &WrapContext, key) -> Vec<u8>`: calls `device::seal_to(&DevicePublic(recipient_ik_dh), WrapAuth::Device(&DeviceSecret::from_bytes(&sender_ik_dh_secret)?), epoch, &context, &key)` from `src/camdeck-sync/src/device.rs` **unchanged** (mode 1, fixed `peeper-sync/v2 keyring-wrap` info, same header). The share binding is only the context: `lp("peeper-share-wrap/v1") lp(group) lp(scope) lp(key_id) lp(epoch) lp(sender) lp(recipient)` (spec §4.1). No new HKDF label.
- `pub fn unwrap(..., allowed_sender: &dyn Fn(UserId, Scope) -> bool)` via `device::open_from(&DeviceSecret::from_bytes(&own_ik_dh_secret)?, &wrapped, WrapCheck::Devices(&[DevicePublic(pinned_sender_ik_dh)]), &context)` (GK only from an admin, CK only from the camera's sharer; `WrapAuth::Psk` / `WrapCheck::Psk` are never used). `IK_dh` is its own key, never an ADR-0051 device key.
- `pub enum Scope { Group, Camera(Uuid) }`.

- [ ] **Step 1: Tests** `wrap_roundtrip`, `wrap_bound_to_every_context_field` (swap group, scope, key id, epoch, sender or recipient → Err), `wrap_context_kat`, `wrap_context_cannot_collide_with_device_or_recovery` (first byte 0x00), `wrap_uses_device_seal_to_unchanged` (a wrap opens with plain `device::open_from` and the same context), `wrap_from_unknown_sender_fails`, `gk_wrap_from_non_admin_refused`, `ck_wrap_from_non_sharer_refused` (an admin's CK wrap is refused too), `secret_needs_camera_key_not_group_key`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): group and camera key wraps`.

### Task C4: shared envelope, signatures and rotation

**Files:** Create `share/envelope.rs`, `share/rotate.rs`, `share/recipients.rs`.

**Interfaces:**
- `pub fn seal_shared(key: &GroupKey|CameraKey, signer: &Identity, aad: &SharedAad, payload) -> SealedShared { envelope, sig }`; the plaintext carries `{payload, writer_sig}`; the signature binds the author's identity epoch, `log_seq`, `locked`, `deleted` and the scope (spec §4.2). Tombstones are sealed and signed too (envelope never empty).
- `pub fn open_shared(…, members: &LogView, attestation: Option<&Reseal>) -> Result<Opened, OpenError>` (reuses `records::envelope` framing; AAD v3 length-prefixed per spec §4.2; reader rules 1–5 of spec §4.2, including: `camera_address`, `camera_recipients` and `secret` count only when written by the sharer named in the camera's `share` entry; one live `secret` row per camera and kind).
- Rotation is split into four steps (spec §4.5), each a pure planner:
  - `pub fn plan_revoke(view, op, subject) -> RevokeBatch` (log entries for `begin_rotation`);
  - `pub fn plan_publish(view, new_epoch) -> PublishBatch` (new GK, one wrap per active member);
  - `pub fn plan_reseal_chunk(rows: &[SharedRow], new_gk, view, limits) -> ResealChunk` (only `scope = 'group'` rows that pass reader rules 1–5, a failing row is never re-sealed or attested, and the plan returns a signed admin tombstone for it to push through `put_shared_records` under the pending epoch; ≤ 100 rows and ≤ 1 MiB; skips rows already at the new epoch; for a removed sharer's cameras, `unshare` entries and the camera ids for the server to delete, no tombstones);
  - `pub fn plan_finish(resealed: &[ResealedRow], signer) -> Reseal` (attestation over only the rows this admin re-sealed in this rotation, with each row's `hlc` and plaintext hash; the server checks the count).
  Only an admin may call publish, reseal and finish.
- `pub fn rekey_camera(sharer: &Identity, scope, own_recipients_record, view, secrets, address) -> RecipientsBatch` for `set_camera_recipients`: recipients come only from the sharer's own signed `camera_recipients` record, filtered to active members.

- [ ] **Step 1: Tests** `tamper_any_aad_field_fails` (loop over every field), `aad_fields_cannot_shift_across_boundaries`, `signature_from_non_member_is_ignored`, `author_id_mismatch_fails`, `signature_binds_epoch_seq_locked_deleted_scope`, `owner_only_kind_from_non_owner_ignored`, `foreign_camera_address_ignored`, `second_secret_row_for_camera_refused`, `tombstone_is_sealed_and_signed`, `writer_sig_survives_reseal`, `reseal_without_admin_attestation_ignored`, `removed_member_cannot_open_rows_after_rotation`, `rotation_reseals_all_live_rows`, `rotation_refused_for_non_admin`, `removed_members_ck_scopes_marked_stale`, `removed_sharers_cameras_unshared_and_deleted`, `gk_rotation_keeps_ck_rows_readable`, `reseal_plan_skips_camera_scope_rows`, `reseal_skips_rows_failing_reader_rules`, `attestation_lists_only_resealed_rows`, `backdated_fresh_row_ignored`, `log_seq_column_mismatch_ignored`, `camera_drop_honoured_by_sharer_client`, `ck_rekey_uses_higher_ck_epoch`, `sharer_rekeys_stale_scope`, `admin_self_wrap_not_rekeyed`, `reseal_chunk_respects_100_rows_and_1_mib`, `reseal_skips_rows_already_at_new_epoch`, `second_revoke_bumps_pending_epoch`, `old_epoch_row_rejected_after_new_key_held`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): shared envelopes and key rotation`.

### Task C5: field-clock merge

**Files:** Create `share/merge.rs`, `share/kinds.rs`.

**Interfaces:**
- `pub struct Clocked<T> { pub value: T, pub clock: Hlc }`, `pub struct ClockedMap<K, V>` with tombstones, `fn merge(&mut self, other)`, `fn gc(&mut self, now, keep: Duration)` (90 days).
- `kinds.rs`: serde structs for `GroupMeta` (with the 32-byte match key), `MemberProfile`, `SharedCamera` (owner-only `link`, runner and `locked`), `CameraAddress`, `CameraRecipients`, `SharedCameraNames`, `SharedPresets`, `SharedDetection`, `SharedLayout`, `SharedSitemap` (spec §3.1), each `Merge`, each with size and per-kind count caps.
- Shared `hlc` may be at most 10 minutes ahead of local time; Undo stamps `max(seen) + 1`.

- [ ] **Step 1: Tests** `merge_is_commutative_associative_idempotent` (proptest, every kind), `delete_vs_edit_resolves_by_clock`, `undo_wins_over_the_change_it_undoes`, `tombstone_gc_after_90_days`, `future_clock_over_10_minutes_refused`, `unknown_fields_survive_roundtrip`, `oversize_payload_rejected`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): field-clock merge for shared kinds`.

### Task C6: simulation

**Files:** Create `share/sim_tests.rs`.

- [ ] **Tests** three users, in-memory server, random delays: `invite_approve_edit_remove_leave_converges`, `leave_then_admin_rotates`, `server_withholding_never_causes_wrong_state` (only staleness), `server_403_never_wipes`, `rotation_interrupted_at_every_step_completes`, `concurrent_revokes_bump_pending_epoch`, `member_writes_during_reseal_are_skipped_not_lost`, `full_group_removal_cut_off_in_one_call` (group at every cap). Commit `test(sync): family share simulation`.

### Task B1: schema draft migration (not applied)

**Files:** Create `supabase/migrations/<date>_family_share.sql` from spec §6, with full function bodies.

- [ ] Every function: `security definer`, `set search_path = ''`, `require_uid()` first (anonymous refused), `revoke all … from public, anon` + `grant execute … to authenticated`, limits as constants at the top, one advisory lock per group, `author_user_id = auth.uid()`, server-set `owner_user_id`. Helper functions in `peeper_private`: `revoke all … from public, anon, authenticated`.
- [ ] Tables: `revoke all … from public, anon, authenticated` then `grant select … to authenticated` (not `share_invites`), as in `20261208000000_sync_init.sql`. Policies use `(select auth.uid())`. Columns `camera_id`, `locked`, `author_user_id`, `resealed_by`; `envelope` NOT NULL; membership state includes `removed` with `removed_seq`.
- [ ] Foreign keys to `auth.users` use `on delete cascade` or `set null`, never `restrict`.
- [ ] Functions from the spec §6 table: `put_identity`, `create_group`, `create_invite`, `list_invites`, `cancel_invite`, `redeem_invite`, `answer_invite`, `invite_state`, `reveal_invite`, `approve_member`, `deny_member`, `append_log`, `begin_rotation`, `publish_epoch`, `reseal_chunk`, `finish_rotation`, `set_camera_recipients` (sharer only; higher `ck_epoch`; refuses members with a `camera_drop` in force), `drop_camera_recipient` (an admin call appends `camera_drop`; refuses the camera's sharer or a non-active member, 422 `invalid_drop_subject`), `put_shared_records` (with the `key_epoch` rule for `scope = 'group'` rows: current epoch, or `pending_epoch` once wraps are published; 409 `rotation_pending` / `epoch_mismatch`; the `ck_epoch` rule for camera rows; the `log_seq` rule, 409 `stale_log_seq`; the per-member sub-quota, rows by `owner_user_id` and bytes by `author_user_id`, 413 `member_quota`; `rid` check with `extensions.digest`), `my_removal`, `delete_group`. `reseal_chunk` and `finish_rotation` touch only `scope = 'group'` rows; `finish_rotation` checks the attestation count and purges tombstones of removed owners older than 90 days.
- [ ] `begin_rotation` locks the group row `for update`, does no row writes, and must succeed whatever the group holds.
- [ ] Header comment: `-- Not applied. Owner gate 3 (plan 2026-12-09-family-share).`
- [ ] Commit `feat(db): family share schema draft (not applied)`.

### Task B2: pgTAP tests

**Files:** Create `supabase/tests/database/family_share.test.sql`.

- [ ] **Tests** (local stack only): `non_member_reads_nothing`, `pending_member_reads_no_records`, `removed_member_reads_nothing`, `removed_member_reads_only_own_removal` (`my_removal`), `secret_rows_hidden_from_non_recipient`, `wraps_only_for_recipient`, `invites_admin_only`, `redeem_once_and_expired_404`, `redeem_rate_limit`, `answer_and_reveal_once_in_order`, `pending_cap_5_counts_toward_16`, `owner_only_unshare`, `owner_set_by_server`, `owner_only_kinds`, `sharer_only_kinds`, `locked_camera_sharer_only`, `kind_scope_camera_immutable`, `rid_must_match`, `kind_check_refuses_unknown`, `secret_scope_must_be_camera`, `envelope_required_on_tombstone`, `stale_scope_secret_hidden`, `author_must_be_caller`, `rotation_steps_admin_only`, `begin_rotation_cas_conflict_409`, `key_epoch_must_match_current_or_published_epoch`, `old_epoch_write_refused_after_leave`, `member_filling_group_cannot_block_removal`, `reseal_skips_rows_already_at_new_epoch`, `reseal_chunk_deletes_only_unshared_camera_rows`, `finish_refused_while_old_rows_remain`, `rotate_with_live_ck_rows`, `ck_epoch_must_match_scope_wraps`, `set_camera_recipients_requires_higher_ck_epoch`, `admin_drop_survives_sharer_rekey`, `backdated_fresh_row_refused`, `finish_attestation_count_must_match_resealed_rows`, `member_sub_quota_enforced_admin_exempt` (includes a member renaming 15 cameras others created), `tombstones_of_removed_owners_purged_after_90_days`, `drop_refuses_sharer_and_non_member`, `unshare_deletes_camera_rows_without_tombstones`, `rid_known_answer`, `publish_wraps_cover_exactly_active_members`, `admin_cannot_remove_admin`, `log_role_rules`, `set_camera_recipients_sharer_only`, `drop_camera_recipient_admin_or_sharer`, `per_kind_caps`, `group_rows_1000_and_4_mib`, `member_cap_16`, `group_cap_8`, `identities_need_both_active`, `anon_refused_everywhere` (reads and every function), `has_function_privilege_every_function` (public, anon, authenticated; `peeper` and `peeper_private`), `no_direct_insert_update_delete`, `account_delete_not_blocked_by_family_rows`.
- [ ] Run `supabase test db` against the local stack. Commit `test(db): family share RLS and limits`.

### Task K1: cloud client and mock

**Files:** Create `cloud/share.rs` (trait `ShareDirectory` + HTTP impl), `cloud/share_wire.rs` (request/response structs), `cloud/mock_share.rs` (in-memory impl that enforces the same rules as spec §6, including the `key_epoch` and `ck_epoch` rules, the `log_seq` rule, `camera_drop`, `rid`, per-kind caps, the per-member sub-quota and sharer-only kinds), `cloud/share_tests.rs`.

- [ ] **Tests** against the mock: `pull_group_reads_since_hlc`, `put_respects_100_rows_and_1_mib`, `reseal_chunk_respects_limits`, `403_maps_to_paused_not_removed`, `409_rotation_pending_holds_outbox`, `409_epoch_mismatch_refetches_wraps`, `409_maps_to_retry`, `413_maps_to_full`, `my_removal_returns_only_up_to_removed_seq`, `wire_never_contains_plaintext` (serialize every request with a known plaintext and search for it), `errors_carry_no_payload`. Commit `feat(cloud): family share directory client`.

### Task R1: local share links and field redirection

**Files:** Create `src/camdeck-config/src/share.rs` (`ShareLink`, address pin per device and camera, `[shares]` table), `record_sync/share_map.rs`.

- [ ] **Tests** `unshared_camera_unchanged`, `shared_camera_reads_fields_from_group_record`, `edit_writes_group_record_not_local_maps`, `stop_sharing_copies_back_to_local`, `config_roundtrip_with_and_without_shares`, `address_pin_never_synced`. Commit `feat(sync): share links and field redirection`.

### Task R2: group round

**Files:** Create `record_sync/share_round.rs`, `record_sync/share_round_tests.rs`, `record_sync/share_notice.rs`.

- [ ] **Tests** `round_order_log_wraps_records_outbox`, `pace_shared_across_groups`, `forbidden_or_empty_never_deletes_local`, `removed_member_reads_own_remove_and_wipes` (via `my_removal`), `signed_remove_converts_to_personal_copy`, `removed_group_drops_outbox_and_secrets_after_signed_remove`, `pending_rotation_holds_outbox`, `admin_continues_pending_rotation_in_chunks`, `changed_host_asks_before_password`, `address_with_credential_query_param_refused`, `unverified_member_writes_not_merged_into_safety_fields`, `changed_by_notice_for_alert_and_schedule`, `undo_restores_previous_value_with_new_clock`, `schedule_runs_only_on_runner_pc`, `cloud_camera_link_suggested_on_hmac_match`, `no_link_without_match`, `pinned_heads_committed_to_bundle_once_per_round`. Commit `feat(sync): family share round`.

### Task S1: secret mapper and allow-list

**Files:** Create `record_sync/secret.rs`, `record_sync/secret_tests.rs`.

- [ ] **Tests** `allow_list_accepts_only_lan_and_device_key_refs` (feed one reference of every shape: `lan/<uuid>`, `device-key/bridge/<provider>/<serial>`, `device-key/lan/<uuid>`, `bridge/<bridge>/<account>/<name>` token, account password, appKey, appSecret, `camdeck-sync/…`, `mcp/http-token`, `share/…`, unknown prefix → exactly the `lan/` and `device-key/` shapes accepted), `ref_built_from_picked_camera_not_payload`, `linking_never_uploads_members_own_credential`, `share_copy_never_overwrites_own_secret`, `own_secret_wins_on_connect`, `share_copy_never_pushed_again`, `payload_over_2048_bytes_refused`, `account_scope_roundtrip`, `account_secrets_resealed_on_device_removal`, `shared_scope_needs_camera_key`, `turn_off_tombstones_and_keeps_local`, `share_targets_deleted_on_remove_leave_unshare_and_recipient_change`. Commit `feat(sync): opt-in credential sync mapper`.

### Task S2: switch and leak tests

**Files:** Create `ui/sync_settings/credentials.rs`; one line in `ui/sync_settings/mod.rs`.

- [ ] **Tests** `switch_off_by_default`, `switch_disabled_before_key_step`, `confirm_card_text`, `secret_never_reaches_log_or_debug` (log capture over push, pull, apply and off), `received_secrets_deleted_on_signed_removal`, `stale_scope_secret_not_used`. Commit `feat(ui): Sync camera passwords switch`.

### Task U1: text safety helper

**Files:** Create `ui/text_safe.rs`.

- [ ] **Tests** `strips_bidi_and_control`, `cuts_at_char_boundary`, `empty_becomes_placeholder`. Commit `feat(ui): untrusted text helper`.

### Task U2: Family page

**Files:** Create `ui/family_settings/{mod,page,members,invite,join,approve,kittest_tests}.rs`; one sidebar line in `ui/settings.rs`.

- [ ] **Tests** (kittest) `hidden_in_local_mode`, `invite_card_shows_code_qr_and_expiry`, `pending_row_approve_and_deny`, `pending_row_shows_16_char_join_code_after_reveal`, `mac_mismatch_shows_deny_only`, `key_changed_needs_code_compare`, `sole_admin_key_change_member_can_confirm_after_compare`, `remove_hidden_on_admin_rows`, `last_admin_cannot_leave`, `cant_reach_family_banner_keeps_data`, `family_change_refused_notice`, `family_history_mismatch_paused_banner`, `emails_never_rendered`, `join_flow_shows_join_code_and_waits`. Commit `feat(ui): Family settings page`.

### Task U3: Share dialog

**Files:** Create `ui/share_dialog.rs`, `ui/share_dialog_tests.rs`; one menu line in `ui/camera_row_menu.rs`.

- [ ] **Tests** `password_section_hidden_when_switch_off`, `member_boxes_unchecked_by_default`, `checking_member_shows_warning`, `cloud_camera_shows_vendor_note_no_password_field`, `admin_view_can_only_remove_recipient`, `stop_sharing_only_for_sharer_or_admin`, `runner_address_and_lock_only_for_sharer`, `address_with_password_param_shows_error`, `address_prompt_shows_host_on_first_use_and_change`, `runner_pc_picker`. Commit `feat(ui): per-camera Share dialog`.

### Task D1: docs

**Files:** Modify `docs/security/threat-model.md` (Family share section from spec §8), add a Family section to `docs/user-guide.md`, add a CHANGELOG `[Unreleased]` line.

- [ ] Grep the diff for e-mails, IPs outside RFC 5737, serial-like strings and project refs → none. Commit `docs: family share threat model and user guide`.

---

## Owner gates

1. ADR-0066 accepted (before any lane).
2. `ed25519-dalek` added: licence (BSD-3-Clause) and audit coverage checked, `cargo deny check
   licenses` green, one `curve25519-dalek` in the tree (before C1).
3. Schema apply to the hosted project, after B2 passes locally and gate 4 has reviewed §6. Done by
   the owner or with the owner's explicit OK through the coordinator. No lane applies it.
4. External security review of the protocol (spec §4) and the schema before the `family-share`
   feature is turned on for anyone.
5. ~~Answers to ADR-0066 open questions 1–13.~~ Answered by the owner on 2026-12-09 (suggested
   defaults, see ADR-0066 "Owner decisions"); U2 and U3 follow them.
6. Privacy text: the server learns who is in a family with whom. The privacy policy and the
   sign-in screen must say so before release.
7. ADR-0051 amendment: removing a device revokes its Peeper session, bumps the identity epoch and
   re-seals account-scope `secret` rows (needed before C2's key-change flow and S1 can ship).
