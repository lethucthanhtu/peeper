# ADR-0010: Bridge supervision: Job Object, backoff, circuit breaker

- Status: accepted
- Date: 2026-11-22

## Context

The requirement is "A crashing bridge never crashes the app". Bridges are third-party processes, and they may crash, hang, leak memory or print garbage ([prior-art-and-bridge-protocol §2.2, §2.9]).

## Decision outcome

- **Spawn.** Each bridge starts inside its own Job Object, using `PROC_THREAD_ATTRIBUTE_JOB_LIST`. The job sets KILL_ON_JOB_CLOSE, DIE_ON_UNHANDLED_EXCEPTION, a process memory cap (256 MB by default) and an active-process cap.
- **Start.** `initialize` must be answered within 10 s, otherwise the start counts as a crash.
- **Health checks.** The core sends `$/ping` every 10 s and kills the bridge after 3 missed replies in a row. Any inbound message resets the counter, and misses are not counted while a `login.*` request is outstanding. Bridges must answer `$/ping` concurrently with other requests.
- **Back-pressure.** Writes to the bridge's stdin time out after 5 s, and a bridge that stops reading is killed.
- **Protocol violations.** Any of these gets the bridge killed: non-protocol output on stdout, frames over 4 MiB, invalid JSON, more than 64 outstanding requests. −32601 is not a violation; it means NotSupported.
- **Timeouts.** A request timeout fails only that call.
- **States.** STARTING, RUNNING, INCOMPATIBLE, CRASHED, BACKOFF, DISABLED.
- **Backoff.** Restart delay starts at 1 s and doubles up to 5 min, with ±20 % jitter.
- **Circuit breaker.** 5 crashes in 10 min → DISABLED until the user retries.
- **Restart.** The core replays `initialize`, `initialized` and `account.connect` for accounts with stored credentials. Streams are **not** replayed: `rtsp` sessions keep playing because media goes straight to the camera, and each tile calls `stream.open` again only when its own state machine needs a new source (architecture §4.9). Stale session ids are never closed.
- **Logs.** The bridge's stderr is redacted and written to `bridge-<id>.log`, with lines cut at 8 KiB, a 64 KiB/s rate cap (with a drop marker) and 10 MB per day. The file holds one UTC day: on its first write of a day the writer renames a file from an earlier day (or one over 10 MB) to `bridge-<id>.log.1`, replacing any older one, so the file length is today's bytes and the daily cap stays correct across restarts. If the rename fails, logging continues in the same file with one notice line.

## Consequences

- Good: the OS guarantees cleanup even if the core is killed.
- Bad: the supervisor code is Windows-specific (`unsafe` in `camdeck-bridge::host::job`). It is tested with the fake bridge's fault switches.

## Sources

[prior-art-and-bridge-protocol §2.2, §2.6, §2.9, §2.10].
