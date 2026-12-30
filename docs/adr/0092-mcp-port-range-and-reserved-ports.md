# ADR-0092: MCP port range and Windows-reserved ports

- Status: Accepted
- Date: 2026-12-30
- Supersedes: the port-range choice in ADR-0047

## Context

Peeper previously selected new MCP HTTP ports from 49152-65535. Windows can reserve
TCP ports in that range at boot. A bind to a reserved port can fail with
`PermissionDenied`, just like an exclusive bind to a port held by another listener.
Treating both failures as "in use" gives the user the wrong diagnosis. Probing an
unheld loopback port with `connect` can also take about two seconds on Windows.

## Decision

- Select new ports from 40000-49151, inclusive.
- Keep every already-saved port unchanged. Do not migrate or silently replace it.
- On `AddrInUse`, report `PortBusy` without probing.
- On `PermissionDenied`, make one loopback TCP connect probe with a 200 ms timeout.
  A successful connection means `PortBusy`; refusal or timeout means `PortReserved`.
  Close a successful probe connection immediately.
- Report other bind errors as `Failed`.
- The panel describes a reserved port and offers the existing choose-another-port
  action. A failed run is not retried while that run remains active; disabling and
  re-enabling access, regenerating the token, or restarting Peeper starts it again.

## Consequences

The panel can distinguish a responding loopback listener from a likely Windows
reservation. A `PermissionDenied` bind may add about 200 ms to the synchronous start
path on the UI thread; no probe is made for other bind error kinds, and there is only
one probe per failed bind. A non-listening bind or a full listen backlog may also
look like a reservation because the probe cannot connect. Existing ports at or above
49152 remain supported.

## Verification

The classifier has unit coverage for reserved, busy, and failed results, including
that `AddrInUse` does not invoke the probe. The probe is tested against a real
exclusive loopback listener. UI tests assert the reserved-port message and both
available new-port actions.
