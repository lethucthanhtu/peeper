# CamDeck v1 code review: core, config, LAN, media session, importer

Reviewed commit: `bb6a57f` (main). Reviewer: quality-control worker, task `task_028d9bb09c34`.

## Scope and method

| Area | Tasks | Files |
|---|---|---|
| camdeck-core | T2, T5 | `src/camdeck-core/src/*` |
| camdeck-config | T6, T7 | `src/camdeck-config/src/*` (store, atomic, migrate, model, keyring store, paths) |
| Studio importer | T4 | `src/camdeck-config/src/import/*` |
| camdeck-lan | T9, T14, T15 | `src/camdeck-lan/src/*`, `presets.toml` |
| Media session state machine | T10 | `src/camdeck-media/src/session.rs` |
| Tests | all of the above | unit tests, `tests/onvif_device.rs`, `tests/onvif_ptz.rs`, `tests/discovery.rs`, `tests/media_session.rs` |

Method:

1. I read every file in scope against the plan (`docs/superpowers/plans/2026-11-22-camdeck-v1.md`).
2. Two read-only subagents covered camdeck-lan and `session.rs`.
3. I checked every candidate finding against the code myself.
4. Each kept finding has a failing scratch test or a concrete input. The scratch tests ran in a separate crate outside the repo (`E:\tmp\camdeck-qc-scratch`); they are not committed.
5. Candidates I could not show were dropped (see the end of this file).

No product code was changed.

## Test results

All runs used `scripts\env.ps1`, so the target directory, TMP and FFmpeg were on E:.

| Command | Result |
|---|---|
| `cargo test -p camdeck-core` | 22 passed |
| `cargo test -p camdeck-config` | 39 passed, 1 ignored |
| `cargo test -p camdeck-lan` (unit) | 34 passed |
| `cargo test -p camdeck-media` (unit, incl. `session::tests`) | 22 passed |
| `cargo test -p camdeck-tests --test onvif_device --test onvif_ptz --test discovery --test media_session` | 11 + 3 + 5 + 1 passed |

**Outside scope:** `cargo test -p camdeck-tests` with no filter stops at `bridge_host.rs` (T13). Two tests panic at `tests/support/mod.rs:43` because the bridge test binaries were not built first.

