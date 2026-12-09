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
- The credential allow-list is closed: only `lan/<uuid>` and the device verification-code ref.
  Anything under `bridge/…` is refused. A new credential kind needs an ADR change.
- Production builds keep `DisabledSyncService`. Family share code sits behind a new cargo feature
  `family-share` in `camdeck-app` (off by default, like `story-preview`) until owner gates 4 and 5.
- `ui/settings.rs`, `app.rs`, `state.rs`: one-line wiring only (a `Msg` variant, a sub-state
  field, a sidebar entry). No god-file growth; new code lives in new modules under 400 lines each.
- Untrusted text (group, member, camera and preset names) is sanitised by one shared helper (spec
  §3.6) before it is stored or drawn.
- RAM is tight on the build PC: `CARGO_BUILD_JOBS=2`, one cargo command at a time. Run the lane
  gate (`cargo test -p <crate>`, `cargo clippy -- -D warnings`, `cargo fmt --check`) before
  `worker_done`.

## Review Focus

1. **Removed member cannot read new data:** after `remove`, every live GK row is sealed under the
   new epoch, the removed person's CK scopes are stale, and RLS stops their reads. Tests:
   `removed_member_cannot_open_rows_after_rotation`, `removed_members_ck_scopes_marked_stale`
   (Task C4) and pgTAP `removed_member_reads_nothing`, `stale_scope_secret_hidden` (Task B2).
2. **Non-recipient never sees a shared password:** neither by RLS nor by key. Tests:
   `secret_needs_camera_key_not_group_key` (Task C3), pgTAP `secret_rows_hidden_from_non_recipient`
   (Task B2).
3. **Vendor credentials never leave the PC:** Test: `allow_list_accepts_exactly_two_ref_shapes`
   (Task S1).
4. **No secret in logs:** a test drives push, pull, apply and turning the switch off with a known
   secret and a log capture. Test: `secret_never_reaches_log_or_debug` (Task S2).
5. **Server cannot add a member or fake a key:** Tests: `log_rejects_add_without_admin_signature`,
   `invite_mac_mismatch_blocks_approve`, `join_code_changes_with_any_bound_field`,
   `diverging_log_pauses_group`, `key_change_gets_no_wraps_until_confirmed` (Task C2).
6. **Concurrent edits converge:** Test: `merge_is_commutative_associative_idempotent` property
   test for every shared kind (Task C5).
7. **The server cannot wipe a member's data:** a 403 or an empty read only pauses. Test:
   `forbidden_or_empty_never_deletes_local` (Task R2), `signed_remove_converts_to_personal_copy`.
8. **Members cannot take over owner-only fields:** Tests: pgTAP `owner_set_by_server`,
   `owner_only_kinds`, `kind_and_scope_immutable` (Task B2); `changed_host_asks_before_password`
   (Task R2).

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

C1 requires owner gate 2 (ed25519-dalek). Until then C can start with C3–C5, which need only
crates already in the lock.

---

### Task C1: identity keys and safety code

**Files:** Create `src/camdeck-sync/src/share/mod.rs`, `share/identity.rs`, `share/labels.rs`. Modify `src/camdeck-sync/Cargo.toml` (add `ed25519-dalek` with the `zeroize` feature, same curve backend as `x25519-dalek`).

**Interfaces:**
- Produces:
  - `pub struct Identity { dh: x25519_dalek::StaticSecret, sig: ed25519_dalek::SigningKey }` (no `Debug` beyond `<redacted>`, zeroize on drop)
  - `pub struct PublicIdentity { pub dh: [u8; 32], pub sig: [u8; 32], pub self_sig: [u8; 64] }`
  - `impl Identity { pub fn generate(rng) -> Self; pub fn public(&self) -> PublicIdentity; pub fn sign(&self, label: &Label, msg: &[u8]) -> [u8; 64] }`
  - `impl PublicIdentity { pub fn verify_self(&self, user_id, epoch) -> Result<()>; pub fn verify(&self, label, msg, sig) -> Result<()> }` (Ed25519 `verify_strict` only)
  - `pub fn safety_code(a: &PublicIdentity, b: &PublicIdentity) -> String` (100 bits, 20 base32 chars in groups of 4, same result whichever side computes it)
  - `labels.rs`: every label from spec §4.1 as a `const`, nothing else.
