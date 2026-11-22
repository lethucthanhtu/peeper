# V1 code review: bridge side (camdeck-bridge proto + host, camdeck-bridge-testkit)

- Reviewed: `main` at `bb6a57f`. Covers T3 (proto), T13 (host), T8 (fake bridge), T12 (conformance runner) and their tests.
- Measured against: `docs/bridge-protocol.md` (bp) and arch §5.1/§7.1.
- Baseline: `cargo nextest run -p camdeck-bridge -p camdeck-bridge-testkit -p camdeck-tests --all-features` passes 100/100.
- How findings were checked: a throwaway integration test `src/camdeck-bridge/tests/zz_review_scratch.rs` holds one test per runtime finding. Each test asserts the correct behaviour, so it fails while the bug exists. The file was run and then deleted; nothing in product code changed. Static findings quote the code that proves them.

Totals: **0 blocker, 4 major, 10 minor.**

## Major

### BR-01 (major): a bridge-supplied secret leaks into a host error string
- **Location:** `src/camdeck-bridge/src/host/rpc.rs:227-228`
- **Code:** `serde_json::from_value(v).map_err(|e| Error::Protocol(format!("{method}: unexpected result: {e}")))`
- **Why it leaks:** serde's `invalid type` errors quote the offending value, and an `Error::Protocol` string ends up in logs and UI.
- **Evidence:** a `stream.open` result whose `auth.secret` is a bare string instead of a `Secret` object:
  ```
  {"sessionId":"s","kind":"rtsp","url":"rtsp://h/x","codec":"h264","auth":{"username":"admin","secret":"FAKE-SENTINEL-PW"}}
  ```
  produces
  ```
  protocol error: stream.open: unexpected result: invalid type: string "FAKE-SENTINEL-PW", expected struct SecretValue
  ```
  Debug output carries the same text. A malformed `account.*`/`login.*` result that carries a token behaves the same way.
- **Fix:** never format the serde error. Report only `e.classify()`, `line`/`column` and the method name (for example `"{method}: result does not match schema ({:?})"`). Add a regression test that puts a sentinel secret in a wrongly typed field.

### BR-02 (major): the 10 MB/day stderr cap resets for every sink, and the log file is never rotated
- **Location:** `src/camdeck-bridge/src/host/stderr.rs:121-136` (state is per instance) and `:231-240` (reset and cap)
- **Why:** bp §11 (line 390) says "10 MB per day per bridge". `day_bytes`/`day_capped` live only in memory in each `StderrSink`. A bridge restart (the supervisor creates a new sink) or an app restart starts at 0 again. The file is opened for append and never rotated per day, so it grows without bound. A bridge that floods stderr and crashes 4 times in 10 min (the DISABLED threshold is 5) writes about 50 MB a day, and more across app restarts.
- **Evidence:** two `StderrSink::new` on the same path, same wall-clock day, each fed 200 s × 8 × 8 KiB lines (just under the 64 KiB/s rate cap), give a file of **19,988,546 bytes** (the assertion was ≤ 10,000,100).
- **Fix:** seed `day_bytes` from the file's current size when the file's mtime date is today, or roll the file per day (`<id>-YYYYMMDD.log`) and seed from that file's length. Keep N days.

### BR-03 (major): an undrained inbound channel stalls every response, `$/ping` included
- **Location:** `src/camdeck-bridge/src/host/rpc.rs:339-344` (`events.send(Inbound::Notification(..)).await` inside `read_loop`). The same pattern is at `:100-102` in `shut()`.
- **Why:** `read_loop` blocks on the bounded (64) events channel. Responses queued behind the 65th notification are never read, so every pending call, including the supervisor's `$/ping`, times out. That turns a slow consumer (UI busy, events burst) into "bridge hung" and a restart. It also hides a real hang because pings fail no matter what the bridge does.
- **Evidence:** the host never reads its events receiver. The peer writes 65 `event` notifications and then the ping reply. `call("$/ping", 2 s)` returns `Err(Timeout)` even though the reply is in the pipe.
- **Fix:** split the paths. Dispatch responses before any await on the events channel. Then either use `try_send` and drop or count notifications when full (with a violation or warning after N drops), or move notifications to an unbounded queue capped by bytes. In `shut()`, use `try_send` or a timeout so shutdown cannot block.

