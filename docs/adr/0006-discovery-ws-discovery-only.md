# ADR-0006: Discovery: ONVIF WS-Discovery only

- Status: accepted
- Date: 2026-11-22

## Context

EZVIZ has SADP and Dahua/Imou has DHDiscover; both are vendor protocols. ONVIF WS-Discovery (UDP 3702 multicast) works on both brands when ONVIF is enabled ([ezviz-protocols §3], [imou-protocols §3]).

## Considered options

1. WS-Discovery only, plus manual add.
2. WS-Discovery, DHDiscover and SADP.
3. Manual add only.

## Decision outcome

Option 1:

- Manual add (host, ports, user, secret, preset) is always available, because EZVIZ ONVIF needs firmware ≥ V5.3.8 and RTSP is off by default ([ezviz-protocols §1.1]).
- The `Manufacturer` field in a ProbeMatch suggests a preset.
- Whether to add DHDiscover or SADP after v1 is the owner's decision ([imou-protocols §3], [prior-art-and-bridge-protocol §4]).

## Consequences

- Good: one standard protocol and no vendor packet formats.
- Bad: cameras with ONVIF off are not found. The add dialog explains how to enable RTSP/ONVIF (EZVIZ onboarding, [ezviz-protocols §6]).

## Sources

[ezviz-protocols §1.1, §3, §6], [imou-protocols §3], [prior-art-and-bridge-protocol §4].