- Bundle v2: identity is added to the ADR-0051 key bundle (`keys.rs` stays owned by the sync crate; C adds a `BundleV2` struct in `share/identity.rs` and a version check; v1 bundles load and get an identity on first unlock).

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn self_signature_verifies_and_tamper_fails() { /* flip one byte of dh → verify_self Err */ }
#[test] fn signature_is_label_bound() { /* sign under SIG, verify under LOG → Err */ }
#[test] fn safety_code_is_symmetric_and_100_bits() { /* fixed keys → known 20-char code (KAT); code(a,b) == code(b,a) */ }
#[test] fn self_sig_bound_to_user_and_epoch() { /* other user_id or epoch → verify_self Err */ }
#[test] fn non_canonical_signature_rejected() { /* malleated s → verify Err (verify_strict) */ }
#[test] fn debug_is_redacted() { /* format!("{:?}", identity) contains no key bytes */ }
#[test] fn bundle_v1_upgrades_to_v2_once() { /* load v1 → v2 with identity; save; load → same identity */ }
```

- [ ] **Step 2:** `cargo test -p camdeck-sync share::identity` → FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** PASS; `cargo deny check licenses` → ok; `cargo tree -d -p camdeck-sync` shows one `curve25519-dalek`.
- [ ] **Step 5:** Commit `feat(sync): share identity keys and safety code`.

### Task C2: membership log and invites

**Files:** Create `share/log.rs`, `share/invite.rs`.

**Interfaces:**
- `pub enum LogOp { Create, Add, Remove, Leave, Promote, Demote, KeyChange, ConfirmKey, Rotate }`; `pub struct LogEntry { group, seq, prev_hash, time, actor, op, subject, subject_keys: Option<PublicIdentity>, epoch }`
- `pub struct LogView { head: (u64, [u8; 32]), members: BTreeMap<UserId, Member> }` where a member's key state is `Verified | Unverified(PublicIdentity)`; `pub fn LogView::apply(&mut self, signed: &SignedEntry, keys: &dyn KeyLookup) -> Result<Applied, LogError>` enforcing spec §4.4 (`Applied::Skipped` for a role-rule break, `LogError::Fork` only for a chain break).
- `pub fn new_invite(group, admin: &Identity, head, …) -> (InviteSecret, InviteRow)`; `pub fn redeem(code: &str, joiner: &Identity, user_id, name) -> Result<(InvitePayload, Redemption)>`; `pub fn check_redemption(secret, redemption) -> Result<JoinCode>` (constant-time MAC check plus joiner signature); `pub fn join_code(bound) -> JoinCode` (6 digits).
- `InviteSecret` is 16 bytes, zeroized, Crockford base32 encode/decode with check of length and alphabet.

- [ ] **Step 1: Tests** `create_must_be_seq0_self_signed`, `log_rejects_add_without_admin_signature`, `leave_must_be_self`, `last_admin_cannot_leave`, `admin_cannot_remove_or_demote_admin`, `key_change_needs_old_and_new_signatures`, `key_change_gets_no_wraps_until_confirmed` (view marks `Unverified`; `confirm_key` by an admin makes it `Verified`), `role_rule_break_is_skipped_not_fork`, `diverging_log_pauses_group` (same seq, different hash → `LogError::Fork`), `shorter_log_is_rejected`, `joiner_starts_from_invite_head`, `invite_roundtrip`, `invite_mac_mismatch_blocks_approve`, `invite_mac_binds_user_id_and_name`, `joiner_signature_required`, `join_code_changes_with_any_bound_field`, `invite_code_rejects_bad_alphabet_and_length`, `invite_blob_wrong_secret_fails`, KATs for each HKDF label.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): signed membership log and invites`.