### BR-04 (major): conformance Check 4 never notices a bridge that replies to notifications
- **Location:** `src/camdeck-bridge-testkit/src/conformance/checks.rs:363-366`
- **Why:** bp §3 says unknown notifications MUST be ignored, and a JSON-RPC peer must never answer a notification. The check sends `conformance.unknownNotification` and `$/conformance.unknown`, but nothing inspects the inbox for a reply. A third-party bridge that answers every notification with a `-32601` error (`id: null`) still passes, and the host then receives unsolicited id-less errors (see BR-11).
- **Evidence:** in the code quoted above, the only later assertions are `call_err("conformance.unknownMethod", …)` and the `$/ping` call. Both match by id, so id-less frames are skipped.
- **Fix:** after the `$/ping` round trip, drain the buffered frames and fail if any of them is a response or error with `id` null or missing.

## Minor

### BR-05 (minor): the redactor misses `"secret"` keys inside escaped JSON
- **Location:** `src/camdeck-bridge/src/host/stderr.rs:64-66` (`mask_secret_fields` looks only for the literal `"secret"`)
- **Evidence:** `Redactor::default().redact(r#"{"msg":"sending {\"secret\":\"FAKE-SENTINEL-PW\"}"}"#)` returns the input unchanged, sentinel included. Bridges that log a request body as a string field (common with `tracing`) are not masked unless the exact value was registered with `add_secret`.
- **Fix:** also match `\"secret\"` followed by optional whitespace, `:` and an escaped string value, then mask up to the closing `\"`. Add the case to the redactor tests.

### BR-06 (minor): `WireStream.codec` is required, but the bp §14 transcript omits it
- **Location:** `src/camdeck-bridge/src/proto/methods.rs:554` against `docs/bridge-protocol.md:441`
- **Evidence:** `serde_json::from_value::<DevicesList>(<the §14 devices.list result>)` gives `Err("missing field `codec`")`. bp §6 (lines 176-177) shows `codec` on each stream, so either the transcript or the type is wrong. A bridge written from the transcript fails `devices.list`.
- **Fix:** decide in bp. Either add `codec` to the §14 transcript (preferred, since §6 implies it is required), or make it `Option<WireCodec>`.

### BR-07 (minor): the no-CAMDECK environment test checks nothing on a clean machine
- **Location:** `tests/bridge_host.rs:72-101` (`child_env_has_no_camdeck_vars`)
- **Evidence:** the test never sets a `CAMDECK_*` variable in the parent before it spawns the child. On a machine without such variables, the assertion at line 100 passes even if `JobSpawner` passes the full parent environment through.
- **Fix:** set `CAMDECK_HOME` and `CAMDECK_TEST_SECRET=FAKE` in the parent process (or a child test process) before `spawn`, then assert that neither appears.

### BR-08 (minor): conformance Check 12 ignores the exit code
- **Location:** `src/camdeck-bridge-testkit/src/conformance/checks.rs:757-763`
- **Evidence:** `wait_exit` is followed by `Ok(format!("exited with code {:?} …"))`. A bridge that panics on stdin EOF (exit 101) passes.
- **Fix:** `if status.code() != Some(0) { return Err(...) }`.

### BR-09 (minor): the fake bridge negotiates only on an exact version string
- **Location:** `src/camdeck-bridge-testkit/src/fake/mod.rs:333`
- **Evidence:** bp lines 115-116 say "picks the highest version it supports with the same MAJOR". If the host offers `["1.1"]`, the fake's `offered.iter().any(|v| v == PROTOCOL_VERSION)` is false and it returns -32001. A 1.1 host would therefore fail its own fake.
- **Fix:** parse `MAJOR.MINOR`, accept any offer with the same MAJOR, and reply with `min(offer, ours)`.