- `bin_path` looks for them next to the test exe, after removing a `deps` folder from the path.
- With this toolchain the test exe is under `debug\build\camdeck-tests\<hash>\out\`, not `debug\deps\`.
- So the lookup may still fail after building. I did not verify this; it is left to the T13 owner.

## Summary

| Severity | Count |
|---|---|
| Blocker | 0 |
| Major | 1 |
| Minor | 9 |

## Findings

| ID | Sev | Location | Finding |
|---|---|---|---|
| CFG-1 | major | `src/camdeck-config/src/store.rs:231`, `:238-254` | A new corrupt-config backup can be deleted straight away |
| MED-1 | minor | `src/camdeck-media/src/session.rs:269-276` | The 60 s healthy-playback reset is lost while a refresh runs |
| MED-2 | minor | `src/camdeck-media/src/session.rs:331-339` | A hidden tile is never paused after a GPU reset |
| MED-3 | minor | `src/camdeck-media/src/session.rs:413`, `:427-428` | `RateLimited.retry_after` has no upper limit |
| LAN-4 | minor | `src/camdeck-lan/src/provider.rs:181-183` | A failed `update_device` still changes the device |
| LAN-3 | minor | `src/camdeck-lan/src/discovery.rs:81-85`, `:228` | Discovery reads replies with no size limit and follows redirects |
| LAN-7 | minor | `src/camdeck-lan/src/onvif/mod.rs:77-80` | The ONVIF client honours system and env proxies |
| CORE-1 | minor | `src/camdeck-core/src/redact.rs:43-44`, `:55-60` | A percent-encoded sensitive query key is not redacted |
| DEP-1 | minor | `src/camdeck-config/Cargo.toml:24`, `src/camdeck-lan/Cargo.toml:16,25` | Unused dependencies |
| TEST-1 | minor | tests for the items above | No test covers these paths |

### CFG-1 (major): a new corrupt-config backup can be deleted straight away

**Location:** `src/camdeck-config/src/store.rs:231` (rename) and `:238-254` (`prune_backups`).

**Problem:**

1. `backup_corrupt` renames the corrupt file to `config.toml.bak-<now>`.
2. `prune_backups` then sorts backups by **modified time**. A rename keeps the original mtime.
3. If the corrupt file was last written before the existing backups (for example, a config copied back from another PC, restored from a backup, or simply older), the backup just created sorts oldest.
4. It is the first one deleted.

The user's only copy of the corrupt config is gone. `LoadOutcome.backup` then names a file that no longer exists.

**Evidence:** scratch test `qc_backup_of_old_mtime_file_is_pruned_immediately`.

1. Write three files `config.toml.bak-20991231-00000{0,1,2}`.
2. Write `config.toml` with the content `not = [toml`.
3. Set its mtime to now − 1 day.
4. Call `ConfigStore::load_config()`.

It fails with:

```
reported backup …\config.toml.bak-20261122-181905 was pruned: the corrupt file is gone
```

**Fix:** sort by the timestamp in the file name, using the numeric `-N` suffix as tiebreaker. The name is written by the same code, so it is a reliable order. Never prune the path just created. Add the scratch test as a unit test.

### MED-1 (minor): the 60 s healthy-playback reset is lost while a refresh runs

**Location:** `src/camdeck-media/src/session.rs:269-276`, and the exits from `Refreshing`.

**Problem:**

- `State::Refreshing { deadline }` does not carry `healthy_since`.
- The exits from it (`StreamEnded`, `Stall`, `MediaError`) call `fail` without `leave_live`.
- `back_to_live` (commit or abort) restarts `healthy_since` at `now`.

So playback that has been healthy for minutes does not reset the backoff in either of these cases:

- the stream drops during a make-before-break refresh, or
- the stream drops within 60 s after one.

The tile then waits up to 30 s instead of 1 s. Plan T10 says healthy playback for 60 s resets the backoff (`healthy_60s_resets_backoff`).

**Evidence:** scratch test `qc_med1_healthy_reset_lost_across_refresh`.

1. 4 failures.
2. `FirstFrame` at t0.
3. `ExpiresSoon` at t0+100 s.
4. `StreamEnded` at t0+101 s.

Expected `Reconnecting { attempt: 1, next_at: +1 s }`. The test fails: the machine reports attempt 5 with a 16 s delay.

**Fix:**

- Carry `healthy_since` in `Refreshing`, and call `leave_live(healthy_since, now)` on every failure exit.
- Keep the original `healthy_since` on abort.
- On commit, keep it too: the tile showed frames throughout.

### MED-2 (minor): a hidden tile is never paused after a GPU reset

**Location:** `src/camdeck-media/src/session.rs:331-339`.

**Problem:**

1. The tile is `Hidden` while `Live`, which arms a pause tick at h+10 s.
2. `GpuLost` arrives before that tick, and the tick is then ignored in `DeviceLost`.
3. `GpuRestored` returns to `Live` with only `[ResumeDecoder]`, so no new pause tick is scheduled.
4. Because `hidden_since` is still set, later `Hidden` events are dropped as duplicates.

The tile keeps decoding while invisible until it is shown again. `open()` re-arms the timer for exactly this reason, but this path skips it.

**Evidence:** scratch test `qc_med2_hidden_pause_lost_after_gpu_restore`.

1. `Live` + `Hidden` at t0.
2. `GpuLost` at t0+5 s.
3. `Tick` at t0+10 s.
4. `GpuRestored` at t0+12 s.

The returned actions are `[ResumeDecoder]`; no `ScheduleTick`.

**Fix:** in the `GpuRestored if self.lost_from_live` arm, when `hidden_since` is `Some(h)`, also push `ScheduleTick((h + HIDDEN_PAUSE).max(now))`.

### MED-3 (minor): `RateLimited.retry_after` has no upper limit

**Location:** `src/camdeck-media/src/session.rs:413` and `:427-428`.

**Problem:**

- `min_delay = *retry_after` is used as given.
- The bridge mapping (`src/camdeck-bridge/src/host/errors.rs:40-44`) takes `retryAfterMs` straight from the bridge's JSON as a `u64`.

**Evidence:** a bridge reply `{"retryAfterMs": 18446744073709551615}` becomes `Duration::from_millis(u64::MAX)`.

- The scratch test `qc_med3_huge_retry_after_panics` shows this does **not** panic on Windows: the `Instant` addition fits.
- But the tile is scheduled to retry about 584 million years later. It stays in `Reconnecting` until the user presses retry.
- The subagent's original claim that this panics was wrong and is not reported.

**Fix:** clamp `retry_after`, either in `map_rpc_error` or in `fail`, for example to `BACKOFF_MAX` or a few minutes. Use `now.checked_add` as a guard.

### LAN-4 (minor): a failed `update_device` still changes the device

**Location:** `src/camdeck-lan/src/provider.rs:181-183`.

**Problem:**

- `dev.update(spec)?` replaces the host, ports and client before `apply_secret` runs.
- If storing the secret fails (`SecretError::TooLarge` → `Error::Protocol`), the call returns `Err`.
- But the device already uses the new settings, and no `DeviceUpdated` event is emitted.

**Evidence:** scratch test `qc_update_device_failed_secret_leaves_device_changed`.

1. Add a device at 192.168.1.20 with the fake secret `FAKE-CODE`.
2. Call `update_device` with host 192.168.1.99 and a 2561-byte secret.

The call returns `Err`, but `spec().host` is `192.168.1.99`.

**Fix:** store or validate the secret first, then call `dev.update(spec)`. Or keep the old spec and restore it on error.

### LAN-3 (minor): discovery reads replies with no size limit and follows redirects

**Location:** `src/camdeck-lan/src/discovery.rs:81-85` (client) and `:228` (`r.bytes()`).

**Problem:**

- `enrich` POSTs `GetDeviceInformation` to whatever XAddr a WS-Discovery reply names. Any host on the LAN can send one.
- The client keeps reqwest's default redirect policy (follows up to 10).
- It reads the whole body with `bytes()`, with no limit apart from the 2 s timeout.
- `OnvifClient` uses `Policy::none()` and the 1 MiB `MAX_SOAP_BYTES` cap.

**Evidence (concrete input):**

- A LAN host answers the probe with XAddr `http://<host>/onvif` and streams an endless `200` body. About 2 s of it is buffered per match, roughly 250 MB at 1 Gb/s, and a reply can list several matches.
- Alternatively, the host answers `307` to another address, and discovery re-POSTs there.

**Fix:** `.redirect(Policy::none())`, and read with the same capped reader the ONVIF client uses (`MAX_SOAP_BYTES`).

### LAN-7 (minor): the ONVIF client honours system and env proxies

**Location:** `src/camdeck-lan/src/onvif/mod.rs:77-80`.

**Problem:** discovery builds its client with `.no_proxy()`, but `OnvifClient::new` does not. reqwest uses `HTTP_PROXY`/`HTTPS_PROXY`/`ALL_PROXY` and, on Windows, the system proxy by default.

**Evidence (concrete input):** with `HTTP_PROXY=http://proxy.corp:8080` set, every SOAP call to `192.168.x.x` is sent to the proxy. That includes WS-Security digests and HTTP Digest exchanges, as well as snapshot GETs on the same client. The proxy usually cannot reach the camera, so the device shows as offline.

**Fix:** add `.no_proxy()` to the builder, the same as discovery.

### CORE-1 (minor): a percent-encoded sensitive query key is not redacted

**Location:** `src/camdeck-core/src/redact.rs:43-44` and `:55-60`.

**Problem:** `is_sensitive` matches the raw, still-encoded key. `redact_url` is what `RtspUrl`'s `Debug` prints (`source.rs:42`).

**Evidence:** scratch test `qc_percent_encoded_sensitive_key_not_redacted`. The input `rtsp://cam/live?p%61ssword=FAKE-SECRET&channel=1` comes back unchanged, secret included.

**Fix:** percent-decode the key (`percent_encoding::percent_decode_str(key).decode_utf8_lossy()`) before matching. Keep the original spelling in the output.

### DEP-1 (minor): unused dependencies

**Location:** `src/camdeck-config/Cargo.toml:24` (`uuid`), and `src/camdeck-lan/Cargo.toml:16` (`fastrand`) and `:25` (`thiserror`).

**Evidence:**

- `cargo check -p camdeck-config` prints ``warning: unused dependency `uuid` `` at `src\camdeck-config\Cargo.toml:24`.
- `grep -rn "fastrand\|thiserror" src/camdeck-lan` matches only the two `Cargo.toml` lines.
- `camdeck-media` also has unused-dependency warnings: `ffmpeg-sys-next`, `retina`, `time`, `tracing` and `windows`. These are expected to be used by later media tasks, so they are not counted here.

**Fix:** remove the three dependencies, or move them to `[dev-dependencies]` if a test needs them.

### TEST-1 (minor): no test covers the paths above

The existing suites pass, but none of them exercises the paths in CFG-1, MED-1, MED-2, LAN-4 or CORE-1. Each scratch test above is small and deterministic and can be added as a regression test when the fix lands:

- `store.rs` tests: the backup mtime case.
- `session::tests`: refresh, GPU and hidden cases.
- `tests/onvif_device.rs` or the `provider.rs` unit tests: the `update_device` order.
- `redact.rs` tests: the encoded key.

## Checked and found fine

**camdeck-core:**

- `SecretString` handling and `Debug` redaction of `DeviceSpec` and `RtspUrl` userinfo.
- `Backoff`: 1 s doubling to 30 s, ±20 % jitter, `attempt` counting.
- The `Error` and `MediaError` mapping, and `retry_policy`.
- ids, caps, frame and the `Provider`/`Device` traits match plan T2/T5.

**camdeck-config:**

- Atomic write: temp file, flush, then rename.
- Migration: version 0 and current are accepted; future versions are refused.
- Model defaults.
- `DataDir` resolution.
- The keyring store:
  - raw-byte blobs, `CRED_MAX_CREDENTIAL_BLOB_SIZE` = 2560 enforced, target-name modifier honoured;
  - failed init maps to `Unavailable`;
  - the `to_vec` → `String` → `SecretString` path does not leave a second plaintext copy.

**Importer (T4):**

- `NEVER_READ` files are skipped by name, case-insensitively.
- 4 MiB read cap.
- Files are opened read-only, and Ezviz Studio files are never written.
- INI decoding handles UTF-8 BOM, UTF-16 LE/BE BOM and a Latin-1 fallback.
- `Key`/`PermanentKey` are never decoded, and parse errors carry positions only.
- PlayScene windows are 0-based, matching the fixture.
- Photo path, `import_done` and paths are correct.

**camdeck-lan:**

- The WS-Security digest follows the ONVIF Core spec.
- HTTP Digest fallback.
- `rebase()` pins camera-advertised URLs to the configured host and port.
- Userinfo is stripped from stream and snapshot URIs.
- XML depth limit, no DTD or entity expansion, 1 MiB SOAP cap.
- HTTPS XAddrs are refused as `NotSupported`.
- PTZ queue coalescing, and `Stop` supersedes queued moves.
- Velocities are clamped and NaN becomes 0.
- RTSP preset fallback applies only on `Offline`, `Timeout` or `NotSupported`.
- WS-Discovery checks `RelatesTo` and de-duplicates.
- `services()` caches only after success: HTTP 5xx maps to the fatal `Offline`, which is not cached.

**Media session (T10):**

- The full state × event table matches the plan's transition test.
- Auth and 401/403 go to `AuthFailed` with no auto-retry.
- `SecretStoreUnavailable` retries every 60 s without advancing the backoff.
- Non-retryable errors stop at `ProviderUnavailable`.
- Make-before-break commit and abort.
- Stale ticks are ignored.
- Hidden pause at exactly 10 s, re-armed on `open()`.
- `Close` from every state.
- No `unwrap` and no clock reads in `next`.

## Candidates dropped after verification

| Candidate | Why it was dropped |
|---|---|
| LAN: `services()` caches empty services after transient errors | HTTP 5xx and timeouts map to fatal errors and are returned, not cached. No transient path reaches the cache. |
| LAN: `ContinuousMove` timeout truncated to whole seconds | Every caller in the plan passes 1 s (T22). Rounding down can only stop earlier. |
| LAN: duplicated `percent_decode`, local `PtzPreset` struct, host-check differences, snapshot MIME default | Style or hygiene only. No failing input found (`connect` runs `check_host` before `preset_url`). |
| MED: `Resume` ignored in `Live` | After a real suspend, `healthy_since` is old, so `leave_live` resets the backoff on the next failure anyway. The plan only requires reset from `Reconnecting`/`SecretStoreUnavailable`. |
| MED: `ExpiresSoon` dropped outside `Live`; `STALL`/`REFRESH_LEAD` not used in `session.rs` | Lead and stall timing belong to the runner (T17), which is still a stub. No failure can be shown in T10. |
| MED: `invalid_streak` not reset by `Offline`/`Timeout` | A network failure between invalid-data errors says nothing against Image Encryption. The behaviour is defensible. |
| MED: huge `retry_after` panics | Disproved on Windows: the scratch test passes. Reported as MED-3 instead. |
| Config: keyring non-UTF-8 blob path | Only affects blobs written by other programs. No secret copy is left behind. |