### Task C3: group and camera key rings, wraps

**Files:** Create `share/keyring.rs`, `share/wrap.rs`.

**Interfaces:**
- `pub struct GroupKey { id: u32, epoch: u64, key: Zeroizing<[u8; 32]> }` (current key only; no old keys).
- `pub fn wrap_for(sender: &Identity, recipient: &PublicIdentity, wi: &WrapInfo, key) -> Vec<u8>` using the ADR-0051 wrap v2 schedule with info `lp("peeper-share-wrap/v1") lp(group) lp(scope) lp(key_id) lp(epoch) lp(sender) lp(recipient)`; `pub fn unwrap(..., allowed_sender: &dyn Fn(UserId, Scope) -> bool)` (GK only from an admin, CK only from the sharer or an admin).
- `pub enum Scope { Group, Camera(Uuid) }`.

- [ ] **Step 1: Tests** `wrap_roundtrip`, `wrap_bound_to_every_info_field` (swap group, scope, key id, epoch, sender or recipient → Err), `wrap_from_unknown_sender_fails`, `gk_wrap_from_non_admin_refused`, `ck_wrap_from_non_sharer_refused`, `secret_needs_camera_key_not_group_key`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): group and camera key wraps`.

### Task C4: shared envelope, signatures and rotation

**Files:** Create `share/envelope.rs`, `share/rotate.rs`.

**Interfaces:**
- `pub fn seal_shared(key: &GroupKey|CameraKey, signer: &Identity, aad: &SharedAad, payload) -> SealedShared { envelope, sig }`; the plaintext carries `{payload, writer_sig}` (spec §4.2); `pub fn open_shared(…, members: &LogView, attestation: Option<&Reseal>) -> Result<Opened, OpenError>` (reuses `records::envelope` framing; AAD v3 length-prefixed per spec §4.2).
- `pub fn plan_rotation(view: &LogView, removed: Option<UserId>, rows: &[SharedRow], …) -> RotationBatch { log_entries, wraps, rows, attestation, stale_scopes }`. Only an admin may call it. A group is capped at 30 cameras, so the batch always fits 1 MiB; no split.
- `pub fn rekey_camera(sharer: &Identity, scope, recipients, secrets) -> RecipientsBatch` for `set_camera_recipients`.

- [ ] **Step 1: Tests** `tamper_any_aad_field_fails` (loop over every field), `aad_fields_cannot_shift_across_boundaries`, `signature_from_non_member_is_ignored`, `writer_id_mismatch_fails`, `owner_only_kind_from_non_owner_ignored`, `writer_sig_survives_reseal`, `reseal_without_admin_attestation_ignored`, `removed_member_cannot_open_rows_after_rotation`, `rotation_reseals_all_live_rows`, `rotation_refused_for_non_admin`, `removed_members_ck_scopes_marked_stale`, `sharer_rekeys_stale_scope`, `rotation_batch_fits_1_mib_at_30_cameras`, `old_epoch_row_rejected_after_new_key_held`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): shared envelopes and key rotation`.

### Task C5: field-clock merge

**Files:** Create `share/merge.rs`, `share/kinds.rs`.

**Interfaces:**
- `pub struct Clocked<T> { pub value: T, pub clock: Hlc }`, `pub struct ClockedMap<K, V>` with tombstones, `fn merge(&mut self, other)`, `fn gc(&mut self, now, keep: Duration)` (90 days).
- `kinds.rs`: serde structs for `GroupMeta` (with the 32-byte match key), `MemberProfile`, `SharedCamera` (owner-only `link` and runner), `SharedCameraNames`, `SharedPresets`, `SharedDetection`, `SharedLayout`, `SharedSitemap` (spec §3.1), each `Merge`, each with size caps.

- [ ] **Step 1: Tests** `merge_is_commutative_associative_idempotent` (proptest, every kind), `delete_vs_edit_resolves_by_clock`, `tombstone_gc_after_90_days`, `future_clock_over_24h_refused`, `unknown_fields_survive_roundtrip`, `oversize_payload_rejected`.
- [ ] **Steps 2-5:** fail → implement → pass → commit `feat(sync): field-clock merge for shared kinds`.

