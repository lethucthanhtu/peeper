# ADR-0003: Bridge transport: stdio JSON-RPC 2.0 with LSP framing

- Status: accepted
- Date: 2026-11-22

## Context

Bridges (ADR-0002) may be written by anyone in any language, and they must be isolated from the core ([prior-art-and-bridge-protocol §2.1]).

## Decision drivers

- Any language can implement it. No ports, no firewall prompts, no auth on a socket.
- Easy to log and test, and validated against a schema.
- Versioned and forward compatible.

## Considered options

1. stdio, JSON-RPC 2.0, with LSP `Content-Length` framing.
2. Local gRPC or HTTP on loopback.
3. Named pipes with a custom binary protocol.
4. In-process DLL plug-ins.

## Decision outcome

Option 1. `docs/bridge-protocol.md` specifies it normatively as camdeck-bridge/1 ([prior-art-and-bridge-protocol §2.1–§2.7]):

- stdout carries protocol only, and stderr carries JSON log lines.
- The message shapes are the Rust types in `camdeck-bridge::proto`; the JSON Schema is generated from them with `schemars` and committed, with a staleness test (ADR-0011).
- `initialize` negotiates the `MAJOR.MINOR` version.
- Unknown fields are ignored.
- Error codes run from −32001 to −32099.

The others were rejected:

- Option 2 needs a listening socket and authentication for it.
- Option 3 is harder for third parties to implement.
- Option 4 breaks crash isolation.

## Consequences

- Good: LSP has already proven this framing, and a 12-check conformance tool can test any bridge ([prior-art-and-bridge-protocol §2.10]).
- Bad: JSON adds overhead. This is acceptable because media does not travel over this channel. Only control does; the reserved `pipe` kind uses a separate named pipe.

## Sources

[prior-art-and-bridge-protocol §2.1–§2.8, §2.10].