### BR-10 (minor): unbounded buffers in the conformance runner
- **Location:** `src/camdeck-bridge-testkit/src/conformance/mod.rs:351` (`mpsc::unbounded_channel()` for frames) and `:370-381` (the stderr `Vec` grows on every read)
- **Evidence:** a bridge under test that floods stderr (the fake has `--stderr-flood`) or stdout grows runner memory without limit for the whole 60 s `CHECK_TIMEOUT`.
- **Fix:** use a bounded frame channel (for example 256) and keep only the last 1 MiB of stderr.

### BR-11 (minor): a bridge error with `id: null` is dropped silently, and the matching call waits for its full timeout
- **Location:** `src/camdeck-bridge/src/host/rpc.rs:368-371` (`complete` returns early for non-numeric ids)
- **Evidence:** when the bridge cannot parse a host frame, it sends -32700 with `id: null` (bp §3). The host logs it at `debug` and the caller waits for its timeout (up to 120 s for login). A malformed host frame is then also never surfaced as a violation.
- **Fix:** treat an error reply with a null id as a protocol violation. Log it at `warn` and report `Inbound::Violation`, or fail the call if exactly one is pending.

### BR-12 (minor): `memory_limit_mb = 0` is accepted
- **Location:** `src/camdeck-bridge/src/host/manifest.rs:67-71`
- **Evidence:** only `mb > MAX_MEMORY_LIMIT_MB` is rejected. A manifest with `memory_limit_mb = 0` loads, and the job's `ProcessMemoryLimit` of 0 makes the bridge fail at startup with an unclear error.
- **Fix:** reject 0 (`ManifestError::MemoryLimit`) or treat it as "use the default".

### BR-13 (minor): blocking file I/O inside async `StderrSink::run`
- **Location:** `src/camdeck-bridge/src/host/stderr.rs:141` onward (`run` calls `write_line_at`, which uses `std::fs` writes)
- **Evidence:** every stderr line does a synchronous append on a tokio worker thread. With several bridges logging at the 64 KiB/s cap on a slow disk, the runtime workers stall.
- **Fix:** use `tokio::fs`, or a `BufWriter` flushed on a timer, or run the sink with `spawn_blocking`.

### BR-14 (minor): dead code, an unused dependency and a weak fixture
- `src/camdeck-bridge-testkit/Cargo.toml:31`: `tempfile.workspace = true` is never used in the testkit's src or tests (`grep -rn tempfile src/camdeck-bridge-testkit` finds only the Cargo.toml line). Remove it.
- `src/camdeck-bridge-testkit/src/fake/faults.rs:36,38`: `Faults::print_env` and `Faults::stderr_flood` are set by the bin (`bin/fake.rs:80-81`) but `serve()` never reads them, because the bin handles both itself. Remove the fields or the bin-side handling.
- `src/camdeck-bridge-testkit/src/fake/state.rs:55`: the fixture `password` is `"FAKE-TOKEN"`, the same string as the token. `--leak-secret` and redaction tests therefore cannot tell a password leak from a token leak. Use `"FAKE-PASSWORD"` here and in `tests/fixtures/fake-account.json`.

## Checked and found OK
- **Error codes:** `proto/codes.rs` matches all 12 codes in bp §10. `host/errors.rs` maps errors as in arch §7.1.
- **Framing:** 4 MiB cap, 64 outstanding requests and the 5 s write timeout are enforced, and malformed headers return errors without panicking.
- **Job Object** (`host/job.rs`):
  - `SPAWN_LOCK` covers both the inheritance toggling and `CreateProcessW`.
  - `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` holds only the three pipe ends, and `JOB_LIST` holds the job.
  - Limits set: `KILL_ON_JOB_CLOSE`, `DIE_ON_UNHANDLED_EXCEPTION`, memory and active-process.
  - The environment is minimal (PATH=exe dir, SystemRoot, TEMP/TMP).
  - Product code contains no other `Command::new` that could race the inheritable window.
- **Manifest:** `deny_unknown_fields`, the id regex, and an exec path check that is both lexical and canonical (inside the bridge directory).
- **Debug output:** `Child`/`ChildHandle` Debug prints only the pid.
- **Dependencies:** the testkit does not enable camdeck-bridge's `host` feature. The workspace sets `default-features = false`, and only `tests/` turns `host` on.