### Task C6: simulation

**Files:** Create `share/sim_tests.rs`.

- [ ] **Tests** three users, in-memory server, random delays: `invite_approve_edit_remove_leave_converges`, `leave_then_admin_rotates`, `server_withholding_never_causes_wrong_state` (only staleness), `server_403_never_wipes`, `concurrent_rotations_one_wins_other_retries`, `rotation_conflicts_with_concurrent_edit_and_retries`. Commit `test(sync): family share simulation`.

### Task B1: schema draft migration (not applied)

**Files:** Create `supabase/migrations/<date>_family_share.sql` from spec §6, with full function bodies.

- [ ] Every function: `security definer`, `set search_path = ''`, `require_uid()` first (anonymous refused), `revoke all … from public, anon` + `grant execute … to authenticated`, limits as constants at the top, one advisory lock per group, `writer_user_id = auth.uid()`, server-set `owner_user_id`.
- [ ] Tables: `revoke all … from public, anon, authenticated` then `grant select … to authenticated` (not `share_invites`), as in `20261208000000_sync_init.sql`. Policies use `(select auth.uid())`.
- [ ] `rotate_group` locks the group row `for update` and refuses (PT409) when a stored row has a newer `hlc` or a live row is missing from the batch.
- [ ] Header comment: `-- Not applied. Owner gate 3 (plan 2026-12-09-family-share).`
- [ ] Commit `feat(db): family share schema draft (not applied)`.

### Task B2: pgTAP tests

**Files:** Create `supabase/tests/database/family_share.test.sql`.

- [ ] **Tests** (local stack only): `non_member_reads_nothing`, `pending_member_reads_no_records`, `removed_member_reads_nothing`, `secret_rows_hidden_from_non_recipient`, `wraps_only_for_recipient`, `invites_admin_only`, `redeem_once_and_expired_404`, `redeem_rate_limit`, `pending_cap_5_counts_toward_16`, `owner_only_unshare`, `owner_set_by_server`, `owner_only_kinds`, `kind_and_scope_immutable`, `kind_check_refuses_unknown`, `secret_scope_must_be_camera`, `stale_scope_secret_hidden`, `writer_must_be_caller`, `rotate_admin_only`, `rotate_cas_conflict_409`, `rotate_refuses_newer_row`, `admin_cannot_remove_admin`, `log_role_rules`, `set_camera_recipients_sharer_or_admin`, `camera_cap_30`, `group_quota_413`, `member_cap_16`, `group_cap_8`, `identities_need_both_active`, `anon_refused_everywhere` (reads and every function), `no_direct_insert_update_delete`, `account_delete_restricted_while_member`.
- [ ] Run `supabase test db` against the local stack. Commit `test(db): family share RLS and limits`.

### Task K1: cloud client and mock

**Files:** Create `cloud/share.rs` (trait `ShareDirectory` + HTTP impl), `cloud/share_wire.rs` (request/response structs), `cloud/mock_share.rs` (in-memory impl that enforces the same rules as spec §6), `cloud/share_tests.rs`.

- [ ] **Tests** against the mock: `pull_group_reads_since_hlc`, `put_respects_100_rows_and_1_mib`, `403_maps_to_paused_not_removed`, `409_maps_to_retry`, `413_maps_to_full`, `wire_never_contains_plaintext` (serialize every request with a known plaintext and search for it), `errors_carry_no_payload`. Commit `feat(cloud): family share directory client`.

### Task R1: local share links and field redirection

**Files:** Create `src/camdeck-config/src/share.rs` (`ShareLink`, `[shares]` table), `record_sync/share_map.rs`.

- [ ] **Tests** `unshared_camera_unchanged`, `shared_camera_reads_fields_from_group_record`, `edit_writes_group_record_not_local_maps`, `stop_sharing_copies_back_to_local`, `config_roundtrip_with_and_without_shares`. Commit `feat(sync): share links and field redirection`.

