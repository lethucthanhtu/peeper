# ADR-0004: RTSP client: retina over TCP interleaved, with reconnect in the app

- Status: accepted
- Date: 2026-11-22

## Context

All v1 live video is RTSP. EZVIZ uses `/Streaming/Channels/101|102` ([ezviz-protocols §1.2]) and Dahua/Imou uses `/cam/realmonitor?channel=1&subtype=0|1` ([imou-protocols §1]). EZVIZ SDP can be non-standard, and H.265 is common ([ezviz-protocols §1.3]).

## Considered options

1. retina (pure-Rust RTSP), with FFmpeg used only for decode.
2. FFmpeg avformat for both RTSP and decode.
3. GStreamer rtspsrc.

## Decision outcome

Option 1 ([rust-stack "RTSP"]):

- Transport is always RTP over TCP interleaved, because retina has no UDP reorder buffer.
- Reconnect, stall detection and backoff (1 s → 30 s, ±20 %) are CamDeck's job.
- ONVIF `GetStreamUri` provides the URL when it is available. Brand presets are kept as data and used as the fallback ([ezviz-protocols §1.2], [imou-protocols §6]).

Option 2 remains a possible per-camera fallback. It is adopted only if the on-device H8c check ([ezviz-protocols §7]) fails with retina.

## Consequences

- Good: memory-safe parsing, and control over buffers and back-pressure.
- Bad: CamDeck must handle the quirks itself, using lenient SDP options and a quirk table kept as data ([prior-art-and-bridge-protocol §3.3]).

## Sources

[rust-stack "RTSP"], [ezviz-protocols §1.1–§1.3, §7], [imou-protocols §1, §6], [prior-art-and-bridge-protocol §3.3].
