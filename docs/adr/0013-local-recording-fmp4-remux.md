# ADR-0013: Local per-tile recording as fragmented MP4 via libavformat remux

- Status: accepted
- Date: 2026-11-24

## Context

CamDeck needs a per-tile "Record" button that saves the live camera stream to a local file. The stream is already H.264 or H.265 (HEVC) coming from the camera via the pipeline. Re-encoding would add CPU load, quality loss, and latency; we want a lightweight remux that preserves the original bitstream.

Key requirements:
- Zero-copy remux: H.264/H.265 elementary stream → fMP4 without re-encoding.
- Playable immediately: fragmented MP4 with `moov` at the start (no post-write atom fixup), so a crash or disk-full leaves a playable file.
- Runs inside the CamDeck process: no `ffmpeg` CLI subprocess, no extra process management.
- Controlled from the UI: Tile UI → reducer → Composition → TileHandle → Runner → Pipeline tap → Recorder writer thread.
- Disk-full handling: ENOSPC / Windows error 112 surfaces as `RecordError::DiskFull` so the UI can show a banner.

## Considered options

1. **libavformat (ffmpeg-sys-next) mp4 muxer** — Use the `avformat` feature of `ffmpeg-sys-next` (LGPL, dynamically linked `avformat-63.dll` already shipped for other reasons) to write fragmented MP4. `movflags=frag_keyframe+empty_moov+default_base_moof`, `frag_duration=2 s`, `AVFMT_FLAG_FLUSH_PACKETS`. Writer thread owns the muxer; pipeline tap calls `Recorder::push` (bounded `sync_channel` depth 128, non-blocking `try_send`, drops non-keyframes on overflow). Timestamps from arrival clock at 90 kHz time base.

2. **Plain MP4 with `moov` at end** — Write the whole stream and finalize with `av_write_trailer` that patches the `moov` atom. Rejected: a crash or disk-full leaves an unplayable file (no `moov`).

3. **Re-encode via libavcodec** — Decode and re-encode to MP4. Rejected: CPU, quality loss, latency, and it changes the bitstream (not a true local record of the camera feed).

4. **Hand-written pure-Rust fMP4 muxer** — Build `avcC`/`hvcC` extradata and `moof`/`mdat` boxes manually, ~400 more lines. Rejected: duplicates mature libavformat logic; more surface for bugs; LGPL `avformat` is already a runtime dependency.

5. **ffmpeg CLI subprocess** — Spawn `ffmpeg -i - -c copy -f mp4 ...` via stdin/stdout. Rejected: process management complexity, Windows console window handling, no direct error channel to UI, harder to guarantee fMP4 flags and roll-on-param-set behavior.

## Decision outcome

- Use **Option 1** (libavformat mp4 muxer) exclusively inside `src/camdeck-media/src/recorder.rs`. The `ffmpeg-sys-next` `avformat` feature and `avformat-63.dll` (LGPL, dynamic, already in the runtime DLL set) are allowed for MP4 muxing in `recorder.rs` only. RTSP input stays on `retina` (ADR-0004).

- Guardrails:
  - `scripts/check-deps.ps1` rule 2 still bans build/gpl/avdevice/avfilter.
  - New rule 2b fails on:
    - any `avformat_*`/`avio_*` call outside `recorder.rs`
    - `avformat_network_init` anywhere
    - `avformat_open_input` outside the recorder's tests
    - `avio_open` not using the recorder's `file_url()` (builds a `file:` URL from an absolute path only)
  - The workspace `Cargo.toml` enables `ffmpeg-sys-next` features `avcodec`, `avformat` and `swscale` only; `avformat` is the one feature this ADR adds.

- Recorder behaviour:
  - Bounded `sync_channel(128)`; non-blocking `try_send`; drop non-keyframes until next keyframe when full.
  - First keyframe opens the file via `Mp4::create`; new codec or changed parameter sets on a keyframe rolls to a new file via `Mp4::finish` + new `create`.
  - `movflags=frag_keyframe+empty_moov+default_base_moof`, `frag_duration=2 s`, `AVFMT_FLAG_FLUSH_PACKETS`.
  - Timestamps follow the stream's PTS (RTP / PS) rebased to 0 and kept monotonic at a 90 kHz time base, falling back to the arrival clock when absent, non-increasing, or jumping past 10 s; last sample duration 40 ms.
  - Writer thread named `camdeck-record`; shutdown wait bounded at 1 s (`RECORDING_CLOSE_TIMEOUT`).

## Consequences

- Good: Zero-copy remux preserves original H.264/H.265 quality and bitstream; no CPU for transcoding.
- Good: fMP4 with `empty_moov` is playable from the first fragment; crash or disk-full leaves a valid file.
- Good: Single Rust thread owns the muxer; non-blocking channel keeps the pipeline responsive; overflow backpressure is explicit (drop non-keyframes).
- Good: `avformat-63.dll` is already shipped; no new runtime dependency beyond LGPL `avformat`.
- Good: Disk-full detected at write time (`ENOSPC` / Windows 112) → `RecordError::DiskFull` → UI banner.
- Bad: `avformat` is LGPL; `THIRD_PARTY_NOTICES.md` must list it (already done for other ffmpeg features).
- Good: Timestamps follow the stream's own RTP / PS PTS rebased to 0, falling back to the arrival clock only when absent or discontinuous.
- Good: Hiding or pausing a recording tile stops only its decoder (`Action::StopDecoder`) while keeping the demux and record tap alive; showing the tile resumes decoding (`Action::ResumeDecoder`), and stopping or failing the recording while paused releases the session.
- Bad: A tile that reconnects or loses its stream stops the recording via `sync_record` — the writer finishes the file as-is.
- Bad: Extra guardrail complexity in `scripts/check-deps.ps1` to prevent `avformat` leakage outside `recorder.rs`.

## Sources

`src/camdeck-media/src/recorder.rs`; `src/camdeck-media/src/runner.rs` (Ctrl::Record, sync_record, start/stop_recording); `src/camdeck-media/src/pipeline/mod.rs` (Shared::set_recorder, tap); `src/camdeck-app/src/state.rs` (Msg::ToggleRecord, RecordEvent, Effect::StartRecording/StopRecording, record_dir); `src/camdeck-app/src/composition/mod.rs` (Effect handlers); `src/camdeck-app/src/composition/tiles.rs` (watch_recording, drain_updates, finish_recordings); `src/camdeck-app/src/composition/runtime.rs` (RECORDING_CLOSE_TIMEOUT); `scripts/check-deps.ps1` rule 2b (guardrail).