### Task R2: group round

**Files:** Create `record_sync/share_round.rs`, `record_sync/share_round_tests.rs`, `record_sync/share_notice.rs`.

- [ ] **Tests** `round_order_log_wraps_records_outbox`, `pace_shared_across_groups`, `forbidden_or_empty_never_deletes_local`, `signed_remove_converts_to_personal_copy`, `removed_group_drops_outbox_and_secrets_after_signed_remove`, `changed_host_asks_before_password`, `unverified_member_writes_not_merged_into_safety_fields`, `changed_by_notice_for_alert_and_schedule`, `undo_restores_previous_value_with_new_clock`, `schedule_runs_only_on_runner_pc`, `cloud_camera_link_suggested_on_hmac_match`, `no_link_without_match`. Commit `feat(sync): family share round`.

### Task S1: secret mapper and allow-list

**Files:** Create `record_sync/secret.rs`, `record_sync/secret_tests.rs`.

- [ ] **Tests** `allow_list_accepts_exactly_two_ref_shapes` (feed every known ref shape: `lan/<uuid>`, verification code, `bridge/ezviz/...` token, account password, appKey, appSecret → exactly two accepted), `payload_over_2048_bytes_refused`, `account_scope_roundtrip`, `shared_scope_needs_camera_key`, `turn_off_tombstones_and_keeps_local`. Commit `feat(sync): opt-in credential sync mapper`.

### Task S2: switch and leak tests

**Files:** Create `ui/sync_settings/credentials.rs`; one line in `ui/sync_settings/mod.rs`.

- [ ] **Tests** `switch_off_by_default`, `switch_disabled_before_key_step`, `confirm_card_text`, `secret_never_reaches_log_or_debug` (log capture over push, pull, apply and off), `received_secrets_deleted_on_signed_removal`, `stale_scope_secret_not_used`. Commit `feat(ui): Sync camera passwords switch`.

### Task U1: text safety helper

**Files:** Create `ui/text_safe.rs`.

- [ ] **Tests** `strips_bidi_and_control`, `cuts_at_char_boundary`, `empty_becomes_placeholder`. Commit `feat(ui): untrusted text helper`.

### Task U2: Family page

**Files:** Create `ui/family_settings/{mod,page,members,invite,join,approve,kittest_tests}.rs`; one sidebar line in `ui/settings.rs`.

- [ ] **Tests** (kittest) `hidden_in_local_mode`, `invite_card_shows_code_qr_and_expiry`, `pending_row_approve_and_deny`, `pending_row_shows_join_code_and_fingerprint`, `mac_mismatch_shows_deny_only`, `key_changed_needs_code_compare`, `remove_hidden_on_admin_rows`, `last_admin_cannot_leave`, `cant_reach_family_banner_keeps_data`, `emails_never_rendered`, `join_flow_shows_join_code_and_waits`. Commit `feat(ui): Family settings page`.

### Task U3: Share dialog

**Files:** Create `ui/share_dialog.rs`, `ui/share_dialog_tests.rs`; one menu line in `ui/camera_row_menu.rs`.

- [ ] **Tests** `password_section_hidden_when_switch_off`, `member_boxes_unchecked_by_default`, `checking_member_shows_warning`, `cloud_camera_shows_vendor_note_no_password_field`, `stop_sharing_only_for_sharer_or_admin`, `runner_and_address_only_for_sharer_or_admin`, `runner_pc_picker`. Commit `feat(ui): per-camera Share dialog`.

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
5. Answers to ADR-0066 open questions 1–13. Questions 1, 4, 5 and 10 change UI tasks U2 and U3, so
   they are needed before U starts.
6. Privacy text: the server learns who is in a family with whom. The privacy policy and the
   sign-in screen must say so before release.
7. ADR-0051 amendment: removing a device revokes its Peeper session and bumps the identity
   epoch (needed before C2's key-change flow can ship).
