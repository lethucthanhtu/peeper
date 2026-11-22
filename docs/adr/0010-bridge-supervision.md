# ADR-0010: Bridge supervision: Job Object, backoff, circuit breaker

- Status: accepted
- Date: 2026-11-22

## Context

The requirement is "A crashing bridge never crashes the app". Bridges are third-party processes, and they may crash, hang, leak memory or print garbage ([prior-art-and-bridge-protocol §2.2, §2.9]).

## Decision outcome

- **Spawn.** Each bridge starts inside its own Job Object, using `PROC_THREAD_ATTRIBUTE_JOB_LIST`. The job sets KILL_ON_JOB_CLOSE, DIE_ON_UNHANDLED_EXCEPTION, a process memory cap (256 MB by default) and an active-process cap.
- **Health checks.** The core sends `$/ping` every 10 s and kills the bridge after 3 missed replies.
- **Protocol violations.** Any of these gets the bridge killed: non-protocol output on stdout, frames over 4 MiB, invalid JSON.
- **Timeouts.** A request timeout fails only that call.
- **States.** STARTING, RUNNING, INCOMPATIBLE, CRASHED, BACKOFF, DISABLED.
- **Backoff.** Restart delay starts at 1 s and doubles up to 5 min, with ±20 % jitter.
- **Circuit breaker.** 5 crashes in 10 min → DISABLED until the user retries.
- **Restart.** The core replays `initialize`, `account.connect` and every active `stream.open`. `rtsp` sessions keep playing during a restart.
- **Logs.** The bridge's stderr is redacted and written to `bridge-<id>.log`.

## Consequences

- Good: the OS guarantees cleanup even if the core is killed.
- Bad: the supervisor code is Windows-specific (`unsafe` in `camdeck-bridge-host`). It is tested with the fake bridge's fault switches.

## Sources

[prior-art-and-bridge-protocol §2.2, §2.6, §2.9, §2.10].
