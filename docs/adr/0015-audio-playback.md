# ADR-0015: Camera audio playback (listen) through FFmpeg and WASAPI on the video clock

- Status: accepted
- Date: 2026-11-24

## Context

EZVIZ H8c cameras (and generic ONVIF cameras) send audio next to the video: G.711 µ-law or A-law, or AAC. The audio arrives over LAN RTSP (retina) or inside the EZVIZ MPEG-PS stream that `helpers/ezviz-cas` demuxes. The owner wants to listen to one tile at a time from the grid. Two-way talk is a separate question; see `docs/recon/ezviz-talk.md`.

Requirements:
- No new audio crate. Decoding uses the FFmpeg that is already shipped, and output uses the `windows` crate.
- Muted by default. A muted tile holds no decoder, no thread and no WASAPI client.
- Audio never blocks or delays video. Late audio is dropped.
- Only one tile plays. A hidden, paused or playback-covered tile stops playing.
- Recordings keep the audio when the container allows it.

## Considered options

1. **FFmpeg avcodec decode + WASAPI shared mode, timed on the video clock**. The decoders are `pcm_mulaw`, `pcm_alaw` and `aac`, with ADTS framing. The output is an `IAudioClient` at the mix format. Samples are converted to f32 and resampled linearly per channel. Chosen.
2. **cpal / rodio crate**. Rejected: a new dependency tree (the brief forbids it), and its own threading model.
3. **Hand-written G.711 tables + Symphonia for AAC**. Rejected: a second decoder stack next to FFmpeg, and a new crate.
4. **WASAPI exclusive mode or a fixed format**. Rejected: it fights other apps for the device, and the device may not support the format.
5. **Play on arrival (no clock)**. Rejected: lip sync drifts as the network jitters, and nothing bounds latency.

## Decision outcome

**Option 1**, in `src/camdeck-media/src/audio/`:

- **Sources.**
  - LAN RTSP (`pipeline/demux.rs`):
    - The first *receiving* audio stream in `pcmu`, `pcma` or `mpeg4-generic` is set up best effort. A failed SETUP leaves the session video-only.
    - AAC access units get a 7-byte ADTS header built from the stream's AudioSpecificConfig.
  - EZVIZ cloud: `helpers/ezviz-cas` keeps the PS audio PES (stream ids 0xC0–0xDF, G.711 or AAC). It writes them as pipe records of type 4 (AAC), 5 (µ-law) or 6 (A-law), with `[u32 len][u8 type][u64 pts_us][payload]`.
  - The bridge advertises this with the `audio` cap (protocol 1.1, `docs/bridge-protocol.md`).
- **Decoder.** FFmpeg avcodec through `ffmpeg-sys-next` (no new feature). It is created lazily on the player thread when the first packet arrives after unmute, and dropped on mute.
- **Output.** `AudioSink` trait, with two implementations:
  - `WasapiSink`: COM MTA on its own thread, `IAudioClient` shared mode, a 200 ms buffer at the device mix format (f32), and `IAudioRenderClient`.
  - `FakeSink`, used in tests.
  - Volume is applied to the samples in software, and stays per tile.
- **Sync.**
  - Each packet carries a PTS on the video clock:
    - RTSP: the audio RTP elapsed time is added to the video PTS of the stream start, since both start together at PLAY.
    - PS: the SCR/PTS clock is shared with the video.
  - The pipeline reports `video_shown(pts)` when a frame is presented, which anchors the audio clock to the wall clock.
  - Audio more than **300 ms** late is dropped. Audio more than 5 s off re-anchors. Early audio waits, polled every 5 ms, bounded at 500 ms of pending audio.
  - Audio never feeds back into video.
- **Threading.**
  - Each tile has one `AudioTap` (shared by Runner and TileHandle).
  - The pipeline pushes packets with a non-blocking `try_send` into a bounded queue of depth 40. When the queue is full, packets drop; the demux never waits.
  - While enabled, one `camdeck-audio` player thread owns the decoder, resampler and sink.
  - Muting joins the thread and frees all of them. `live_objects()` counts them, and tests assert it stays 0 while muted.
  - A stream change (reconnect, codec change) calls `reset_stream()`.
- **UI.** `AppState.audio.on: Option<DeviceId>` is the one unmuted tile.
  - `ui::audio::sync` runs every frame. It enables a tile only when that tile is unmuted *and* shown (`grid.shown`, no playback overlay). It sends `Msg::StopAudio` when the unmuted tile is hidden.
  - A minimised window stops the video clock, so audio stops too.
  - The speaker button is hidden when the stream has no audio. The volume slider (0–100 %) sits in the tile's overflow menu.
- **Recording.** `recorder.rs` muxes **AAC** as a second fMP4 track (time base 1/sample rate, 1024 samples per frame). **G.711 is not muxed**: MP4 has no widely played G.711 sample entry, and transcoding would add an encoder. G.711 cameras record video only.
- **Talk.** Not shipped here; the `talk` cap stays `false`. Superseded for LAN cameras by ADR-0017 (ONVIF backchannel push-to-talk).
  - The H8c's ONVIF profile does not confirm a backchannel offline.
  - retina 0.4 can describe sending streams, so a LAN backchannel is a later, isolated change if a camera advertises it.
  - Cloud talk (EZVIZ talk service) needs its own protocol work; the estimate is in `docs/recon/ezviz-talk.md`.

## Consequences

- Good: no new crate and no new DLL. Muted tiles cost nothing beyond an empty `AudioTap`.
- Good: video timing is untouched. The worst case for audio is silence, never a stall.
- Good: `AudioSink` keeps WASAPI out of tests, and fixtures cover G.711 and AAC decoding.
- Bad: linear resampling is basic. It is fine for 8–16 kHz speech, but not for hi-fi audio.
- Bad: G.711 recordings have no sound.
- Bad: audio follows the video clock, so a tile whose video stalls goes silent too.

## Sources

- `src/camdeck-media/src/audio/` (mod.rs, decode.rs, sink.rs).
- `src/camdeck-media/src/pipeline/` (demux.rs, pipe.rs, mod.rs).
- `src/camdeck-media/src/recorder.rs` and `src/camdeck-media/src/runner.rs`.
- `helpers/ezviz-cas/src/ps.rs` and `helpers/ezviz-cas/src/stream.rs`.
- `src/camdeck-app/src/state.rs` (AudioState, Msg::ToggleAudio/SetVolume/StopAudio).
- `src/camdeck-app/src/ui/audio.rs` and `src/camdeck-app/src/composition/tiles.rs`.
- `docs/bridge-protocol.md` and `docs/recon/ezviz-talk.md`.
