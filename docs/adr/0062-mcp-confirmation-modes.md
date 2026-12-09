# ADR-0062: MCP confirmation modes

- Status: Accepted
- Date: 2026-12-08, updated 2026-12-09

## Context

Q-06 asks whether MCP confirmation depends on the AI agent's mode. The two Settings switches
(allow agents, let them control Peeper) stay the outer gates, but users need a per-call choice that
limits what a connected agent can do without switching off its useful reads.

## Options

- Keep the two switches only. Simple, but every enabled control call runs unasked.
- Ask before every call. The strongest oversight, but it interrupts harmless reads.
- Offer `never`, `control` and `all`. Reads stay uninterrupted by default, and a user can ask for
  more or less.

## Decision

A persisted mode, `control` by default. `never` asks for nothing; `control` asks before calls that
change something (`Call::needs_control`, which has no wildcard arm, so a new tool must be
classified before it compiles); `all` also asks before reads. A value this version does not know
reads as `control`, never `never`, and does not reset the rest of `config.toml`.

The switches and the panic latch are checked first, and again when the user answers, so they always
win and an open prompt cannot outlive them. A prompt names the agent (its `hello` name with control,
invisible and bidi characters removed) and the action in plain words, in the display language.
Answers: Allow once, Allow for this session, Deny; Deny holds the focus first.

**Session scope.** "Allow for this session" is a grant for one connection and one class of call:
`(connection, Read | Control)`. A Control grant also covers reads; a Read grant never covers
Control. It is dropped when the connection closes, when the mode or either switch changes, and when
the HTTP token is replaced. All HTTP agents share one connection (the `http` hello), so Peeper
cannot tell them apart: such a call cannot be remembered, the prompt hides the button and
every call asks.

**Timeouts.** The prompt waits 60 seconds, then the call is answered `timeout`. The order is
prompt (60 s) < app call limit (65 s) < `peeper-mcp` call limit (70 s) < HTTP request limit (75 s),
checked by compile-time assertions. A call whose agent already gave up is dropped, never run, even
if the user clicks Allow late; an answer after the deadline gets the timeout, not the action. A
queued prompt requests a repaint, and the main loop repaints once a second while one waits, so
expiry does not depend on the window being visible.

## Consequences

- Calls that need approval pause until the user answers; denial and timeout are explicit MCP
  errors, and an unanswered prompt never runs the action.
- The policy, queue, timeouts and panic latch live in `mcp_confirm` (`queue`, `gate`, `describe`)
  behind the `Confirmation` trait; `app.rs` only holds one gate and calls it once per frame.
- A new tool must keep its read or control classification, or `control` mode cannot be trusted.
- The settings row is its own module (`ui/mcp_confirm_row.rs`); `settings.rs` only places it.