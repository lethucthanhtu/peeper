# ADR-0017: Push-to-talk over the LAN ONVIF RTSP backchannel

- Status: accepted (amended 2026-12-07: ADR-0050 fixes the H8c's empty `RTP-Info:` header in the PLAY reply; "Talk works" is not verified on the H8c until the owner's live test; amended 2026-12-07 by ADR-0054: talk is full duplex by default)
- Date: 2026-11-25

## Context

The owner wants to talk through a camera's speaker from a tile. ADR-0015 shipped listen only and kept `AudioCaps.talk` false, because the EZVIZ H8c's ONVIF profile does not confirm a backchannel offline (`docs/recon/ezviz-talk.md`). ONVIF Streaming Spec §5.3 defines a standard way: a DESCRIBE with `Require: www.onvif.org/ver20/backchannel` makes the camera add an `a=sendonly` audio track to the SDP. The client SETUPs that track and sends RTP to it. retina 0.4.22 can describe and send on such a track.

Requirements:
- No new crate. Capture uses the `windows` crate (WASAPI), as the listen path does.
- Nothing is sent while the user is not pressing talk.
- Only one tile talks at a time. The mic button shows only on tiles that can talk.
- The change stays small and separate from the capability-v2 work. It sets one flag; it does not reshape `Capabilities`.

## Considered options

1. **ONVIF backchannel on a separate RTSP session per press, G.711 from WASAPI capture.** Chosen.
2. **The backchannel on the tile's own viewing session.** Rejected. The `Require` header has to be on that session's DESCRIBE, so every viewing session would depend on how the camera handles it. Some cameras answer 551 and refuse the whole session. A talk failure would also drop the video.
3. **One long-lived talk session per tile that sends silence when the button is up.** Rejected. It breaks "nothing is sent while not pressed" and keeps the camera speaker path open.
4. **EZVIZ cloud talk (VTDU/TTS through `ezviz-cas`).** Not now: 3–5 weeks of reverse engineering. See the follow-up in `docs/recon/ezviz-talk.md`.
5. **AAC or G.726 encoding.** Rejected for v3.1. It needs an encoder, either FFmpeg's encoder path or a new crate. Formats other than G.711 are reported by the probe as unsupported.

## Decision outcome

**Option 1.**

- **Probe** (`camdeck_media::talk::session::probe`, `composition/talk.rs`).
  - About 3 s after a LAN tile starts, the app sends one read-only DESCRIBE with the backchannel requirement. It uses the tile's own URL, username and secret.
  - Every `a=sendonly` audio track is listed. PCMU/8000/1 and PCMA/8000/1 are supported; any other format is logged and marked unsupported.
  - A 551 reply or a missing supported track means no talk.
  - The result sets `caps.audio.talk` for that tile in `Tiles::capabilities`. Providers still report `talk = false`.
  - `camdeck --probe-talk <id|name>` prints the same result for diagnostics. It never prints the URL or the credentials.
- **Capture** (`talk::capture`).
  - The default capture endpoint is opened in WASAPI shared mode at its mix format.
  - The audio is downmixed to mono and linearly resampled to 8 kHz.
  - A missing device maps to `MicError::Missing`. `E_ACCESSDENIED` (Windows privacy setting) maps to `MicError::Denied`. Each shows its own error banner.
- **Encode and packetize** (`talk::g711`, `talk::packetizer`).
  - G.711 µ-law or A-law is computed in code, with no tables.
  - Packets are 160-sample (20 ms) frames. The RTP timestamp advances by 160 per frame, and the marker bit is set on the first frame.
- **Send** (`talk::session::start`).
  - Each press opens a new RTSP session: DESCRIBE with `Require`, SETUP of the sendonly track over TCP interleaved, then PLAY.
  - RTP packets go on the RTSP TCP connection through retina's sending sink. retina writes the RTP header and the RTCP sender reports.
  - Polling the receive side answers RTCP and sends retina's keepalive.
  - Release drops the `TalkHandle`. Its stop channel closes and the session tears down (TEARDOWN, then the socket closes).
- **App state** (`crate::talk::TalkState`, pure, unit tested).
  - Each frame, the UI reports which tile the user holds talk on. The hold comes from the mouse held on the one mic button of the view (the tile hover bar, or the focus view's tool bar) or from Space held on the keyboard-focused tile.
  - `TalkState::hold` turns changes into `Effect::StartTalk(id, seq)` and `Effect::StopTalk(id)`. A new hold stops the old tile first, so only one tile talks.
  - The hold is dropped when the window loses focus or playback covers the grid.
  - Each start gets a sequence number, and updates from an older talk are ignored.
  - After a failure, talk restarts only on a new press. A held button never retries in a loop.
  - Removing or editing a camera forgets its talk. Stopping the tile aborts the talk task.
- **Half-duplex, no AEC.** Amended by ADR-0054: talk is now full duplex by default, and this half-duplex behaviour applies only when `[media] mute_live_while_talking` is on.
  - While a tile talks, `ui::audio::sync` mutes that tile's listen audio, so the camera does not hear itself. The user's audio choice is kept and comes back on release.
  - There is no acoustic echo cancellation. With listen on and laptop speakers, the user may hear an echo; headphones avoid it.
- **UI.**
  - A "talking" pill on the tile, with "…" while connecting.
  - Error banners for: mic missing, mic access denied (with a pointer to the Windows privacy setting), camera has no supported talk channel, camera refused the credentials, and generic failure.

## Consequences

- Talk works only on LAN cameras whose RTSP server implements the ONVIF backchannel with G.711. Cameras that answer 551 or offer only AAC show no mic button.
- Each talk press is one extra RTSP session on the camera. Cameras with a low session limit may refuse it while sub and main streams are also open; that shows as the generic failure banner.
- The probe adds one DESCRIBE per LAN tile start. It is read-only (no SETUP, no PLAY) and runs after the tile's own connection has started.
- The latency between press and sound is one RTSP handshake (about 100–300 ms on a LAN).
- Cloud (EZVIZ bridge) tiles never get `talk`. That needs a bridge method and a cloud talk path (`docs/recon/ezviz-talk.md`).

## Tests

- No real camera is needed: a fake RTSP server checks the `Require` header, SETUP of the sendonly track, and interleaved PCMU RTP on the right channel. It also checks that 551 maps to no talk and 401 to an auth error, that a missing mic fails before any RTSP, and that dropping the handle sends TEARDOWN.
- Also covered: G.711 encoder vectors, 20 ms framing and timestamps, `TalkState` transitions, the hold reporting rules, and muting a talking tile without losing its audio choice.
