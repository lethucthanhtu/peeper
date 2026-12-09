# ADR-0062: MCP confirmation modes

- Status: Accepted
- Date: 2026-12-08

## Context

Q-06 asks whether MCP confirmation depends on the AI agent's mode. The existing access and
control switches remain the outer gates, but users need a per-call choice that can limit a
connected agent's ability to act without disabling useful reads.

## Options

- Keep the two existing switches only. This is simple, but every enabled control call runs
  without a per-call user decision.
- Ask before every call. This gives the strongest per-call oversight, but interrupts harmless
  reads and status checks.
- Offer `never`, `control` and `all` modes. This preserves uninterrupted reads by default while
  allowing users to require approval for all calls or none.

## Decision

Add a persisted MCP confirmation mode with `control` as the default. `never` asks for no calls;
`control` asks before control actions; `all` asks before control actions and reads. The existing
access and control switches are checked first and always win. A pending approval names the client
and describes the action in plain language; Allow once, Allow for this session and Deny are
keyboard-accessible choices. No answer within 60 seconds denies the call.

## Consequences

- Calls that require approval pause until the user responds; timeout and denial are explicit MCP
  errors, and an unanswered prompt never runs the action.
- Session approval avoids repeated prompts for one agent connection; it ends when that connection closes.
- The policy, the prompt queue and the timeout live in mcp_confirm.rs behind the Confirmation trait; pp.rs only forwards jobs and runs what comes back.
- New tool calls must retain their read/control classification so `control` mode cannot silently
  default a new action to a read.
- The policy setting and its UI are separate from the existing access and control switches.
