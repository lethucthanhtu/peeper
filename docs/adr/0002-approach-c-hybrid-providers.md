# ADR-0002: Hybrid providers: in-process LAN, out-of-process bridges (approach C)

- Status: accepted
- Date: 2026-11-22

## Context

The owner's EZVIZ H8c reports RtspSupport, PtzSupport and SubStreamSupport = 1 ([ezviz-studio-inspection §0]). Imou/Dahua cameras expose standard RTSP and ONVIF ([imou-protocols §1, §2]). The cloud and P2P paths are proprietary, paid (EZVIZ Open Platform costs $599.99/yr after the trial, [ezviz-protocols §5.3]) or sensitive under the vendors' ToS ([imou-protocols §4]). Prior art (go2rtc, Frigate, Scrypted, HA) keeps standard protocols separate from vendor plug-ins ([prior-art-and-bridge-protocol §1.3]).

## Decision drivers

- v1 must work with LAN RTSP/ONVIF only: no reverse-engineering and no cloud.
- Future vendor support must not be able to crash the app.
- One media pipeline and one capability model ([imou-protocols §6]).

## Considered options

- A: LAN only, monolithic, with no plug-in seam.
- B: everything, including LAN, as out-of-process plug-ins.
- C: an in-process `lan` provider for RTSP/ONVIF, plus out-of-process bridges over a versioned stdio protocol. Every provider returns source descriptors to one core media pipeline.

## Decision outcome

C. With A, vendor support would always mean changing the core. B pays the IPC and process cost (against the RAM target) for the protocol that every camera uses. C keeps the common path in-process and isolates the risky part. v1 ships only the bridge protocol crate, the supervisor and a reference fake bridge. It ships no vendor bridge ([prior-art-and-bridge-protocol §1.4, §4]).

## Consequences

- Good: v1 delivers with standard protocols only, and vendor support can be added later without changing the core.
- Good: bridges never touch media bytes for `rtsp` descriptors, so a bridge crash does not stop live tiles.
- Bad: two implementations of one trait set (`lan` and `BridgeProvider`) must be kept in sync.

## Sources

[ezviz-studio-inspection §0], [ezviz-protocols §5.3, §6], [imou-protocols §1, §2, §4, §6], [prior-art-and-bridge-protocol §1.3, §1.4, §4].
